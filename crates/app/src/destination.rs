//! The folder a destination as typed names, for Move by Format's rows and Save as JPEG's Save in:
//! a folder's name, or a path that starts with one, is in the folder the photos are in, `..` goes
//! up from it, and a full path is that folder.
//!
//! It calls no file system: what's at the folder is looked at by whoever asks, in the background.

use std::path::{Component, Path, PathBuf};

use imangoe_core::fileops;

/// Why a destination as typed names no folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Empty,
    /// A drive without the folder's path from its top, as `D:Photos`, or a path from the top of
    /// a drive without the drive, as `\Photos`.
    Partial,
    /// A name with a character Windows doesn't take in names, or ending in a space or a dot.
    BadName,
}

impl Problem {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "Type a folder's name, or a path",
            Self::Partial => r"Give the drive and the whole path, as D:\Photos, or a folder's name",
            Self::BadName => {
                r#"A folder's name can't have any of < > : " | ? * in it, or end in a space or a dot"#
            }
        }
    }
}

/// The folder that `text`, as typed for a destination, names for photos in `folder`. A name, or
/// a path that starts with one, is in `folder`, and `..` goes up from it. Quotes around the text
/// are dropped, as Explorer's Copy as Path puts there.
pub fn resolve(folder: &Path, text: &str) -> Result<PathBuf, Problem> {
    let text = unquoted(text);
    if text.is_empty() {
        return Err(Problem::Empty);
    }
    let typed = Path::new(text);
    let has_prefix = matches!(typed.components().next(), Some(Component::Prefix(_)));
    if (has_prefix || typed.has_root()) && !typed.is_absolute() {
        return Err(Problem::Partial);
    }
    let bad_name = typed.components().any(|component| match component {
        Component::Normal(name) => !is_good_name(&name.to_string_lossy()),
        _ => false,
    });
    if bad_name {
        return Err(Problem::BadName);
    }
    Ok(if typed.is_absolute() {
        normalize(typed)
    } else {
        normalize(&folder.join(typed))
    })
}

/// `text` as typed for a destination, without the spaces and quotes around it.
pub fn unquoted(text: &str) -> &str {
    text.trim().trim_matches('"').trim()
}

/// `path` as a full path: one that's relative, as a folder typed in the path bar can be, is taken
/// from the folder the app was started in. Asks nothing of the drive.
pub fn full(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Whether `a` and `b` name the same folder, once `.` and `..` are worked out, ignoring case as
/// Windows does.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    fileops::same_path(&normalize(a), &normalize(b))
}

/// The path of `path` from `folder`, when it's in `folder`, ignoring case as Windows does: `Edits`
/// for `D:\Photos\Edits` in `D:\Photos`, and nothing at all for `folder` itself.
pub fn inside(path: &Path, folder: &Path) -> Option<PathBuf> {
    let (path, folder) = (normalize(path), normalize(folder));
    if !fileops::is_within(&path, &folder) {
        return None;
    }
    Some(
        path.components()
            .skip(folder.components().count())
            .collect(),
    )
}

