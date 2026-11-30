//! Moving a file on Windows without replacing another.

use std::io;
use std::iter;
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

use windows_sys::Win32::Foundation::ERROR_NOT_SAME_DEVICE;
use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

/// The error a rename gives for a destination on another drive.
pub(super) const NOT_SAME_DEVICE: i32 = ERROR_NOT_SAME_DEVICE as i32;

/// Renames `from` to `to`, failing rather than replace a file at `to`, and rather than copy the
/// file when `to` is on another drive. A path over 260 characters fails: Windows takes one here
/// only in its `\\?\` form, which std's own calls make but this one doesn't.
pub(super) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both are NUL-terminated UTF-16 paths that outlive the call. Without
    // MOVEFILE_REPLACE_EXISTING the call fails rather than replace a file at `to`, and without
    // MOVEFILE_COPY_ALLOWED rather than copy the file to another drive.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(iter::once(0))
        .collect()
}
