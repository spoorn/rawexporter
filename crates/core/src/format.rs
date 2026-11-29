//! The image formats the browser shows. The extension decides what the browser lists; the
//! file's first bytes decide how it's decoded.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufReader, Read as _, Seek as _, SeekFrom};
use std::path::Path;

use anyhow::{Result, anyhow};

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

/// The `ftyp` brands that mark a HEIF image. The a6700 writes `heix` HIF files.
const HEIF_BRANDS: [&[u8; 4]; 8] = [
    b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1",
];

impl ImageFormat {
    /// How many leading bytes [`ImageFormat::sniff`] needs.
    pub const SNIFF_LEN: usize = 16;

    /// The format a file's first bytes show, whatever its name says, or `None` for a file that
    /// is none of the four. ARW is TIFF-based, so any TIFF counts as ARW.
    pub fn sniff(header: &[u8]) -> Option<Self> {
        if header.starts_with(&[0xff, 0xd8, 0xff]) {
            return Some(Self::Jpeg);
        }
        if header.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Some(Self::Png);
        }
        if header.starts_with(b"II*\0") || header.starts_with(b"MM\0*") {
            return Some(Self::Arw);
        }
        let is_heif = header.get(4..8) == Some(b"ftyp".as_slice())
            && header
                .get(8..12)
                .is_some_and(|brand| HEIF_BRANDS.iter().any(|known| known.as_slice() == brand));
        is_heif.then_some(Self::Heif)
    }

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

/// Opens the image at `path` for reading, with its format read from its first bytes.
pub(crate) fn open_image(path: &Path) -> Result<(ImageFormat, BufReader<File>)> {
    let mut file = File::open(path)?;
    let mut header = Vec::with_capacity(ImageFormat::SNIFF_LEN);
    (&mut file)
        .take(ImageFormat::SNIFF_LEN as u64)
        .read_to_end(&mut header)?;
    file.seek(SeekFrom::Start(0))?;
    let format =
        ImageFormat::sniff(&header).ok_or_else(|| anyhow!("not a JPEG, PNG, HEIF or ARW image"))?;
    Ok((format, BufReader::new(file)))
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
    fn recognizes_formats_by_their_first_bytes() {
        let heif = b"\0\0\0\x18ftypheix\0\0\0\0";
        let cases: [(&[u8], Option<ImageFormat>); 7] = [
            (&[0xff, 0xd8, 0xff, 0xe1, 0, 0], Some(ImageFormat::Jpeg)),
            (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", Some(ImageFormat::Png)),
            (b"II*\0\x08\0\0\0", Some(ImageFormat::Arw)),
            (b"MM\0*\0\0\0\x08", Some(ImageFormat::Arw)),
            (heif, Some(ImageFormat::Heif)),
            (b"\0\0\0\x18ftypavif\0\0\0\0", None),
            (b"GIF89a", None),
        ];
        for (header, format) in cases {
            assert_eq!(ImageFormat::sniff(header), format, "{header:?}");
        }
        assert_eq!(ImageFormat::sniff(&[]), None);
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
