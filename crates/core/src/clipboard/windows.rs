//! The clipboard on Windows.
//!
//! What this module puts on the clipboard, it puts there from a thread of its own, through a
//! hidden window of that thread's, which then owns what's on the clipboard. A photo's picture is
//! promised with the files rather than given: Windows asks the window for it, with
//! `WM_RENDERFORMAT`, once a program pastes it, and the thread decodes the photo then. Before the
//! window goes, Windows has it make whatever is still promised (`WM_RENDERALLFORMATS`), so the
//! picture can still be pasted once the app has quit. The thread starts on first use, takes its
//! messages for as long as the app runs, and ends with [`shutdown`].
//!
//! What goes on the clipboard is copied into blocks of memory before the clipboard is opened, so
//! other programs wait on it as briefly as possible. Once the clipboard takes a block, the system
//! owns it, and frees it when the clipboard is next emptied. Files are read back from any thread:
//! they're never promised, so reading them asks nothing of a window.

use std::cell::RefCell;
use std::ffi::OsString;
use std::io;
use std::iter;
use std::marker::PhantomData;
use std::mem;
use std::os::windows::ffi::OsStringExt as _;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use image::RgbaImage;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_CLASS_ALREADY_EXISTS, GlobalFree, HGLOBAL, HWND, LPARAM, LRESULT,
    WPARAM,
};
#[cfg(test)]
use windows_sys::Win32::Globalization::GetACP;
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::{CF_DIB, CF_HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE,
    MSG, MsgWaitForMultipleObjects, PM_NOREMOVE, PM_QS_SENDMESSAGE, PeekMessageW, PostMessageW,
    QS_SENDMESSAGE, RegisterClassW, WM_APP, WM_DESTROYCLIPBOARD, WM_RENDERALLFORMATS,
    WM_RENDERFORMAT, WNDCLASSW,
};

use super::{ClipboardFiles, dib_layout, files_in, fill_dib, png};
use crate::format::{ImageFormat, open_image};

/// How many times to try opening the clipboard, which another program can have open for a
/// moment, as a clipboard manager does after every copy.
const TRIES: u32 = 10;

/// How long to wait between tries, in milliseconds.
const RETRY_MS: u32 = 20;

/// How long to wait between tries.
const RETRY_DELAY: Duration = Duration::from_millis(RETRY_MS as u64);

/// The registered formats, by the names all programs know them by.
const DROP_EFFECT: &str = "Preferred DropEffect";
const PNG: &str = "PNG";
/// Given 0, keeps what's on the clipboard out of Windows' clipboard history.
const HISTORY: &str = "CanIncludeInClipboardHistory";
/// Given 0, keeps what's on the clipboard from being synced to the user's other devices.
const CLOUD: &str = "CanUploadToCloudClipboard";

/// The message that wakes the clipboard's thread to run the jobs it's been sent.
const WAKE: u32 = WM_APP;

/// The name of the clipboard window's class.
const CLASS: &str = "imangoe clipboard";

/// Puts `list`, a `CF_HDROP`, on the clipboard in place of what's there, with `effect` as its
/// "Preferred DropEffect", and with `picture`, promises that photo's picture. Returns the
/// clipboard's sequence number, read once it's closed with all of them there.
pub(super) fn put_files(list: Vec<u8>, effect: u32, picture: Option<&Path>) -> Result<u32> {
    let picture = picture.map(|photo| Picture {
        photo: photo.to_path_buf(),
        png: matches!(open_image(photo), Ok((ImageFormat::Png, _))),
    });
    on_owner_thread(move |window| put_as_owner(window, &list, effect, picture))
}

/// The files on the clipboard, if it holds any, and whether they were cut.
pub(super) fn files() -> Result<Option<ClipboardFiles>> {
    if !has_files() {
        return Ok(None);
    }
    let open = Open::new()?;
    open.files()
}

/// Empties the clipboard while it holds exactly `files`, and leaves anything else as it is.
pub(super) fn clear_files(files: &ClipboardFiles) -> Result<()> {
    if !has_files() {
        return Ok(());
    }
    let files = files.clone();
    on_owner_thread(move |window| {
        let open = Open::as_owner(window)?;
        // Files that can't be read aren't known to be these, so they stay too.
        if open.files().ok().flatten().as_ref() != Some(&files) {
            return Ok(());
        }
        // SAFETY: the clipboard is open on this thread, for its window.
        if unsafe { EmptyClipboard() } == 0 {
            return Err(io::Error::last_os_error()).context("unable to empty the clipboard");
        }
        // A picture this window promised with them goes with them.
        forget();
        Ok(())
    })
}

/// Whether the clipboard holds files, asked without opening it.
pub(super) fn has_files() -> bool {
    // SAFETY: asks about the clipboard without opening it.
    unsafe { IsClipboardFormatAvailable(u32::from(CF_HDROP)) != 0 }
}

/// The clipboard's sequence number, which the system changes whenever the clipboard changes.
pub(super) fn sequence_number() -> u32 {
    // SAFETY: takes nothing, and only reads a number the system keeps.
    unsafe { GetClipboardSequenceNumber() }
}

