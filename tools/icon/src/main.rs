//! Draws imangoe's icon, `crates/app/resources/imangoe.svg`, at each size Windows shows it, into
//! `imangoe.ico` beside it, which the app's build script puts in the executable, and at each size
//! the installer's wizard shows it in the top corner of its pages, into PNGs in `setup` beside
//! it. Run it with `just icon` after changing the SVG: the tests below fail until then.
//!
//! Each size is drawn from the SVG, not shrunk from a larger picture, so its edges are as sharp as
//! that size allows. The ICO's pictures below 256 pixels are 32-bit bitmaps, which everything that
//! reads an ICO takes, and the 256-pixel one a PNG, as in Windows' own icons. The wizard's are PNGs
//! with what's around the drawing transparent, so they're on the wizard's own color, light or
//! dark.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg;

/// The sizes Windows shows an app's icon at, in pixels, as Microsoft lists them for 100% to 400%
/// scale: title bars and context menus take 16 to 64, the taskbar and the Start menu's list 24 to
/// 96, and the pins in Start 32 to 256. Windows takes the size it's after, or shrinks the next one
/// up.
const SIDES: [u32; 14] = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 256];

/// The side of the picture kept as a PNG, the largest an ICO can have.
const PNG_SIDE: u32 = 256;

/// The sides of the square the installer's wizard shows a picture in, at the top corner of its
/// pages, in pixels, as Inno Setup lists them for its `WizardSmallImageFile` at 100% to 250% scale
/// with its default fonts. It takes the picture nearest the size it's after.
const WIZARD_SMALL_SIDES: [u32; 7] = [58, 77, 97, 116, 124, 143, 159];

fn main() -> Result<()> {
    let resources = resources();
    let svg = resources.join("imangoe.svg");
    let ico = resources.join("imangoe.ico");
    let drawing =
        fs::read_to_string(&svg).with_context(|| format!("unable to read {}", svg.display()))?;
    let tree = drawing_of(&drawing).with_context(|| format!("unable to read {}", svg.display()))?;
    let icon = icon(&tree).with_context(|| format!("unable to draw {}", svg.display()))?;
    fs::write(&ico, icon).with_context(|| format!("unable to write {}", ico.display()))?;
    println!(
        "Drew {} at {} sizes into {}",
        svg.display(),
        SIDES.len(),
        ico.display()
    );
    let setup = resources.join("setup");
    fs::create_dir_all(&setup).with_context(|| format!("unable to create {}", setup.display()))?;
    for side in WIZARD_SMALL_SIDES {
        let png = setup.join(wizard_small_name(side));
        let drawn =
            draw(&tree, side).with_context(|| format!("unable to draw {}", png.display()))?;
        let picture = drawn
            .encode_png()
            .with_context(|| format!("unable to encode {}", png.display()))?;
        fs::write(&png, picture).with_context(|| format!("unable to write {}", png.display()))?;
    }
    println!(
        "Drew it at {} sizes into {} for the installer's wizard",
        WIZARD_SMALL_SIDES.len(),
        setup.display()
    );
    Ok(())
}

/// The app's resources, where the SVG is and the ICO goes.
fn resources() -> PathBuf {
    // This package is `tools/icon` in the workspace.
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2);
    let workspace = workspace.expect("the icon tool is two folders down the workspace");
    workspace.join("crates").join("app").join("resources")
}

/// The name of the wizard's picture for the top corner of its pages, `side` pixels square, in
/// `setup`.
fn wizard_small_name(side: u32) -> String {
    format!("wizard-small-{side}.png")
}

/// The drawing an SVG makes, which has to be square.
fn drawing_of(svg: &str) -> Result<usvg::Tree> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default())?;
    let size = tree.size();
    ensure!(size.width() == size.height(), "the drawing isn't square");
    Ok(tree)
}

/// An ICO of a drawing, with a picture of it at each of `SIDES`.
fn icon(tree: &usvg::Tree) -> Result<Vec<u8>> {
    let pictures = SIDES
        .iter()
        .map(|&side| {
            let drawn = draw(tree, side)?;
            let picture = if side == PNG_SIDE {
                drawn.encode_png()?
            } else {
                bitmap(&drawn)
            };
            Ok((side, picture))
        })
        .collect::<Result<Vec<_>>>()?;
    ico(&pictures)
}

/// A drawing at `side` pixels square, its colors premultiplied by their alpha.
fn draw(tree: &usvg::Tree, side: u32) -> Result<Pixmap> {
    let mut pixmap = Pixmap::new(side, side).context("a picture of no size")?;
    let size = tree.size();
    let scale = Transform::from_scale(side as f32 / size.width(), side as f32 / size.height());
    resvg::render(tree, scale, &mut pixmap.as_mut());
    Ok(pixmap)
}

