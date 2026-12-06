//! Dragging files out of the app's window, and dropping files into it, with OLE, which GPUI sets
//! up on the UI thread.
//!
//! A drag runs `SHDoDragDrop`, which takes the mouse and runs a loop of its own until the drop,
//! taking the thread's other messages meanwhile, so the app goes on drawing and running its
//! tasks. Run from one of the app's handlers, that loop would be inside GPUI's handling of an
//! event, where GPUI can't take the messages it brings. So [`start`] leaves the drag to a hidden
//! window of the UI thread's own, which a message wakes once the handler has returned. The files
//! go as the shell's own data object for them, which Explorer reads best, wrapped so the program
//! they're dropped on can say that it takes them in the background, as Explorer does, and when
//! it's done (`IDataObjectAsyncCapability`).
//!
//! The drop target takes the place of the one GPUI puts on the window, which says every drop is
//! a copy and can't refuse one. Ours asks the app's [`DropHandler`] what a drop at the pointer
//! would do, tells the program the files come from, and has the shell draw the drag's picture
//! over the window, with words saying what a drop does (`DROPDESCRIPTION`). A move it takes is
//! done by the app, so it tells the program the files come from that it has nothing to remove,
//! as Explorer does.

use std::cell::RefCell;
use std::ffi::c_void;
use std::io;
use std::mem::{self, ManuallyDrop};
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::ptr;
use std::rc::Rc;
use std::slice;

use anyhow::{Context as _, Result, anyhow, bail};
use image::RgbaImage;
use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, GlobalFree, HGLOBAL, HWND, LPARAM, LRESULT, POINT,
    POINTL, S_OK, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
    ScreenToClient,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IBindCtx,
    IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0,
    TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{
    CFSTR_DROPDESCRIPTION, CFSTR_LOGICALPERFORMEDDROPEFFECT, CFSTR_PERFORMEDDROPEFFECT,
    CLSID_DragDropHelper, DROPDESCRIPTION, DROPIMAGE_COPY, DROPIMAGE_INVALID, DROPIMAGE_MOVE,
    DROPIMAGE_NONE, DSH_ALLOWDROPDESCRIPTIONTEXT, IDataObjectAsyncCapability,
    IDataObjectAsyncCapability_Impl, IDragSourceHelper, IDragSourceHelper2, IDropTargetHelper,
    SHCreateDataObject, SHDRAGIMAGE, SHDoDragDrop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, HWND_MESSAGE, PostMessageW, RegisterClassW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WNDCLASSW,
};
use windows_core::{BOOL, HRESULT, Interface as _, PCWSTR, Ref, implement, w};

use super::{
    Answer, Description, Drag, DragEnd, DragRequest, DropHandler, Effect, Ended, Keys, MOVE,
};
use crate::clipboard::{file_list, paths_in};
use crate::shell::windows::{Pidl, children};

/// The message that has the drag window start the drag waiting for it.
const START: u32 = WM_APP;

/// The class of the window drags start from.
const CLASS: PCWSTR = w!("imangoe drag");

/// The `MK_ALT` bit of the keys a drop target is given, held for a shortcut.
const MK_ALT: u32 = 0x20;

thread_local! {
    /// The UI thread's window that drags start from, once made, and the drag waiting for it.
    static DRAGGER: RefCell<Dragger> = const {
        RefCell::new(Dragger {
            window: None,
            waiting: None,
        })
    };
}

struct Dragger {
    window: Option<HWND>,
    waiting: Option<(DragRequest, Ended)>,
}

/// Leaves the drag of `request` to the UI thread's drag window, making it first if need be, and
/// wakes it with a message, which comes once the handler that called this has returned.
pub(super) fn start(request: DragRequest, ended: Ended) -> Result<()> {
    if request.paths.is_empty() {
        bail!("there's nothing to drag");
    }
    let window = DRAGGER.with_borrow_mut(|dragger| -> Result<HWND> {
        let window = match dragger.window {
            Some(window) => window,
            None => {
                let window = make_window()?;
                dragger.window = Some(window);
                window
            }
        };
        // One still waiting, as from a second drag before the first began, gives way.
        if let Some((_, earlier)) = dragger.waiting.replace((request, ended)) {
            earlier(Ok(DragEnd::default()));
        }
        Ok(window)
    })?;
    // SAFETY: posts a message that carries nothing to the drag window, this thread's.
    unsafe { PostMessageW(Some(window), START, WPARAM(0), LPARAM(0)) }
        .context("unable to start the drag")
}