/// Ends the clipboard's thread, if it's running: its window goes, which has Windows ask it for
/// what it still promises, and this waits for it.
pub(super) fn shutdown() {
    let owner = OWNER.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Some(Owner {
        jobs,
        window,
        thread,
    }) = owner
    else {
        return;
    };
    // With its queue closed, the thread runs the jobs still waiting, destroys its window and ends.
    drop(jobs);
    window.wake();
    let _ = thread.join();
}

/// A photo whose picture is to be promised.
struct Picture {
    photo: PathBuf,
    /// The photo is a PNG, so its picture is promised as a PNG too, which keeps its transparency.
    png: bool,
}

/// [`put_files`], on the clipboard's thread, whose window is `window`.
fn put_as_owner(window: HWND, list: &[u8], effect: u32, picture: Option<Picture>) -> Result<u32> {
    let files = Block::copy_of(list)?;
    let effect_format = registered(DROP_EFFECT)?;
    let effect = Block::copy_of(&effect.to_le_bytes())?;
    let mut promised = Vec::new();
    let mut unlisted = Vec::new();
    if let Some(picture) = &picture {
        promised.push(u32::from(CF_DIB));
        if picture.png {
            promised.push(registered(PNG)?);
        }
        // Windows' clipboard history and its cloud clipboard would otherwise ask for the picture
        // after every copy, which would decode the photo each time.
        for name in [HISTORY, CLOUD] {
            unlisted.push((registered(name)?, Block::copy_of(&0_u32.to_le_bytes())?));
        }
    }
    {
        let _open = Open::as_owner(window)?;
        // SAFETY: the clipboard is open on this thread, for `window`, which owns what's put on it
        // once it's emptied.
        if unsafe { EmptyClipboard() } == 0 {
            return Err(io::Error::last_os_error()).context("unable to empty the clipboard");
        }
        // Emptying it ended any promise this window made before, with WM_DESTROYCLIPBOARD.
        let standing = picture.map(|picture| Promise::new(picture.photo, promised.clone()));
        PROMISE.with_borrow_mut(|current| *current = standing);
        // The files go first: they're what's copied, and the picture is for the programs that
        // take no files.
        files
            .hand_over(u32::from(CF_HDROP))
            .context("unable to put the files on the clipboard")?;
        effect
            .hand_over(effect_format)
            .context("unable to put the files on the clipboard")?;
        for format in promised {
            promise(format);
        }
        for (format, block) in unlisted {
            block
                .hand_over(format)
                .context("unable to keep the copy out of the clipboard's history")?;
        }
    }
    Ok(sequence_number())
}

/// Promises `format`: the clipboard lists it, with no data until a program asks for it, when
/// Windows asks this thread's window to make it. For a promise, SetClipboardData gives a null
/// handle whether it worked or not, and one that didn't leaves the files copied all the same: the
/// picture is only for the programs that take no files.
fn promise(format: u32) {
    // SAFETY: the clipboard is open on this thread, for its window, which emptied it and so owns
    // it. A null handle gives no data: the window gives it when asked.
    unsafe { SetClipboardData(format, ptr::null_mut()) };
}

/// The clipboard's number for the format registered as `name`. The first program to ask
/// registers it, and every other one gets the same number.
fn registered(name: &str) -> Result<u32> {
    let wide: Vec<u16> = name.encode_utf16().chain(iter::once(0)).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
    let format = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
    if format == 0 {
        return Err(io::Error::last_os_error())
            .with_context(|| format!("unable to register the clipboard's {name} format"));
    }
    Ok(format)
}

/// The picture the clipboard's window has promised, while the promise stands.
struct Promise {
    /// Which promise this is, to tell it from one made after.
    number: u64,
    /// The photo it's made of.
    photo: PathBuf,
    /// The formats promised and not given yet.
    owed: Vec<u32>,
    /// The photo, decoded for one format while another is still owed.
    decoded: Option<RgbaImage>,
}

/// How many promises have been made.
static PROMISES: AtomicU64 = AtomicU64::new(0);

impl Promise {
    fn new(photo: PathBuf, owed: Vec<u32>) -> Self {
        Self {
            number: PROMISES.fetch_add(1, Ordering::Relaxed),
            photo,
            owed,
            decoded: None,
        }
    }
}

thread_local! {
    /// What this thread's window has promised. Only the clipboard's thread has one.
    static PROMISE: RefCell<Option<Promise>> = const { RefCell::new(None) };
}