/// An ICO of pictures, each with its side: a header, an entry for each picture saying how large
/// it is and where, then the pictures.
fn ico(pictures: &[(u32, Vec<u8>)]) -> Result<Vec<u8>> {
    const HEADER: usize = 6;
    const ENTRY: usize = 16;
    let mut ico = Vec::new();
    ico.extend(0u16.to_le_bytes()); // Reserved.
    ico.extend(1u16.to_le_bytes()); // An icon, not a cursor.
    ico.extend(u16::try_from(pictures.len())?.to_le_bytes());
    let mut at = HEADER + ENTRY * pictures.len();
    for (side, picture) in pictures {
        ensure!(
            (1..=256).contains(side),
            "an ICO's pictures are 1 to 256 pixels across"
        );
        // 256 is kept as 0.
        let side = if *side == 256 { 0 } else { *side as u8 };
        ico.extend([side, side, 0, 0]); // Width, height, no palette, reserved.
        ico.extend(1u16.to_le_bytes()); // Color planes.
        ico.extend(32u16.to_le_bytes()); // Bits per pixel.
        ico.extend(u32::try_from(picture.len())?.to_le_bytes());
        ico.extend(u32::try_from(at)?.to_le_bytes());
        at += picture.len();
    }
    for (_, picture) in pictures {
        ico.extend(picture);
    }
    Ok(ico)
}

/// A picture as an ICO keeps a bitmap: a `BITMAPINFOHEADER` saying it's twice as high as it is,
/// for the colors and a mask, then the colors as BGRA, not premultiplied by their alpha, from the
/// bottom row up, then the mask, a bit for each pixel, set where the picture is wholly
/// transparent, from the bottom row up, each row padded to 4 bytes. The mask is for drawing
/// without alpha, which keeps what's behind where the mask is set and XORs the colors into it: a
/// wholly transparent pixel's are black, which leave it as it is.
fn bitmap(pixmap: &Pixmap) -> Vec<u8> {
    let (width, height) = (pixmap.width() as usize, pixmap.height() as usize);
    let mask_row = width.div_ceil(32) * 4;
    let size = (4 * width + mask_row) * height;
    let rows: Vec<_> = pixmap.pixels().chunks(width).rev().collect();
    let mut bitmap = Vec::with_capacity(40 + size);
    bitmap.extend(40u32.to_le_bytes()); // The header's size.
    bitmap.extend((width as u32).to_le_bytes());
    bitmap.extend((2 * height as u32).to_le_bytes());
    bitmap.extend(1u16.to_le_bytes()); // Color planes.
    bitmap.extend(32u16.to_le_bytes()); // Bits per pixel.
    bitmap.extend(0u32.to_le_bytes()); // `BI_RGB`, as it is.
    bitmap.extend((size as u32).to_le_bytes()); // The colors' and the mask's size.
    bitmap.extend([0; 16]); // No resolution and no palette.
    for row in &rows {
        for pixel in *row {
            let color = pixel.demultiply();
            bitmap.extend([color.blue(), color.green(), color.red(), color.alpha()]);
        }
    }
    for row in &rows {
        let mut mask = vec![0; mask_row];
        for (x, pixel) in row.iter().enumerate() {
            if pixel.alpha() == 0 {
                mask[x / 8] |= 0x80 >> (x % 8);
            }
        }
        bitmap.extend(mask);
    }
    bitmap
}

#[cfg(test)]
mod tests {
    use resvg::tiny_skia::{ColorU8, PremultipliedColorU8};

    use super::*;

    /// How far each premultiplied channel of the ICO's pictures and the wizard's may be from the
    /// drawing's: a level for the alpha taken out of the colors and put back, and one for the
    /// sines and cosines of the drawing's turns and arcs, which come from the system's C library
    /// and may round differently on Windows and Linux.
    const TOLERANCE: u8 = 2;

    #[test]
    fn the_ico_is_what_the_svg_draws() {
        let resources = resources();
        let tree = tree(&fs::read_to_string(resources.join("imangoe.svg")).unwrap());
        let pictures = pictures(&fs::read(resources.join("imangoe.ico")).unwrap());
        let sides: Vec<u32> = pictures.iter().map(|&(side, _)| side).collect();
        assert_eq!(
            sides, SIDES,
            "imangoe.ico has other sizes than it's drawn at: run `just icon`"
        );
        for (side, pixels) in pictures {
            let what = format!("imangoe.ico's {side}-pixel picture");
            assert_drawn(&what, &tree, side, &pixels);
        }
    }

    #[test]
    fn the_wizards_pictures_are_what_the_svg_draws() {
        let resources = resources();
        let tree = tree(&fs::read_to_string(resources.join("imangoe.svg")).unwrap());
        let setup = resources.join("setup");
        let mut kept: Vec<String> = fs::read_dir(&setup)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        let mut drawn: Vec<String> = WIZARD_SMALL_SIDES
            .iter()
            .map(|&side| wizard_small_name(side))
            .collect();
        kept.sort();
        drawn.sort();
        assert_eq!(
            kept, drawn,
            "setup has other pictures than the wizard's are drawn at: run `just icon`, and \
             delete those it doesn't draw"
        );
        for side in WIZARD_SMALL_SIDES {
            let name = wizard_small_name(side);
            let png = Pixmap::decode_png(&fs::read(setup.join(&name)).unwrap()).unwrap();
            assert_eq!([png.width(), png.height()], [side, side], "{name}");
            assert_drawn(&format!("setup/{name}"), &tree, side, png.pixels());
        }
    }

