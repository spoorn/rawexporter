//! The folder tree on the left: the drives, and the folders under them, loaded as they're
//! expanded. Clicking a folder opens and expands it, while its arrow only expands or collapses
//! it, and the tree follows the folder that's open. The drives are checked every few seconds, so
//! a card put in or taken out shows up.

use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, ClickEvent, Context, EventEmitter, ScrollStrategy, Task, UniformListScrollHandle,
    Window, div, px, uniform_list,
};
use imangoe_core::browse::{self, ListOptions, Root, RootKind, compare_names};

pub type NodeId = usize;

/// How often the drives are checked for a card put in or taken out.
const DRIVE_CHECK_INTERVAL: Duration = Duration::from_secs(2);

pub enum FolderTreeEvent {
    /// Asks the browser to open a folder.
    Open(PathBuf),
    /// Drives came or went, or got or lost their cards: the roots of those drives.
    DrivesChanged(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Drive(RootKind),
    Folder,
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
    /// Whether to show an expand arrow: unless the node is known to have no subfolders.
    pub fn may_have_children(&self) -> bool {
        self.ready && !matches!(&self.children, Children::Loaded(children) if children.is_empty())
    }

    /// Whether to show the node as expanded, as an open folder: not once it's known to have no
    /// subfolders, though a click expanded it, since nothing shows under it.
    pub fn shows_expanded(&self) -> bool {
        self.expanded && self.may_have_children()
    }
}

/// What revealing a folder needs next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal {
    /// The folder is visible and selected.
    Shown(NodeId),
    /// The subfolders of this node have to be loaded first. They're marked as loading.
    Load(NodeId),
    /// A load already under way has to finish first.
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
                self.add_node(root.path, root.name, kind, 0, root.ready)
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
                None => self.add_node(root.path, root.name, kind, 0, root.ready),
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

    /// Expands or collapses a node. Returns the node when its subfolders have to be loaded; they
    /// are then marked as loading.
    pub fn toggle(&mut self, id: NodeId) -> Option<NodeId> {
        if !self.nodes[id].expanded {
            return self.expand(id);
        }
        self.nodes[id].expanded = false;
        self.rebuild_rows();
        None
    }