/// How many times a photo has been decoded for its picture, for the tests to tell when it's made.
#[cfg(test)]
static DECODES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The window's messages: Windows asks it for what it promised, and says when the clipboard's
/// emptied, which ends the promise. A panic stops here, as Windows can't take one: a format that
/// panicked isn't given.
extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_RENDERFORMAT => {
            let format = u32::try_from(wparam).unwrap_or_default();
            let _ = panic::catch_unwind(AssertUnwindSafe(|| render(format)));
            0
        }
        WM_RENDERALLFORMATS => {
            let _ = panic::catch_unwind(AssertUnwindSafe(|| render_all(window)));
            0
        }
        WM_DESTROYCLIPBOARD => {
            let _ = panic::catch_unwind(forget);
            0
        }
        // SAFETY: passes on, as Windows gave them, the messages this window leaves to Windows.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// Gives the clipboard `format`, if it's owed: the photo's picture, decoded now, or kept from
/// making another format. Windows' rule for WM_RENDERFORMAT: the clipboard isn't opened, as the
/// program that asked holds it open. A photo that can't be decoded, as one that's gone, gives no
/// picture in any format.
fn render(format: u32) {
    // Nothing is borrowed while the photo is decoded and given.
    let Some((number, photo, decoded)) = PROMISE.with_borrow_mut(|promise| {
        let promise = promise
            .as_mut()
            .filter(|promise| promise.owed.contains(&format))?;
        Some((
            promise.number,
            promise.photo.clone(),
            promise.decoded.take(),
        ))
    }) else {
        return;
    };
    let image = match decoded {
        Some(image) => image,
        None => match decode(&photo) {
            Ok(image) => image,
            Err(_) => {
                settle(number, |promise| promise.owed.clear());
                return;
            }
        },
    };
    // A format given or refused is done with: a program asks for it once.
    if let Ok(block) = picture_block(format, &image) {
        let _ = block.hand_over(format);
    }
    settle(number, |promise| {
        promise.owed.retain(|&owed| owed != format);
        if !promise.owed.is_empty() {
            promise.decoded = Some(image);
        }
    });
}

/// Changes the promise numbered `number` with `change`, if it still stands.
fn settle(number: u64, change: impl FnOnce(&mut Promise)) {
    PROMISE.with_borrow_mut(|promise| {
        if let Some(promise) = promise.as_mut().filter(|promise| promise.number == number) {
            change(promise);
        }
    });
}

/// The photo at `photo`, decoded at full size and the right way up for its picture.
fn decode(photo: &Path) -> Result<RgbaImage> {
    #[cfg(test)]
    DECODES.fetch_add(1, Ordering::Relaxed);
    super::decode(photo)
}

/// `image` as the clipboard takes `format`: a DIB, written straight into its block, or else a PNG.
fn picture_block(format: u32, image: &RgbaImage) -> Result<Block> {
    if format == u32::from(CF_DIB) {
        let layout = dib_layout(image.width(), image.height())?;
        Block::filled(layout.len, |dib| fill_dib(image, &layout, dib))
    } else {
        Block::copy_of(&png(image)?)
    }
}

/// Gives the clipboard every format still owed, as the window is about to go. As the docs have
/// it, the clipboard is opened, and only while this window still owns it is anything given:
/// another program may have taken it meanwhile, and its data stays.
fn render_all(window: HWND) {
    let owed = PROMISE.with_borrow(|promise| {
        promise
            .as_ref()
            .map(|promise| promise.owed.clone())
            .unwrap_or_default()
    });
    if owed.is_empty() {
        return;
    }
    let Ok(_open) = Open::as_owner(window) else {
        return;
    };
    // SAFETY: asks which window owns the clipboard, which is open on this thread.
    if unsafe { GetClipboardOwner() } != window {
        return;
    }
    for format in owed {
        render(format);
    }
}

/// Ends what the window promised: the clipboard was emptied, or holds something else now.
fn forget() {
    PROMISE.with_borrow_mut(|promise| *promise = None);
}

/// The clipboard's thread, once started.
static OWNER: Mutex<Option<Owner>> = Mutex::new(None);

/// Work for the clipboard's thread, given its window, which sends its answer back itself.
type Job = Box<dyn FnOnce(HWND) + Send>;

/// The clipboard's thread, as other threads reach it.
struct Owner {
    jobs: mpsc::Sender<Job>,
    window: Window,
    thread: JoinHandle<()>,
}

impl Owner {
    /// Starts the thread, and waits until its window is made.
    fn start() -> Result<Self> {
        let (jobs, inbox) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("clipboard".to_owned())
            .spawn(move || serve(&inbox, &ready))
            .context("unable to start a thread for the clipboard")?;
        let window = started
            .recv()
            .unwrap_or_else(|_| Err(anyhow!("the clipboard's thread stopped")))?;
        Ok(Self {
            jobs,
            window,
            thread,
        })
    }
}

/// The clipboard's window, as other threads name it to wake its thread.
#[derive(Clone, Copy)]
struct Window(HWND);

// SAFETY: a window's handle names the same window on every thread of the process. Other threads
// only post to it; only its own thread does anything else with it.
unsafe impl Send for Window {}

impl Window {
    /// Wakes the window's thread to run the jobs it's been sent.
    fn wake(self) {
        // SAFETY: posts a message that carries nothing to the window, which its thread made before
        // saying it was ready. A post only fails once the window is gone, when its thread has
        // ended, or while its queue is full, when the thread runs the jobs waiting after the next
        // message it takes.
        let _ = unsafe { PostMessageW(self.0, WAKE, 0, 0) };
    }
}

