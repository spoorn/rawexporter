//! Windows-specific browsing: drive letters, hidden files, and keeping Windows from asking the
//! user to insert a disk.

use std::fs::Metadata;
use std::iter;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::Win32::Foundation::MAX_PATH;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, GetDriveTypeW, GetLogicalDrives,
    GetVolumeInformationW, GetVolumePathNameW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    GetThreadErrorMode, SEM_FAILCRITICALERRORS, SetThreadErrorMode,
};
use windows_sys::Win32::System::WindowsProgramming::{
    DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE,
};

use super::listing::Visibility;
use super::roots::{Root, RootKind};

/// Whether Windows hides the entry from users, from its hidden and system attributes.
pub(super) fn visibility(metadata: &Metadata) -> Visibility {
    let attributes = metadata.file_attributes();
    if attributes & FILE_ATTRIBUTE_SYSTEM != 0 {
        Visibility::System
    } else if attributes & FILE_ATTRIBUTE_HIDDEN != 0 {
        Visibility::Hidden
    } else {
        Visibility::Shown
    }
}

/// While alive, keeps Windows from showing the "There is no disk in the drive" dialog on this
/// thread, so reading an empty card reader or disc drive fails with an error instead.
pub(crate) struct CriticalErrorDialogsOff {
    previous: u32,
}

impl CriticalErrorDialogsOff {
    pub(crate) fn new() -> Self {
        // SAFETY: these only read and set this thread's error mode.
        let previous = unsafe { GetThreadErrorMode() };
        unsafe { SetThreadErrorMode(previous | SEM_FAILCRITICALERRORS, ptr::null_mut()) };
        Self { previous }
    }
}

impl Drop for CriticalErrorDialogsOff {
    fn drop(&mut self) {
        // SAFETY: restores the error mode `new` found; only this thread's mode changes.
        unsafe { SetThreadErrorMode(self.previous, ptr::null_mut()) };
    }
}

/// The drive letters in use, in order.
pub(super) fn drives() -> Vec<Root> {
    let _no_dialogs = CriticalErrorDialogsOff::new();
    // SAFETY: takes no arguments and returns a bit mask of drive letters.
    let mask = unsafe { GetLogicalDrives() };
    (0..26_u8)
        .filter(|index| mask & (1_u32 << index) != 0)
        .map(|index| drive(char::from(b'A' + index)))
        .collect()
}

/// Whether the drives differ from `known`: another set of letters, or a removable drive whose
/// card came, went or changed its label.
pub(super) fn drives_changed(known: &[Root]) -> bool {
    let _no_dialogs = CriticalErrorDialogsOff::new();
    // SAFETY: takes no arguments and returns a bit mask of drive letters.
    let mask = unsafe { GetLogicalDrives() };
    let known_mask = known
        .iter()
        .filter_map(letter_of)
        .fold(0_u32, |mask, letter| mask | 1 << (letter - b'A'));
    if mask != known_mask {
        return true;
    }
    known
        .iter()
        .filter(|root| root.kind == RootKind::Removable)
        .filter_map(|root| letter_of(root).map(|letter| (root, char::from(letter))))
        .any(|(root, letter)| {
            let now = drive(letter);
            (now.ready, &now.name) != (root.ready, &root.name)
        })
}

/// The drive letter of a root such as `E:\`.
fn letter_of(root: &Root) -> Option<u8> {
    let path = root.path.to_str()?.as_bytes();
    match path {
        [letter @ b'A'..=b'Z', b':', b'\\'] => Some(*letter),
        _ => None,
    }
}

/// What kind of drive `path` is on: the drive, network share or mounted folder it's under.
pub(super) fn drive_kind(path: &Path) -> RootKind {
    let _no_dialogs = CriticalErrorDialogsOff::new();
    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(iter::once(0))
        .collect();
    // The volume's root is at most as long as the path, or a drive's root such as `C:\`.
    let mut root = vec![0_u16; wide_path.len().max(MAX_PATH as usize) + 1];
    // SAFETY: `wide_path` is NUL-terminated, and `root` is writable for the length passed.
    let found =
        unsafe { GetVolumePathNameW(wide_path.as_ptr(), root.as_mut_ptr(), root.len() as u32) };
    if found == 0 {
        return RootKind::Other;
    }
    // SAFETY: on success, `root` holds a NUL-terminated path.
    kind_of(unsafe { GetDriveTypeW(root.as_ptr()) })
}