    /// Checks that `pixels`, of `what`, are the drawing's at `side` pixels square, each
    /// premultiplied channel within [`TOLERANCE`].
    fn assert_drawn(what: &str, tree: &usvg::Tree, side: u32, pixels: &[PremultipliedColorU8]) {
        let drawing = draw(tree, side).unwrap();
        assert_eq!(pixels.len(), drawing.pixels().len(), "{what}'s size");
        for (at, (kept, drawn)) in pixels.iter().zip(drawing.pixels()).enumerate() {
            let close = channels(*kept)
                .into_iter()
                .zip(channels(*drawn))
                .all(|(kept, drawn)| kept.abs_diff(drawn) <= TOLERANCE);
            let (x, y) = (at as u32 % side, at as u32 / side);
            assert!(
                close,
                "{what} has {kept:?} at ({x}, {y}), where imangoe.svg draws {drawn:?}: run \
                 `just icon`"
            );
        }
    }

    #[test]
    fn a_bitmap_has_its_rows_bottom_up_in_bgra_and_masks_what_is_transparent() {
        // Red in its top half, transparent in its bottom half.
        let tree = tree(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">
                <rect width="16" height="8" fill="#F00" shape-rendering="crispEdges"/>
            </svg>"##,
        );
        let mut expected = Vec::new();
        for field in [40u32, 16, 32] {
            expected.extend(field.to_le_bytes()); // Its size, its width and twice its height.
        }
        expected.extend([1, 0, 32, 0]); // A plane, of 32 bits.
        expected.extend(0u32.to_le_bytes());
        expected.extend((16 * 16 * 4 + 16 * 4u32).to_le_bytes());
        expected.extend([0; 16]);
        expected.extend([0; 8 * 16 * 4]);
        for _ in 0..8 * 16 {
            expected.extend([0, 0, 255, 255]);
        }
        // A row of 16 bits, padded to 32.
        for _ in 0..8 {
            expected.extend([0xFF, 0xFF, 0, 0]);
        }
        expected.extend([0; 8 * 4]);
        assert_eq!(bitmap(&draw(&tree, 16).unwrap()), expected);
    }

    fn tree(svg: &str) -> usvg::Tree {
        usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap()
    }

    fn channels(color: PremultipliedColorU8) -> [u8; 4] {
        [color.red(), color.green(), color.blue(), color.alpha()]
    }

    /// An ICO's pictures, each with its side and its pixels, premultiplied, from the top row
    /// down, read by the format's rules.
    fn pictures(ico: &[u8]) -> Vec<(u32, Vec<PremultipliedColorU8>)> {
        let u16_at = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
        let u32_at = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap());
        assert_eq!([u16_at(0), u16_at(2)], [0, 1], "an ICO starts with 0 and 1");
        (0..usize::from(u16_at(4)))
            .map(|index| {
                let entry = 6 + 16 * index;
                let side = match ico[entry] {
                    0 => 256,
                    side => u32::from(side),
                };
                assert_eq!(ico[entry + 1], ico[entry], "a picture that isn't square");
                assert_eq!(u16_at(entry + 6), 32, "a picture that isn't of 32 bits");
                let start = u32_at(entry + 12) as usize;
                let picture = &ico[start..start + u32_at(entry + 8) as usize];
                let pixels = if picture.starts_with(b"\x89PNG\r\n\x1a\n") {
                    let pixmap = Pixmap::decode_png(picture).unwrap();
                    assert_eq!([pixmap.width(), pixmap.height()], [side, side]);
                    pixmap.pixels().to_vec()
                } else {
                    bitmap_pixels(picture, side)
                };
                (side, pixels)
            })
            .collect()
    }

    /// The pixels of a picture an ICO keeps as a bitmap, premultiplied, from the top row down,
    /// once its header and its mask are checked.
    fn bitmap_pixels(bitmap: &[u8], side: u32) -> Vec<PremultipliedColorU8> {
        let u32_at = |at: usize| u32::from_le_bytes(bitmap[at..at + 4].try_into().unwrap());
        assert_eq!([u32_at(0), u32_at(4), u32_at(8)], [40, side, 2 * side]);
        assert_eq!(bitmap[12..16], [1, 0, 32, 0], "a plane, of 32 bits");
        assert_eq!(u32_at(16), 0, "a bitmap as it is");
        let side = side as usize;
        let mask_row = side.div_ceil(32) * 4;
        let (colors, mask) = bitmap[40..].split_at(4 * side * side);
        assert_eq!(mask.len(), mask_row * side);
        let rows = colors.chunks(4 * side).zip(mask.chunks(mask_row)).rev();
        rows.flat_map(|(colors, mask)| {
            colors.chunks(4).enumerate().map(|(x, bgra)| {
                let masked = mask[x / 8] & (0x80 >> (x % 8)) != 0;
                assert_eq!(masked, bgra[3] == 0, "the mask isn't what's transparent");
                ColorU8::from_rgba(bgra[2], bgra[1], bgra[0], bgra[3]).premultiply()
            })
        })
        .collect()
    }
}
