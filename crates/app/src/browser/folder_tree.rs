//! The folder tree on the left: the drives, and the folders and files in them, listed as they're
//! expanded, folders first. A click on a row highlights it, and the browser selects its entry if
//! the open folder shows it. A double-click opens it: a drive or folder in the browser, which
//! expands it too, a photo in the viewer, and another file in its app, once the browser has
//! asked. A folder's arrow only expands or collapses it. The highlight follows the entry selected
//! in the open folder, where the tree shows it, or else is on the open folder. The drives are
//! checked every few seconds, so a card put in or taken out shows up.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, ClickEvent, Context, EventEmitter, ScrollStrategy, SharedString, Task,
    TestSupportExt as _, UniformListScrollHandle, Window, div, px, uniform_list,
};
use imangoe_core::browse::{self, Entry, EntryKind, ListOptions, Root, RootKind, compare_names};

use super::drag_drop::{Scroller, SharedZones, Zone, mark};

pub type NodeId = usize;

/// How often the drives are checked for a card put in or taken out.
const DRIVE_CHECK_INTERVAL: Duration = Duration::from_secs(2);

pub enum FolderTreeEvent {
    /// A click on a row: the browser selects the entry at this path, if the open folder shows it.
    Select(PathBuf),
    /// A double-click on a drive or folder: the browser opens it.
    Open(PathBuf),
    /// A double-click on a file: the browser opens a photo in the viewer, and asks before opening
    /// another file in its app.
    OpenFile { path: PathBuf, photo: bool },
    /// Drives came or went, or got or lost their cards: the roots of those drives.
    DrivesChanged(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Drive(RootKind),
    Folder,
    /// A photo, which the viewer shows.
    Photo,
    /// Any other file.
    File,
}

impl NodeKind {
    fn of(kind: EntryKind) -> Self {
        match kind {
            EntryKind::Folder => Self::Folder,
            EntryKind::Image(_) => Self::Photo,
            EntryKind::File => Self::File,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Children {
    Unloaded,
    Loading,
    Loaded(Vec<NodeId>),
    Failed,
}

#[derive(Debug)]
pub struct Node {
    pub path: PathBuf,
    pub name: String,
    pub kind: NodeKind,
    pub depth: usize,
    /// False for a drive with nothing in it, which can't be expanded.
    pub ready: bool,
    pub expanded: bool,
    children: Children,
    /// The path's components in lowercase, to match paths the way Windows does.
    key: Vec<String>,
}

impl Node {
    /// Whether it has an arrow that expands it: a drive that's ready, or a folder, even one found
    /// to have nothing in it. A file never has.
    pub fn can_expand(&self) -> bool {
        match self.kind {
            NodeKind::Drive(_) => self.ready,
            NodeKind::Folder => true,
            NodeKind::Photo | NodeKind::File => false,
        }
    }
}

/// What revealing a folder needs next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal {
    /// The folder is visible and selected.
    Shown(NodeId),
    /// What's in this node has to be listed first. It's marked as loading.
    Load(NodeId),
    /// A listing already under way has to finish first.
    Wait,
    /// The folder isn't in the tree: it's on no listed drive, or a folder on the way to it is
    /// hidden or can't be read.
    NotFound,
}

/// The tree's structure and state, kept apart from the view so it can be tested directly.
#[derive(Debug, Default)]
pub struct TreeModel {
    nodes: Vec<Node>,
    roots: Vec<NodeId>,
    /// The visible nodes, top to bottom.
    rows: Vec<NodeId>,
    /// The row highlighted.
    selected: Option<NodeId>,
}

impl TreeModel {
    /// Starts the tree over with these drives at the top.
    pub fn set_roots(&mut self, roots: Vec<Root>) {
        self.nodes.clear();
        self.selected = None;
        self.roots = roots
            .into_iter()
            .map(|root| {
                let kind = NodeKind::Drive(root.kind);
                self.add_node(root.path, root.name, kind, None, root.ready)
            })
            .collect();
        self.rebuild_rows();
    }

    /// Changes the drives at the top. A drive still there unchanged keeps the folders opened
    /// under it; one that came, or changed, such as a card reader that got a card, starts
    /// collapsed. The nodes of drives that went stay unused, so loads under way stay valid.
    pub fn update_roots(&mut self, roots: Vec<Root>) {
        let mut kept = Vec::with_capacity(roots.len());
        for root in roots {
            let kind = NodeKind::Drive(root.kind);
            let unchanged = self.roots.iter().copied().find(|&id| {
                let node = &self.nodes[id];
                (&node.path, &node.name, node.kind, node.ready)
                    == (&root.path, &root.name, kind, root.ready)
            });
            let id = match unchanged {
                Some(id) => id,
                None => self.add_node(root.path, root.name, kind, None, root.ready),
            };
            kept.push(id);
        }
        self.roots = kept;
        self.rebuild_rows();
    }

    pub fn rows(&self) -> &[NodeId] {
        &self.rows
    }

    pub fn row_of(&self, id: NodeId) -> Option<usize> {
        self.rows.iter().position(|&row| row == id)
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn selected(&self) -> Option<NodeId> {
        self.selected
    }

    pub fn select(&mut self, id: Option<NodeId>) {
        self.selected = id;
    }

    /// Expands or collapses a drive or folder. Returns it when what's in it has to be listed;
    /// it's then marked as loading.
    pub fn toggle(&mut self, id: NodeId) -> Option<NodeId> {
        if !self.nodes[id].expanded {
            return self.expand(id);
        }
        self.nodes[id].expanded = false;
        self.rebuild_rows();
        None
    }

    /// Expands a drive or folder, but not a drive with nothing in it, nor a file. Returns it when
    /// what's in it has to be listed: the first time, and again after it couldn't be. It's then
    /// marked as loading.
    pub fn expand(&mut self, id: NodeId) -> Option<NodeId> {
        let node = &mut self.nodes[id];
        if !node.can_expand() {
            return None;
        }
        node.expanded = true;
        let needs_load = matches!(node.children, Children::Unloaded | Children::Failed);
        if needs_load {
            node.children = Children::Loading;
        }
        self.rebuild_rows();
        needs_load.then_some(id)
    }

    /// Takes what's in a drive or folder once it's listed: its folders, then its files; `None`
    /// when it couldn't be read.
    pub fn finish_loading(&mut self, id: NodeId, listed: Option<Listed>) {
        let children = match listed {
            Some(Listed(entries)) => {
                let ids = entries
                    .into_iter()
                    .map(|(entry, key)| self.add_entry(entry, key, id))
                    .collect();
                Children::Loaded(ids)
            }
            None => Children::Failed,
        };
        self.nodes[id].children = children;
        self.rebuild_rows();
    }

    /// Whether what's in the drive or folder `id` has been listed.
    pub fn is_listed(&self, id: NodeId) -> bool {
        matches!(self.nodes[id].children, Children::Loaded(_))
    }

    /// The node at `path`, wherever the tree has listed it, shown or not.
    pub fn find(&self, path: &Path) -> Option<NodeId> {
        self.find_node(path, false)
    }

    /// The node at `path` if it's a row: the folders it's in are listed and expanded.
    pub fn find_shown(&self, path: &Path) -> Option<NodeId> {
        self.find_node(path, true)
    }

    fn find_node(&self, path: &Path, shown: bool) -> Option<NodeId> {
        self.find_key(&path_key(path), shown)
    }

    /// The node whose key is `target`, as [`TreeModel::find_node`] finds it.
    fn find_key(&self, target: &[String], shown: bool) -> Option<NodeId> {
        let mut candidates: &[NodeId] = &self.roots;
        loop {
            let id = candidates
                .iter()
                .copied()
                .find(|&id| target.starts_with(&self.nodes[id].key))?;
            let node = &self.nodes[id];
            if node.key.len() == target.len() {
                return Some(id);
            }
            match &node.children {
                Children::Loaded(children) if node.expanded || !shown => candidates = children,
                _ => return None,
            }
        }
    }

    /// The deepest node above `path`, if what's in it is listed: where a folder made at `path`
    /// shows, or the first of the folders made on the way to it. `None` when it isn't: they show
    /// once it is.
    pub fn loaded_above(&self, path: &Path) -> Option<NodeId> {
        let target = path_key(path);
        let mut candidates: &[NodeId] = &self.roots;
        let mut found = None;
        loop {
            let deeper = candidates.iter().copied().find(|&id| {
                let key = &self.nodes[id].key;
                key.len() < target.len() && target.starts_with(key)
            });
            let Some(id) = deeper else {
                return found;
            };
            let Children::Loaded(children) = &self.nodes[id].children else {
                return None;
            };
            found = Some(id);
            candidates = children;
        }
    }

    /// The drives and folders to list again to show `paths`, files and folders just made, or
    /// renamed, moved or copied in: the deepest one listed above each, and those of `paths`
    /// that are folders the tree has listed. Each folder's children are looked through once, not
    /// once a path, as an undo can put thousands back.
    pub fn to_list_again(&self, paths: &[PathBuf]) -> Vec<NodeId> {
        // The one above depends only on the folder a path is in: asked once a folder.
        let mut asked: HashSet<&Path> = HashSet::new();
        let above = paths
            .iter()
            .filter(|path| path.parent().is_none_or(|folder| asked.insert(folder)))
            .filter_map(|path| self.loaded_above(path));
        let listed = self
            .find_all(paths)
            .into_iter()
            .flatten()
            .filter(|&id| self.is_listed(id));
        let mut folders: Vec<NodeId> = above.chain(listed).collect();
        folders.sort_unstable();
        folders.dedup();
        folders
    }

    /// The node at each of `paths`, as [`TreeModel::find`] finds it, looking through each
    /// folder's children once rather than once a path.
    fn find_all(&self, paths: &[PathBuf]) -> Vec<Option<NodeId>> {
        // The children of each folder, by name, the first of each.
        let mut folders: HashMap<Vec<String>, Option<HashMap<String, NodeId>>> = HashMap::new();
        paths
            .iter()
            .map(|path| {
                let mut key = path_key(path);
                // A drive's own path is in no folder.
                if self.roots.iter().any(|&root| self.nodes[root].key == key) {
                    return self.find_key(&key, false);
                }
                let name = key.pop()?;
                let children = folders.entry(key).or_insert_with_key(|folder| {
                    let (_, children) = self.listed_children(folder)?;
                    let mut by_name = HashMap::with_capacity(children.len());
                    for &child in children {
                        by_name.entry(name_of(&self.nodes[child])).or_insert(child);
                    }
                    Some(by_name)
                });
                children.as_ref()?.get(&name).copied()
            })
            .collect()
    }

    /// The node whose key is `key`, and its children, if what's in it is listed.
    fn listed_children(&self, key: &[String]) -> Option<(NodeId, &[NodeId])> {
        let id = self.find_key(key, false)?;
        match &self.nodes[id].children {
            Children::Loaded(children) => Some((id, children)),
            _ => None,
        }
    }

    /// Takes what's in a drive or folder already listed, as listed again: those still there keep
    /// their nodes, and what's expanded under them, new ones join, and those gone leave. `None`,
    /// when it couldn't be read, leaves them as they were.
    pub fn relisted(&mut self, id: NodeId, listed: Option<Listed>) {
        let (Some(Listed(entries)), Children::Loaded(before)) = (listed, &self.nodes[id].children)
        else {
            return;
        };
        // By name: all in this folder, their keys differ only in their last component.
        let mut known: HashMap<String, NodeId> = before
            .iter()
            .map(|&child| (name_of(&self.nodes[child]), child))
            .collect();
        let mut children = Vec::with_capacity(entries.len());
        for (entry, key) in entries {
            let kind = NodeKind::of(entry.kind);
            let child = match key.last().and_then(|name| known.remove(name)) {
                Some(child) if self.nodes[child].kind == kind => {
                    // Its name may differ in the case of its letters now.
                    let node = &mut self.nodes[child];
                    node.name = entry.name;
                    node.path = entry.path;
                    child
                }
                _ => self.add_entry(entry, key, id),
            };
            children.push(child);
        }
        self.nodes[id].children = Children::Loaded(children);
        self.rebuild_rows();
    }

    /// Takes the files and folders at `paths` out of the folders they're in, as once they're
    /// deleted or moved away, without listing those again. Returns false, changing nothing, when
    /// the tree has none of them.
    pub fn remove(&mut self, paths: &[PathBuf]) -> bool {
        // As if one path at a time, each taking the first child of its name left in its folder,
        // but each folder found and looked through once rather than once a path: thousands of
        // photos can go at once.
        type ByName = HashMap<String, VecDeque<NodeId>>;
        let mut folders: HashMap<Vec<String>, Option<(NodeId, ByName)>> = HashMap::new();
        let mut gone: HashMap<NodeId, HashSet<NodeId>> = HashMap::new();
        for path in paths {
            let mut key = path_key(path);
            let Some(name) = key.pop() else {
                continue;
            };
            let folder = folders.entry(key).or_insert_with_key(|folder| {
                let (id, children) = self.listed_children(folder)?;
                let mut by_name = ByName::new();
                for &child in children {
                    let name = name_of(&self.nodes[child]);
                    by_name.entry(name).or_default().push_back(child);
                }
                Some((id, by_name))
            });
            if let Some((folder, by_name)) = folder
                && let Some(child) = by_name.get_mut(&name).and_then(VecDeque::pop_front)
            {
                gone.entry(*folder).or_default().insert(child);
            }
        }
        for (folder, gone) in &gone {
            if let Children::Loaded(children) = &mut self.nodes[*folder].children {
                children.retain(|child| !gone.contains(child));
            }
        }
        let removed = !gone.is_empty();
        if removed {
            self.rebuild_rows();
        }
        removed
    }

    /// Takes the next step toward showing `target`: expands the folders above it and selects it
    /// once it's visible. Call it again after each load it asks for.
    pub fn reveal(&mut self, target: &Path) -> Reveal {
        let target = path_key(target);
        let mut candidates = self.roots.clone();
        let step = loop {
            let found = candidates
                .iter()
                .copied()
                .find(|&id| target.starts_with(&self.nodes[id].key));
            let Some(id) = found else {
                self.selected = None;
                break Reveal::NotFound;
            };
            let node = &mut self.nodes[id];
            if node.key.len() == target.len() {
                self.selected = Some(id);
                break Reveal::Shown(id);
            }
            match &node.children {
                Children::Loaded(children) => {
                    candidates = children.clone();
                    node.expanded = true;
                }
                Children::Loading => break Reveal::Wait,
                Children::Unloaded if node.ready => {
                    node.children = Children::Loading;
                    node.expanded = true;
                    break Reveal::Load(id);
                }
                // Don't retry a folder that failed to load, or it would be retried forever.
                Children::Unloaded | Children::Failed => {
                    self.selected = None;
                    break Reveal::NotFound;
                }
            }
        };
        self.rebuild_rows();
        step
    }

    fn add_entry(&mut self, entry: Entry, key: Vec<String>, parent: NodeId) -> NodeId {
        let kind = NodeKind::of(entry.kind);
        self.add_keyed(entry.path, key, entry.name, kind, Some(parent), true)
    }

    fn add_node(
        &mut self,
        path: PathBuf,
        name: String,
        kind: NodeKind,
        parent: Option<NodeId>,
        ready: bool,
    ) -> NodeId {
        let key = path_key(&path);
        self.add_keyed(path, key, name, kind, parent, ready)
    }

    /// Adds a node at `path`, whose key is `key`.
    fn add_keyed(
        &mut self,
        path: PathBuf,
        key: Vec<String>,
        name: String,
        kind: NodeKind,
        parent: Option<NodeId>,
        ready: bool,
    ) -> NodeId {
        let depth = parent.map_or(0, |parent| self.nodes[parent].depth + 1);
        self.nodes.push(Node {
            key,
            path,
            name,
            kind,
            depth,
            ready,
            expanded: false,
            children: Children::Unloaded,
        });
        self.nodes.len() - 1
    }

    fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        let mut stack: Vec<NodeId> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            rows.push(id);
            let node = &self.nodes[id];
            if node.expanded
                && let Children::Loaded(children) = &node.children
            {
                stack.extend(children.iter().rev().copied());
            }
        }
        self.rows = rows;
    }
}

/// What's in a drive or folder, in the order the tree shows it, each with its path's key: worked
/// out off the UI thread, as a folder can hold thousands of photos.
pub struct Listed(Vec<(Entry, Vec<String>)>);

impl Listed {
    pub fn new(entries: Vec<Entry>) -> Self {
        let entries = in_tree_order(entries).into_iter().map(|entry| {
            let key = path_key(&entry.path);
            (entry, key)
        });
        Self(entries.collect())
    }
}

/// The last component of a node's key: what tells it from the others in its folder.
fn name_of(node: &Node) -> String {
    node.key.last().cloned().unwrap_or_default()
}

/// A folder's entries in the order the tree shows them: its folders, then its files, each by name.
fn in_tree_order(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_by(|a, b| {
        b.is_folder()
            .cmp(&a.is_folder())
            .then_with(|| compare_names(&a.name, &b.name))
    });
    entries
}

/// A path's components in lowercase, so that `c:\users` matches `C:\Users` as it does on Windows.
fn path_key(path: &Path) -> Vec<String> {
    path.components()
        .filter(|component| !matches!(component, Component::CurDir))
        .map(|component| component.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

/// Whether `path` is `folder` or inside it, ignoring case as Windows does.
pub fn is_within(path: &Path, folder: &Path) -> bool {
    path_key(path).starts_with(&path_key(folder))
}

/// Whether `a` and `b` are the same path, ignoring case as Windows does.
pub fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// The roots of the drives that came, went or changed from `before` to `after`.
fn changed_drives(before: &[Root], after: &[Root]) -> Vec<PathBuf> {
    let went = before.iter().filter(|root| !after.contains(root));
    let came = after.iter().filter(|root| !before.contains(root));
    let mut changed: Vec<PathBuf> = went.chain(came).map(|root| root.path.clone()).collect();
    changed.sort();
    changed.dedup();
    changed
}

/// `options` with every file listed, as the tree lists folders.
fn every_file(options: ListOptions) -> ListOptions {
    ListOptions {
        all_files: true,
        ..options
    }
}

/// What's in `folder`, in the order the tree shows it, or `None` if it can't be read. Listed,
/// sorted and given keys here, off the UI thread.
fn listed_in(folder: &Path, options: ListOptions) -> Option<Listed> {
    let listing = browse::list_folder(folder, options).ok()?;
    Some(Listed::new(listing.entries))
}

const ROW_HEIGHT: f32 = 26.;
const INDENT: f32 = 14.;

pub struct FolderTree {
    model: TreeModel,
    /// The drives, once listed; the tree starts over from them when the options change.
    roots: Option<Vec<Root>>,
    /// How folders are listed: with every file, and the hidden ones as the settings say.
    options: ListOptions,
    /// Changes when the tree starts over, so listings begun before are ignored.
    generation: u64,
    /// The folder open in the browser, which the tree shows, and highlights unless an entry of it
    /// the tree shows is selected.
    open_folder: Option<PathBuf>,
    /// The open folder, until the listings it waits on to show finish.
    pending_reveal: Option<PathBuf>,
    /// The entry selected in the open folder, which the tree highlights where it shows it.
    following: Option<PathBuf>,
    /// The row clicked last, which keeps the highlight until the open folder or what's selected in
    /// it changes, though the open folder doesn't show it.
    clicked: Option<NodeId>,
    /// The row highlighted last, which was scrolled into view.
    highlighted: Option<NodeId>,
    /// The folders being listed again, each with whether to list it once more after, as it changed
    /// again meanwhile.
    relisting: HashMap<NodeId, bool>,
    scroll: UniformListScrollHandle,
    /// Where files can be dropped: the drives' and folders' rows are marked there as they're
    /// drawn, and the list, which scrolls for a drag near its top or bottom.
    zones: SharedZones,
    /// Checks the drives every few seconds, for as long as the tree is there.
    _drive_check: Task<()>,
}

impl EventEmitter<FolderTreeEvent> for FolderTree {}

impl FolderTree {
    pub fn new(options: ListOptions, zones: SharedZones, cx: &mut Context<Self>) -> Self {
        let roots = cx.background_spawn(async { browse::roots() });
        cx.spawn(async move |tree, cx| {
            let roots = roots.await;
            let _ = tree.update(cx, |tree, cx| {
                tree.model.set_roots(roots.clone());
                tree.roots = Some(roots);
                tree.continue_reveal(cx);
                tree.highlight();
                cx.notify();
            });
        })
        .detach();
        let drive_check = cx.spawn(async move |tree, cx| {
            loop {
                cx.background_executor().timer(DRIVE_CHECK_INTERVAL).await;
                let Ok(known) = tree.read_with(cx, |tree, _| tree.roots.clone()) else {
                    break;
                };
                let Some(known) = known else {
                    continue;
                };
                let changed = cx
                    .background_executor()
                    .spawn(async move { browse::drives_changed(&known).then(browse::roots) })
                    .await;
                if let Some(roots) = changed
                    && tree
                        .update(cx, |tree, cx| tree.drives_changed(roots, cx))
                        .is_err()
                {
                    break;
                }
            }
        });
        Self {
            model: TreeModel::default(),
            roots: None,
            options: every_file(options),
            generation: 0,
            open_folder: None,
            pending_reveal: None,
            following: None,
            clicked: None,
            highlighted: None,
            relisting: HashMap::new(),
            scroll: UniformListScrollHandle::new(),
            zones,
            _drive_check: drive_check,
        }
    }

    /// The tree's scroll, for a drag near its top or bottom to scroll it.
    pub fn scroll_handle(&self) -> UniformListScrollHandle {
        self.scroll.clone()
    }

    /// Expands the drive or folder at `path`, if the tree shows it collapsed, as a click on its
    /// arrow does, for a drag that stays over it.
    pub fn expand_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(id) = self.model.find_shown(path) else {
            return;
        };
        let node = self.model.node(id);
        if node.expanded || !node.can_expand() {
            return;
        }
        if let Some(id) = self.model.expand(id) {
            self.load(id, cx);
        }
        self.highlight();
        cx.notify();
    }

    /// Shows the drives as they are now, and tells the browser which changed: its folder may be
    /// on a card that was taken out.
    fn drives_changed(&mut self, roots: Vec<Root>, cx: &mut Context<Self>) {
        let changed = changed_drives(self.roots.as_deref().unwrap_or_default(), &roots);
        self.model.update_roots(roots.clone());
        self.roots = Some(roots);
        self.continue_reveal(cx);
        self.highlight();
        cx.emit(FolderTreeEvent::DrivesChanged(changed));
        cx.notify();
    }

    /// Changes how folders are listed, such as whether hidden files and folders show. The tree
    /// starts over from the drives; reveal the open folder again afterward.
    pub fn set_options(&mut self, options: ListOptions, cx: &mut Context<Self>) {
        let options = every_file(options);
        if options == self.options {
            return;
        }
        self.options = options;
        self.generation += 1;
        self.relisting.clear();
        self.clicked = None;
        self.highlighted = None;
        if let Some(roots) = self.roots.clone() {
            self.model.set_roots(roots);
        }
        cx.notify();
    }

    /// Shows `folder`, open in the browser, expanding and listing the folders above it as needed,
    /// and highlights it, unless an entry of it the tree shows is selected.
    pub fn reveal(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.open_folder.clone_from(&folder);
        self.pending_reveal = folder;
        self.clicked = None;
        self.continue_reveal(cx);
        self.highlight();
        cx.notify();
    }

    fn continue_reveal(&mut self, cx: &mut Context<Self>) {
        if self.roots.is_none() {
            return;
        }
        let Some(target) = self.pending_reveal.clone() else {
            return;
        };
        match self.model.reveal(&target) {
            Reveal::Shown(_) | Reveal::NotFound => self.pending_reveal = None,
            Reveal::Load(id) => self.load(id, cx),
            Reveal::Wait => {}
        }
    }

    /// Highlights the entry at `path`, selected in the open folder, where the tree shows it, or
    /// else the open folder, as when nothing is selected.
    pub fn follow(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.following == path {
            return;
        }
        self.following = path;
        self.clicked = None;
        self.highlight();
        cx.notify();
    }

    /// Highlights the row it should: the row clicked last, while it's there, or else the entry
    /// selected in the open folder, where the tree shows it, or else the open folder. A row newly
    /// highlighted is scrolled into view.
    fn highlight(&mut self) {
        self.clicked = self.clicked.filter(|&id| self.model.row_of(id).is_some());
        let shown =
            |path: &Option<PathBuf>| path.as_deref().and_then(|path| self.model.find_shown(path));
        let id = self
            .clicked
            .or_else(|| shown(&self.following))
            .or_else(|| shown(&self.open_folder));
        self.model.select(id);
        if id != self.highlighted {
            self.highlighted = id;
            if let Some(row) = id.and_then(|id| self.model.row_of(id)) {
                self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            }
        }
    }

    /// Lists `folder` again, if the tree has listed it, so it shows what's in it now, as the
    /// browser does when it lists its open folder.
    pub fn relist(&mut self, folder: &Path, cx: &mut Context<Self>) {
        if let Some(id) = self
            .model
            .find(folder)
            .filter(|&id| self.model.is_listed(id))
        {
            self.relist_node(id, cx);
        }
    }

    /// Shows `paths`, files and folders just made or renamed, or moved or copied in, where the
    /// tree shows the folders they're in: those folders are listed again, and those of `paths`
    /// that are folders the tree has listed, so what went into them shows too. Nothing changes
    /// where the tree hasn't listed the folder they're in yet; they show once it does.
    pub fn show_made(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        for id in self.model.to_list_again(paths) {
            self.relist_node(id, cx);
        }
    }

    /// Takes the files and folders at `paths` out of the tree, as once they're deleted or moved
    /// away.
    pub fn remove(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if self.model.remove(paths) {
            self.highlight();
            cx.notify();
        }
    }

    /// Lists what's in a drive or folder already listed again, off the UI thread. Asked while it's
    /// being listed again already, it lists it once more after that.
    fn relist_node(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if let Some(again) = self.relisting.get_mut(&id) {
            *again = true;
            return;
        }
        self.relisting.insert(id, false);
        let path = self.model.node(id).path.clone();
        let (options, generation) = (self.options, self.generation);
        let listed = cx.background_spawn(async move { listed_in(&path, options) });
        cx.spawn(async move |tree, cx| {
            let listed = listed.await;
            let _ = tree.update(cx, |tree, cx| {
                // The tree started over meanwhile; `id` is someone else now.
                if tree.generation != generation {
                    return;
                }
                tree.model.relisted(id, listed);
                if tree.relisting.remove(&id) == Some(true) {
                    tree.relist_node(id, cx);
                }
                tree.highlight();
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if let Some(id) = self.model.toggle(id) {
            self.load(id, cx);
        }
        self.highlight();
        cx.notify();
    }

    /// A click on a row: highlights it, and has the browser select its entry if the open folder
    /// shows it.
    fn click(&mut self, id: NodeId, cx: &mut Context<Self>) {
        self.clicked = Some(id);
        self.highlight();
        cx.emit(FolderTreeEvent::Select(self.model.node(id).path.clone()));
        cx.notify();
    }

    /// A double-click on a row. A drive or folder opens in the browser, and expands to show what's
    /// in it, staying expanded if it was, so a second double-click doesn't collapse it. A file
    /// opens as the browser has it: a photo in the viewer, another file in its app.
    fn open(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let (kind, path) = {
            let node = self.model.node(id);
            (node.kind, node.path.clone())
        };
        let event = match kind {
            NodeKind::Drive(_) | NodeKind::Folder => {
                if let Some(id) = self.model.expand(id) {
                    self.load(id, cx);
                }
                self.highlight();
                FolderTreeEvent::Open(path)
            }
            NodeKind::Photo => FolderTreeEvent::OpenFile { path, photo: true },
            NodeKind::File => FolderTreeEvent::OpenFile { path, photo: false },
        };
        cx.emit(event);
        cx.notify();
    }

    /// Puts `roots` in place of the drives the tree found, as when a card is put in a reader.
    #[cfg(test)]
    pub fn set_drives(&mut self, roots: Vec<Root>, cx: &mut Context<Self>) {
        self.drives_changed(roots, cx);
    }

    /// Expands the row highlighted, as a click on its arrow does.
    #[cfg(test)]
    pub fn expand_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.model.selected().and_then(|id| self.model.expand(id)) {
            self.load(id, cx);
        }
        self.highlight();
        cx.notify();
    }

    /// The names of the drives, folders and files the tree shows, top to bottom.
    #[cfg(test)]
    pub fn row_names(&self) -> Vec<String> {
        let model = &self.model;
        let names = model.rows().iter().map(|&id| model.node(id).name.clone());
        names.collect()
    }

    /// The first row called `name`.
    #[cfg(test)]
    pub fn row_named(&self, name: &str) -> NodeId {
        let model = &self.model;
        model
            .rows()
            .iter()
            .copied()
            .find(|&id| model.node(id).name == name)
            .unwrap_or_else(|| panic!("no row called {name} in {:?}", self.row_names()))
    }

    /// The name of the row highlighted.
    #[cfg(test)]
    pub fn highlighted_name(&self) -> Option<String> {
        let id = self.model.selected()?;
        Some(self.model.node(id).name.clone())
    }

    /// Lists what's in a node off the UI thread. The node is already marked as loading.
    fn load(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let path = self.model.node(id).path.clone();
        let (options, generation) = (self.options, self.generation);
        let listed = cx.background_spawn(async move { listed_in(&path, options) });
        cx.spawn(async move |tree, cx| {
            let listed = listed.await;
            let _ = tree.update(cx, |tree, cx| {
                // The tree started over while this was loading; `id` is someone else now.
                if tree.generation != generation {
                    return;
                }
                tree.model.finish_loading(id, listed);
                tree.continue_reveal(cx);
                tree.highlight();
                cx.notify();
            });
        })
        .detach();
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        range
            .filter_map(|row| self.model.rows().get(row).copied())
            .map(|id| self.render_row(id, cx))
            .collect()
    }

    fn render_row(&self, id: NodeId, cx: &Context<Self>) -> AnyElement {
        let node = self.model.node(id);
        let selected = self.model.selected() == Some(id);
        let theme = cx.theme();

        let chevron = if node.can_expand() {
            let icon = if node.expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            div()
                .id(("folder-tree-chevron", id))
                .flex_none()
                .size_4()
                .flex()
                .items_center()
                .justify_center()
                .test_support()
                .child(Icon::new(icon).size_3().text_color(theme.muted_foreground))
                .on_click(cx.listener(move |tree, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    tree.toggle(id, cx);
                }))
                .into_any_element()
        } else {
            div().flex_none().size_4().into_any_element()
        };
        let icon = match node.kind {
            NodeKind::Drive(RootKind::Network) => Icon::new(IconName::Network),
            NodeKind::Drive(_) => Icon::new(IconName::HardDrive),
            NodeKind::Folder if node.expanded => Icon::new(IconName::FolderOpen),
            NodeKind::Folder => Icon::new(IconName::Folder),
            NodeKind::Photo => Icon::new(Lucide::FileImage),
            NodeKind::File => Icon::new(IconName::File),
        };

        let name = SharedString::from(node.name.clone());
        // A drive or folder takes files dropped on it, and shows it while they're dragged over it.
        let takes_files = matches!(node.kind, NodeKind::Drive(_) | NodeKind::Folder) && node.ready;
        let zone =
            takes_files.then(|| mark(&self.zones, Some(Zone::TreeFolder(node.path.clone())), None));
        let drop_target = takes_files && self.zones.borrow().is_target(&node.path);
        h_flex()
            .id(("folder-tree-row", id))
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .pl(px(4. + node.depth as f32 * INDENT))
            .pr_2()
            .gap_1()
            .rounded(theme.radius)
            .text_sm()
            .test_support()
            .aria_label(name.clone())
            .aria_selected(selected)
            .when(selected, |row| row.bg(theme.list_active))
            .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
            .when(drop_target, |row| row.bg(theme.drop_target))
            .when(!node.ready, |row| row.text_color(theme.muted_foreground))
            .child(chevron)
            .child(icon.size_4().flex_none().text_color(theme.muted_foreground))
            .child(div().truncate().child(name))
            .children(zone)
            // Each click of a double-click is a click too: the first highlights the row.
            .on_click(cx.listener(move |tree, event: &ClickEvent, _, cx| {
                tree.click(id, cx);
                if event.click_count() == 2 {
                    tree.open(id, cx);
                }
            }))
            .into_any_element()
    }
}

impl Render for FolderTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground) = (theme.sidebar, theme.sidebar_foreground);
        let rows = self.model.rows().len();
        v_flex()
            .id("folder-tree")
            .test_support()
            .size_full()
            .p_1()
            .bg(background)
            .text_color(foreground)
            .child(
                div()
                    .relative()
                    .size_full()
                    // The list scrolls for a drag near its top or bottom.
                    .child(mark(&self.zones, None, Some(Scroller::Tree)))
                    .child(
                        uniform_list(
                            "folder-tree-rows",
                            rows,
                            cx.processor(|tree, range: Range<usize>, _, cx| {
                                tree.render_rows(range, cx)
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .size_full(),
                    )
                    .child(Scrollbar::vertical(&self.scroll)),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;

    use gpui_kit::TestAppContext;
    use imangoe_core::format::ImageFormat;

    use super::*;

    fn drive(letter: char, ready: bool) -> Root {
        Root {
            path: PathBuf::from(format!("{letter}:\\")),
            name: format!("Local Disk ({letter}:)"),
            kind: RootKind::Fixed,
            ready,
        }
    }

    /// A listing of `parent`: a folder for each name without a dot, and a file for each other
    /// name, a photo if its extension says so.
    fn listed(parent: &str, names: &[&str]) -> Option<Listed> {
        let entries = names.iter().map(|&name| {
            let path = Path::new(parent).join(name);
            let kind = if name.contains('.') {
                ImageFormat::from_path(&path).map_or(EntryKind::File, EntryKind::Image)
            } else {
                EntryKind::Folder
            };
            Entry {
                path,
                name: name.to_owned(),
                kind,
                size: None,
                modified: None,
            }
        });
        Some(Listed::new(entries.collect()))
    }

    fn row_names(model: &TreeModel) -> Vec<&str> {
        model
            .rows()
            .iter()
            .map(|&id| model.node(id).name.as_str())
            .collect()
    }

    fn model() -> TreeModel {
        let mut model = TreeModel::default();
        model.set_roots(vec![drive('C', true), drive('E', false)]);
        model
    }

    #[test]
    fn starts_with_the_drives() {
        let model = model();

        assert_eq!(row_names(&model), ["Local Disk (C:)", "Local Disk (E:)"]);
        assert!(model.node(0).can_expand());
        assert!(!model.node(1).can_expand());
    }

    #[test]
    fn expanding_lists_folders_then_files_once_in_name_order() {
        let mut model = model();

        assert_eq!(model.toggle(0), Some(0));
        let names = [
            "Users",
            "photos10",
            "notes.txt",
            "photos2",
            "DSC10.ARW",
            "DSC2.ARW",
        ];
        model.finish_loading(0, listed(r"C:\", &names));
        assert_eq!(
            row_names(&model),
            [
                "Local Disk (C:)",
                "photos2",
                "photos10",
                "Users",
                "DSC2.ARW",
                "DSC10.ARW",
                "notes.txt",
                "Local Disk (E:)"
            ]
        );
        let kind = |row: usize| model.node(model.rows()[row]).kind;
        assert_eq!(
            [kind(1), kind(4), kind(6)],
            [NodeKind::Folder, NodeKind::Photo, NodeKind::File]
        );

        assert_eq!(model.toggle(0), None);
        assert_eq!(row_names(&model), ["Local Disk (C:)", "Local Disk (E:)"]);
        // Expanding again shows what was listed without listing it again.
        assert_eq!(model.toggle(0), None);
        assert_eq!(model.rows().len(), 8);
    }

    #[test]
    fn expanding_again_keeps_the_subfolders_showing() {
        let mut model = model();

        assert_eq!(model.expand(0), Some(0));
        // Nor does it list them twice, as for a double-click while they load.
        assert_eq!(model.expand(0), None);
        model.finish_loading(0, listed(r"C:\", &["Photos", "Users"]));
        assert_eq!(model.expand(0), None);

        assert_eq!(
            row_names(&model),
            ["Local Disk (C:)", "Photos", "Users", "Local Disk (E:)"]
        );
        // The arrow still collapses it.
        assert_eq!(model.toggle(0), None);
        assert_eq!(row_names(&model), ["Local Disk (C:)", "Local Disk (E:)"]);
    }

    #[test]
    fn expanding_a_folder_that_could_not_be_listed_tries_again() {
        let mut model = model();
        model.expand(0);
        model.finish_loading(0, None);
        assert_eq!(model.rows().len(), 2);

        assert_eq!(model.expand(0), Some(0));
        model.finish_loading(0, listed(r"C:\", &["Users"]));
        assert_eq!(
            row_names(&model),
            ["Local Disk (C:)", "Users", "Local Disk (E:)"]
        );
    }

    #[test]
    fn a_folder_keeps_its_arrow_with_nothing_in_it_and_a_file_has_none() {
        let mut model = model();
        model.expand(0);
        model.finish_loading(0, listed(r"C:\", &["Empty", "Photos", "notes.txt"]));
        let (empty, notes) = (model.rows()[1], model.rows()[3]);

        model.expand(empty);
        model.finish_loading(empty, Some(Listed::new(Vec::new())));

        // An empty folder stays open, with nothing under it, as in a file explorer.
        assert!(model.node(empty).can_expand());
        assert!(model.node(empty).expanded);
        assert_eq!(
            row_names(&model),
            [
                "Local Disk (C:)",
                "Empty",
                "Photos",
                "notes.txt",
                "Local Disk (E:)"
            ]
        );
        assert!(!model.node(notes).can_expand());
        assert_eq!(model.expand(notes), None);
        assert_eq!(model.toggle(notes), None);
        assert!(!model.node(notes).expanded);
    }

    #[test]
    fn lists_a_folder_again_keeping_what_is_expanded_under_it() {
        let mut model = model();
        model.expand(0);
        model.finish_loading(0, listed(r"C:\", &["Photos", "Users"]));
        let photos = model.rows()[1];
        model.expand(photos);
        let before = ["2026", "DSC0001.ARW", "notes.txt"];
        model.finish_loading(photos, listed(r"C:\Photos", &before));
        let year = model.rows()[2];
        let notes = model.find(Path::new(r"C:\Photos\notes.txt"));
        model.expand(year);
        model.finish_loading(year, listed(r"C:\Photos\2026", &["Trip"]));

        // Folders made in Photos, or in a folder made in it, show under Photos.
        assert_eq!(
            model.loaded_above(Path::new(r"C:\Photos\ARW")),
            Some(photos)
        );
        assert_eq!(
            model.loaded_above(Path::new(r"c:\photos\Sorted\RAW")),
            Some(photos)
        );
        // In a folder whose subfolders aren't listed yet, they show once they are.
        let trip = Path::new(r"C:\Photos\2026\Trip\ARW");
        assert_eq!(model.loaded_above(trip), None);
        assert_eq!(model.loaded_above(Path::new(r"D:\ARW")), None);

        let after = ["2026", "ARW", "HIF", "DSC0002.ARW", "Notes.txt"];
        model.relisted(photos, listed(r"C:\Photos", &after));

        assert_eq!(
            row_names(&model),
            [
                "Local Disk (C:)",
                "Photos",
                "2026",
                "Trip",
                "ARW",
                "HIF",
                "DSC0002.ARW",
                "Notes.txt",
                "Users",
                "Local Disk (E:)"
            ]
        );
        // A file renamed in the case of its letters alone is the same file.
        assert_eq!(model.find(Path::new(r"C:\Photos\Notes.txt")), notes);
        // Not readable again, it keeps what it showed.
        model.relisted(photos, None);
        assert_eq!(model.rows().len(), 10);
    }

    #[test]
    fn takes_out_what_was_deleted_or_moved_away() {
        let mut model = model();
        model.expand(0);
        model.finish_loading(0, listed(r"C:\", &["Photos", "a.jpg", "b.jpg"]));
        let photos = model.rows()[1];
        model.expand(photos);
        model.finish_loading(photos, listed(r"C:\Photos", &["c.jpg"]));

        let gone = [
            PathBuf::from(r"c:\A.JPG"),
            PathBuf::from(r"C:\Photos\c.jpg"),
        ];
        assert!(model.remove(&gone));

        assert_eq!(
            row_names(&model),
            ["Local Disk (C:)", "Photos", "b.jpg", "Local Disk (E:)"]
        );
        // What the tree hasn't listed, or no longer has, changes nothing.
        let elsewhere = [
            PathBuf::from(r"C:\Photos\c.jpg"),
            PathBuf::from(r"D:\x.jpg"),
        ];
        assert!(!model.remove(&elsewhere));
    }

    #[test]
    fn takes_many_out_at_once_as_one_at_a_time_would() {
        // Names that differ only in case are one name to the tree, each path taking the first
        // of them left; a path given twice takes the next.
        let build = || {
            let mut model = model();
            model.expand(0);
            let names = ["Photos", "A.jpg", "a.jpg", "b.jpg", "c.jpg", "d.jpg"];
            model.finish_loading(0, listed(r"C:\", &names));
            let photos = model.find(Path::new(r"C:\Photos")).unwrap();
            model.expand(photos);
            model.finish_loading(photos, listed(r"C:\Photos", &["e.jpg", "f.jpg"]));
            model
        };
        let gone = [
            r"C:\a.jpg",
            r"C:\c.jpg",
            r"C:\C.JPG",
            r"C:\Photos\f.jpg",
            r"C:\Photos\x.jpg",
            r"D:\b.jpg",
            r"C:\",
        ]
        .map(PathBuf::from);

        let (mut together, mut one_at_a_time) = (build(), build());
        assert!(together.remove(&gone));
        for path in &gone {
            one_at_a_time.remove(std::slice::from_ref(path));
        }

        assert_eq!(row_names(&together), row_names(&one_at_a_time));
        assert_eq!(
            row_names(&together),
            [
                "Local Disk (C:)",
                "Photos",
                "e.jpg",
                "a.jpg",
                "b.jpg",
                "d.jpg",
                "Local Disk (E:)"
            ]
        );
    }

    #[test]
    fn finds_the_folders_to_list_again_as_one_path_at_a_time_would() {
        let mut model = model();
        model.expand(0);
        model.finish_loading(0, listed(r"C:\", &["Photos", "a.jpg"]));
        let photos = model.find(Path::new(r"C:\Photos")).unwrap();
        model.finish_loading(photos, listed(r"C:\Photos", &["2026", "b.jpg"]));
        let year = model.find(Path::new(r"C:\Photos\2026")).unwrap();
        model.finish_loading(year, listed(r"C:\Photos\2026", &["c.jpg"]));
        let paths = [
            r"C:\Photos\new.jpg",
            r"C:\Photos\New folder",
            r"C:\Photos\2026",
            r"C:\photos\2026\d.jpg",
            r"C:\",
            r"C:\Users\Public\e.jpg",
            r"D:\f.jpg",
            r"E:\g.jpg",
        ]
        .map(PathBuf::from);

        let above = paths.iter().filter_map(|path| model.loaded_above(path));
        let listed = paths
            .iter()
            .filter_map(|path| model.find(path))
            .filter(|&id| model.is_listed(id));
        let mut one_at_a_time: Vec<NodeId> = above.chain(listed).collect();
        one_at_a_time.sort_unstable();
        one_at_a_time.dedup();

        let folders = model.to_list_again(&paths);
        assert_eq!(folders, one_at_a_time);
        let names: Vec<&str> = folders
            .iter()
            .map(|&id| model.node(id).name.as_str())
            .collect();
        assert_eq!(names, ["Local Disk (C:)", "Photos", "2026"]);
    }

    #[test]
    fn finds_a_row_only_where_the_folders_it_is_in_are_expanded() {
        let mut model = model();
        model.expand(0);
        model.finish_loading(0, listed(r"C:\", &["Photos"]));
        let photos = model.rows()[1];
        model.expand(photos);
        model.finish_loading(photos, listed(r"C:\Photos", &["a.jpg"]));
        let photo = model.rows()[2];

        assert_eq!(model.find_shown(Path::new(r"c:\photos\A.jpg")), Some(photo));
        model.toggle(photos);
        assert_eq!(model.find_shown(Path::new(r"C:\Photos\a.jpg")), None);
        assert_eq!(model.find(Path::new(r"C:\Photos\a.jpg")), Some(photo));
        // The folder itself still shows.
        assert_eq!(model.find_shown(Path::new(r"C:\Photos")), Some(photos));
        assert_eq!(model.find(Path::new(r"C:\Photos\b.jpg")), None);
    }

    #[test]
    fn does_not_expand_a_drive_with_nothing_in_it() {
        let mut model = model();

        assert_eq!(model.toggle(1), None);
        assert_eq!(model.expand(1), None);
        assert_eq!(model.rows().len(), 2);
        assert!(!model.node(1).expanded);
    }

    #[test]
    fn reveals_a_folder_by_loading_the_folders_above_it() {
        let mut model = model();
        let target = Path::new(r"c:\users\gluser");

        assert_eq!(model.reveal(target), Reveal::Load(0));
        assert_eq!(model.reveal(target), Reveal::Wait);
        model.finish_loading(0, listed(r"C:\", &["Program Files", "Users"]));
        let users = model.rows()[2];
        assert_eq!(model.reveal(target), Reveal::Load(users));
        model.finish_loading(users, listed(r"C:\Users", &["gluser", "Public"]));

        let Reveal::Shown(id) = model.reveal(target) else {
            panic!("expected the folder to be shown");
        };
        assert_eq!(model.node(id).path, Path::new(r"C:\Users\gluser"));
        assert_eq!(model.selected(), Some(id));
        assert_eq!(
            row_names(&model),
            [
                "Local Disk (C:)",
                "Program Files",
                "Users",
                "gluser",
                "Public",
                "Local Disk (E:)",
            ]
        );
    }

    #[test]
    fn a_change_of_drives_keeps_the_folders_open_under_the_others() {
        let mut model = model();
        let c = model.rows()[0];
        model.toggle(c);
        model.finish_loading(c, listed(r"C:\", &["Photos", "Users"]));
        assert_eq!(
            row_names(&model),
            ["Local Disk (C:)", "Photos", "Users", "Local Disk (E:)"]
        );

        // E: gets a card, and F: comes.
        model.update_roots(vec![drive('C', true), drive('E', true), drive('F', true)]);

        assert_eq!(
            row_names(&model),
            [
                "Local Disk (C:)",
                "Photos",
                "Users",
                "Local Disk (E:)",
                "Local Disk (F:)"
            ]
        );
        let e = model.rows()[3];
        assert!(model.node(e).ready);
        assert!(!model.node(e).expanded);

        // C: goes.
        model.update_roots(vec![drive('E', true), drive('F', true)]);
        assert_eq!(row_names(&model), ["Local Disk (E:)", "Local Disk (F:)"]);
    }

    #[test]
    fn tells_which_drives_changed() {
        let before = [drive('C', true), drive('E', false)];
        let after = [drive('C', true), drive('E', true), drive('F', true)];
        let roots = |letters: &[char]| -> Vec<PathBuf> {
            letters
                .iter()
                .map(|letter| PathBuf::from(format!("{letter}:\\")))
                .collect()
        };

        assert_eq!(changed_drives(&before, &after), roots(&['E', 'F']));
        assert_eq!(changed_drives(&after, &before), roots(&['E', 'F']));
        assert_eq!(changed_drives(&before, &before), roots(&[]));
        assert_eq!(changed_drives(&[], &before), roots(&['C', 'E']));
    }

    #[test]
    fn tells_whether_a_path_is_within_a_folder() {
        assert!(is_within(Path::new(r"E:\DCIM\100MSDCF"), Path::new(r"E:\")));
        assert!(is_within(Path::new(r"e:\dcim"), Path::new(r"E:\DCIM")));
        assert!(is_within(Path::new(r"E:\"), Path::new(r"E:\")));
        assert!(!is_within(Path::new(r"F:\DCIM"), Path::new(r"E:\")));
        assert!(!is_within(Path::new(r"E:\DCIM2"), Path::new(r"E:\DCIM")));
        assert!(same_path(Path::new(r"e:\dcim"), Path::new(r"E:\DCIM")));
        assert!(!same_path(
            Path::new(r"E:\DCIM\a.jpg"),
            Path::new(r"E:\DCIM")
        ));
    }

    #[test]
    fn reveals_a_drive() {
        let mut model = model();

        assert_eq!(model.reveal(Path::new(r"C:\")), Reveal::Shown(0));
        assert_eq!(model.selected(), Some(0));
    }

    #[test]
    fn gives_up_on_folders_it_cannot_reach() {
        let mut model = model();

        assert_eq!(model.reveal(Path::new(r"\\nas\photos")), Reveal::NotFound);
        assert_eq!(model.reveal(Path::new(r"E:\DCIM")), Reveal::NotFound);

        model.reveal(Path::new(r"C:\Hidden\Inside"));
        model.finish_loading(0, listed(r"C:\", &["Users"]));
        assert_eq!(
            model.reveal(Path::new(r"C:\Hidden\Inside")),
            Reveal::NotFound
        );
        assert_eq!(model.selected(), None);

        model.reveal(Path::new(r"C:\Users\Locked"));
        let users = model.rows()[1];
        model.finish_loading(users, None);
        assert_eq!(
            model.reveal(Path::new(r"C:\Users\Locked")),
            Reveal::NotFound
        );
    }

    #[gpui_kit::test]
    fn a_click_highlights_a_row_and_a_double_click_opens_it(cx: &mut TestAppContext) {
        let card = tempfile::tempdir().unwrap();
        let root = card.path().to_path_buf();
        let dcim = root.join("DCIM");
        fs::create_dir_all(dcim.join("100MSDCF")).unwrap();
        fs::write(dcim.join("DSC00001.ARW"), "a raw").unwrap();
        fs::write(dcim.join("notes.txt"), "a note").unwrap();
        let tree = cx.new(|cx| FolderTree::new(ListOptions::default(), SharedZones::default(), cx));
        let events = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            let (events, root) = (events.clone(), root.clone());
            cx.subscribe(&tree, move |_, event: &FolderTreeEvent, _| {
                let name = |path: &Path| match path.file_name() {
                    _ if path == root => "Card".to_owned(),
                    Some(name) => name.to_string_lossy().into_owned(),
                    None => path.display().to_string(),
                };
                let event = match event {
                    FolderTreeEvent::Select(path) => format!("select {}", name(path)),
                    FolderTreeEvent::Open(path) => format!("open {}", name(path)),
                    FolderTreeEvent::OpenFile { path, photo: true } => {
                        format!("open photo {}", name(path))
                    }
                    FolderTreeEvent::OpenFile { path, photo: false } => {
                        format!("open file {}", name(path))
                    }
                    FolderTreeEvent::DrivesChanged(_) => return,
                };
                events.borrow_mut().push(event);
            })
            .detach();
        });
        // Once the drives are listed, the temp folder takes their place, as a card.
        cx.run_until_parked();
        tree.update(cx, |tree, cx| {
            let card = Root {
                path: root.clone(),
                name: "Card".to_owned(),
                kind: RootKind::Removable,
                ready: true,
            };
            tree.set_drives(vec![card], cx);
        });
        let row =
            |name: &str, cx: &TestAppContext| tree.read_with(cx, |tree, _| tree.row_named(name));
        let rows = |cx: &TestAppContext| tree.read_with(cx, |tree, _| tree.row_names());
        let highlighted =
            |cx: &TestAppContext| tree.read_with(cx, |tree, _| tree.highlighted_name());
        // A double-click: its first click is a click too.
        let double_click = |id: NodeId, cx: &mut TestAppContext| {
            tree.update(cx, |tree, cx| {
                tree.click(id, cx);
                tree.open(id, cx);
            });
        };

        let card_row = row("Card", cx);
        tree.update(cx, |tree, cx| tree.click(card_row, cx));
        cx.run_until_parked();
        assert_eq!(rows(cx), ["Card"]);
        assert_eq!(highlighted(cx).as_deref(), Some("Card"));

        double_click(card_row, cx);
        cx.run_until_parked();
        assert_eq!(rows(cx), ["Card", "DCIM"]);
        let dcim_row = row("DCIM", cx);
        // A second double-click before the folder is listed.
        double_click(dcim_row, cx);
        double_click(dcim_row, cx);
        cx.run_until_parked();
        let shown = ["Card", "DCIM", "100MSDCF", "DSC00001.ARW", "notes.txt"];
        assert_eq!(rows(cx), shown);
        assert_eq!(highlighted(cx).as_deref(), Some("DCIM"));
        // One once it's expanded leaves it so.
        double_click(dcim_row, cx);
        cx.run_until_parked();
        assert_eq!(rows(cx), shown);
        // Files open as the browser has them, and expand nothing.
        let (photo, notes) = (row("DSC00001.ARW", cx), row("notes.txt", cx));
        double_click(photo, cx);
        double_click(notes, cx);
        cx.run_until_parked();
        assert_eq!(rows(cx), shown);

        assert_eq!(
            *events.borrow(),
            [
                "select Card",
                "select Card",
                "open Card",
                "select DCIM",
                "open DCIM",
                "select DCIM",
                "open DCIM",
                "select DCIM",
                "open DCIM",
                "select DSC00001.ARW",
                "open photo DSC00001.ARW",
                "select notes.txt",
                "open file notes.txt"
            ]
        );
    }
}