/// Runs `call` on the clipboard's thread, starting the thread first if need be, and waits for
/// what it returns.
fn on_owner_thread<T: Send + 'static>(
    call: impl FnOnce(HWND) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (answer, answered) = mpsc::channel();
    send(Box::new(move |window| {
        let _ = answer.send(call(window));
    }))?;
    // A call that panicked dropped its answer.
    answered
        .recv()
        .unwrap_or_else(|_| Err(anyhow!("the clipboard's thread gave no answer")))
}

/// Hands `job` to the clipboard's thread and wakes it, starting the thread if there's none yet,
/// or another if it has ended.
fn send(job: Job) -> Result<()> {
    let mut slot = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
    let owner = match slot.take() {
        Some(owner) => owner,
        None => Owner::start()?,
    };
    let owner = match owner.jobs.send(job) {
        Ok(()) => owner,
        // It only ends if Windows can't give it its messages.
        Err(mpsc::SendError(job)) => {
            let owner = Owner::start()?;
            owner
                .jobs
                .send(job)
                .map_err(|_| anyhow!("the clipboard's thread stopped"))?;
            owner
        }
    };
    owner.window.wake();
    *slot = Some(owner);
    Ok(())
}

/// The clipboard's thread: makes its window, says when it's ready, then runs the jobs it's sent
/// and takes its messages until its queue is closed. Its window goes last, giving the clipboard
/// what it still promises.
fn serve(inbox: &mpsc::Receiver<Job>, ready: &mpsc::Sender<Result<Window>>) {
    let window = match make_window() {
        Ok(window) => window,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    if ready.send(Ok(Window(window))).is_ok() {
        take_messages(window, inbox);
    }
    // SAFETY: the window is this thread's, made by `make_window`, and nothing uses it after this.
    // Destroying it sends it WM_RENDERALLFORMATS first, while it still promises a format.
    unsafe { DestroyWindow(window) };
    forget();
}

/// Makes the clipboard's window: a message-only window, which is never shown.
fn make_window() -> Result<HWND> {
    let class: Vec<u16> = CLASS.encode_utf16().chain(iter::once(0)).collect();
    // SAFETY: a null name asks for this program's own module, which isn't freed while it runs.
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    let description = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        ..Default::default()
    };
    // SAFETY: `description` is filled in as RegisterClassW expects, its name NUL-terminated and
    // alive for the call, which copies it.
    if unsafe { RegisterClassW(&description) } == 0 {
        let error = io::Error::last_os_error();
        // The class an earlier thread registered is the same.
        if error.raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS as i32) {
            return Err(error).context("unable to register the clipboard's window class");
        }
    }
    // SAFETY: makes a message-only window of that class, with no name, menu or data to create it
    // with. It belongs to this thread, which destroys it.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            instance,
            ptr::null(),
        )
    };
    if window.is_null() {
        return Err(io::Error::last_os_error()).context("unable to make the clipboard's window");
    }
    Ok(window)
}

/// Runs each job sent, and takes the thread's messages in between: its wake-ups, and the
/// window's, as Windows asks it for a picture. Returns once the queue is closed, or if Windows
/// can't give it a message.
fn take_messages(window: HWND, inbox: &mpsc::Receiver<Job>) {
    let mut message = MSG::default();
    loop {
        // Every job waiting runs before the next wait.
        loop {
            match inbox.try_recv() {
                // A job that panics drops its answer, which tells its caller.
                Ok(job) => {
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| job(window)));
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        // SAFETY: `message` is writable. This waits for the thread's next message.
        match unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) } {
            // Only for arguments that aren't valid.
            -1 => return,
            // WM_QUIT, which isn't this thread's to heed: it ends when its queue is closed.
            0 => {}
            _ => {
                // SAFETY: `message` holds the message just taken.
                unsafe { DispatchMessageW(&message) };
            }
        }
    }
}

/// Waits a moment for a message sent to this thread's windows, then takes those sent, as a
/// request for a promised format is.
fn take_sent_messages() {
    // SAFETY: waits up to RETRY_MS for a message sent to this thread, with no handles to wait on.
    unsafe { MsgWaitForMultipleObjects(0, ptr::null(), 0, RETRY_MS, QS_SENDMESSAGE) };
    let mut message = MSG::default();
    // SAFETY: `message` is writable. Looking for a message delivers those sent to this thread's
    // windows; the flags take nothing posted off the queue.
    unsafe {
        PeekMessageW(
            &mut message,
            ptr::null_mut(),
            0,
            0,
            PM_NOREMOVE | PM_QS_SENDMESSAGE,
        )
    };
}

/// The clipboard, open on this thread until dropped.
struct Open {
    /// The thread that opened the clipboard has to close it, so the guard can't leave it.
    _thread: PhantomData<*const ()>,
}

