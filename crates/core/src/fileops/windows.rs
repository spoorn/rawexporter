//! Moving a file or folder on Windows without replacing another, and holding a file open while
//! it's moved to another drive.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::iter;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{self, Path};
use std::ptr;

use windows_sys::Win32::Foundation::{
    ERROR_HANDLE_EOF, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SAME_DEVICE,
    ERROR_NOT_SUPPORTED, GENERIC_READ, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FileDispositionInfo, FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard,
    GetFileInformationByHandle, GetVolumeInformationByHandleW, MoveFileExW,
    SetFileInformationByHandle, WIN32_FIND_STREAM_DATA,
};
use windows_sys::Win32::System::SystemServices::FILE_NAMED_STREAMS;

/// The error a rename gives for a destination on another drive.
pub(super) const NOT_SAME_DEVICE: i32 = ERROR_NOT_SAME_DEVICE as i32;

/// Opens the file at `path` to move it to another drive: only for reading, so nothing else can
/// write to it, delete it or rename it, or put another file in its place, while it's open, and
/// with the right to delete it, for [`delete_open`]. A file it may not delete, as a protected
/// one, is opened without, to be copied all the same.
pub(super) fn open_to_move(path: &Path) -> io::Result<File> {
    let open = |access: u32| {
        OpenOptions::new()
            .access_mode(access)
            .share_mode(FILE_SHARE_READ)
            .open(path)
    };
    match open(GENERIC_READ | DELETE) {
        Err(error) if error.kind() == ErrorKind::PermissionDenied => open(GENERIC_READ),
        opened => opened,
    }
}

/// Deletes the file `file` has open, as [`open_to_move`] opens one: it goes as the handle is
/// closed, the file it has open, whatever has its name.
pub(super) fn delete_open(file: &File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the handle is `file`'s, open for the call; `info` outlives it, and its size is the
    // one given.
    let done = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const info).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The file at `path`, through any link to it, as the file system counts it: its volume's serial
/// number and its index there, which no other file on the volume has while it's there.
pub(super) fn file_id(path: &Path) -> io::Result<(u32, u64)> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        // A folder opens only with it.
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is `file`'s, open for the call, and `info` is the structure it fills.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((info.dwVolumeSerialNumber, index))
}

/// Opens the named stream at `path`, as `photo.jpg:Zone.Identifier:$DATA`, to copy it for a move:
/// for reading, so nothing else can write to it while it's open, as [`open_to_move`] keeps them
/// from the file's own data; each stream is shared on its own. The file can still be deleted
/// through its own handle while this is open.
pub(super) fn open_stream_to_move(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(GENERIC_READ)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(path)
}

/// Whether the drive the file `file` has open is on keeps named streams, as NTFS does and a
/// card's FAT doesn't; `None` when it won't say, as a network share doesn't.
fn keeps_streams(file: &File) -> Option<bool> {
    let mut flags = 0_u32;
    // SAFETY: the handle is `file`'s, open for the call. Only the flags are asked for: the
    // other outputs are null, with no length.
    let answered = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut flags,
            ptr::null_mut(),
            0,
        )
    };
    (answered != 0).then_some(flags & FILE_NAMED_STREAMS != 0)
}

/// Whether the drive the file `file` has open is on keeps named streams, as NTFS does and a
/// card's FAT doesn't. One that won't say is taken not to, so a file with streams of its own
/// isn't moved there without them.
pub(super) fn takes_streams(file: &File) -> bool {
    keeps_streams(file) == Some(true)
}