/// Makes the window drags start from: a message-only window of the UI thread's, kept for as long
/// as the app runs.
fn make_window() -> Result<HWND> {
    // SAFETY: a null name asks for this program's own module, which isn't freed while it runs.
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .context("unable to make the window drags start from")?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance.into(),
        lpszClassName: CLASS,
        ..Default::default()
    };
    // SAFETY: `class` is filled in as RegisterClassW expects, its name a static NUL-terminated
    // string, which the call copies.
    if unsafe { RegisterClassW(&class) } == 0 {
        let error = io::Error::last_os_error();
        // The class is this module's, registered before on another try.
        if error.raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS.0 as i32) {
            return Err(error).context("unable to register the drag window's class");
        }
    }
    // SAFETY: makes a message-only window of that class on this thread, with no name, menu or
    // data to create it with. It's never destroyed: it lasts as long as the thread.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )
    }
    .context("unable to make the window drags start from")
}

/// The drag window's messages: the one that starts the drag waiting, and the rest as Windows has
/// them.
extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == START {
        let waiting = DRAGGER.with_borrow_mut(|dragger| dragger.waiting.take());
        if let Some((request, ended)) = waiting {
            // A panic mustn't unwind into Windows; `ended`, dropped with it, says it's over.
            let _ = panic::catch_unwind(AssertUnwindSafe(|| drag(&request, ended)));
        }
        return LRESULT(0);
    }
    // SAFETY: passes the message on as it came, for the window it came to.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Drags the files of `request` until they're dropped, and says how it went through `ended`:
/// now, or once the program they were dropped on is done with them in the background.
fn drag(request: &DragRequest, ended: Ended) {
    // The button may have gone up before this message came, in which case there's no drag.
    // SAFETY: reads the button's state as of the thread's last message.
    if unsafe { GetKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
        ended(Ok(DragEnd::default()));
        return;
    }
    let operation = Rc::new(RefCell::new(Operation {
        async_mode: true,
        ..Operation::default()
    }));
    let data = match outgoing(&request.paths, &operation) {
        Ok(data) => data,
        Err(error) => {
            ended(Err(format!("{error:#}")));
            return;
        }
    };
    if let Some(picture) = &request.picture {
        // Without it, the shell shows a picture of its own.
        let _ = show_picture(&data, picture);
    }
    let window = HWND(request.window as *mut c_void);
    // SAFETY: `data` holds the files, on this thread, which takes messages. The shell makes the
    // drop source, and takes the mouse until the drop. Explorer may move the files, as on the
    // same drive, or copy them, and a link is offered for a shortcut, as Explorer offers it.
    let dropped = unsafe {
        SHDoDragDrop(
            Some(window),
            &data,
            None,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
        )
    };
    let effect = match dropped {
        Ok(effect) => effect,
        Err(error) => {
            ended(Err(error.message()));
            return;
        }
    };
    // A move the program took as a copy, asking for the originals to be removed: they aren't.
    let performed = dword(&data, registered(CFSTR_PERFORMEDDROPEFFECT));
    let end = DragEnd {
        originals_kept: effect == DROPEFFECT_MOVE && performed.unwrap_or(MOVE) == MOVE,
    };
    let mut operation = operation.borrow_mut();
    if operation.started && !operation.ended {
        operation.waiting = Some((ended, end));
    } else {
        drop(operation);
        ended(Ok(end));
    }
}

/// What the program the files were dropped on says it does with them in the background.
#[derive(Default)]
struct Operation {
    /// The app lets it take them in the background, as it does.
    async_mode: bool,
    started: bool,
    ended: bool,
    /// The drag is over, waiting for the program to be done: who to tell then, and what.
    waiting: Option<(Ended, DragEnd)>,
}

/// The files' data object as the program they're dropped on sees it: the shell's own for them,
/// and what lets that program take them in the background.
#[implement(IDataObject, IDataObjectAsyncCapability)]
struct Outgoing {
    inner: IDataObject,
    operation: Rc<RefCell<Operation>>,
}