/// The serial number of the volume at `root`, a drive's root as `E:\` or a share's, which ends
/// in a backslash. `None` when the drive doesn't answer.
pub(super) fn volume_serial(root: &Path) -> Option<u32> {
    let _no_dialogs = CriticalErrorDialogsOff::new();
    let wide_root: Vec<u16> = root
        .as_os_str()
        .encode_wide()
        .chain(iter::once(0))
        .collect();
    let mut serial = 0_u32;
    // SAFETY: `wide_root` is NUL-terminated and outlives the call. Only the serial number is
    // asked for: the other outputs are null, with no length.
    let answered = unsafe {
        GetVolumeInformationW(
            wide_root.as_ptr(),
            ptr::null_mut(),
            0,
            &mut serial,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
        )
    };
    (answered != 0).then_some(serial)
}

/// The kind of drive `GetDriveTypeW` says a root is.
fn kind_of(drive_type: u32) -> RootKind {
    match drive_type {
        DRIVE_FIXED | DRIVE_RAMDISK => RootKind::Fixed,
        DRIVE_REMOVABLE => RootKind::Removable,
        DRIVE_REMOTE => RootKind::Network,
        DRIVE_CDROM => RootKind::Optical,
        _ => RootKind::Other,
    }
}

fn drive(letter: char) -> Root {
    let path = format!("{letter}:\\");
    let wide_path: Vec<u16> = path.encode_utf16().chain(iter::once(0)).collect();
    // SAFETY: `wide_path` is a NUL-terminated UTF-16 string that outlives the call.
    let kind = kind_of(unsafe { GetDriveTypeW(wide_path.as_ptr()) });
    // A disconnected network drive can take many seconds to answer, so don't ask it.
    let (label, ready) = if kind == RootKind::Network {
        (None, true)
    } else {
        volume_label(&wide_path)
    };
    Root {
        name: drive_name(letter, label.as_deref(), kind),
        path: PathBuf::from(path),
        kind,
        ready,
    }
}

/// The volume label of the drive at `root` (a NUL-terminated wide string) and whether the drive
/// answered at all. A card reader or disc drive with nothing in it doesn't.
fn volume_label(root: &[u16]) -> (Option<String>, bool) {
    let mut buffer = [0_u16; 261];
    // SAFETY: `root` is NUL-terminated, `buffer` is writable for the length passed, and the
    // outputs we don't need are optional and passed as null.
    let answered = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
        )
    };
    if answered == 0 {
        return (None, false);
    }
    let length = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    let label = String::from_utf16_lossy(&buffer[..length]);
    ((!label.is_empty()).then_some(label), true)
}

/// Names a drive the way Explorer does: its label, or what kind of drive it is, then the letter.
fn drive_name(letter: char, label: Option<&str>, kind: RootKind) -> String {
    let label = label.unwrap_or(match kind {
        RootKind::Fixed => "Local Disk",
        RootKind::Removable => "Removable Disk",
        RootKind::Network => "Network Drive",
        RootKind::Optical => "CD Drive",
        RootKind::Other => "Drive",
    });
    format!("{label} ({letter}:)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_drives_like_explorer() {
        assert_eq!(
            drive_name('C', Some("Windows"), RootKind::Fixed),
            "Windows (C:)"
        );
        assert_eq!(drive_name('D', None, RootKind::Fixed), "Local Disk (D:)");
        assert_eq!(
            drive_name('E', None, RootKind::Removable),
            "Removable Disk (E:)"
        );
        assert_eq!(
            drive_name('Z', None, RootKind::Network),
            "Network Drive (Z:)"
        );
    }

    #[test]
    fn restores_the_thread_error_mode() {
        // SAFETY: only reads this thread's error mode.
        let before = unsafe { GetThreadErrorMode() };
        {
            let _off = CriticalErrorDialogsOff::new();
            // SAFETY: as above.
            let during = unsafe { GetThreadErrorMode() };
            assert_ne!(during & SEM_FAILCRITICALERRORS, 0);
        }
        // SAFETY: as above.
        assert_eq!(unsafe { GetThreadErrorMode() }, before);
    }
}