impl Open {
    /// Opens the clipboard for this thread, trying again while another program has it open.
    fn new() -> Result<Self> {
        Self::for_window(ptr::null_mut(), || thread::sleep(RETRY_DELAY))
    }

    /// Opens the clipboard for `window`, this thread's, which owns what's put on it once it's
    /// emptied. Between tries, the thread takes the messages sent to it: the program holding the
    /// clipboard open may be waiting for the window's picture.
    fn as_owner(window: HWND) -> Result<Self> {
        Self::for_window(window, take_sent_messages)
    }

    fn for_window(window: HWND, mut wait: impl FnMut()) -> Result<Self> {
        let mut tries = 1;
        loop {
            // SAFETY: opens the clipboard for this thread, with `window`, this thread's, or none.
            // The guard returned closes it on this thread, which it can't leave.
            if unsafe { OpenClipboard(window) } != 0 {
                return Ok(Self {
                    _thread: PhantomData,
                });
            }
            let error = io::Error::last_os_error();
            if tries == TRIES {
                // That's what Windows says while another program has it open.
                if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                    bail!("the clipboard is in use by another program");
                }
                return Err(error).context("unable to open the clipboard");
            }
            tries += 1;
            wait();
        }
    }

    /// The files the clipboard holds, if any, and whether they were cut.
    fn files(&self) -> Result<Option<ClipboardFiles>> {
        let Some(list) = self.read(u32::from(CF_HDROP))? else {
            return Ok(None);
        };
        // An effect that can't be read counts as none, so the files count as copied: a paste
        // never moves them by mistake.
        let effect = registered(DROP_EFFECT)
            .and_then(|effect| self.read(effect))
            .ok()
            .flatten();
        files_in(&list, effect.as_deref())
    }

    /// A copy of what the clipboard holds as `format`, or `None` when it holds nothing as that.
    /// It can be longer than what was put there, as a block can be larger than asked for.
    fn read(&self, format: u32) -> Result<Option<Vec<u8>>> {
        // SAFETY: asks about the clipboard, which is open on this thread.
        if unsafe { IsClipboardFormatAvailable(format) } == 0 {
            return Ok(None);
        }
        // SAFETY: the clipboard is open on this thread, which `self` can't leave. The handle it
        // gives is the clipboard's, valid until the clipboard is closed, emptied or given this
        // format again, which only this thread can do while it's open.
        let handle = unsafe { GetClipboardData(format) };
        if handle.is_null() {
            let error = io::Error::last_os_error();
            // A program that offers a format and then fails to give it leaves no error.
            if error.raw_os_error() == Some(0) {
                bail!("the program that put this on the clipboard didn't hand it over");
            }
            return Err(error).context("unable to read the clipboard");
        }
        let lock = Lock::new(handle)?;
        // SAFETY: `handle` is the clipboard's block, as above. Its size is how many bytes it
        // holds, or 0 when it can't be told.
        let len = unsafe { GlobalSize(handle) };
        // SAFETY: the block is locked at `lock.address` and is `len` bytes long. Nothing changes
        // it while the clipboard is open on this thread.
        let bytes = unsafe { slice::from_raw_parts(lock.address, len) }.to_vec();
        Ok(Some(bytes))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard, in `Open::for_window`.
        unsafe { CloseClipboard() };
    }
}

/// A block of movable memory for the clipboard, freed when dropped unless the clipboard took it.
struct Block(HGLOBAL);

impl Block {
    /// A block holding a copy of `bytes`.
    fn copy_of(bytes: &[u8]) -> Result<Self> {
        Self::filled(bytes.len(), |block| block.copy_from_slice(bytes))
    }

    /// A block of `len` bytes, zeroed, then filled in by `fill`.
    fn filled(len: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self> {
        // SAFETY: GlobalAlloc takes any size, and gives a null handle when it fails.
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, len) };
        if handle.is_null() {
            return Err(io::Error::last_os_error()).context("not enough memory for the clipboard");
        }
        let block = Self(handle);
        let lock = Lock::new(handle)?;
        // SAFETY: the block is locked at `lock.address` and holds at least `len` bytes, zeroed.
        // It's new memory, which nothing else uses while it's locked.
        fill(unsafe { slice::from_raw_parts_mut(lock.address, len) });
        drop(lock);
        Ok(block)
    }

    /// Gives the block to the clipboard as `format`. The system owns it from then on; a block
    /// the clipboard refuses is freed.
    fn hand_over(self, format: u32) -> io::Result<()> {
        // SAFETY: the clipboard is open on this thread, which emptied it, or Windows asked this
        // thread's window for `format`, so it takes data. The block is unlocked, as
        // SetClipboardData wants it.
        let taken = unsafe { SetClipboardData(format, self.0) };
        if taken.is_null() {
            return Err(io::Error::last_os_error());
        }
        // Freeing it is the system's now.
        mem::forget(self);
        Ok(())
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: the block is still this program's: the clipboard didn't take it. It's
        // unlocked, and nothing uses it after this.
        unsafe { GlobalFree(self.0) };
    }
}