#[allow(non_snake_case)] // The names are COM's.
impl IDataObject_Impl for Outgoing_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows_core::Result<STGMEDIUM> {
        // SAFETY: passed on as it came, to the data object this one wraps.
        unsafe { self.inner.GetData(format) }
    }

    fn GetDataHere(
        &self,
        format: *const FORMATETC,
        medium: *mut STGMEDIUM,
    ) -> windows_core::Result<()> {
        // SAFETY: as above.
        unsafe { self.inner.GetDataHere(format, medium) }
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        // SAFETY: as above.
        unsafe { self.inner.QueryGetData(format) }
    }

    fn GetCanonicalFormatEtc(&self, format: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
        // SAFETY: as above.
        unsafe { self.inner.GetCanonicalFormatEtc(format, out) }
    }

    fn SetData(
        &self,
        format: *const FORMATETC,
        medium: *const STGMEDIUM,
        release: BOOL,
    ) -> windows_core::Result<()> {
        // SAFETY: as above. The drag's picture, and what a drop target says, are kept there.
        unsafe { self.inner.SetData(format, medium, release.as_bool()) }
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows_core::Result<IEnumFORMATETC> {
        // SAFETY: as above.
        unsafe { self.inner.EnumFormatEtc(direction) }
    }

    fn DAdvise(
        &self,
        format: *const FORMATETC,
        flags: u32,
        sink: Ref<'_, IAdviseSink>,
    ) -> windows_core::Result<u32> {
        // SAFETY: as above.
        unsafe { self.inner.DAdvise(format, flags, sink.as_ref()) }
    }

    fn DUnadvise(&self, connection: u32) -> windows_core::Result<()> {
        // SAFETY: as above.
        unsafe { self.inner.DUnadvise(connection) }
    }

    fn EnumDAdvise(&self) -> windows_core::Result<IEnumSTATDATA> {
        // SAFETY: as above.
        unsafe { self.inner.EnumDAdvise() }
    }
}

#[allow(non_snake_case)] // The names are COM's.
impl IDataObjectAsyncCapability_Impl for Outgoing_Impl {
    fn SetAsyncMode(&self, on: BOOL) -> windows_core::Result<()> {
        self.operation.borrow_mut().async_mode = on.as_bool();
        Ok(())
    }

    fn GetAsyncMode(&self) -> windows_core::Result<BOOL> {
        Ok(self.operation.borrow().async_mode.into())
    }

    fn StartOperation(&self, _: Ref<'_, IBindCtx>) -> windows_core::Result<()> {
        self.operation.borrow_mut().started = true;
        Ok(())
    }

    fn InOperation(&self) -> windows_core::Result<BOOL> {
        let operation = self.operation.borrow();
        Ok((operation.started && !operation.ended).into())
    }

    fn EndOperation(&self, _: HRESULT, _: Ref<'_, IBindCtx>, _: u32) -> windows_core::Result<()> {
        let waiting = {
            let mut operation = self.operation.borrow_mut();
            operation.ended = true;
            operation.waiting.take()
        };
        if let Some((ended, end)) = waiting {
            ended(Ok(end));
        }
        Ok(())
    }
}

/// A data object for the files and folders at `paths`, all in one folder, as Explorer makes one
/// for its own drags, holding them by the shell's IDs for them and by their paths, wrapped as
/// [`Outgoing`] with `operation`.
fn outgoing(paths: &[PathBuf], operation: &Rc<RefCell<Operation>>) -> Result<IDataObject> {
    let folder = paths
        .first()
        .and_then(|path| path.parent())
        .ok_or_else(|| anyhow!("there's nothing to drag"))?;
    if paths.iter().any(|path| path.parent() != Some(folder)) {
        bail!("the files to drag aren't all in one folder");
    }
    let folder_id = Pidl::parse(folder)?;
    let items = paths
        .iter()
        .map(|path| Pidl::parse(path))
        .collect::<Result<Vec<_>>>()?;
    let children = children(&items);
    // SAFETY: `folder_id` is the folder's full ID and `children` the items' IDs in it, which
    // outlive the call; the data object copies them. COM is set up on this thread.
    let inner: IDataObject =
        unsafe { SHCreateDataObject(Some(folder_id.as_ptr()), Some(&children), None) }
            .context("unable to offer the files")?;
    // Programs that read only paths, as many do, find them there too.
    if !offers(&inner, CF_HDROP.0) {
        set_block(&inner, CF_HDROP.0, &file_list(paths)?)?;
    }
    let outgoing = Outgoing {
        inner,
        operation: operation.clone(),
    };
    Ok(outgoing.into())
}

