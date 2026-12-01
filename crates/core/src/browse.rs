//! Browsing the file system: the drives and what kind each is, a folder's contents, the orders to
//! show them in, and which files are one shot.

mod listing;
mod roots;
mod shot;
mod sort;
#[cfg(windows)]
mod windows;

pub use listing::{Entry, EntryKind, ListOptions, Listing, list_folder};
pub use roots::{Root, RootKind, drive_kind, drives_changed, roots, volume_serial};
pub use shot::shot_key;
pub use sort::{SortDirection, SortKey, SortOrder, compare_names, sort_entries};
/// Moving files to and from a card uses it too.
#[cfg(windows)]
pub(crate) use windows::CriticalErrorDialogsOff;