    /// Expands a node, unless it's a drive with nothing in it. Returns the node when its
    /// subfolders have to be loaded: the first time, and again after they couldn't be listed.
    /// They are then marked as loading.
    pub fn expand(&mut self, id: NodeId) -> Option<NodeId> {
        let node = &mut self.nodes[id];
        if !node.ready {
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

    /// Adds a node's subfolders, as `(path, name)` pairs, once they're listed; `None` when the
    /// folder couldn't be read.
    pub fn finish_loading(&mut self, id: NodeId, folders: Option<Vec<(PathBuf, String)>>) {
        let depth = self.nodes[id].depth + 1;
        let children = match folders {
            Some(mut folders) => {
                folders.sort_by(|a, b| compare_names(&a.1, &b.1));
                let ids = folders
                    .into_iter()
                    .map(|(path, name)| self.add_node(path, name, NodeKind::Folder, depth, true))
                    .collect();
                Children::Loaded(ids)
            }
            None => Children::Failed,
        };
        self.nodes[id].children = children;
        self.rebuild_rows();
    }

    /// The deepest node above `path`, if its subfolders are loaded: where a folder made at `path`
    /// shows, or the first of the folders made on the way to it. `None` when they aren't: they
    /// show once they are.
    pub fn loaded_above(&self, path: &Path) -> Option<NodeId> {
        let target = path_key(path);
        let mut candidates = self.roots.clone();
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
            candidates = children.clone();
        }
    }

    /// Takes the subfolders of a node whose subfolders were loaded, as listed again: those still
    /// there keep their nodes, and what's expanded under them, new ones join, and those gone
    /// leave. `None`, when the folder couldn't be read, leaves them as they were.
    pub fn relisted(&mut self, id: NodeId, folders: Option<Vec<(PathBuf, String)>>) {
        let (Some(mut folders), Children::Loaded(before)) = (folders, &self.nodes[id].children)
        else {
            return;
        };
        let before = before.clone();
        folders.sort_by(|a, b| compare_names(&a.1, &b.1));
        let depth = self.nodes[id].depth + 1;
        let mut children = Vec::with_capacity(folders.len());
        for (path, name) in folders {
            let key = path_key(&path);
            let known = before
                .iter()
                .copied()
                .find(|&child| self.nodes[child].key == key);
            children.push(match known {
                Some(child) => child,
                None => self.add_node(path, name, NodeKind::Folder, depth, true),
            });
        }
        self.nodes[id].children = Children::Loaded(children);
        self.rebuild_rows();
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

    fn add_node(
        &mut self,
        path: PathBuf,
        name: String,
        kind: NodeKind,
        depth: usize,
        ready: bool,
    ) -> NodeId {
        self.nodes.push(Node {
            key: path_key(&path),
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

/// The roots of the drives that came, went or changed from `before` to `after`.
fn changed_drives(before: &[Root], after: &[Root]) -> Vec<PathBuf> {
    let went = before.iter().filter(|root| !after.contains(root));
    let came = after.iter().filter(|root| !before.contains(root));
    let mut changed: Vec<PathBuf> = went.chain(came).map(|root| root.path.clone()).collect();
    changed.sort();
    changed.dedup();
    changed
}

/// The subfolders of `folder` as `(path, name)` pairs, or `None` if it can't be read.
fn subfolders(folder: &Path, options: ListOptions) -> Option<Vec<(PathBuf, String)>> {
    let listing = browse::list_folder(folder, options).ok()?;
    let folders = listing
        .entries
        .into_iter()
        .filter(|entry| entry.is_folder())
        .map(|entry| (entry.path, entry.name))
        .collect();
    Some(folders)
}

const ROW_HEIGHT: f32 = 26.;
const INDENT: f32 = 14.;

pub struct FolderTree {
    model: TreeModel,
    /// The drives, once listed; the tree starts over from them when the options change.
    roots: Option<Vec<Root>>,
    options: ListOptions,
    /// Changes when the tree starts over, so loads begun before are ignored.
    generation: u64,
    /// The folder to show once the loads it waits on finish.
    pending_reveal: Option<PathBuf>,
    scroll: UniformListScrollHandle,
    /// Checks the drives every few seconds, for as long as the tree is there.
    _drive_check: Task<()>,
}

impl EventEmitter<FolderTreeEvent> for FolderTree {}

impl FolderTree {
    pub fn new(options: ListOptions, cx: &mut Context<Self>) -> Self {
        let roots = cx.background_spawn(async { browse::roots() });
        cx.spawn(async move |tree, cx| {
            let roots = roots.await;
            let _ = tree.update(cx, |tree, cx| {
                tree.model.set_roots(roots.clone());
                tree.roots = Some(roots);
                tree.continue_reveal(cx);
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
            options,
            generation: 0,
            pending_reveal: None,
            scroll: UniformListScrollHandle::new(),
            _drive_check: drive_check,
        }
    }

    /// Shows the drives as they are now, and tells the browser which changed: its folder may be
    /// on a card that was taken out.
    fn drives_changed(&mut self, roots: Vec<Root>, cx: &mut Context<Self>) {
        let changed = changed_drives(self.roots.as_deref().unwrap_or_default(), &roots);
        self.model.update_roots(roots.clone());
        self.roots = Some(roots);
        self.continue_reveal(cx);
        cx.emit(FolderTreeEvent::DrivesChanged(changed));
        cx.notify();
    }

    /// Changes how folders are listed, such as whether hidden ones show. The tree starts over
    /// from the drives; reveal the open folder again afterward.
    pub fn set_options(&mut self, options: ListOptions, cx: &mut Context<Self>) {
        if options == self.options {
            return;
        }
        self.options = options;
        self.generation += 1;
        if let Some(roots) = self.roots.clone() {
            self.model.set_roots(roots);
        }
        cx.notify();
    }

    /// Shows `folder` in the tree, expanding and loading the folders above it as needed.
    pub fn reveal(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.pending_reveal = folder;
        if self.pending_reveal.is_none() {
            self.model.select(None);
            cx.notify();
            return;
        }
        self.continue_reveal(cx);
    }

    fn continue_reveal(&mut self, cx: &mut Context<Self>) {
        if self.roots.is_none() {
            return;
        }
        let Some(target) = self.pending_reveal.clone() else {
            return;
        };
        match self.model.reveal(&target) {
            Reveal::Shown(id) => {
                self.pending_reveal = None;
                if let Some(row) = self.model.row_of(id) {
                    self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
                }
            }
            Reveal::Load(id) => self.load(id, cx),
            Reveal::Wait => {}
            Reveal::NotFound => self.pending_reveal = None,
        }
        cx.notify();
    }

    fn toggle(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if let Some(id) = self.model.toggle(id) {
            self.load(id, cx);
        }
        cx.notify();
    }

    /// Opens a folder clicked in the tree, and expands it to show the folders in it. A click
    /// leaves an expanded folder expanded, so a double-click doesn't expand it and collapse it
    /// again: its second click is a click too.
    fn open(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if let Some(id) = self.model.expand(id) {
            self.load(id, cx);
        }
        let path = self.model.node(id).path.clone();
        self.model.select(Some(id));
        cx.emit(FolderTreeEvent::Open(path));
        cx.notify();
    }

    /// Shows `folders`, just made, as Move by Format makes them, where the tree shows the folders
    /// above them: the folders shown above them are listed again. Nothing changes where the tree
    /// hasn't listed the folder above them yet; it lists them when it does.
    pub fn show_made(&mut self, folders: &[PathBuf], cx: &mut Context<Self>) {
        let mut above: Vec<NodeId> = folders
            .iter()
            .filter_map(|folder| self.model.loaded_above(folder))
            .collect();
        above.sort_unstable();
        above.dedup();
        for id in above {
            let path = self.model.node(id).path.clone();
            let (options, generation) = (self.options, self.generation);
            let listed = cx.background_spawn(async move { subfolders(&path, options) });
            cx.spawn(async move |tree, cx| {
                let listed = listed.await;
                let _ = tree.update(cx, |tree, cx| {
                    // As for a load: the tree started over meanwhile.
                    if tree.generation == generation {
                        tree.model.relisted(id, listed);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// Expands the folder selected, as a click on its arrow does.
    #[cfg(test)]
    pub fn expand_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.model.selected().and_then(|id| self.model.expand(id)) {
            self.load(id, cx);
        }
        cx.notify();
    }

    /// The names of the drives and folders the tree shows, top to bottom.
    #[cfg(test)]
    pub fn row_names(&self) -> Vec<String> {
        let model = &self.model;
        let names = model.rows().iter().map(|&id| model.node(id).name.clone());
        names.collect()
    }

    /// Lists a node's subfolders off the UI thread. The node is already marked as loading.
    fn load(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let path = self.model.node(id).path.clone();
        let (options, generation) = (self.options, self.generation);
        let folders = cx.background_spawn(async move { subfolders(&path, options) });
        cx.spawn(async move |tree, cx| {
            let folders = folders.await;
            let _ = tree.update(cx, |tree, cx| {
                // The tree started over while this was loading; `id` is someone else now.
                if tree.generation != generation {
                    return;
                }
                tree.model.finish_loading(id, folders);
                tree.continue_reveal(cx);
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

        let chevron = if node.may_have_children() {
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
            NodeKind::Drive(RootKind::Network) => IconName::Network,
            NodeKind::Drive(_) => IconName::HardDrive,
            NodeKind::Folder if node.shows_expanded() => IconName::FolderOpen,
            NodeKind::Folder => IconName::Folder,
        };

        h_flex()
            .id(("folder-tree-row", id))
            .w_full()
            .h(px(ROW_HEIGHT))
            .pl(px(4. + node.depth as f32 * INDENT))
            .pr_2()
            .gap_1()
            .rounded(theme.radius)
            .text_sm()
            .when(selected, |row| row.bg(theme.list_active))
            .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
            .when(!node.ready, |row| row.text_color(theme.muted_foreground))
            .child(chevron)
            .child(
                Icon::new(icon)
                    .size_4()
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(div().truncate().child(node.name.clone()))
            .on_click(cx.listener(move |tree, _: &ClickEvent, _, cx| tree.open(id, cx)))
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
            .size_full()
            .p_1()
            .bg(background)
            .text_color(foreground)
            .child(
                div()
                    .relative()
                    .size_full()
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

    use super::*;

    fn drive(letter: char, ready: bool) -> Root {
        Root {
            path: PathBuf::from(format!("{letter}:\\")),
            name: format!("Local Disk ({letter}:)"),
            kind: RootKind::Fixed,
            ready,
        }
    }

    fn folders(parent: &str, names: &[&str]) -> Option<Vec<(PathBuf, String)>> {
        Some(
            names
                .iter()
                .map(|name| (Path::new(parent).join(name), (*name).to_owned()))
                .collect(),
        )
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
        assert!(model.node(0).may_have_children());
        assert!(!model.node(1).may_have_children());
    }

    #[test]
    fn expanding_loads_subfolders_once_in_name_order() {
        let mut model = model();

        assert_eq!(model.toggle(0), Some(0));
        model.finish_loading(0, folders(r"C:\", &["Users", "photos10", "photos2"]));
        assert_eq!(
            row_names(&model),
            [
                "Local Disk (C:)",
                "photos2",
                "photos10",
                "Users",
                "Local Disk (E:)"
            ]
        );

        assert_eq!(model.toggle(0), None);
        assert_eq!(row_names(&model), ["Local Disk (C:)", "Local Disk (E:)"]);
        // Expanding again shows the loaded subfolders without loading them again.
        assert_eq!(model.toggle(0), None);
        assert_eq!(model.rows().len(), 5);
    }

    #[test]
    fn expanding_again_keeps_the_subfolders_showing() {
        let mut model = model();

        assert_eq!(model.expand(0), Some(0));
        // Nor does it list them twice, as for a double-click while they load.
        assert_eq!(model.expand(0), None);
        model.finish_loading(0, folders(r"C:\", &["Photos", "Users"]));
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
        model.finish_loading(0, folders(r"C:\", &["Users"]));
        assert_eq!(
            row_names(&model),
            ["Local Disk (C:)", "Users", "Local Disk (E:)"]
        );
    }

    #[test]
    fn a_folder_without_subfolders_looks_closed_once_expanded() {
        let mut model = model();
        model.expand(0);
        model.finish_loading(0, folders(r"C:\", &["Empty", "Photos"]));
        let (empty, photos) = (model.rows()[1], model.rows()[2]);

        model.expand(empty);
        model.expand(photos);
        // Until it's listed, it may have some.
        assert!(model.node(empty).shows_expanded());
        model.finish_loading(empty, Some(Vec::new()));
        model.finish_loading(photos, folders(r"C:\Photos", &["2026"]));

        assert!(!model.node(empty).shows_expanded());
        assert!(model.node(photos).shows_expanded());
        assert!(model.node(0).shows_expanded());
    }

    #[test]
    fn hides_the_expand_arrow_of_a_folder_without_subfolders() {
        let mut model = model();
        model.toggle(0);
        model.finish_loading(0, folders(r"C:\", &["Empty"]));
        let empty = model.rows()[1];

        model.toggle(empty);
        model.finish_loading(empty, Some(Vec::new()));

        assert!(!model.node(empty).may_have_children());
    }

    #[test]
    fn lists_a_folder_again_keeping_what_is_expanded_under_it() {
        let mut model = model();
        model.expand(0);
        model.finish_loading(0, folders(r"C:\", &["Photos", "Users"]));
        let photos = model.rows()[1];
        model.expand(photos);
        model.finish_loading(photos, folders(r"C:\Photos", &["2026"]));
        let year = model.rows()[2];
        model.expand(year);
        model.finish_loading(year, folders(r"C:\Photos\2026", &["Trip"]));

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

        model.relisted(photos, folders(r"C:\Photos", &["2026", "ARW", "HIF"]));

        assert_eq!(
            row_names(&model),
            [
                "Local Disk (C:)",
                "Photos",
                "2026",
                "Trip",
                "ARW",
                "HIF",
                "Users",
                "Local Disk (E:)"
            ]
        );
        // Not readable again, it keeps what it showed.
        model.relisted(photos, None);
        assert_eq!(model.rows().len(), 8);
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
        model.finish_loading(0, folders(r"C:\", &["Program Files", "Users"]));
        let users = model.rows()[2];
        assert_eq!(model.reveal(target), Reveal::Load(users));
        model.finish_loading(users, folders(r"C:\Users", &["gluser", "Public"]));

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
        model.finish_loading(c, folders(r"C:\", &["Photos", "Users"]));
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
        model.finish_loading(0, folders(r"C:\", &["Users"]));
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
    fn opening_a_folder_expands_it(cx: &mut TestAppContext) {
        let card = tempfile::tempdir().unwrap();
        let root = card.path().to_path_buf();
        let dcim = root.join("DCIM");
        fs::create_dir_all(dcim.join("100MSDCF")).unwrap();
        let tree = cx.new(|cx| FolderTree::new(ListOptions::default(), cx));
        let opened = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            let opened = opened.clone();
            cx.subscribe(&tree, move |_, event: &FolderTreeEvent, _| {
                if let FolderTreeEvent::Open(path) = event {
                    opened.borrow_mut().push(path.clone());
                }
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
            tree.drives_changed(vec![card], cx);
        });
        // Clicks the folder in `row`, and reveals it, as the browser does once it opens it.
        let click = |row: usize, cx: &mut TestAppContext| {
            tree.update(cx, |tree, cx| {
                let id = tree.model.rows()[row];
                tree.open(id, cx);
                let path = tree.model.node(id).path.clone();
                tree.reveal(Some(path), cx);
            });
        };
        let rows = |cx: &TestAppContext| {
            tree.read_with(cx, |tree, _| {
                let names = row_names(&tree.model);
                names.into_iter().map(str::to_owned).collect::<Vec<_>>()
            })
        };

        click(0, cx);
        cx.run_until_parked();
        assert_eq!(rows(cx), ["Card", "DCIM"]);
        // A double-click, whose second click comes before the folder is listed.
        click(1, cx);
        click(1, cx);
        cx.run_until_parked();
        assert_eq!(rows(cx), ["Card", "DCIM", "100MSDCF"]);
        // A click once it's expanded leaves it so.
        click(1, cx);
        cx.run_until_parked();
        assert_eq!(rows(cx), ["Card", "DCIM", "100MSDCF"]);

        assert_eq!(
            *opened.borrow(),
            [root, dcim.clone(), dcim.clone(), dcim.clone()]
        );
        let selected = tree.read_with(cx, |tree, _| {
            let id = tree.model.selected()?;
            Some(tree.model.node(id).path.clone())
        });
        assert_eq!(selected, Some(dcim));
    }
}