/// Has the shell show `picture` under the pointer as the files of `data` are dragged, with
/// words saying what a drop does below it, where a drop target says them.
fn show_picture(data: &IDataObject, picture: &RgbaImage) -> Result<()> {
    // SAFETY: makes the shell's drag-and-drop helper, in this process.
    let helper: IDragSourceHelper =
        unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }?;
    if let Ok(helper) = helper.cast::<IDragSourceHelper2>() {
        // SAFETY: a flag the helper reads before it's given the picture.
        let _ = unsafe { helper.SetFlags(DSH_ALLOWDROPDESCRIPTIONTEXT.0 as u32) };
    }
    let (width, height) = picture.dimensions();
    let bitmap = bitmap_of(picture)?;
    let image = SHDRAGIMAGE {
        sizeDragImage: SIZE {
            cx: width as i32,
            cy: height as i32,
        },
        // The pointer is at the photo's middle, a little low, as in Explorer.
        ptOffset: POINT {
            x: (width / 2) as i32,
            y: (height * 3 / 4) as i32,
        },
        hbmpDragImage: bitmap,
        // No color is see-through: the bitmap has its own transparency.
        crColorKey: COLORREF(0xFFFF_FFFF),
    };
    // SAFETY: `image` describes `bitmap`, which the helper owns once it has taken it, and `data`
    // is the drag's data object, where it keeps the picture.
    if let Err(error) = unsafe { helper.InitializeFromBitmap(&image, data) } {
        // SAFETY: the helper didn't take the bitmap, which nothing else uses.
        let _ = unsafe { DeleteObject(bitmap.into()) };
        return Err(error.into());
    }
    Ok(())
}

/// A bitmap of `picture`, as the shell takes one for a drag: 32 bits a pixel, top down, its
/// colors straight, as [`bgra`] has them.
fn bitmap_of(picture: &RgbaImage) -> Result<HBITMAP> {
    let (width, height) = picture.dimensions();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // Top down.
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = ptr::null_mut();
    // SAFETY: `info` describes a 32-bit top-down bitmap of the picture's size, for no device;
    // `bits` takes where its pixels are.
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }
        .context("unable to make the drag's picture")?;
    if bits.is_null() {
        // SAFETY: the bitmap was just made, and nothing uses it.
        let _ = unsafe { DeleteObject(bitmap.into()) };
        bail!("unable to make the drag's picture");
    }
    // The bitmap's size, not the picture's buffer's, which can be longer than its pixels.
    let length = width as usize * height as usize * 4;
    // SAFETY: a top-down 32-bit bitmap of this size has `length` bytes, 4 a pixel, at `bits`,
    // which nothing else uses until it's handed over.
    let pixels = unsafe { slice::from_raw_parts_mut(bits.cast::<u8>(), length) };
    for (out, pixel) in pixels.chunks_exact_mut(4).zip(picture.pixels()) {
        out.copy_from_slice(&bgra(*pixel));
    }
    Ok(bitmap)
}

/// A pixel as the drag's bitmap has it: blue, green, red and alpha, its colours straight.
/// `InitializeFromBitmap` multiplies them by their opacity itself: premultiplied, those partly
/// seen through would be darkened twice.
fn bgra(pixel: image::Rgba<u8>) -> [u8; 4] {
    let [red, green, blue, alpha] = pixel.0;
    [blue, green, red, alpha]
}

/// Puts the app's drop target on `window`, in place of GPUI's.
pub(super) fn register(window: isize, handler: Box<dyn DropHandler>) -> Result<()> {
    let window = HWND(window as *mut c_void);
    // SAFETY: makes the shell's drag-and-drop helper, in this process. Without it there's no
    // picture over the window, but drops work.
    let helper: Option<IDropTargetHelper> =
        unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
    let target: IDropTarget = Target {
        window,
        helper,
        handler,
        current: RefCell::new(None),
    }
    .into();
    // SAFETY: the window is this thread's, and OLE is set up on it. A window has one drop target,
    // so GPUI's goes first; it may have none. Ours stays, OLE keeping it, until GPUI revokes it as
    // the window goes.
    unsafe {
        let _ = RevokeDragDrop(window);
        RegisterDragDrop(window, &target)
    }
    .context("unable to take files dropped on the window")
}

/// The app's drop target on its window.
#[implement(IDropTarget)]
struct Target {
    window: HWND,
    /// Draws the drag's picture over the window.
    helper: Option<IDropTargetHelper>,
    handler: Box<dyn DropHandler>,
    /// The drag over the window now.
    current: RefCell<Option<Current>>,
}