/// The named streams of the file `file` has open, at `path`, as `:Zone.Identifier:$DATA`, with
/// their sizes, leaving out its own, `::$DATA`: none on a drive that keeps none, as a card's FAT.
/// On one that won't say whether it keeps them, as a network share, they're listed all the same:
/// a failure there that doesn't say there are none is an error, which keeps a moved file where
/// it is.
pub(super) fn named_streams(file: &File, path: &Path) -> io::Result<Vec<(OsString, u64)>> {
    let keeps = keeps_streams(file);
    if keeps == Some(false) {
        return Ok(Vec::new());
    }
    let path = long_form(path);
    let mut data = WIN32_FIND_STREAM_DATA::default();
    // SAFETY: `path` is NUL-terminated, and `data` is the structure the standard level fills.
    let find = unsafe {
        FindFirstStreamW(
            path.as_ptr(),
            FindStreamInfoStandard,
            (&raw mut data).cast(),
            0,
        )
    };
    if find == INVALID_HANDLE_VALUE {
        let error = io::Error::last_os_error();
        return if none_listed(error.raw_os_error(), keeps) {
            Ok(Vec::new())
        } else {
            Err(error)
        };
    }
    let mut streams = Vec::new();
    let found = loop {
        let length = data
            .cStreamName
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(data.cStreamName.len());
        let name = OsString::from_wide(&data.cStreamName[..length]);
        if name != "::$DATA" {
            streams.push((name, u64::try_from(data.StreamSize).unwrap_or(0)));
        }
        // SAFETY: `find` is the search's, still open, and `data` as above.
        if unsafe { FindNextStreamW(find, (&raw mut data).cast()) } == 0 {
            break no_more(streams);
        }
    };
    // SAFETY: closes the search's handle, which nothing uses after.
    unsafe { FindClose(find) };
    found
}

/// Whether a search for a file's named streams that found none, failing with the error `code`,
/// says it has none, on a drive that keeps named streams by `keeps`, or won't say: when it ends
/// with no more to find, or when a drive that won't say whether it keeps them can't list them
/// either, as one without them can't. Any other failure can't tell.
fn none_listed(code: Option<i32>, keeps: Option<bool>) -> bool {
    let Some(code) = code.and_then(|code| u32::try_from(code).ok()) else {
        return false;
    };
    match code {
        ERROR_HANDLE_EOF => true,
        ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED | ERROR_INVALID_PARAMETER => keeps.is_none(),
        _ => false,
    }
}

/// `found` once a search for streams says it has found them all, or why it couldn't go on.
fn no_more(found: Vec<(OsString, u64)>) -> io::Result<Vec<(OsString, u64)>> {
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_HANDLE_EOF as i32) {
        Ok(found)
    } else {
        Err(error)
    }
}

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
    fn a_listing_of_streams_that_fails_says_there_are_none_only_when_it_can() {
        let code = |code: u32| Some(code as i32);
        // The end of the listing, on any drive.
        assert!(none_listed(code(ERROR_HANDLE_EOF), Some(true)));
        assert!(none_listed(code(ERROR_HANDLE_EOF), None));
        // A drive that won't say whether it keeps streams, and can't list them: it has none.
        assert!(none_listed(code(ERROR_NOT_SUPPORTED), None));
        assert!(none_listed(code(ERROR_INVALID_FUNCTION), None));
        // One that keeps them, and fails to list them, can't tell; nor can a denial anywhere.
        assert!(!none_listed(code(ERROR_NOT_SUPPORTED), Some(true)));
        assert!(!none_listed(code(5), None));
        assert!(!none_listed(None, None));
    }

    #[test]
    fn a_stream_held_for_a_move_takes_no_writes_but_lets_the_file_go() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("photo.jpg");
        std::fs::write(&photo, "the photo").unwrap();
        let stream = dir.path().join("photo.jpg:imangoe");
        std::fs::write(&stream, "its own").unwrap();
        let file = open_to_move(&photo).unwrap();
        let held = open_stream_to_move(&stream).unwrap();

        // Nothing else writes to the stream while it's held.
        let error = OpenOptions::new().write(true).open(&stream).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(32), "{error}");
        // The file goes through its own handle all the same, once both are closed.
        delete_open(&file).unwrap();
        drop((file, held));
        assert!(!photo.exists());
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
