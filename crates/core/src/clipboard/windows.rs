//! The clipboard on Windows.
//!
//! Each picture is copied into a block of memory before the clipboard is opened, so other
//! programs wait on it as briefly as possible. Once the clipboard takes a block, the system owns
//! it, and frees it when the clipboard is next emptied.

use std::io;
use std::iter;
use std::marker::PhantomData;
use std::mem;
use std::ptr;
use std::thread;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GlobalFree, HGLOBAL};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_DIB;

/// How many times to try opening the clipboard, which another program can have open for a
/// moment, as a clipboard manager does after every copy.
const TRIES: u32 = 10;

/// How long to wait between tries.
const RETRY_DELAY: Duration = Duration::from_millis(20);

/// Puts `dib` on the clipboard as `CF_DIB`, and `png`, if there's one, as the registered "PNG"
/// format, in place of what's there.
pub(super) fn put(dib: &[u8], png: Option<&[u8]>) -> Result<()> {
    let png = match png {
        Some(png) => Some((png_format()?, Block::copy_of(png)?)),
        None => None,
    };
    let dib = Block::copy_of(dib)?;
    let _open = Open::new()?;
    // SAFETY: the clipboard is open on this thread.
    if unsafe { EmptyClipboard() } == 0 {
        return Err(io::Error::last_os_error()).context("unable to empty the clipboard");
    }
    // The richer format goes first: a program that takes the first format it knows then keeps
    // the transparency.
    if let Some((format, png)) = png {
        png.hand_over(format)?;
    }
    dib.hand_over(u32::from(CF_DIB))
}

/// The registered format programs read a PNG from, found by the name they all use.
fn png_format() -> Result<u32> {
    let name: Vec<u16> = "PNG".encode_utf16().chain(iter::once(0)).collect();
    // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
    let format = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    if format == 0 {
        return Err(io::Error::last_os_error())
            .context("unable to register the clipboard's PNG format");
    }
    Ok(format)
}

/// The clipboard, open on this thread until dropped.
struct Open {
    /// The thread that opened the clipboard has to close it, so the guard can't leave it.
    _thread: PhantomData<*const ()>,
}

impl Open {
    /// Opens the clipboard, trying again while another program has it open.
    fn new() -> Result<Self> {
        let mut tries = 1;
        loop {
            // SAFETY: without a window, the clipboard opens for this thread. The guard returned
            // closes it on this thread, which it can't leave.
            if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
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
            thread::sleep(RETRY_DELAY);
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard, in `Open::new`.
        unsafe { CloseClipboard() };
    }
}

/// A block of movable memory for the clipboard, freed when dropped unless the clipboard took it.
struct Block(HGLOBAL);

impl Block {
    /// A block holding a copy of `bytes`.
    fn copy_of(bytes: &[u8]) -> Result<Self> {
        // SAFETY: GlobalAlloc takes any size, and gives a null handle when it fails.
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error()).context("not enough memory for the clipboard");
        }
        let block = Self(handle);
        // SAFETY: `handle` is the block just made. Locking it gives its address until it's
        // unlocked, or null, as for a block of no bytes.
        let address = unsafe { GlobalLock(handle) }.cast::<u8>();
        if address.is_null() {
            return Err(io::Error::last_os_error())
                .context("unable to use memory for the clipboard");
        }
        // SAFETY: the block is locked at `address` and holds at least `bytes.len()` bytes. It's
        // new memory, so it doesn't overlap `bytes`.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), address, bytes.len()) };
        // SAFETY: the block was locked once, above. Unlocked, it gives 0 without an error, so
        // the result says nothing worth checking.
        unsafe { GlobalUnlock(handle) };
        Ok(block)
    }

    /// Gives the block to the clipboard as `format`. The system owns it from then on; a block
    /// the clipboard refuses is freed.
    fn hand_over(self, format: u32) -> Result<()> {
        // SAFETY: the clipboard is open on this thread, which emptied it, so it takes data. The
        // block is unlocked, as SetClipboardData wants it.
        let taken = unsafe { SetClipboardData(format, self.0) };
        if taken.is_null() {
            return Err(io::Error::last_os_error())
                .context("unable to put the picture on the clipboard");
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

#[cfg(test)]
mod tests {
    use std::slice;

    use image::{Rgba, RgbaImage};
    use windows_sys::Win32::System::DataExchange::{GetClipboardData, IsClipboardFormatAvailable};
    use windows_sys::Win32::System::Memory::GlobalSize;

    use super::*;
    use crate::clipboard::{self, from_pixels};

    /// Whether the clipboard holds `format`.
    fn holds(format: u32) -> bool {
        // SAFETY: asks about the clipboard without opening it.
        unsafe { IsClipboardFormatAvailable(format) != 0 }
    }

    /// What the clipboard holds as `format`. That can be longer than what was put there, as a
    /// block can be larger than asked for.
    fn read(format: u32) -> Vec<u8> {
        let _open = Open::new().unwrap();
        // SAFETY: the clipboard is open on this thread. The handle it gives is the clipboard's,
        // and stays valid until the clipboard is closed.
        let handle = unsafe { GetClipboardData(format) };
        assert!(!handle.is_null(), "{}", io::Error::last_os_error());
        // SAFETY: `handle` is the clipboard's block, as above.
        let len = unsafe { GlobalSize(handle) };
        // SAFETY: as above. Locking it gives its address until it's unlocked.
        let address = unsafe { GlobalLock(handle) }.cast::<u8>();
        assert!(!address.is_null(), "{}", io::Error::last_os_error());
        // SAFETY: the block is locked at `address`, and is `len` bytes long.
        let bytes = unsafe { slice::from_raw_parts(address, len) }.to_vec();
        // SAFETY: the block was locked once, above.
        unsafe { GlobalUnlock(handle) };
        bytes
    }

    /// Run on its own, as it replaces what's on the clipboard:
    /// `cargo test -p imangoe-core puts_pictures_on_the_clipboard -- --ignored`.
    #[test]
    #[ignore = "replaces what's on the clipboard"]
    fn puts_pictures_on_the_clipboard() {
        let mut image = RgbaImage::from_pixel(3, 2, Rgba([220, 20, 20, 255]));
        image.put_pixel(1, 1, Rgba([20, 20, 220, 128]));
        let clear = from_pixels(image.clone(), "clear.png".to_owned()).unwrap();
        image.put_pixel(1, 1, Rgba([20, 20, 220, 255]));
        let opaque = from_pixels(image, "opaque.png".to_owned()).unwrap();
        let (dib, png) = (u32::from(CF_DIB), png_format().unwrap());

        clipboard::put(&clear).unwrap();
        assert!(holds(dib) && holds(png));
        assert!(read(dib).starts_with(&clear.dib));
        assert!(read(png).starts_with(clear.png.as_deref().unwrap()));

        // A picture without transparency takes the place of both, as a DIB alone.
        clipboard::put(&opaque).unwrap();
        assert!(holds(dib) && !holds(png));
        assert!(read(dib).starts_with(&opaque.dib));
    }
}