/// Whether Windows takes `name` as a folder's name as it is. It drops a space or a dot at the
/// end, so a folder of another name would be made.
fn is_good_name(name: &str) -> bool {
    let bad_character = name
        .chars()
        .any(|character| character < ' ' || r#"<>:"|?*"#.contains(character));
    !bad_character && !name.ends_with([' ', '.'])
}

/// `path` with `.` and `..` worked out, never going above its drive.
fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            other => normal.push(other.as_os_str()),
        }
    }
    normal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn works_out_the_folder_a_destination_names() {
        let folder = Path::new(r"E:\DCIM\100MSDCF");
        let resolved = |text| resolve(folder, text);

        assert_eq!(resolved("ARW"), Ok(PathBuf::from(r"E:\DCIM\100MSDCF\ARW")));
        assert_eq!(
            resolved(r"Sorted\RAW\"),
            Ok(PathBuf::from(r"E:\DCIM\100MSDCF\Sorted\RAW"))
        );
        assert_eq!(resolved(r"..\ARW"), Ok(PathBuf::from(r"E:\DCIM\ARW")));
        assert_eq!(
            resolved(r"D:\Photos\RAW"),
            Ok(PathBuf::from(r"D:\Photos\RAW"))
        );
        assert_eq!(
            resolved(r#" "D:\Photos\RAW" "#),
            Ok(PathBuf::from(r"D:\Photos\RAW"))
        );
        assert_eq!(
            resolved("D:/Photos/RAW"),
            Ok(PathBuf::from(r"D:\Photos\RAW"))
        );
        assert_eq!(
            resolved(r"\\nas\photos\RAW"),
            Ok(PathBuf::from(r"\\nas\photos\RAW"))
        );
        // `..` stops at the top of the drive.
        assert_eq!(resolved(r"..\..\..\..\RAW"), Ok(PathBuf::from(r"E:\RAW")));
        // The folder itself is a folder like any other.
        assert_eq!(resolved("."), Ok(PathBuf::from(r"E:\DCIM\100MSDCF")));
        assert_eq!(
            resolved(r"e:\dcim\100msdcf"),
            Ok(PathBuf::from(r"e:\dcim\100msdcf"))
        );
    }

    #[test]
    fn says_why_a_destination_names_no_folder() {
        let folder = Path::new(r"E:\DCIM\100MSDCF");
        let resolved = |text| resolve(folder, text);

        assert_eq!(resolved("  "), Err(Problem::Empty));
        assert_eq!(resolved(r#""""#), Err(Problem::Empty));
        assert_eq!(resolved("D:Photos"), Err(Problem::Partial));
        assert_eq!(resolved(r"\Photos"), Err(Problem::Partial));
        assert_eq!(resolved("RAW?"), Err(Problem::BadName));
        assert_eq!(resolved(r"Sorted\RAW."), Err(Problem::BadName));
        assert_eq!(resolved(r"RAW \2026"), Err(Problem::BadName));
        // Spaces around the whole are only dropped.
        assert_eq!(
            resolved(" RAW "),
            Ok(PathBuf::from(r"E:\DCIM\100MSDCF\RAW"))
        );
    }

    #[test]
    fn takes_a_relative_path_from_where_the_app_started() {
        let started_in = std::env::current_dir().unwrap();

        assert_eq!(full(Path::new("Photos")), started_in.join("Photos"));
        assert_eq!(
            full(Path::new(r"D:\Photos\Trip")),
            PathBuf::from(r"D:\Photos\Trip")
        );
        assert_eq!(unquoted(r#" "D:\Photos" "#), r"D:\Photos");
    }

    #[test]
    fn tells_the_same_folder_by_any_case_or_route() {
        let folder = Path::new(r"E:\DCIM\100MSDCF");

        assert!(same_folder(Path::new(r"e:\dcim\100msdcf"), folder));
        assert!(same_folder(Path::new(r"E:\DCIM\100MSDCF\ARW\.."), folder));
        assert!(same_folder(Path::new(r"E:\DCIM\.\100MSDCF"), folder));
        assert!(!same_folder(Path::new(r"E:\DCIM"), folder));
    }

    #[test]
    fn gives_the_path_of_a_folder_from_one_it_is_in() {
        let folder = Path::new(r"D:\Photos\Trip");

        assert_eq!(
            inside(Path::new(r"D:\Photos\Trip\Edits\2026"), folder),
            Some(PathBuf::from(r"Edits\2026"))
        );
        assert_eq!(
            inside(Path::new(r"d:\photos\trip\Edits"), folder),
            Some(PathBuf::from("Edits"))
        );
        assert_eq!(inside(folder, folder), Some(PathBuf::new()));
        assert_eq!(inside(Path::new(r"D:\Photos\Trip 2"), folder), None);
        assert_eq!(inside(Path::new(r"D:\Photos"), folder), None);
        assert_eq!(inside(Path::new(r"E:\Photos\Trip\Edits"), folder), None);
    }
}
