# To do

Work that's planned but not in a milestone yet. Each entry says what's
missing, what's known, and the ways to do it.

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
