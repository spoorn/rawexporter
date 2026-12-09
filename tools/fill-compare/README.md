# fill-compare

Compares imangoe's content-aware fill with two inpainting models, MI-GAN and
LaMa, on holes in the photos in `samples/`, and tries each model in the two
runtimes written in Rust alone, tract and rten. It's step 10 of the plan for
the retouch tools, a developer tool with a workspace of its own: the app and
`cargo test --workspace` never build ONNX Runtime.

## Models

They go in `models/` at the repository's root, which git ignores:

| File | From | Size | SHA-256 | Licence |
|---|---|---|---|---|
| `migan_pipeline_v2.onnx` | [andraniksargsyan/migan](https://huggingface.co/andraniksargsyan/migan) | 28.1 MB | `6f1f3530…8c40b` | MIT (code and weights) |
| `lama_fp32.onnx` | [Carve/LaMa-ONNX](https://huggingface.co/Carve/LaMa-ONNX) | 208 MB | `1faef530…b68d6` | Apache-2.0, as LaMa itself |

`runtimes` also reads LaMa's example from its model card, `image.jpg`,
`mask.png` and `output_onnx_fp32.png`, in `models/lama-example/`.

```bash
cd models
curl -LO https://huggingface.co/andraniksargsyan/migan/resolve/main/migan_pipeline_v2.onnx
curl -LO https://huggingface.co/Carve/LaMa-ONNX/resolve/main/lama_fp32.onnx
mkdir lama-example && cd lama-example
for f in image.jpg mask.png output_onnx_fp32.png; do
  curl -LO https://huggingface.co/Carve/LaMa-ONNX/resolve/main/$f
done
```

## Running

`ort` downloads ONNX Runtime's library as it builds. In WSL, keep the build
out of the Windows `target/`:

```bash
cd tools/fill-compare
export CARGO_TARGET_DIR=~/.cache/cargo-target/fill-compare
cargo build --release
$CARGO_TARGET_DIR/release/fill-compare compare DSC00273.ARW
$CARGO_TARGET_DIR/release/fill-compare runtimes
```

- `compare [PHOTO]... [--hole NAME]... [--out FOLDER]` fills each hole with
  the three engines, on every core, and keeps 100% crops of each in a temp
  folder, or `FOLDER`, with `times.md` and `page.html`, a page of them that
  switches between the holes and the engines at the same place.
- `runtimes [--out FOLDER]` runs each model on LaMa's example in ONNX Runtime,
  tract and rten, and writes how each went in `runtimes.md`: whether it loads
  and runs, how far its output is from ONNX Runtime's, and its times.
- `draw-mask PHOTO NAME X,Y,RX,RY...` draws a hole of ellipses, by their
  middles and radii in the photo's pixels, as `samples/masks/<photo>-NAME.png`.
- `overview PHOTO OUT.png` and `region PHOTO X Y WIDTH HEIGHT OUT.png` save
  the photo a quarter as large, or a part of it at 100%, with lines to read
  places off.

## Holes

The masks in `samples/masks/` (`<photo>-<name>.png`, white where the hole is,
or `<photo>-<name>.json`, a retouch's area as core's `Area` has it), then the
four the core's sample-photo test fills: an ellipse in the middle, one a third
of the way in, a large one, and a wire.

## How each engine fills

- **Built-in**: as a Remove does, at the photo's full size, from seed 2026.
- **MI-GAN**: its own ONNX pipeline, which crops a square around the hole,
  as wide as the hole's longer side and 128 pixels each side, at least 512,
  shrinks it to 512, fills it, enlarges it back and blends it in through the
  hole grown a pixel and blurred.
- **LaMa**: given the same square, shrunk to 512 here, the hole there
  wherever any of the square's pixels is in it; what it fills is enlarged
  and blended in as MI-GAN's pipeline blends.

A hole more than four times as long as it's wide, as the wire, is filled by
both models in pieces about as long as it's wide, one after the other; pieces
of a shorter hole met with a seam where each was filled apart.

LaMa has to be given all of the object: run on its own example with the hole
only where the card's soft mask is over half, it leaves the person's soft
edge, and makes the person again from it (23 dB from the card's output, 42 dB
with the hole wherever the mask has any of it).