/// A block of movable memory, locked in place until dropped.
struct Lock {
    handle: HGLOBAL,
    /// Where the block is while it's locked.
    address: *mut u8,
}

impl Lock {
    /// Locks `handle`, a block of movable memory: this program's, or the clipboard's while it's
    /// open on this thread.
    fn new(handle: HGLOBAL) -> Result<Self> {
        // SAFETY: `handle` is a block of movable memory, as above. Locking it gives its address
        // until it's unlocked, or null, as for a block of no bytes.
        let address = unsafe { GlobalLock(handle) }.cast::<u8>();
        if address.is_null() {
            return Err(io::Error::last_os_error())
                .context("unable to use memory for the clipboard");
        }
        Ok(Self { handle, address })
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: the block was locked once, in `Lock::new`. Unlocked, it gives 0 without an
        // error, so the result says nothing worth checking.
        unsafe { GlobalUnlock(self.handle) };
    }
}

/// A path from `name`, a name in the ANSI code page, as old programs put one in a list of files.
pub(super) fn path_from_ansi(name: &[u8]) -> PathBuf {
    let Ok(length) = i32::try_from(name.len()) else {
        return PathBuf::new();
    };
    if length == 0 {
        return PathBuf::new();
    }
    // SAFETY: `name` is readable for `length` bytes. With no output, the call says how many
    // UTF-16 units the name takes.
    let units =
        unsafe { MultiByteToWideChar(CP_ACP, 0, name.as_ptr(), length, ptr::null_mut(), 0) };
    let Ok(capacity) = usize::try_from(units) else {
        return PathBuf::new();
    };
    let mut wide = vec![0_u16; capacity];
    // SAFETY: as above, and `wide` is writable for the `units` units given.
    let written =
        unsafe { MultiByteToWideChar(CP_ACP, 0, name.as_ptr(), length, wide.as_mut_ptr(), units) };
    wide.truncate(usize::try_from(written).unwrap_or(0));
    PathBuf::from(OsString::from_wide(&wide))
}

/// The ANSI code page, as Windows-1252 on a Western system, for the tests.
#[cfg(test)]
pub(super) fn ansi_code_page() -> u32 {
    // SAFETY: takes nothing, and only says which code page the system has.
    unsafe { GetACP() }
}

#[cfg(test)]
mod tests {
    //! These replace what the user has on the clipboard, so they're ignored. Run them on their
    //! own: `cargo test -p imangoe-core --lib clipboard -- --ignored`. They take turns, as the
    //! clipboard is one for all of them. A clipboard manager that asks for every picture copied
    //! would decode the photos before them, and fail those that count decodes.

    use std::fs;
    use std::sync::MutexGuard;

    use image::codecs::jpeg::JpegEncoder;
    use image::codecs::png::PngEncoder;
    use image::{Rgb, RgbImage, Rgba};
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

    use super::*;
    use crate::clipboard::{self, file_list};

    static CLIPBOARD: Mutex<()> = Mutex::new(());

    /// Waits for the other tests to be done with the clipboard.
    fn turn() -> MutexGuard<'static, ()> {
        CLIPBOARD.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the clipboard holds `format`, or has it promised.
    fn holds(format: u32) -> bool {
        // SAFETY: asks about the clipboard without opening it.
        unsafe { IsClipboardFormatAvailable(format) != 0 }
    }

    /// What the clipboard holds as `format`, read on a thread of its own, as another program
    /// reads it, or `None` when it gives nothing.
    fn read(format: u32) -> Option<Vec<u8>> {
        thread::spawn(move || Open::new().ok()?.read(format).ok().flatten())
            .join()
            .unwrap()
    }

    fn decodes() -> usize {
        DECODES.load(Ordering::Relaxed)
    }

    /// Puts `bytes` on the clipboard as `format`, as another program would.
    fn put_from_elsewhere(format: u32, bytes: &[u8]) {
        let block = Block::copy_of(bytes).unwrap();
        let _open = Open::new().unwrap();
        // SAFETY: the clipboard is open on this thread.
        assert_ne!(unsafe { EmptyClipboard() }, 0);
        block.hand_over(format).unwrap();
    }

