//! The colors of a window's title bar, which Windows draws, so the app's can follow its theme
//! rather than Windows' own light or dark mode.

use anyhow::Result;

#[cfg(windows)]
mod windows;

/// A color, as its levels of red, green and blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Rgb {
    /// The color as Windows takes one, a `COLORREF`: `0x00BBGGRR`.
    pub fn colorref(self) -> u32 {
        u32::from(self.red) | u32::from(self.green) << 8 | u32::from(self.blue) << 16
    }
}

/// How a window's title bar looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TitleBar {
    /// Whether it's dark, which Windows draws the minimize, maximize and close buttons for.
    pub dark: bool,
    /// The bar's color.
    pub background: Rgb,
    /// The title's color.
    pub text: Rgb,
    /// The color of the line around the window.
    pub border: Rgb,
}

/// Colors the title bar of the window whose handle is `window`. Windows 10 takes only whether
/// it's dark and keeps its own colors, which only Windows 11 lets an app set; that isn't an
/// error. It fails if Windows doesn't take whether it's dark either, as an early Windows 10
/// doesn't. Elsewhere than on Windows, which has no such title bar, it does nothing.
pub fn color(window: isize, title_bar: TitleBar) -> Result<()> {
    #[cfg(windows)]
    {
        windows::color(window, title_bar)
    }
    #[cfg(not(windows))]
    {
        let _ = (window, title_bar);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_goes_to_windows_with_its_red_lowest() {
        let one_dark = Rgb {
            red: 0x28,
            green: 0x2c,
            blue: 0x34,
        };
        assert_eq!(one_dark.colorref(), 0x0034_2c28);
        let white = Rgb {
            red: 0xff,
            green: 0xff,
            blue: 0xff,
        };
        // Never Windows' own "the default color" or "no color", which are above it.
        assert_eq!(white.colorref(), 0x00ff_ffff);
    }
}
