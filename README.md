# rawexporter

`rawexporter` extracts the largest camera-rendered JPEG stored inside a Sony
ARW file. It does not demosaic the RAW sensor data, apply a third-party camera
profile, or recompress the embedded JPEG. The result therefore retains the
camera's own color rendering, white balance, tone curve, Creative Look, DRO,
sharpening, and noise reduction.

Sony a6700 ARW files normally contain a full-resolution `6192x4128` JPEG in
addition to the small thumbnail and HD preview. `rawexporter` validates all
top-level embedded JPEGs and selects the one with the largest pixel area.

## Usage

Process one or more files:

```powershell
rawexporter.exe DSC00001.ARW DSC00002.ARW
```

Recursively process a folder. JPEGs are written beside their ARW files:

```powershell
rawexporter.exe C:\Photos
```

Write the same relative folder structure under a separate output directory:

```powershell
rawexporter.exe C:\Photos --output-dir C:\Exports
```

Existing JPEGs are skipped by default. Replace them explicitly:

```powershell
rawexporter.exe C:\Photos --overwrite
```

By default, standard EXIF fields such as orientation, capture time, exposure,
lens, color space, and GPS are copied into the JPEG. To produce the exact bare
JPEG byte stream stored in the ARW, without metadata:

```powershell
rawexporter.exe DSC00001.ARW --no-metadata
```

Run `rawexporter.exe --help` for the complete command reference.

## Important Details

- Image pixels and JPEG entropy data are copied byte-for-byte from the ARW.
- Sony MakerNotes, RAW image offsets, embedded thumbnails, and XMP are not
  copied into the output JPEG. Their offsets are only meaningful inside the
  original ARW, and MakerNotes can exceed JPEG's EXIF size limit.
- The output is the camera's embedded 8-bit JPEG. It does not gain the 10-bit
  depth, wider gamut, or HDR behavior that may be present in a camera HIF.
- JPEG quality is fixed by the camera when the ARW is written. A quality flag
  would require recompression and therefore is intentionally not provided.
- The source ARW is opened read-only and is never modified.
- GPS is copied when present. Use `--no-metadata` when location privacy is more
  important than retaining capture metadata.

## Build

Build on Windows with the Rust toolchain:

```powershell
cargo build --release
```

The executable is written to `target\release\rawexporter.exe`.

From a Linux or WSL environment with the MinGW Rust target installed:

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

Run the test suite with:

```bash
cargo test
```
