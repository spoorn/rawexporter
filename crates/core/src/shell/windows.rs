//! Explorer, the Properties window and opening files in their apps on Windows, through the
//! shell's own functions.
//!
//! The shell wants COM set up on the thread that calls it, as a single-threaded apartment. The
//! Properties window wants more of that thread: the shell shows the window on a thread it starts
//! in this process, so it stays open after the call, but it may go on using what the shell made
//! for it on the calling thread, such as the list of files it shows, and a call into an apartment
//! like that arrives as a message for its thread. So the shell is only called from a thread of
//! this module's own, started on first use and kept for as long as the app runs, which takes its
//! messages between calls, as the threads Chromium calls the shell from do. One that ended after
//! the call, as the Recycle Bin's does, could leave the window unable to read its files.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::iter;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::{self, NonNull};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;

use anyhow::{Context as _, Result, anyhow, bail};
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize, IDataObject,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_NOTRUNCATE, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW,
    ILFindLastID, ILFree, SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST,
    SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHCreateDataObject, SHELLEXECUTEINFOW,
    SHMultiFileProperties, SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SW_SHOWNORMAL, TranslateMessage, WM_NULL, WM_USER,
};
use windows_core::{PCWSTR, PWSTR, w};

use super::Opener;
use crate::browse::CriticalErrorDialogsOff;

/// The extensions Windows runs as programs when `PATHEXT` isn't set: its own default.
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD;.VBS;.VBE;.JS;.JSE;.WSF;.WSH;.MSC";

pub(super) fn show_in_explorer(folder: &Path, items: &[PathBuf]) -> Result<()> {
    let (folder, items) = (folder.to_owned(), items.to_vec());
    on_shell_thread(move || {
        if !look_at(&folder)?.is_dir() {
            bail!("{} isn't a folder", folder.display());
        }
        for item in &items {
            look_at(item)?;
            if !is_in(item, &folder) {
                bail!("{} isn't in {}", item.display(), folder.display());
            }
        }
        select(&folder, &items)
            .with_context(|| format!("unable to show {} in Explorer", folder.display()))
    })
}

pub(super) fn show_properties(paths: &[PathBuf]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let paths = paths.to_vec();
    on_shell_thread(move || {
        for path in &paths {
            look_at(path)?;
        }
        let [first, others @ ..] = paths.as_slice() else {
            return Ok(());
        };
        if others.is_empty() {
            return properties_of(first)
                .with_context(|| format!("unable to show the properties of {}", first.display()));
        }
        let folder = first
            .parent()
            .ok_or_else(|| anyhow!("{} isn't in a folder", first.display()))?;
        if let Some(other) = others.iter().find(|other| !is_in(other, folder)) {
            bail!(
                "{} isn't in the same folder as {}",
                other.display(),
                first.display()
            );
        }
        properties_together(folder, &paths).with_context(|| {
            format!(
                "unable to show the properties of {} and {} others",
                first.display(),
                others.len()
            )
        })
    })
}

pub(super) fn opener(path: &Path) -> Result<Opener> {
    // A file without an extension is of no kind that has an app.
    let Some(extension) = path.extension() else {
        return Ok(Opener::NoApp);
    };
    if runs_as_program(extension) {
        return Ok(Opener::Program);
    }
    let kind: Vec<u16> = iter::once(u16::from(b'.'))
        .chain(extension.encode_wide())
        .chain(iter::once(0))
        .collect();
    on_shell_thread(move || Ok(app_for(&kind)))
}

pub(super) fn open(path: &Path) -> Result<()> {
    let path = path.to_owned();
    on_shell_thread(move || {
        if !look_at(&path)?.is_file() {
            bail!("{} isn't a file", path.display());
        }
        launch(&path);
        Ok(())
    })
}