/// A drag over the window.
struct Current {
    data: IDataObject,
    /// The files and folders dragged; none when it holds none, as with text.
    paths: Rc<Vec<PathBuf>>,
    /// What the drag's picture was last told to say.
    said: Option<Description>,
}

impl Target_Impl {
    /// Asks the app what a drop at `point` would do, or with `dropped`, has it take the files,
    /// and gives OLE, through `effect`, the effect the app chose. Returns it.
    fn ask(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
        entered: bool,
        dropped: bool,
    ) -> Option<Effect> {
        // SAFETY: OLE gives the effects the source allows there, and takes the one chosen.
        let allowed = unsafe { *effect }.0;
        let paths = self
            .current
            .borrow()
            .as_ref()
            .map(|current| current.paths.clone())
            .unwrap_or_default();
        let answer = if paths.is_empty() {
            Answer::none()
        } else {
            let (x, y) = self.in_window(point);
            let drag = Drag {
                paths: &paths,
                keys: keys_of(keys),
                allowed,
                x,
                y,
                entered,
            };
            if dropped {
                self.handler.dropped(&drag)
            } else {
                self.handler.over(&drag)
            }
        };
        let chosen = answer
            .effect
            .map_or(DROPEFFECT_NONE, |effect| DROPEFFECT(effect.bit()));
        // SAFETY: as above.
        unsafe { *effect = chosen };
        if let Some(current) = self.current.borrow_mut().as_mut()
            && current.said.as_ref() != Some(&answer.description)
        {
            describe(&current.data, &answer.description);
            current.said = Some(answer.description);
        }
        answer.effect
    }

    /// Where `point`, on the screen, is in the window, in its own pixels.
    fn in_window(&self, point: &POINTL) -> (i32, i32) {
        let mut inside = POINT {
            x: point.x,
            y: point.y,
        };
        // SAFETY: converts a point on the screen to one in the window, this thread's.
        let _ = unsafe { ScreenToClient(self.window, &mut inside) };
        (inside.x, inside.y)
    }
}

