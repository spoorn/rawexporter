//! Moving a file or folder on Windows without replacing another.

use std::io;
use std::iter;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{self, Path};

use windows_sys::Win32::Foundation::ERROR_NOT_SAME_DEVICE;
use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

/// The error a rename gives for a destination on another drive.
pub(super) const NOT_SAME_DEVICE: i32 = ERROR_NOT_SAME_DEVICE as i32;

/// Renames `from` to `to`, failing rather than replace a file at `to`, and rather than copy the
/// file when `to` is on another drive. A folder moves with all that's in it, on the same drive.
/// Paths of any length are taken: they're given in their `\\?\` form, as std's own calls give
/// one over 260 characters.
pub(super) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (long_form(from), long_form(to));
    // SAFETY: both are NUL-terminated UTF-16 paths that outlive the call. Without
    // MOVEFILE_REPLACE_EXISTING the call fails rather than replace a file at `to`, and without
    // MOVEFILE_COPY_ALLOWED rather than copy the file to another drive.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// `path` as a NUL-terminated UTF-16 path Windows takes at any length: its full path, in its
/// `\\?\` form, which Windows doesn't shorten or work out further. One in that form already, or
/// a device's, as `\\.\`, is taken as it is.
fn long_form(path: &Path) -> Vec<u16> {
    let full = path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let units: Vec<u16> = full.as_os_str().encode_wide().collect();
    let starts = |prefix: &str| {
        let prefix: Vec<u16> = prefix.encode_utf16().collect();
        units.starts_with(&prefix)
    };
    let mut long: Vec<u16> = if starts(r"\\?\") || starts(r"\\.\") {
        units
    } else if let Some(share) = units.strip_prefix(&[u16::from(b'\\'), u16::from(b'\\')]) {
        // `\\server\share\…` is `\\?\UNC\server\share\…`.
        r"\\?\UNC\"
            .encode_utf16()
            .chain(share.iter().copied())
            .collect()
    } else {
        r"\\?\".encode_utf16().chain(units).collect()
    };
    long.extend(iter::once(0));
    long
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt as _;

    use super::*;

    fn text(units: &[u16]) -> String {
        let units = units.strip_suffix(&[0]).unwrap_or(units);
        OsString::from_wide(units).to_string_lossy().into_owned()
    }

    #[test]
    fn gives_paths_in_their_long_form() {
        assert_eq!(
            text(&long_form(Path::new(r"C:\Photos\a.ARW"))),
            r"\\?\C:\Photos\a.ARW"
        );
        assert_eq!(
            text(&long_form(Path::new(r"C:\Photos\..\Selects\.\a.ARW"))),
            r"\\?\C:\Selects\a.ARW"
        );
        assert_eq!(
            text(&long_form(Path::new(r"\\nas\photos\a.ARW"))),
            r"\\?\UNC\nas\photos\a.ARW"
        );
        assert_eq!(
            text(&long_form(Path::new(r"\\?\C:\a.ARW"))),
            r"\\?\C:\a.ARW"
        );
    }
}