/// Whether Windows runs a file with `extension` as a program, when it's opened or typed as a
/// command: whether `PATHEXT` lists it, ignoring case.
fn runs_as_program(extension: &OsStr) -> bool {
    let listed = env::var_os("PATHEXT").unwrap_or_else(|| OsString::from(DEFAULT_PATHEXT));
    let extension = format!(".{}", extension.to_string_lossy()).to_lowercase();
    listed
        .to_string_lossy()
        .split(';')
        .any(|listed| listed.trim().to_lowercase() == extension)
}

/// What opens a file of `kind`, an extension with its dot as a NUL-terminated wide string: the
/// app Windows has for it, by the name Windows gives it, or none.
fn app_for(kind: &[u16]) -> Opener {
    match app_name(kind) {
        Some(app) => Opener::App(app),
        // A kind Windows has a class for opens without an app it names, as a shortcut does.
        None if has_class(kind) => Opener::UnnamedApp,
        None => Opener::NoApp,
    }
}

/// Whether Windows has files of `kind`, an extension with its dot as a NUL-terminated wide
/// string, registered: whether its classes have a key for it, which says how they open. The
/// shell's own calls can't tell: they answer for any kind, as for an unknown one.
fn has_class(kind: &[u16]) -> bool {
    let mut key = HKEY::default();
    // SAFETY: `kind` is NUL-terminated and outlives the call, and `key` is writable. The key it
    // opens, if it does, is this call's own.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CLASSES_ROOT,
            PCWSTR(kind.as_ptr()),
            None,
            KEY_READ,
            &mut key,
        )
    };
    if opened != ERROR_SUCCESS {
        return false;
    }
    // SAFETY: the key was opened above for this alone, and isn't used after.
    let _ = unsafe { RegCloseKey(key) };
    true
}

