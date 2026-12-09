# fill-compare

Compares imangoe's two fills, the content-aware fill built in and LaMa, as the
app runs them, with MI-GAN, another inpainting model, on holes in the photos
in `samples/`, and tries each model in the two runtimes written in Rust alone,
tract and rten. It was step 10 of the plan for the retouch tools, and its
`trial` commands step 11, which chose LaMa in rten for the app: a developer
tool with a workspace of its own, so the app and `cargo test --workspace`
never build ONNX Runtime.

## Models

They go in `models/` at the repository's root, which git ignores:

| File | From | Size | SHA-256 | Licence |
|---|---|---|---|---|
| `migan_pipeline_v2.onnx` | [andraniksargsyan/migan](https://huggingface.co/andraniksargsyan/migan) | 28.1 MB | `6f1f3530…8c40b` | MIT (code and weights) |
| `lama_fp32.onnx` | [Carve/LaMa-ONNX](https://huggingface.co/Carve/LaMa-ONNX) | 208 MB | `1faef530…b68d6` | Apache-2.0, as LaMa itself |
| `lama_fp16.onnx` | [ipsilondev/lama-onnx](https://huggingface.co/ipsilondev/lama-onnx), revision `59d0468` | 106 MB | `f45fe5e9…eb4b32` | Apache-2.0 |

`lama_fp16.onnx` is `lama_fp32.onnx` with its weights stored as fp16, each
widened back to fp32 by a `Cast` its arithmetic reads, so it's half the size
and computes in fp32. rten widens them as it loads. It's the one the app ships,
which `just models` downloads, checking its SHA-256; `compare` needs it, and
the others only `runtimes` and the trial.

`runtimes` also reads LaMa's example from its model card, `image.jpg`,
`mask.png` and `output_onnx_fp32.png`, in `models/lama-example/`.

```bash
cd models
curl -LO https://huggingface.co/andraniksargsyan/migan/resolve/main/migan_pipeline_v2.onnx
curl -LO https://huggingface.co/Carve/LaMa-ONNX/resolve/main/lama_fp32.onnx
curl -LO https://huggingface.co/ipsilondev/lama-onnx/resolve/59d0468fc499153dc92107dfa7ccd3d4d0ee3284/lama_fp16.onnx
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
  the three engines, and keeps 100% crops of each in a temp folder, or
  `FOLDER`, with `times.md` and `page.html`, a page of them that switches
  between the holes and the engines at the same place.
- `runtimes [--out FOLDER]` runs each model on LaMa's example in ONNX Runtime,
  tract and rten, and writes how each went in `runtimes.md`: whether it loads
  and runs, how far its output is from ONNX Runtime's, and its times.
- `draw-mask PHOTO NAME X,Y,RX,RY...` draws a hole of ellipses, by their
  middles and radii in the photo's pixels, as `samples/masks/<photo>-NAME.png`.
- `overview PHOTO OUT.png` and `region PHOTO X Y WIDTH HEIGHT OUT.png` save
  the photo a quarter as large, or a part of it at 100%, with lines to read
  places off.
- `trial [--out FOLDER]` runs LaMa in rten as the app will, writing
  `trial.md` and `trial.html`: the fp16 file against the fp32 one, on LaMa's
  example and on `DSC00273.ARW`'s holes; the same output again and on other
  numbers of threads; a square the photo's edges cut, stretched to LaMa's or
  padded by reflection; and three variants of each fill for Fill again,
  mirrored, the square 1.5 times as large, and both.
- `trial-edges [--out FOLDER]` fills the holes in the photo shrunk to a
  tenth, 619 by 412, where every square is cut by its edges, stretched and
  padded.
- `trial-threads N...` times the fp16 file on LaMa's example on each number
  of threads given, and says whether each gives the same bytes.
- `trial-memory MODEL [--prepack]` loads a model in a process of its own,
  runs it once and lets it go, saying the memory at each point from Linux's
  `/proc/self/status`. Windows' figures differ: its heap gives large blocks
  back as they're freed, where glibc's keeps them.

## Holes

The masks in `samples/masks/` (`<photo>-<name>.png`, white where the hole is,
or `<photo>-<name>.json`, a retouch's area as core's `Area` has it), then the
four the core's sample-photo test fills: an ellipse in the middle, one a third
of the way in, a large one, and a wire.

## How each engine fills

- **Built-in**: as a Remove does, at the photo's full size, on every core,
  from seed 2026.
- **LaMa**: as a Remove does in the app, from seed 1: core's
  `retouch::fill::Lama`, with `lama_fp16.onnx` in rten on a thread for each
  physical core. Its module says how it's given the hole; where LaMa fails,
  `compare` stops rather than taking the fill built in as the app does.
- **MI-GAN**: its own ONNX pipeline in ONNX Runtime, on every core, which
  crops a square around the hole, as wide as the hole's longer side and 128
  pixels each side, at least 512, shrinks it to 512, fills it, enlarges it
  back and blends it in through the hole grown a pixel and blurred. A hole
  more than four times as long as it's wide, as the wire, is filled in pieces
  about as long as it's wide, one after the other; pieces of a shorter hole
  met with a seam where each was filled apart.

The trial runs this tool's own copy of LaMa's square (`lama_with` in
`engines.rs`), which core's took after, with options core doesn't have: its
`LamaOptions` give LaMa a square the photo's edges cut out of shape or padded,
mirrored, or widened. Core's differs in what it was changed to after: it
shrinks the square leaving out the hole's pixels, keeps the photo's own colors
only in the hole's outer ring, so pieces meet without what was taken out, and
fills in no more than 12 pieces of at least 256 pixels.

LaMa has to be given all of the object: run on its own example with the hole
only where the card's soft mask is over half, it leaves the person's soft
edge, and makes the person again from it (23 dB from the card's output, 42 dB
with the hole wherever the mask has any of it).
