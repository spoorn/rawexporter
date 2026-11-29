//! Browsing the file system: the drives, a folder's contents, and the orders to show them in.

mod listing;
mod roots;
mod sort;
#[cfg(windows)]
mod windows;

pub use listing::{Entry, EntryKind, ListOptions, Listing, list_folder};
pub use roots::{Root, RootKind, drives_changed, roots};
pub use sort::{SortDirection, SortKey, SortOrder, compare_names, sort_entries};