/// The name Windows gives the app that opens files of `kind`, an extension with its dot as a
/// NUL-terminated wide string. `None` when it gives none, as for a kind with no app.
fn app_name(kind: &[u16]) -> Option<String> {
    // Without IGNOREUNKNOWN, a kind with no app would come back with the app that asks which to
    // use, as if it were its app.
    let flags = ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOTRUNCATE;
    let mut length = 0_u32;
    // SAFETY: `kind` is NUL-terminated and outlives the call. Given no buffer, the call only
    // writes into `length` how long the name is, with its NUL.
    let asked = unsafe {
        AssocQueryStringW(
            flags,
            ASSOCSTR_FRIENDLYAPPNAME,
            PCWSTR(kind.as_ptr()),
            PCWSTR::null(),
            None,
            &mut length,
        )
    };
    if asked.is_err() || length == 0 {
        return None;
    }
    let mut name = vec![0_u16; length as usize];
    // SAFETY: as above, with `name` writable for the `length` given.
    let asked = unsafe {
        AssocQueryStringW(
            flags,
            ASSOCSTR_FRIENDLYAPPNAME,
            PCWSTR(kind.as_ptr()),
            PCWSTR::null(),
            Some(PWSTR(name.as_mut_ptr())),
            &mut length,
        )
    };
    if asked.is_err() {
        return None;
    }
    let end = name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(name.len());
    let name = String::from_utf16_lossy(&name[..end]).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// Opens the file at `path` with the shell's own command for its kind, from its folder, as a
/// double-click in Explorer does.
fn launch(path: &Path) {
    let file = wide(path);
    let folder = path.parent().map(wide);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // With the shell's own windows: it asks which app to use for a kind of file with none,
        // warns about a program downloaded from the internet, and says what went wrong, as for a
        // double-click in Explorer. It returns once the shell has been asked.
        fMask: SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: folder
            .as_ref()
            .map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // It fails once the shell has said why, in a window of its own, or once the user has
    // cancelled one of its questions: there's nothing more to say.
    // SAFETY: `info` is filled in as the call expects, with its size, and the shell only reads
    // the file's and folder's names, NUL-terminated, which outlive the call. COM is set up on
    // this thread, by `serve`.
    let _ = unsafe { ShellExecuteExW(&mut info) };
}

/// `path` written the ordinary way, as a NUL-terminated wide string for the shell.
fn wide(path: &Path) -> Vec<u16> {
    plain(path)
        .as_os_str()
        .encode_wide()
        .chain(iter::once(0))
        .collect()
}

/// Opens an Explorer window on `folder` with `items`, which are in it, selected, or with none
/// selected when there are none.
fn select(folder: &Path, items: &[PathBuf]) -> Result<()> {
    let folder = Pidl::parse(folder)?;
    // Given no items, SHOpenFolderAndSelectItems would open the folder's parent with the folder
    // selected in it.
    if items.is_empty() {
        return explore(&folder);
    }
    let items = items
        .iter()
        .map(|item| Pidl::parse(item))
        .collect::<Result<Vec<_>>>()?;
    let children = children(&items);
    // SAFETY: `folder` is the folder's full ID and `children` are the items' IDs in it, which
    // outlive the call. COM is set up on this thread, by `serve`.
    unsafe { SHOpenFolderAndSelectItems(folder.as_ptr(), Some(&children), 0) }?;
    Ok(())
}

/// Opens an Explorer window on the folder with the ID `folder`, with the shell's command for
/// exploring a folder.
fn explore(folder: &Pidl) -> Result<()> {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // As a folder, whatever its name says, and without the shell's own error dialogs: the
        // app says what went wrong. It returns once Explorer has been asked.
        fMask: SEE_MASK_IDLIST | SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("explore"),
        lpClass: w!("folder"),
        lpIDList: folder.as_ptr().cast_mut().cast(),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` is filled in as the call expects, with its size, and the shell only reads
    // the ID, which outlives the call. COM is set up on this thread, by `serve`.
    unsafe { ShellExecuteExW(&mut info) }?;
    Ok(())
}

/// Opens the Properties window of the file or folder at `path`, as the Properties command of its
/// context menu does.
fn properties_of(path: &Path) -> Result<()> {
    let item = Pidl::parse(path)?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // The command of the item's context menu, without the shell's own error dialogs. It
        // returns once the shell has been asked.
        fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("properties"),
        lpIDList: item.as_ptr().cast_mut().cast(),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: as in `explore`.
    unsafe { ShellExecuteExW(&mut info) }?;
    Ok(())
}

/// Opens the Properties window Explorer shows for the files and folders at `paths`, which are
/// all in `folder`, together.
fn properties_together(folder: &Path, paths: &[PathBuf]) -> Result<()> {
    let folder = Pidl::parse(folder)?;
    let items = paths
        .iter()
        .map(|path| Pidl::parse(path))
        .collect::<Result<Vec<_>>>()?;
    let children = children(&items);
    // The items as Explorer hands them over: the folder's ID, and each item's in it.
    // SAFETY: `folder` is the folder's full ID and `children` are the items' IDs in it, which
    // outlive the call. COM is set up on this thread, by `serve`.
    let items: IDataObject =
        unsafe { SHCreateDataObject(Some(folder.as_ptr()), Some(&children), None) }?;
    // SAFETY: `items` is a live data object that lists them by their IDs, as the call expects.
    // Its flags are reserved and have to be 0.
    unsafe { SHMultiFileProperties(&items, 0) }?;
    Ok(())
}

/// Each item's ID in its folder: the last part of its full ID, which it points into.
pub(crate) fn children(items: &[Pidl]) -> Vec<*const ITEMIDLIST> {
    items
        .iter()
        // SAFETY: each is a full ID from the shell. The part found is inside it, so it lasts as
        // long as the item does.
        .map(|item| unsafe { ILFindLastID(item.as_ptr()) }.cast_const())
        .collect()
}

/// What's at `path`, following links, or why it can't be shown: it's not a full path, it isn't
/// there, or it can't be looked at.
fn look_at(path: &Path) -> Result<fs::Metadata> {
    if !path.is_absolute() {
        bail!("{} isn't a full path", path.display());
    }
    fs::metadata(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            anyhow!("{} is no longer there", path.display())
        } else {
            anyhow::Error::new(error).context(format!("unable to look at {}", path.display()))
        }
    })
}

/// Whether `path` is right in `folder`, with their paths read as the shell reads them and the
/// case of their letters ignored, as Windows ignores it.
fn is_in(path: &Path, folder: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let (parent, folder) = (plain(parent), plain(folder));
    let same = |a: Component, b: Component| {
        a.as_os_str().to_string_lossy().to_lowercase()
            == b.as_os_str().to_string_lossy().to_lowercase()
    };
    parent.components().count() == folder.components().count()
        && parent
            .components()
            .zip(folder.components())
            .all(|(a, b)| same(a, b))
}

/// `path` written the ordinary way. The shell doesn't take a path in its `\\?\` form, so a
/// drive's or share's is written without it.
fn plain(path: &Path) -> PathBuf {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let plain = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            // `\\?\C:\…` is `C:\…`.
            Prefix::VerbatimDisk(_) => wide.get(r"\\?\".len()..).map(<[u16]>::to_vec),
            // `\\?\UNC\server\share\…` is `\\server\share\…`.
            Prefix::VerbatimUNC(..) => wide.get(r"\\?\UNC".len()..).map(|rest| {
                iter::once(u16::from(b'\\'))
                    .chain(rest.iter().copied())
                    .collect()
            }),
            _ => None,
        },
        _ => None,
    };
    plain.map_or_else(
        || path.to_owned(),
        |plain| PathBuf::from(OsString::from_wide(&plain)),
    )
}

/// A full item ID, the shell's name for a file or folder, freed when dropped.
pub(crate) struct Pidl(NonNull<ITEMIDLIST>);

impl Pidl {
    /// The shell's ID for the file or folder at `path`.
    pub(crate) fn parse(path: &Path) -> Result<Self> {
        let name = wide(path);
        let mut id = ptr::null_mut();
        // SAFETY: `name` is a NUL-terminated UTF-16 path that outlives the call, and `id` takes
        // the ID, or null when the call fails. COM is set up on this thread, by `serve`.
        unsafe { SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut id, 0, None) }
            .with_context(|| format!("unable to look at {}", path.display()))?;
        NonNull::new(id)
            .map(Self)
            .ok_or_else(|| anyhow!("unable to look at {}", path.display()))
    }

    pub(crate) fn as_ptr(&self) -> *const ITEMIDLIST {
        self.0.as_ptr()
    }
}

impl Drop for Pidl {
    fn drop(&mut self) {
        // SAFETY: the shell made the ID for this alone, and what pointed into it is gone.
        unsafe { ILFree(Some(self.as_ptr())) };
    }
}

/// The shell's thread, once started.
static SHELL: Mutex<Option<Shell>> = Mutex::new(None);

/// A call for the shell's thread to make, which sends its answer back itself.
type Job = Box<dyn FnOnce() + Send>;

/// The thread the shell is called from, as other threads reach it.
struct Shell {
    jobs: mpsc::Sender<Job>,
    /// The thread's id, to post it the message that wakes it.
    thread_id: u32,
}

impl Shell {
    /// Starts the thread, and waits until it's set up.
    fn start() -> Result<Self> {
        let (jobs, inbox) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        thread::Builder::new()
            .name("shell".to_owned())
            .spawn(move || serve(&inbox, &ready))
            .context("unable to start a thread for the shell")?;
        let thread_id = started
            .recv()
            .unwrap_or_else(|_| Err(anyhow!("the shell's thread stopped")))?;
        Ok(Self { jobs, thread_id })
    }

    /// Wakes the thread to run the jobs it's been sent.
    fn wake(&self) {
        // SAFETY: posts a message that carries nothing to a thread of this process, whose queue
        // `serve` made before saying it was ready. A post only fails once the thread has ended,
        // which drops the job and so answers its caller, or while its queue is full, when it's
        // busy taking messages and runs the jobs waiting after each one.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_NULL, WPARAM(0), LPARAM(0)) };
    }
}

/// Runs `call` on the shell's thread, starting the thread first if need be, and waits for what
/// it returns.
fn on_shell_thread<T: Send + 'static>(
    call: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let (answer, answered) = mpsc::channel();
    send(Box::new(move || {
        let _ = answer.send(call());
    }))?;
    // A call that panicked dropped its answer.
    answered
        .recv()
        .unwrap_or_else(|_| Err(anyhow!("the shell's thread gave no answer")))
}

/// Hands `job` to the shell's thread and wakes it, starting the thread if there's none yet, or
/// another if it has ended.
fn send(job: Job) -> Result<()> {
    let mut slot = SHELL.lock().unwrap_or_else(PoisonError::into_inner);
    let shell = match slot.take() {
        Some(shell) => shell,
        None => Shell::start()?,
    };
    let shell = match shell.jobs.send(job) {
        Ok(()) => shell,
        // It only ends if Windows can't give it its messages.
        Err(mpsc::SendError(job)) => {
            let shell = Shell::start()?;
            shell
                .jobs
                .send(job)
                .map_err(|_| anyhow!("the shell's thread stopped"))?;
            shell
        }
    };
    shell.wake();
    *slot = Some(shell);
    Ok(())
}

/// The shell's thread: sets COM up, says when it's ready, then runs the jobs it's sent and takes
/// its messages for as long as the app runs.
fn serve(inbox: &mpsc::Receiver<Job>, ready: &mpsc::Sender<Result<u32>>) {
    // SAFETY: sets COM up on this thread, which was started for this alone. It's balanced by
    // `CoUninitialize` below.
    let initialized =
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    if let Err(error) = initialized.ok() {
        let _ = ready.send(Err(
            anyhow::Error::new(error).context("unable to set up COM for the shell")
        ));
        return;
    }
    // An empty card reader's "insert a disk" dialog would hold up every call after.
    let _no_dialogs = CriticalErrorDialogsOff::new();
    let mut message = MSG::default();
    // Looking for a message makes the thread's message queue, which `Shell::wake` posts to.
    // SAFETY: `message` is writable, and nothing is taken from the queue.
    let _ = unsafe { PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE) };
    // SAFETY: takes nothing, and only gives this thread's id.
    let thread_id = unsafe { GetCurrentThreadId() };
    if ready.send(Ok(thread_id)).is_ok() {
        take_messages(inbox, &mut message);
    }
    // SAFETY: on the thread that set COM up above, which makes no more COM calls.
    unsafe { CoUninitialize() };
}

/// Runs each job sent, and takes the thread's messages in between: its wake-ups, calls into its
/// apartment from other threads, and those of any window the shell makes on it. Returns only if
/// Windows can't give it a message.
fn take_messages(inbox: &mpsc::Receiver<Job>, message: &mut MSG) {
    loop {
        // Every job waiting runs before the next wait, even one whose wake-up a dialog's own
        // message loop took while another job ran.
        while let Ok(job) = inbox.try_recv() {
            // A job that panics drops its answer, which tells its caller. The thread goes on:
            // the windows opened from it may still need it.
            let _ = panic::catch_unwind(AssertUnwindSafe(job));
        }
        // SAFETY: `message` is writable. This waits for the thread's next message.
        match unsafe { GetMessageW(message, None, 0, 0) }.0 {
            // Only for arguments that aren't valid.
            -1 => return,
            // WM_QUIT, which isn't this thread's to heed: it runs as long as the app does.
            0 => {}
            _ => {
                // SAFETY: `message` holds the message just taken.
                let _ = unsafe { TranslateMessage(message) };
                // SAFETY: as above.
                unsafe { DispatchMessageW(message) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::slice;
    use std::time::Duration;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, GetClassNameW, GetWindowThreadProcessId, IsWindow,
        IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_CLOSE,
    };
    use windows_core::BOOL;

    use super::*;
    use crate::shell;

    fn write(path: &Path) {
        fs::write(path, "not a real photo").unwrap();
    }

    #[test]
    fn writes_verbatim_paths_the_ordinary_way() {
        let plain = |path: &str| plain(Path::new(path)).display().to_string();
        assert_eq!(plain(r"\\?\E:\DCIM\DSC00001.ARW"), r"E:\DCIM\DSC00001.ARW");
        assert_eq!(
            plain(r"\\?\UNC\nas\photos\DSC00001.ARW"),
            r"\\nas\photos\DSC00001.ARW"
        );
        assert_eq!(plain(r"E:\DCIM\DSC00001.ARW"), r"E:\DCIM\DSC00001.ARW");
        assert_eq!(
            plain(r"\\nas\photos\DSC00001.ARW"),
            r"\\nas\photos\DSC00001.ARW"
        );
    }

    #[test]
    fn tells_whether_a_path_is_right_in_a_folder() {
        let folder = Path::new(r"E:\DCIM\100MSDCF");
        assert!(is_in(Path::new(r"E:\DCIM\100MSDCF\DSC00001.ARW"), folder));
        assert!(is_in(Path::new(r"e:\dcim\100msdcf\DSC00001.ARW"), folder));
        assert!(is_in(
            Path::new(r"\\?\E:\DCIM\100MSDCF\DSC00001.ARW"),
            folder
        ));
        assert!(is_in(
            Path::new(r"E:\DCIM\100MSDCF\DSC00001.ARW"),
            Path::new(r"E:\DCIM\100MSDCF\")
        ));
        assert!(is_in(Path::new(r"E:\DSC00001.ARW"), Path::new(r"E:\")));
        assert!(is_in(
            Path::new(r"C:\Été\DSC00001.ARW"),
            Path::new(r"c:\été")
        ));

        assert!(!is_in(Path::new(r"E:\DCIM\DSC00001.ARW"), folder));
        assert!(!is_in(
            Path::new(r"E:\DCIM\100MSDCF\Kept\DSC00001.ARW"),
            folder
        ));
        assert!(!is_in(Path::new(r"F:\DCIM\100MSDCF\DSC00001.ARW"), folder));
        assert!(!is_in(Path::new(r"E:\"), Path::new(r"E:\")));
    }

    // These fail before the shell is asked, so they open nothing.
    #[test]
    fn a_missing_file_fails_naming_it() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("DSC00001.ARW");
        write(&photo);
        let missing = dir.path().join("DSC00002.ARW");
        let gone = format!("{} is no longer there", missing.display());

        let error = shell::show_properties(slice::from_ref(&missing)).unwrap_err();
        assert_eq!(error.to_string(), gone);
        let error = shell::show_properties(&[photo.clone(), missing.clone()]).unwrap_err();
        assert_eq!(error.to_string(), gone);
        let error = shell::show_in_explorer(dir.path(), &[photo, missing]).unwrap_err();
        assert_eq!(error.to_string(), gone);

        let folder = dir.path().join("DCIM");
        let error = shell::show_in_explorer(&folder, &[]).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("{} is no longer there", folder.display())
        );
    }

    #[test]
    fn several_have_to_be_in_the_folder() {
        let (dir, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (arw, hif) = (
            dir.path().join("DSC00001.ARW"),
            elsewhere.path().join("DSC00001.HIF"),
        );
        write(&arw);
        write(&hif);

        let error = shell::show_properties(&[arw.clone(), hif.clone()]).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "{} isn't in the same folder as {}",
                hif.display(),
                arw.display()
            )
        );
        let error = shell::show_in_explorer(dir.path(), slice::from_ref(&hif)).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("{} isn't in {}", hif.display(), dir.path().display())
        );
        let error = shell::show_in_explorer(&arw, &[]).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("{} isn't a folder", arw.display())
        );
    }

    #[test]
    fn tells_a_program_by_its_extension() {
        assert!(runs_as_program(OsStr::new("exe")));
        assert!(runs_as_program(OsStr::new("Bat")));
        assert!(!runs_as_program(OsStr::new("psd")));
        assert!(!runs_as_program(OsStr::new("txt")));
    }

    // These ask the shell about kinds of file and open nothing.
    #[test]
    fn says_what_opening_a_file_would_do() {
        let opener = |name: &str| shell::opener(&env::temp_dir().join(name)).unwrap();

        assert_eq!(opener("setup.exe"), Opener::Program);
        assert_eq!(opener("README"), Opener::NoApp);
        assert_eq!(opener("notes.imangoe-test-kind"), Opener::NoApp);
        // Windows has an app for text on every machine, and a shortcut opens what it points to.
        for name in ["notes.txt", "shortcut.lnk"] {
            let opens = opener(name);
            assert!(
                matches!(opens, Opener::App(_) | Opener::UnnamedApp),
                "{name}: {opens:?}"
            );
        }
    }

    #[test]
    fn opening_a_missing_file_or_a_folder_fails_and_opens_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("notes.txt");

        let error = shell::open(&missing).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("{} is no longer there", missing.display())
        );
        let error = shell::open(dir.path()).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("{} isn't a file", dir.path().display())
        );
    }

    #[test]
    fn takes_full_paths_only() {
        let error = shell::show_properties(&[PathBuf::from("DSC00001.ARW")]).unwrap_err();
        assert_eq!(error.to_string(), "DSC00001.ARW isn't a full path");
    }

    #[test]
    fn no_paths_open_nothing() {
        shell::show_properties(&[]).unwrap();
    }

    /// A folder in the temp folder for the Explorer tests, with two photos of one name and one of
    /// another. It's kept after, so the windows they open still have it to show.
    fn explorer_test_folder() -> PathBuf {
        let folder = std::env::temp_dir().join("imangoe explorer test");
        fs::create_dir_all(&folder).unwrap();
        for name in ["DSC00001.ARW", "DSC00001.HIF", "DSC00002.ARW"] {
            let photo = folder.join(name);
            if !photo.exists() {
                write(&photo);
            }
        }
        folder
    }

    /// Opens an Explorer window on that folder, with DSC00001.ARW and DSC00001.HIF selected and
    /// DSC00002.ARW not: look at it, then close it. Run on its own, with the others that open
    /// windows: `cargo test -p imangoe-core shell:: -- --ignored`.
    #[test]
    #[ignore = "opens an Explorer window, and leaves a small folder in the temp folder for it"]
    fn opens_explorer_with_files_selected() {
        let folder = explorer_test_folder();
        let photos = [folder.join("DSC00001.ARW"), folder.join("DSC00001.HIF")];

        shell::show_in_explorer(&folder, &photos).unwrap();
    }

    /// Opens an Explorer window on that folder, with nothing selected: look at it, then close it.
    /// Run as above.
    #[test]
    #[ignore = "opens an Explorer window, and leaves a small folder in the temp folder for it"]
    fn opens_a_folder_in_explorer() {
        shell::show_in_explorer(&explorer_test_folder(), &[]).unwrap();
    }

    /// Opens the Properties window of a photo in a temp folder, then the one of two photos
    /// together. Each has to open in this process, still be open and answering a second after
    /// the call returned, show each of its pages, and close again. They're on the desktop for a
    /// few seconds. Run as above.
    #[test]
    #[ignore = "opens Properties windows on the desktop for a few seconds"]
    fn opens_properties_windows_that_stay_open() {
        let dir = tempfile::tempdir().unwrap();
        let (arw, hif) = (
            dir.path().join("DSC00001.ARW"),
            dir.path().join("DSC00001.HIF"),
        );
        write(&arw);
        write(&hif);

        for photos in [vec![arw.clone()], vec![arw, hif]] {
            let before = property_sheets();
            shell::show_properties(&photos).unwrap();
            let sheet = new_sheet(&before);

            thread::sleep(Duration::from_secs(1));
            assert!(answers(sheet), "the Properties window stopped answering");
            show_each_page(sheet);
            assert!(answers(sheet), "the Properties window stopped answering");
            close(sheet);
        }
    }

    /// The tab control's message for how many tabs it has.
    const TCM_GETITEMCOUNT: u32 = 0x1304;
    /// A property sheet's message for showing one of its pages, by its index.
    const PSM_SETCURSEL: u32 = WM_USER + 101;

    /// The Properties windows open in this process: visible dialogs with tabs.
    fn property_sheets() -> Vec<HWND> {
        let mut windows: Vec<HWND> = Vec::new();
        // SAFETY: `collect` adds each top-level window to `windows`, which outlives the call and
        // isn't otherwise used during it.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
        windows
            .into_iter()
            .filter(|&window| is_property_sheet(window))
            .collect()
    }

    /// Adds `window` to the list `windows` points to, for `EnumWindows`.
    unsafe extern "system" fn collect(window: HWND, windows: LPARAM) -> BOOL {
        // SAFETY: `windows` points to the list `property_sheets` passed, alive for the call.
        unsafe { &mut *(windows.0 as *mut Vec<HWND>) }.push(window);
        BOOL(1)
    }

    fn is_property_sheet(window: HWND) -> bool {
        let mut process = 0;
        // SAFETY: `process` is writable. A window that's gone gives no process.
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        let mut class = [0_u16; 16];
        // SAFETY: `class` is writable for its length.
        let length = unsafe { GetClassNameW(window, &mut class) };
        let class = String::from_utf16_lossy(&class[..usize::try_from(length).unwrap_or(0)]);
        // SAFETY: asks about a window by its handle; one that's gone isn't visible.
        let visible = unsafe { IsWindowVisible(window) }.as_bool();
        process == std::process::id() && class == "#32770" && visible && tabs(window).is_some()
    }

    /// The tab control of a property sheet.
    fn tabs(sheet: HWND) -> Option<HWND> {
        // SAFETY: looks for a child window of `sheet` by its class.
        unsafe { FindWindowExW(Some(sheet), None, w!("SysTabControl32"), PCWSTR::null()) }.ok()
    }

    /// The Properties window that opens that isn't among `before`, waiting up to 10 seconds.
    fn new_sheet(before: &[HWND]) -> HWND {
        for _ in 0..100 {
            if let Some(sheet) = property_sheets()
                .into_iter()
                .find(|sheet| !before.contains(sheet))
            {
                return sheet;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("no Properties window opened");
    }

    /// Whether `window`'s thread takes a message within a second.
    fn answers(window: HWND) -> bool {
        // SAFETY: sends a message that asks nothing, giving up after a second, or at once if the
        // window's thread isn't answering.
        let sent = unsafe {
            SendMessageTimeoutW(
                window,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                1000,
                None,
            )
        };
        sent.0 != 0
    }

    /// Shows each page of `sheet` in turn, as clicking its tabs does. A page is made the first
    /// time it's shown, which is when it reads what it shows.
    fn show_each_page(sheet: HWND) {
        let tabs = tabs(sheet).expect("a Properties window has tabs");
        let mut count = 0;
        // SAFETY: asks the tab control how many tabs it has, into `count`, which is writable.
        let asked = unsafe {
            SendMessageTimeoutW(
                tabs,
                TCM_GETITEMCOUNT,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                1000,
                Some(&mut count),
            )
        };
        assert!(
            asked.0 != 0 && count > 0,
            "the Properties window has no pages"
        );
        for page in 0..count {
            let mut shown = 0;
            // SAFETY: asks the sheet to show a page it has, by its index, into `shown`.
            let asked = unsafe {
                SendMessageTimeoutW(
                    sheet,
                    PSM_SETCURSEL,
                    WPARAM(page),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    5000,
                    Some(&mut shown),
                )
            };
            assert!(asked.0 != 0 && shown != 0, "page {page} didn't show");
        }
    }

    /// Closes `sheet`, as its Cancel button does, and waits up to 5 seconds for it to go.
    fn close(sheet: HWND) {
        // SAFETY: posts the message that asks a window to close.
        unsafe { PostMessageW(Some(sheet), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        for _ in 0..50 {
            // SAFETY: asks whether a handle is still a window's.
            if !unsafe { IsWindow(Some(sheet)) }.as_bool() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("the Properties window didn't close");
    }
}
