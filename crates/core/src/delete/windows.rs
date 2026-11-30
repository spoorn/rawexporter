//! The Recycle Bin on Windows, through the shell's `IFileOperation`, a COM interface.
//!
//! Before the shell deletes a file, it tells the operation's progress sink whether the file is
//! going to the Recycle Bin. One that isn't would be deleted for good, so the sink, [`Guard`],
//! stops it, as Electron's `shell.trashItem` does.

use std::cell::Cell;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Component, Path, PathBuf, Prefix};
use std::{iter, thread};

use windows::Win32::Foundation::{E_ABORT, E_ACCESSDENIED};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::Shell::{
    COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_ACCESSDENIED_READONLY,
    COPYENGINE_E_PATH_TOO_DEEP_SRC, COPYENGINE_E_REQUIRES_ELEVATION,
    COPYENGINE_E_SHARING_VIOLATION_SRC, FOF_NO_UI, FOFX_RECYCLEONDELETE, FileOperation,
    IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows_core::{ComObject, Error, HRESULT, PCWSTR, Ref, Result, implement};

use super::{Outcome, is_missing};

/// The facility of the shell's copy engine errors, `COPYENGINE_E_*`.
const FACILITY_SHELL: u32 = 0x27;

pub(super) fn recycle(paths: &[PathBuf]) -> Vec<Outcome> {
    let count = paths.len();
    let paths = paths.to_vec();
    // The shell's file operations only work in a single-threaded COM apartment. A thread of its
    // own gets one, whatever the thread this is called on has set COM up as.
    let worker = thread::Builder::new()
        .name("recycle".to_owned())
        .spawn(move || in_apartment(&paths));
    let failed = |reason: &str| vec![Outcome::Failed(reason.to_owned()); count];
    match worker {
        Ok(worker) => worker
            .join()
            .unwrap_or_else(|_| failed("the Recycle Bin's thread stopped")),
        Err(_) => failed("the Recycle Bin's thread couldn't start"),
    }
}

/// Recycles each file in turn, with COM set up on this thread for the time.
fn in_apartment(paths: &[PathBuf]) -> Vec<Outcome> {
    // SAFETY: sets COM up on this thread, which was started for this alone. It's balanced by
    // `CoUninitialize` below.
    let initialized =
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    if initialized.is_err() {
        return vec![Outcome::Failed(reason(initialized)); paths.len()];
    }
    let outcomes = paths.iter().map(|path| recycle_one(path)).collect();
    // SAFETY: on the thread that set COM up above. Every COM object made since was dropped at
    // the end of `send`.
    unsafe { CoUninitialize() };
    outcomes
}

fn recycle_one(path: &Path) -> Outcome {
    if is_missing(path) {
        return Outcome::Missing;
    }
    match send(path) {
        Ok(Sent::Recycled) if is_missing(path) => Outcome::Deleted,
        Ok(Sent::Recycled) => Outcome::Failed("Windows left it where it is".to_owned()),
        Ok(Sent::Refused) => Outcome::NoRecycleBin,
        // It went, whatever the shell says.
        Err(_) if is_missing(path) => Outcome::Deleted,
        Err(error) => Outcome::Failed(reason(error.code())),
    }
}

/// What the shell did with a file sent to the Recycle Bin.
enum Sent {
    Recycled,
    /// It would have deleted the file for good, and was stopped.
    Refused,
}

/// Sends the file at `path` to the Recycle Bin, in an operation of its own: a file the shell is
/// stopped from deleting cancels the rest of its operation.
fn send(path: &Path) -> Result<Sent> {
    let name = shell_name(path);
    // SAFETY: COM is set up on this thread, by `in_apartment`.
    let operation: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }?;
    // SAFETY: `operation` is a live file operation, and these are flags it takes. Without the
    // shell's dialogs, nothing asks the user anything.
    unsafe { operation.SetOperationFlags(FOF_NO_UI | FOFX_RECYCLEONDELETE) }?;
    // SAFETY: `name` is a NUL-terminated UTF-16 path that outlives the call.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None) }?;
    let guard = ComObject::new(Guard {
        refused: Cell::new(false),
        failure: Cell::new(None),
    });
    let sink: IFileOperationProgressSink = guard.to_interface();
    // SAFETY: `item` and `sink` are live COM objects, and stay alive until the operation is done.
    unsafe { operation.DeleteItem(&item, &sink) }?;
    // SAFETY: as above. The operation runs on this thread and is done when this returns.
    let performed = unsafe { operation.PerformOperations() };
    if guard.refused.get() {
        return Ok(Sent::Refused);
    }
    if let Some(code) = guard.failure.get() {
        return Err(Error::from_hresult(code));
    }
    performed?;
    // SAFETY: as above.
    if unsafe { operation.GetAnyOperationsAborted() }?.as_bool() {
        return Err(Error::from_hresult(E_ABORT));
    }
    Ok(Sent::Recycled)
}