#[allow(non_snake_case)] // The names are COM's.
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let data = data.ok()?.clone();
        let paths = files_in(&data).unwrap_or_default();
        *self.current.borrow_mut() = Some(Current {
            data: data.clone(),
            paths: Rc::new(paths),
            said: None,
        });
        let chosen = self.ask(keys, point, effect, true, false);
        if let Some(helper) = &self.helper {
            // SAFETY: the helper draws the picture `data` holds over the window, this thread's.
            let _ = unsafe {
                helper.DragEnter(self.window, &data, &on_screen(point), effect_of(chosen))
            };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let chosen = self.ask(keys, point, effect, false, false);
        if let Some(helper) = &self.helper {
            // SAFETY: as in `DragEnter`.
            let _ = unsafe { helper.DragOver(&on_screen(point), effect_of(chosen)) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows_core::Result<()> {
        if let Some(current) = self.current.borrow_mut().take() {
            // The picture says what the next window it's over says, or nothing.
            clear_description(&current.data);
        }
        self.handler.leave();
        if let Some(helper) = &self.helper {
            // SAFETY: as in `DragEnter`.
            let _ = unsafe { helper.DragLeave() };
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let data = data.ok()?.clone();
        let chosen = self.ask(keys, point, effect, false, true);
        // The app moves the files itself, as Explorer does: the program they come from is told
        // it has nothing to remove. A copy is said to be one.
        let (told, performed) = match chosen {
            Some(Effect::Move) => (DROPEFFECT_NONE, DROPEFFECT_NONE),
            Some(Effect::Copy) => (DROPEFFECT_COPY, DROPEFFECT_COPY),
            None => (DROPEFFECT_NONE, DROPEFFECT_NONE),
        };
        // SAFETY: as in `ask`.
        unsafe { *effect = told };
        if let Some(chosen) = chosen {
            let _ = set_dword(&data, registered(CFSTR_PERFORMEDDROPEFFECT), performed.0);
            let logical = registered(CFSTR_LOGICALPERFORMEDDROPEFFECT);
            let _ = set_dword(&data, logical, chosen.bit());
        }
        self.current.borrow_mut().take();
        if let Some(helper) = &self.helper {
            // SAFETY: as in `DragEnter`.
            let _ = unsafe { helper.Drop(&data, &on_screen(point), effect_of(chosen)) };
        }
        Ok(())
    }
}

/// The keys a drop target is given, as the app has them.
fn keys_of(keys: MODIFIERKEYS_FLAGS) -> Keys {
    Keys {
        control: keys.0 & MK_CONTROL.0 != 0,
        shift: keys.0 & MK_SHIFT.0 != 0,
        alt: keys.0 & MK_ALT != 0,
    }
}

fn effect_of(effect: Option<Effect>) -> DROPEFFECT {
    effect.map_or(DROPEFFECT_NONE, |effect| DROPEFFECT(effect.bit()))
}

fn on_screen(point: &POINTL) -> POINT {
    POINT {
        x: point.x,
        y: point.y,
    }
}

/// The files and folders `data` holds, by their paths, if it holds any.
fn files_in(data: &IDataObject) -> Option<Vec<PathBuf>> {
    let list = block(data, CF_HDROP.0)?;
    paths_in(&list).ok()
}

/// Tells the drag's picture what a drop does, in words, as Explorer does.
fn describe(data: &IDataObject, description: &Description) {
    // The struct is packed, so its strings are made apart and copied in whole.
    let value = DROPDESCRIPTION {
        r#type: match description.effect {
            Some(Effect::Move) => DROPIMAGE_MOVE,
            Some(Effect::Copy) => DROPIMAGE_COPY,
            None => DROPIMAGE_NONE,
        },
        szMessage: text_of(&description.message),
        szInsert: text_of(&description.insert),
    };
    let _ = set_value(data, registered(CFSTR_DROPDESCRIPTION), &value);
}

/// Has the drag's picture say what it would without the app's words.
fn clear_description(data: &IDataObject) {
    let value = DROPDESCRIPTION {
        r#type: DROPIMAGE_INVALID,
        ..Default::default()
    };
    let _ = set_value(data, registered(CFSTR_DROPDESCRIPTION), &value);
}

/// `text` as a drop description's NUL-terminated UTF-16 string, cut short to fit.
fn text_of(text: &str) -> [u16; 260] {
    let mut field = [0; 260];
    for (slot, unit) in field.iter_mut().zip(text.encode_utf16().take(259)) {
        *slot = unit;
    }
    field
}

/// The number Windows gives the registered format `name`.
fn registered(name: PCWSTR) -> u16 {
    // SAFETY: `name` is a static NUL-terminated string.
    let format = unsafe { RegisterClipboardFormatW(name) };
    // Registered formats are from 0xC000 up; 0 is none, which nothing holds.
    u16::try_from(format).unwrap_or(0)
}

/// How a format is asked for: in a block of memory.
fn format_of(format: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

/// Whether `data` holds `format` as a block of memory.
fn offers(data: &IDataObject, format: u16) -> bool {
    // SAFETY: asks without taking anything.
    let answer = unsafe { data.QueryGetData(&format_of(format)) };
    answer == S_OK
}

/// A copy of what `data` holds as `format`, a block of memory, if it holds it. It can be
/// longer than what was put there.
fn block(data: &IDataObject, format: u16) -> Option<Vec<u8>> {
    // SAFETY: asks for the format as a block of memory, which comes in a medium this frees.
    let mut medium = unsafe { data.GetData(&format_of(format)) }.ok()?;
    let bytes = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
        // SAFETY: the medium holds a block of memory, as asked.
        let handle = unsafe { medium.u.hGlobal };
        read_global(handle)
    } else {
        None
    };
    // SAFETY: the medium came from GetData, and nothing uses it after this.
    unsafe { ReleaseStgMedium(&mut medium) };
    bytes
}

/// What the block of memory `handle` holds.
fn read_global(handle: HGLOBAL) -> Option<Vec<u8>> {
    // SAFETY: `handle` is a block of movable memory, locked here and unlocked below.
    let address = unsafe { GlobalLock(handle) };
    if address.is_null() {
        return None;
    }
    // SAFETY: the block is locked at `address` and is as long as its size says.
    let bytes = unsafe { slice::from_raw_parts(address.cast::<u8>(), GlobalSize(handle)) }.to_vec();
    // SAFETY: locked once, above.
    let _ = unsafe { GlobalUnlock(handle) };
    Some(bytes)
}

/// The number `data` holds as `format`, as a drop target puts its effects there.
fn dword(data: &IDataObject, format: u16) -> Option<u32> {
    let bytes = block(data, format)?;
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
}

fn set_dword(data: &IDataObject, format: u16, value: u32) -> Result<()> {
    set_block(data, format, &value.to_le_bytes())
}

/// Puts `value`, a plain C struct, in `data` as `format`.
fn set_value<T: Copy>(data: &IDataObject, format: u16, value: &T) -> Result<()> {
    // SAFETY: `value` is a plain C struct of no references, as `DROPDESCRIPTION` is, whose bytes
    // are read as they are.
    let bytes = unsafe { slice::from_raw_parts(ptr::from_ref(value).cast::<u8>(), size_of::<T>()) };
    set_block(data, format, bytes)
}

/// Puts `bytes` in `data` as `format`, in a block of memory, which `data` owns once it has it.
fn set_block(data: &IDataObject, format: u16, bytes: &[u8]) -> Result<()> {
    let block = Global::copy_of(bytes)?;
    let medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: block.0 },
        pUnkForRelease: ManuallyDrop::new(None),
    };
    // SAFETY: the medium holds a block of movable memory, unlocked. Given with `release`, the
    // data object frees it once it has taken it; refused, it's still the app's to free.
    unsafe { data.SetData(&format_of(format), &medium, true) }
        .context("the program the files come from didn't take it")?;
    mem::forget(block);
    Ok(())
}

