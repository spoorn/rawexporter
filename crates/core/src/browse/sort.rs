//! The orders a listing can be shown in. Folders always come first, and names compare the way
//! people read them: `DSC2.ARW` before `DSC10.ARW`, without regard to case.

use std::cmp::Ordering;

use super::listing::Entry;

/// The column a listing is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SortKey {
    #[default]
    Name,
    Modified,
    Size,
    Type,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SortDirection {
    #[default]
    Ascending,
    Descending,
}

/// What to sort a listing by, and which way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SortOrder {
    pub key: SortKey,
    pub direction: SortDirection,
}

/// Sorts `entries` by `order`, with folders first in either direction. Entries that tie on the
/// key, such as two files of the same size, stay in ascending name order.
pub fn sort_entries(entries: &mut [Entry], order: SortOrder) {
    entries.sort_by(|a, b| compare_entries(a, b, order));
}

fn compare_entries(a: &Entry, b: &Entry, order: SortOrder) -> Ordering {
    b.is_folder()
        .cmp(&a.is_folder())
        .then_with(|| {
            let by_key = match order.key {
                SortKey::Name => compare_names(&a.name, &b.name),
                SortKey::Modified => a.modified.cmp(&b.modified),
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Type => a.kind.label().cmp(b.kind.label()),
            };
            match order.direction {
                SortDirection::Ascending => by_key,
                SortDirection::Descending => by_key.reverse(),
            }
        })
        .then_with(|| compare_names(&a.name, &b.name))
        .then_with(|| a.path.cmp(&b.path))
}

/// Compares file names the way people read them: runs of digits by their value, so `DSC2` comes
/// before `DSC10`, and letters without regard to case. Names that differ only in case or in
/// leading zeros fall back to a plain comparison, so different names never compare equal.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    compare_naturally(a, b).then_with(|| a.cmp(b))
}

fn compare_naturally(mut a: &str, mut b: &str) -> Ordering {
    loop {
        let (x, y) = match (a.chars().next(), b.chars().next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => (x, y),
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let a_digits = leading_digits(a);
            let b_digits = leading_digits(b);
            let ordering = compare_numbers(a_digits, b_digits);
            if ordering != Ordering::Equal {
                return ordering;
            }
            a = &a[a_digits.len()..];
            b = &b[b_digits.len()..];
        } else {
            let ordering = x.to_lowercase().cmp(y.to_lowercase());
            if ordering != Ordering::Equal {
                return ordering;
            }
            a = &a[x.len_utf8()..];
            b = &b[y.len_utf8()..];
        }
    }
}

/// The run of ASCII digits `text` starts with.
fn leading_digits(text: &str) -> &str {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    &text[..end]
}

/// Compares two runs of digits by value, however long they are.
fn compare_numbers(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::browse::EntryKind;
    use crate::format::ImageFormat;

    fn file(name: &str, size: u64, modified: u64) -> Entry {
        let format = ImageFormat::from_path(Path::new(name)).unwrap();
        Entry {
            path: PathBuf::from(name),
            name: name.to_owned(),
            kind: EntryKind::Image(format),
            size: Some(size),
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(modified)),
        }
    }

    fn folder(name: &str) -> Entry {
        Entry {
            path: PathBuf::from(name),
            name: name.to_owned(),
            kind: EntryKind::Folder,
            size: None,
            modified: Some(SystemTime::UNIX_EPOCH),
        }
    }

    fn sorted(mut entries: Vec<Entry>, key: SortKey, direction: SortDirection) -> Vec<String> {
        sort_entries(&mut entries, SortOrder { key, direction });
        entries.into_iter().map(|entry| entry.name).collect()
    }

    #[test]
    fn compares_names_naturally_and_without_case() {
        let mut names = [
            "img10.png",
            "IMG1.png",
            "img2.png",
            "img02.png",
            "b.jpg",
            "a.jpg",
            "A.jpg",
            "DSC00010.HIF",
            "DSC00009.HIF",
            "DSC00010.ARW",
            "DSC00009.ARW",
        ];
        names.sort_by(|a, b| compare_names(a, b));

        assert_eq!(
            names,
            [
                "A.jpg",
                "a.jpg",
                "b.jpg",
                "DSC00009.ARW",
                "DSC00009.HIF",
                "DSC00010.ARW",
                "DSC00010.HIF",
                "IMG1.png",
                "img02.png",
                "img2.png",
                "img10.png",
            ]
        );
    }

    #[test]
    fn compares_digit_runs_of_any_length() {
        let longer = "frame100000000000000000000000.png";
        let shorter = "frame99999999999999999999999.png";

        assert_eq!(compare_names(longer, shorter), Ordering::Greater);
        assert_eq!(compare_names("frame007.png", "frame7.png"), Ordering::Less);
        assert_eq!(compare_names("frame7.png", "frame7.png"), Ordering::Equal);
    }

    #[test]
    fn puts_folders_first_in_both_directions() {
        let entries = vec![
            file("a.jpg", 1, 1),
            folder("Zion"),
            file("b.jpg", 1, 1),
            folder("Yosemite"),
        ];

        assert_eq!(
            sorted(entries.clone(), SortKey::Name, SortDirection::Ascending),
            ["Yosemite", "Zion", "a.jpg", "b.jpg"]
        );
        assert_eq!(
            sorted(entries, SortKey::Name, SortDirection::Descending),
            ["Zion", "Yosemite", "b.jpg", "a.jpg"]
        );
    }

    #[test]
    fn sorts_by_size_with_ties_in_name_order() {
        let entries = vec![
            file("c.jpg", 10, 1),
            file("a.jpg", 30, 1),
            file("b.jpg", 10, 1),
        ];

        assert_eq!(
            sorted(entries.clone(), SortKey::Size, SortDirection::Ascending),
            ["b.jpg", "c.jpg", "a.jpg"]
        );
        assert_eq!(
            sorted(entries, SortKey::Size, SortDirection::Descending),
            ["a.jpg", "b.jpg", "c.jpg"]
        );
    }

    #[test]
    fn sorts_by_modified_time() {
        let entries = vec![
            file("noon.jpg", 1, 200),
            file("evening.jpg", 1, 300),
            file("morning.jpg", 1, 100),
        ];

        assert_eq!(
            sorted(entries.clone(), SortKey::Modified, SortDirection::Ascending),
            ["morning.jpg", "noon.jpg", "evening.jpg"]
        );
        assert_eq!(
            sorted(entries, SortKey::Modified, SortDirection::Descending),
            ["evening.jpg", "noon.jpg", "morning.jpg"]
        );
    }

    #[test]
    fn sorts_by_type() {
        let entries = vec![
            file("a.png", 1, 1),
            file("m.jpg", 1, 1),
            file("z.arw", 1, 1),
            file("b.hif", 1, 1),
        ];

        assert_eq!(
            sorted(entries, SortKey::Type, SortDirection::Ascending),
            ["z.arw", "b.hif", "m.jpg", "a.png"]
        );
    }
}