/// Watches the shell delete a file, and stops it from deleting the file for good.
#[implement(IFileOperationProgressSink)]
struct Guard {
    /// The shell was about to delete the file outright, and was stopped.
    refused: Cell<bool>,
    /// Why the shell couldn't delete the file.
    failure: Cell<Option<HRESULT>>,
}

#[allow(non_snake_case)] // The names are COM's.
impl IFileOperationProgressSink_Impl for Guard_Impl {
    fn PreDeleteItem(&self, flags: u32, _item: Ref<'_, IShellItem>) -> Result<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 != 0 {
            return Ok(());
        }
        // Not to the Recycle Bin, so for good: an error here stops the shell.
        self.refused.set(true);
        Err(Error::from_hresult(E_ABORT))
    }

    fn PostDeleteItem(
        &self,
        _flags: u32,
        _item: Ref<'_, IShellItem>,
        result: HRESULT,
        _in_recycle_bin: Ref<'_, IShellItem>,
    ) -> Result<()> {
        // Success codes include the copy engine's own, such as the one for a recycled folder.
        if result.is_err() && !self.refused.get() {
            self.failure.set(Some(result));
        }
        Ok(())
    }

    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }

    fn FinishOperations(&self, _result: HRESULT) -> Result<()> {
        Ok(())
    }

    fn PreRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn PreNewItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _total: u32, _done: u32) -> Result<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// `path` as the shell parses it, a NUL-terminated UTF-16 string. The shell doesn't take a path
/// in its `\\?\` form, so a drive or share's is written the ordinary way.
fn shell_name(path: &Path) -> Vec<u16> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let verbatim = r"\\?\".len();
    let plain = match path.components().next() {
        // `\\?\C:\…` is `C:\…`.
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_)) => {
            wide[verbatim..].to_vec()
        }
        // `\\?\UNC\server\share\…` is `\\server\share\…`.
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimUNC(..)) => {
            let unc = r"\\?\UNC".len();
            iter::once(u16::from(b'\\'))
                .chain(wide[unc..].iter().copied())
                .collect()
        }
        _ => wide,
    };
    plain.into_iter().chain(iter::once(0)).collect()
}

/// Why the shell couldn't delete a file, in a few words.
fn reason(code: HRESULT) -> String {
    let words = match code {
        COPYENGINE_E_ACCESS_DENIED_SRC | E_ACCESSDENIED => "access is denied",
        COPYENGINE_E_ACCESSDENIED_READONLY => "it's read-only",
        COPYENGINE_E_SHARING_VIOLATION_SRC => "another program is using it",
        COPYENGINE_E_REQUIRES_ELEVATION => "it needs an administrator to delete it",
        COPYENGINE_E_PATH_TOO_DEEP_SRC => "its path is too long",
        // The system has no words for the copy engine's errors: FormatMessage finds none, or a
        // message of another facility's with the same number.
        _ if (code.0 as u32 >> 16) & 0x1FFF == FACILITY_SHELL => {
            return format!("Windows couldn't delete it ({:#010x})", code.0 as u32);
        }
        _ => {
            let message = code.message();
            let message = message.trim().trim_end_matches('.');
            return if message.is_empty() {
                format!("Windows couldn't delete it ({:#010x})", code.0 as u32)
            } else {
                message.to_owned()
            };
        }
    };
    words.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(path: &str) -> String {
        let name = shell_name(Path::new(path));
        assert_eq!(name.last(), Some(&0));
        String::from_utf16(&name[..name.len() - 1]).unwrap()
    }

    #[test]
    fn writes_verbatim_paths_the_ordinary_way() {
        assert_eq!(shell(r"\\?\E:\DCIM\DSC00001.ARW"), r"E:\DCIM\DSC00001.ARW");
        assert_eq!(
            shell(r"\\?\UNC\nas\photos\DSC00001.ARW"),
            r"\\nas\photos\DSC00001.ARW"
        );
        assert_eq!(shell(r"E:\DCIM\DSC00001.ARW"), r"E:\DCIM\DSC00001.ARW");
        assert_eq!(
            shell(r"\\nas\photos\DSC00001.ARW"),
            r"\\nas\photos\DSC00001.ARW"
        );
    }

    #[test]
    fn says_why_the_shell_could_not_delete_a_file() {
        assert_eq!(
            reason(COPYENGINE_E_SHARING_VIOLATION_SRC),
            "another program is using it"
        );
        // A copy engine error without words of its own.
        assert_eq!(
            reason(HRESULT(0x8027_00FF_u32 as i32)),
            "Windows couldn't delete it (0x802700ff)"
        );
        // Other errors in the system's words, without the full stop.
        let write_protected = HRESULT(0x8007_0013_u32 as i32);
        let words = reason(write_protected);
        assert!(!words.is_empty() && !words.ends_with('.'), "{words}");
    }
}