/// A block of movable memory, freed when dropped unless it's been handed over.
struct Global(HGLOBAL);

impl Global {
    fn copy_of(bytes: &[u8]) -> Result<Self> {
        // SAFETY: GlobalAlloc takes any size, and fails with no block.
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }
            .context("not enough memory for the drag")?;
        let block = Self(handle);
        // SAFETY: the block is new, locked here and unlocked below.
        let address = unsafe { GlobalLock(handle) };
        if address.is_null() {
            bail!("not enough memory for the drag");
        }
        // SAFETY: the block holds at least `bytes.len()` bytes at `address`, and nothing else
        // uses it.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), address.cast::<u8>(), bytes.len()) };
        // SAFETY: locked once, above.
        let _ = unsafe { GlobalUnlock(handle) };
        Ok(block)
    }
}

impl Drop for Global {
    fn drop(&mut self) {
        // SAFETY: the block is still the app's, unlocked, and nothing uses it after this.
        let _ = unsafe { GlobalFree(Some(self.0)) };
    }
}

#[cfg(test)]
mod tests {
    //! What's tried here needs no mouse and shows no window: the data object a drag offers, and
    //! the drop target, called as OLE calls it.

    use std::cell::RefCell;
    use std::fs;

    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::Win32::System::SystemServices::MK_LBUTTON;

    use super::*;

    /// OLE on the test's thread, as GPUI sets it up on the UI thread.
    struct Ole;

    impl Ole {
        fn new() -> Self {
            // SAFETY: sets up OLE on this thread, which ends it when dropped.
            unsafe { OleInitialize(None) }.unwrap();
            Self
        }
    }

    impl Drop for Ole {
        fn drop(&mut self) {
            // SAFETY: OLE was set up on this thread, in `Ole::new`.
            unsafe { OleUninitialize() };
        }
    }

