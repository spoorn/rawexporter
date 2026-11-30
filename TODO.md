# To do

Work that's planned but not in a milestone yet. Each entry says what's
missing, what's known, and the ways to do it.

## Delete in the browser

The viewer deletes the photo shown, or side by side the formats ticked, but
the browser can't delete its selection: Delete is bound in the viewer only.

What's known:

- `core::delete` already works on many files: `recycle` takes each in an
  operation of its own, so one Windows won't take doesn't stop the rest, and
  `delete_permanently` leaves read-only files alone.
- The Delete dialog (`crates/app/src/delete.rs`) lists the photos offered
  with a tick each. It suits a shot's few files; a selection of hundreds
  needs a summary instead, such as `Move 240 photos (6.2 GB) to the Recycle
  Bin?`.
- The viewer's Delete has no progress or cancel, as a shot's files take well
  under a second. A selection can take long, on a card or a network drive
  especially, and AGENTS.md asks for both on file actions.
- `BrowserState::remove_entries` takes deleted photos out without listing the
  folder again.

Ways to do it:

1. Bind Delete in `Browser` too, on the selection, with the same dialog for a
   few photos and a summary for many, and recycle in batches, reporting
   progress between them and stopping between them on cancel.
2. Offer the photos of a selected name as one, as side by side does, so
   deleting `DSC01234.ARW` can take its HIF with it. Whether that's the
   default, or a tick in the dialog, is to decide.

## Crisp pixels when zoomed in past 100%

Above 100%, the viewer blurs a photo's pixels into each other rather than
showing them as sharp squares, which makes focus hard to judge at 400% to
1600%. Photo viewers commonly show crisp pixels there, often as an option.

What's known:

- GPUI samples every picture bilinearly. Its DirectX sampler is
  `D3D11_FILTER_MIN_MAG_MIP_LINEAR` for all sprites, with no option per
  picture (`directx_renderer.rs` in `gpui-pre-windows` 0.3.14).
- The viewer draws the full picture with `paint_image` and lets the pane
  clip it (`render_picture` in `crates/app/src/viewer.rs`).
- Few photo pixels are in view at high zoom: a 2560x1440 pane shows 640x360
  of them at 400%, and 160x90 at 1600%.

Ways to do it:

1. Make an enlarged copy of the part in view on the CPU, each photo pixel
   repeated to whole screen pixels, and draw it 1:1, as the copies below 50%
   are made (`pictures::shrink`). It's at most the pane's size, about 15 MB at
   2560x1440, but has to be made again as the photo pans, so the blurred
   picture would stand in while dragging.
2. Enlarge the part in view by a whole factor on the CPU, such as 4x, and let
   GPUI scale the rest: each photo pixel becomes a square with edges only a
   screen pixel soft. A copy of a larger part lasts for more panning.
3. From 800% up, draw each photo pixel in view as a square with
   `paint_quad`: at most 320x180 of them, 57,600 squares, in a 2560x1440
   pane. There's no copy to make, but that's many squares a frame; measure
   it first.
4. Give GPUI a point-sampled picture. That's a change to the pinned GPUI Kit,
   so a fork until upstream takes it.

To decide: from which zoom pixels show as squares, and whether it's a
setting.
