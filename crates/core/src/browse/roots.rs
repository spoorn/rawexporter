//! The places the folder tree starts from, and what kind of drive a path is on.

use std::path::{Path, PathBuf};

/// A drive at the top of the folder tree, or on systems without drive letters, the root folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    /// The root folder, such as `C:\`.
    pub path: PathBuf,
    /// The name to show, such as `Windows (C:)` or `Removable Disk (E:)`.
    pub name: String,
    pub kind: RootKind,
    /// False when there is nothing to read, such as a card reader without a card.
    pub ready: bool,
}

/// The kind of drive a root is, to pick its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RootKind {
    Fixed,
    Removable,
    Network,
    Optical,
    Other,
}

/// The drives in use, in drive-letter order, including removable drives with nothing in them.
///
/// Each drive is asked for its label, which can take a moment, so call this off the UI thread.
/// Network drives aren't asked, since a disconnected one can take many seconds to answer; they
/// are shown as ready and without a label.
#[cfg(windows)]
pub fn roots() -> Vec<Root> {
    super::windows::drives()
}

/// Whether the drives differ from `known`, as [`roots`] listed them: a drive letter came or went,
/// or a removable drive got or lost its card, or got another one. Only removable drives are asked,
/// so this is cheap enough to call every few seconds. A disc put into a CD drive isn't noticed.
#[cfg(windows)]
pub fn drives_changed(known: &[Root]) -> bool {
    super::windows::drives_changed(known)
}

/// The file system root never changes.
#[cfg(not(windows))]
pub fn drives_changed(_known: &[Root]) -> bool {
    false
}

/// What kind of drive `path` is on, such as [`RootKind::Removable`] for a camera's card in a
/// reader. A path Windows can't place on a drive is [`RootKind::Other`]. Asks the drive, which
/// for a network share can take a moment, so call this off the UI thread.
#[cfg(windows)]
pub fn drive_kind(path: &Path) -> RootKind {
    super::windows::drive_kind(path)
}

/// Everything is under the one file system root, taken for a fixed drive.
#[cfg(not(windows))]
pub fn drive_kind(_path: &Path) -> RootKind {
    RootKind::Fixed
}

/// The serial number of the volume at `root`, as `E:\`, which a card gets when it's formatted:
/// another card in the same reader has another. `None` when the drive doesn't answer. Asks the
/// drive, so call it off the UI thread.
#[cfg(windows)]
pub fn volume_serial(root: &Path) -> Option<u32> {
    super::windows::volume_serial(root)
}

/// Elsewhere, for the tests, no volume has one.
#[cfg(not(windows))]
pub fn volume_serial(_root: &Path) -> Option<u32> {
    None
}

/// The file system root. The app targets Windows; this exists so `core` builds and tests
/// elsewhere.
#[cfg(not(windows))]
pub fn roots() -> Vec<Root> {
    vec![Root {
        path: PathBuf::from("/"),
        name: "/".to_owned(),
        kind: RootKind::Fixed,
        ready: true,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn lists_the_system_drive_as_ready() {
        let system_drive = std::env::var("SystemDrive").unwrap();
        let system_root = format!("{system_drive}\\");

        let roots = roots();

        let system = roots
            .iter()
            .find(|root| root.path.as_os_str() == system_root.as_str())
            .expect("the system drive is listed");
        assert!(system.ready);
        assert_eq!(system.kind, RootKind::Fixed);
        assert!(
            system.name.ends_with(&format!("({system_drive})")),
            "{}",
            system.name
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_temp_folder_is_on_a_fixed_drive() {
        assert_eq!(drive_kind(&std::env::temp_dir()), RootKind::Fixed);
    }

    #[test]
    fn drives_just_listed_have_not_changed() {
        let roots = roots();

        assert!(!drives_changed(&roots));
        // A drive the list doesn't know about yet: the list is out of date.
        assert!(!roots.is_empty());
        assert_eq!(cfg!(windows), drives_changed(&roots[1..]));
    }

    #[cfg(not(windows))]
    #[test]
    fn starts_at_the_file_system_root() {
        let roots = roots();

        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].path, PathBuf::from("/"));
        assert!(roots[0].ready);
    }
}
