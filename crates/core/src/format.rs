//! The image formats the browser shows, recognized by file extension.

use std::ffi::OsStr;
use std::path::Path;

/// An image format the browser shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    /// Sony RAW. The browser shows the camera-rendered JPEG embedded in it.
    Arw,
    /// HEIF, which the a6700 writes as `.HIF`.
    Heif,
    Jpeg,
    Png,
}

/// Every extension the browser shows, lowercase, with its format.
const EXTENSIONS: [(&str, ImageFormat); 7] = [
    ("arw", ImageFormat::Arw),
    ("hif", ImageFormat::Heif),
    ("heif", ImageFormat::Heif),
    ("heic", ImageFormat::Heif),
    ("jpg", ImageFormat::Jpeg),
    ("jpeg", ImageFormat::Jpeg),
    ("png", ImageFormat::Png),
];

impl ImageFormat {
    /// The format a file extension stands for, ignoring case, or `None` for a file the browser
    /// doesn't show.
    pub fn from_extension(extension: &OsStr) -> Option<Self> {
        let extension = extension.to_str()?;
        EXTENSIONS
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(extension))
            .map(|&(_, format)| format)
    }

    /// The format of the file at `path`, judged by its extension.
    pub fn from_path(path: &Path) -> Option<Self> {
        path.extension().and_then(Self::from_extension)
    }

    /// A short name for the format, as the Type column shows it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Arw => "ARW",
            Self::Heif => "HEIF",
            Self::Jpeg => "JPEG",
            Self::Png => "PNG",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_extensions_in_any_case() {
        let cases = [
            ("DSC00001.ARW", ImageFormat::Arw),
            ("dsc00001.arw", ImageFormat::Arw),
            ("DSC00001.HIF", ImageFormat::Heif),
            ("export.heif", ImageFormat::Heif),
            ("IMG_0001.HEIC", ImageFormat::Heif),
            ("DSC00001.JPG", ImageFormat::Jpeg),
            ("photo.Jpeg", ImageFormat::Jpeg),
            ("Screenshot.PNG", ImageFormat::Png),
        ];
        for (name, format) in cases {
            assert_eq!(
                ImageFormat::from_path(Path::new(name)),
                Some(format),
                "{name}"
            );
        }
    }

    #[test]
    fn ignores_other_files() {
        for name in [
            "notes.txt",
            "C0001.MP4",
            "scan.tif",
            "README",
            "photos.jpg.zip",
            ".jpg",
        ] {
            assert_eq!(ImageFormat::from_path(Path::new(name)), None, "{name}");
        }
    }
}
