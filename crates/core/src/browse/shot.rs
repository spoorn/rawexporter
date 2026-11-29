//! Which files of a folder are one shot: the camera writes a RAW+HEIF pair under one name, as
//! `DSC01234.ARW` and `DSC01234.HIF`, and a JPEG made from either keeps that name.

use std::path::Path;

/// What the files of one shot have in common, to compare within a folder: the file name without
/// its extension, in lower case, so `DSC01234.ARW`, `DSC01234.HIF` and `dsc01234.jpg` all give
/// `dsc01234`. Only the last extension goes: `DSC01234.ARW.jpg` gives `dsc01234.arw`, another
/// shot.
pub fn shot_key(path: &Path) -> String {
    path.file_stem()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(path: &str) -> String {
        shot_key(Path::new(path))
    }

    #[test]
    fn a_raw_and_heif_pair_and_a_jpeg_of_it_are_one_shot() {
        // Only the file name counts, not the folder.
        assert_eq!(key("DCIM/100MSDCF/DSC01234.ARW"), "dsc01234");
        assert_eq!(key("DCIM/100MSDCF/DSC01234.HIF"), "dsc01234");
        // Names match whatever their case.
        assert_eq!(key("dsc01234.jpg"), "dsc01234");
    }

    #[test]
    fn other_names_are_other_shots() {
        assert_ne!(key("DSC01234.ARW"), key("DSC01235.ARW"));
        assert_ne!(key("DSC01234.ARW"), key("DSC01234-edit.jpg"));
        assert_eq!(key("DSC01234.ARW.jpg"), "dsc01234.arw");
        // A name without an extension is its own key.
        assert_eq!(key("Scan"), "scan");
    }
}