    fn put_text(text: &str) {
        let wide: Vec<u8> = text
            .encode_utf16()
            .chain(iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        put_from_elsewhere(u32::from(CF_UNICODETEXT), &wide);
    }

    /// A JPEG of `width` by `height` red pixels in `folder`.
    fn photo(folder: &Path, width: u32, height: u32) -> PathBuf {
        let mut bytes = Vec::new();
        RgbImage::from_pixel(width, height, Rgb([220, 20, 20]))
            .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 90))
            .unwrap();
        let path = folder.join("DSC00001.JPG");
        fs::write(&path, bytes).unwrap();
        path
    }

    /// The width and height in a DIB's header.
    fn size_of(dib: &[u8]) -> (i32, i32) {
        let number = |at: usize| i32::from_le_bytes(dib[at..at + 4].try_into().unwrap());
        (number(4), number(8))
    }

    /// The blue, green and red `dib`, of a `width` by `height` picture, holds for the pixel at
    /// `x`, `y` counted from the top.
    fn pixel(dib: &[u8], (width, height): (u32, u32), x: u32, y: u32) -> [u8; 3] {
        let row_len = (width as usize * 3).next_multiple_of(4);
        let at = 40 + (height - 1 - y) as usize * row_len + x as usize * 3;
        [dib[at], dib[at + 1], dib[at + 2]]
    }

    /// Paths that needn't be there, with names that aren't ASCII.
    fn paths() -> Vec<PathBuf> {
        vec![
            PathBuf::from("C:\\DCIM\\\u{c9}t\u{e9}\\DSC00001.ARW"),
            PathBuf::from("C:\\DCIM\\\u{5199}\u{771f}\\DSC00001 \u{1f338}.HIF"),
        ]
    }

    /// What `files` should read: `paths`, cut or copied.
    fn files_of(paths: &[PathBuf], cut: bool) -> Option<ClipboardFiles> {
        Some(ClipboardFiles {
            paths: paths.to_vec(),
            cut,
        })
    }

    #[test]
    #[ignore = "replaces what's on the clipboard"]
    fn makes_the_picture_promised_when_a_program_asks() {
        let _turn = turn();
        let dir = tempfile::tempdir().unwrap();
        let photo = photo(dir.path(), 900, 600);
        let before = decodes();

        clipboard::put_files(slice::from_ref(&photo), false, Some(&photo)).unwrap();

        // Promised, not made.
        assert!(holds(u32::from(CF_DIB)) && !holds(registered(PNG).unwrap()));
        assert_eq!(decodes(), before);
        assert_eq!(
            clipboard::files().unwrap(),
            files_of(slice::from_ref(&photo), false)
        );
        let dib = read(u32::from(CF_DIB)).expect("the picture, made when asked");
        assert_eq!(size_of(&dib), (900, 600));
        assert_eq!(decodes(), before + 1);
        // Once made, it's there: asking again decodes nothing.
        assert_eq!(size_of(&read(u32::from(CF_DIB)).unwrap()), (900, 600));
        assert_eq!(decodes(), before + 1);
    }

    #[test]
    #[ignore = "replaces what's on the clipboard"]
    fn makes_what_is_still_promised_before_it_goes() {
        let _turn = turn();
        let dir = tempfile::tempdir().unwrap();
        let photo = photo(dir.path(), 900, 600);
        clipboard::put_files(slice::from_ref(&photo), false, Some(&photo)).unwrap();
        let before = decodes();

        clipboard::shutdown();

        // Made as the window went, it's there with no window to ask.
        assert_eq!(decodes(), before + 1);
        let dib = read(u32::from(CF_DIB)).expect("the picture, made before the window went");
        assert_eq!(size_of(&dib), (900, 600));
        assert_eq!(
            clipboard::files().unwrap(),
            files_of(slice::from_ref(&photo), false)
        );
        // Again, it does nothing.
        clipboard::shutdown();
    }

    #[test]
    #[ignore = "replaces what's on the clipboard"]
    fn promises_a_png_photo_as_a_png_too_and_decodes_it_once() {
        let _turn = turn();
        let dir = tempfile::tempdir().unwrap();
        let mut clear = RgbaImage::from_pixel(30, 20, Rgba([20, 20, 220, 255]));
        clear.put_pixel(4, 3, Rgba([20, 20, 220, 100]));
        let photo = dir.path().join("Screenshot.png");
        let mut bytes = Vec::new();
        clear
            .write_with_encoder(PngEncoder::new(&mut bytes))
            .unwrap();
        fs::write(&photo, bytes).unwrap();

        clipboard::put_files(slice::from_ref(&photo), false, Some(&photo)).unwrap();

        let png = registered(PNG).unwrap();
        assert!(holds(u32::from(CF_DIB)) && holds(png));
        let before = decodes();
        let kept = image::load_from_memory(&read(png).unwrap()).unwrap();
        assert_eq!(kept.into_rgba8().into_raw(), clear.into_raw());
        // The DIB shows it over white, made of what was decoded for the PNG.
        let dib = read(u32::from(CF_DIB)).unwrap();
        assert_eq!(size_of(&dib), (30, 20));
        assert_eq!(pixel(&dib, (30, 20), 4, 3), [241, 163, 163]);
        assert_eq!(decodes(), before + 1);
    }

    #[test]
    #[ignore = "replaces what's on the clipboard"]
    fn files_alone_promise_no_picture() {
        let _turn = turn();
        let dir = tempfile::tempdir().unwrap();
        let photo = photo(dir.path(), 30, 20);
        let history = registered(HISTORY).unwrap();

        clipboard::put_files(&paths(), false, None).unwrap();
        assert!(clipboard::has_files());
        assert!(!holds(u32::from(CF_DIB)) && !holds(history));

        // A cut takes no picture, even when asked to.
        clipboard::put_files(slice::from_ref(&photo), true, Some(&photo)).unwrap();
        assert!(!holds(u32::from(CF_DIB)) && !holds(history));
        assert_eq!(
            clipboard::files().unwrap(),
            files_of(slice::from_ref(&photo), true)
        );
    }

    #[test]
    #[ignore = "replaces what's on the clipboard"]
    fn keeps_a_copy_with_a_picture_out_of_clipboard_history() {
        let _turn = turn();
        let dir = tempfile::tempdir().unwrap();
        let photo = photo(dir.path(), 30, 20);

        clipboard::put_files(slice::from_ref(&photo), false, Some(&photo)).unwrap();

        for name in [HISTORY, CLOUD] {
            let marker = read(registered(name).unwrap()).unwrap();
            assert_eq!(marker[..4], 0_u32.to_le_bytes(), "{name}");
        }
    }

    #[test]
    #[ignore = "replaces what's on the clipboard"]
    fn a_photo_that_is_gone_gives_no_picture() {
        let _turn = turn();
        let dir = tempfile::tempdir().unwrap();
        let photo = photo(dir.path(), 30, 20);
        clipboard::put_files(slice::from_ref(&photo), false, Some(&photo)).unwrap();

        fs::remove_file(&photo).unwrap();

        assert!(read(u32::from(CF_DIB)).is_none());
        assert!(clipboard::has_files());
    }

    #[test]
    #[ignore = "replaces what's on the clipboard"]
    fn puts_files_copied_and_cut() {
        let _turn = turn();
        let paths = paths();
        let effect = registered(DROP_EFFECT).unwrap();

        let copied = clipboard::put_files(&paths, false, None).unwrap();
        assert_eq!(copied, clipboard::sequence_number());
        assert!(clipboard::has_files() && !holds(u32::from(CF_DIB)));
        let list = read(u32::from(CF_HDROP)).unwrap();
        assert!(list.starts_with(&file_list(&paths).unwrap()));
        assert_eq!(
            read(effect).unwrap()[..4],
            1_u32.to_le_bytes(),
            "DROPEFFECT_COPY"
        );
        assert_eq!(clipboard::files().unwrap(), files_of(&paths, false));

        let cut = clipboard::put_files(&paths, true, None).unwrap();
        assert_ne!(cut, copied);
        assert_eq!(
            read(effect).unwrap()[..4],
            2_u32.to_le_bytes(),
            "DROPEFFECT_MOVE"
        );
        assert_eq!(clipboard::files().unwrap(), files_of(&paths, true));

        // Another program's copy changes the number, and holds no files.
        put_text("another program's");
        assert_ne!(clipboard::sequence_number(), cut);
        assert!(!clipboard::has_files());
        assert_eq!(clipboard::files().unwrap(), None);
    }

    #[test]
    #[ignore = "replaces what's on the clipboard"]
    fn clears_only_the_files_it_was_given() {
        let _turn = turn();
        let paths = paths();
        let cut = files_of(&paths, true).unwrap();
        let reversed: Vec<PathBuf> = paths.iter().rev().cloned().collect();

        // The same files copied rather than cut stay, as do others, or these in another order.
        clipboard::put_files(&paths, false, None).unwrap();
        clipboard::clear_files(&cut).unwrap();
        assert_eq!(clipboard::files().unwrap(), files_of(&paths, false));
        clipboard::put_files(&paths[..1], true, None).unwrap();
        clipboard::clear_files(&cut).unwrap();
        assert_eq!(clipboard::files().unwrap(), files_of(&paths[..1], true));
        clipboard::put_files(&reversed, true, None).unwrap();
        clipboard::clear_files(&cut).unwrap();
        assert_eq!(clipboard::files().unwrap(), files_of(&reversed, true));

        // So does another program's text, and its picture.
        put_text("another program's");
        clipboard::clear_files(&cut).unwrap();
        assert!(holds(u32::from(CF_UNICODETEXT)));
        let image = RgbaImage::from_pixel(3, 2, Rgba([220, 20, 20, 255]));
        let layout = dib_layout(3, 2).unwrap();
        let mut dib = vec![0; layout.len];
        fill_dib(&image, &layout, &mut dib);
        put_from_elsewhere(u32::from(CF_DIB), &dib);
        clipboard::clear_files(&cut).unwrap();
        assert!(holds(u32::from(CF_DIB)));

        // The files cut themselves go, and their effect with them.
        clipboard::put_files(&paths, true, None).unwrap();
        clipboard::clear_files(&cut).unwrap();
        assert!(!clipboard::has_files());
        assert!(!holds(registered(DROP_EFFECT).unwrap()));

        // A photo copied with its picture goes with the picture promised.
        let dir = tempfile::tempdir().unwrap();
        let photo = photo(dir.path(), 30, 20);
        clipboard::put_files(slice::from_ref(&photo), false, Some(&photo)).unwrap();
        clipboard::clear_files(&files_of(slice::from_ref(&photo), false).unwrap()).unwrap();
        assert!(!clipboard::has_files() && !holds(u32::from(CF_DIB)));
    }
}