    fn files() -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let paths = vec![
            dir.path().join("DSC00001.ARW"),
            dir.path().join("DSC00001.HIF"),
            dir.path().join("Trip"),
        ];
        fs::write(&paths[0], "a").unwrap();
        fs::write(&paths[1], "b").unwrap();
        fs::create_dir(&paths[2]).unwrap();
        (dir, paths)
    }

    #[test]
    fn a_drag_offers_the_files_by_their_paths_and_waits_for_a_program_done_in_the_background() {
        let _ole = Ole::new();
        let (_dir, paths) = files();
        let operation = Rc::new(RefCell::new(Operation {
            async_mode: true,
            ..Operation::default()
        }));

        let data = outgoing(&paths, &operation).unwrap();

        assert_eq!(files_in(&data).unwrap(), paths);
        let capability: IDataObjectAsyncCapability = data.cast().unwrap();
        // SAFETY: asks and tells the data object, on this thread, as Explorer would.
        unsafe {
            assert!(capability.GetAsyncMode().unwrap().as_bool());
            capability.StartOperation(None).unwrap();
            assert!(capability.InOperation().unwrap().as_bool());
        }
        let told = std::sync::Arc::new(std::sync::Mutex::new(None));
        let heard = told.clone();
        let end = DragEnd {
            originals_kept: false,
        };
        operation.borrow_mut().waiting =
            Some((Box::new(move |end| *heard.lock().unwrap() = Some(end)), end));
        // SAFETY: as above.
        unsafe { capability.EndOperation(S_OK, None, DROPEFFECT_MOVE.0) }.unwrap();
        assert_eq!(*told.lock().unwrap(), Some(Ok(end)));
        assert!(
            outgoing(
                &[PathBuf::from(r"C:\a"), PathBuf::from(r"D:\b")],
                &operation
            )
            .is_err()
        );
    }

    #[test]
    fn makes_the_drag_picture_of_straight_colours() {
        let half_seen = image::Rgba([200, 100, 50, 128]);
        let picture = RgbaImage::from_pixel(3, 2, half_seen);

        let bitmap = bitmap_of(&picture).unwrap();

        // SAFETY: the bitmap was just made, and nothing else uses it.
        assert!(unsafe { DeleteObject(bitmap.into()) }.as_bool());
        // Not multiplied by the opacity, which the shell does itself.
        assert_eq!(bgra(half_seen), [50, 100, 200, 128]);
    }

    /// A drop handler that answers as the app would on the same drive, and remembers what it
    /// was asked.
    #[derive(Default)]
    struct Handler {
        asked: Rc<RefCell<Vec<String>>>,
    }

    impl DropHandler for Handler {
        fn over(&self, drag: &Drag<'_>) -> Answer {
            self.asked.borrow_mut().push(format!(
                "over {} {:?} {} {}",
                drag.paths.len(),
                drag.keys,
                drag.allowed,
                drag.entered
            ));
            answer(drag)
        }

        fn leave(&self) {
            self.asked.borrow_mut().push("leave".to_owned());
        }

        fn dropped(&self, drag: &Drag<'_>) -> Answer {
            self.asked
                .borrow_mut()
                .push(format!("dropped {}", drag.paths.len()));
            answer(drag)
        }
    }

    fn answer(drag: &Drag<'_>) -> Answer {
        let effect = if drag.keys.control {
            Effect::Copy
        } else {
            Effect::Move
        };
        Answer {
            effect: Some(effect),
            description: super::super::Verdict::Go(effect).description("Selects"),
        }
    }

    #[test]
    fn the_drop_target_asks_the_app_and_says_a_move_is_its_own() {
        let _ole = Ole::new();
        let (_dir, paths) = files();
        let operation = Rc::default();
        let data = outgoing(&paths, &operation).unwrap();
        let handler = Handler::default();
        let asked = handler.asked.clone();
        let target: IDropTarget = Target {
            window: HWND(ptr::null_mut()),
            helper: None,
            handler: Box::new(handler),
            current: RefCell::new(None),
        }
        .into();
        let point = POINTL { x: 10, y: 20 };
        let allowed = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;

        let mut effect = allowed;
        // SAFETY: calls the drop target as OLE does, on this thread.
        unsafe { target.DragEnter(&data, MK_LBUTTON, point, &mut effect) }.unwrap();
        assert_eq!(effect, DROPEFFECT_MOVE);
        let description = block(&data, registered(CFSTR_DROPDESCRIPTION)).unwrap();
        let said = String::from_utf16_lossy(
            &description[4..4 + 2 * 10]
                .chunks_exact(2)
                .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
                .collect::<Vec<_>>(),
        );
        assert_eq!(said, "Move to %1");

        let mut effect = allowed;
        // SAFETY: as above.
        unsafe { target.DragOver(MK_LBUTTON | MK_CONTROL, point, &mut effect) }.unwrap();
        assert_eq!(effect, DROPEFFECT_COPY);

        let mut effect = allowed;
        // SAFETY: as above.
        unsafe { target.Drop(&data, MK_LBUTTON, point, &mut effect) }.unwrap();
        // The app moves them: the program they come from is told it has nothing to remove.
        assert_eq!(effect, DROPEFFECT_NONE);
        assert_eq!(dword(&data, registered(CFSTR_PERFORMEDDROPEFFECT)), Some(0));
        assert_eq!(
            dword(&data, registered(CFSTR_LOGICALPERFORMEDDROPEFFECT)),
            Some(MOVE)
        );
        assert_eq!(
            *asked.borrow(),
            [
                format!("over 3 {:?} 7 true", Keys::default()),
                format!(
                    "over 3 {:?} 7 false",
                    Keys {
                        control: true,
                        ..Keys::default()
                    }
                ),
                "dropped 3".to_owned(),
            ]
        );
    }
}
