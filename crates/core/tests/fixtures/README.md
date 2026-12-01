# Test fixtures

Cut-down camera files, small enough to commit. `../real_photos.rs` reads them
on every test run. Full-size photos don't belong here; they go in the
git-ignored `samples/` folder at the repo root.

## a6700.arw

The first 479,411 bytes of a Sony a6700 (ILCE-6700, firmware 2.00) ARW, a
landscape shot. It ends right after the 1616x1080 preview:

| Bytes | Contents |
| --- | --- |
| 0 to 43,891 | TIFF header, the directories and the metadata |
| 43,892 to 51,405 | The 160x120 thumbnail JPEG |
| 192,674 to 479,410 | The 1616x1080 preview JPEG |

The full-size 6192x4128 JPEG and the raw sensor data came after that and are
gone. The third directory still points at the full-size JPEG, past the end of
the file, so readers have to skip it.

The Sony MakerNote, bytes 5,222 to 43,445, is zeroed. It held scrambled
camera data, likely including the body's serial number, and nothing in the
app reads it. Every other byte is what the camera wrote.

The orientation in the first directory is the 16-bit little-endian value at
byte 78, which is 1 (upright). Tests change it in a temp copy to get a
rotated file.

It was made from the original with:

```bash
head -c 479411 DSC00273.ARW > a6700.arw
dd if=/dev/zero of=a6700.arw bs=1 seek=5222 count=38224 conv=notrunc
```

## a6700.hif

The HIF the camera wrote with that ARW (RAW+HEIF), 290,816 bytes: its first
126,976 bytes, which end right after the 320x212 thumbnail, then the 1616x1080
preview, which was the last 163,840 bytes of the file:

| Bytes | Contents |
| --- | --- |
| 0 to 4,095 | `ftyp`, `meta` (the item list), `free`, the `mdat` header |
| 4,096 to 102,399 | The XMP and Exif items, zeroed |
| 102,400 to 110,591 | The 160x120 thumbnail JPEG |
| 110,592 to 126,975 | The 320x212 thumbnail: 10-bit HEVC, 4:2:0 |
| 126,976 to 290,815 | The 1616x1080 preview: 10-bit HEVC, 4:2:2 |

The four 3136x2112 tiles of the full-size 6192x4128 picture, about 5.1 MB, are
gone. The item list still points at them, past the end of the file, so the
main picture can't be decoded.

Two fields were changed to match: the preview's offset in the `iloc` box, the
32-bit big-endian value at byte 1,888, became 126,976, and the `mdat` box's
size at byte 4,088 became 286,728, so the box ends with the file. The XMP and
Exif items are zeroed, which removes the Sony MakerNote and anything else
personal; nothing in the app reads them, and the HEVC data holds no metadata.
Every other byte is what the camera wrote.

All three pictures share one rotation property, `irot`, which is 0. Tests set
it in a temp copy to get a rotated file.

It was made from the original with:

```bash
head -c 126976 DSC00273.HIF > a6700.hif
dd if=/dev/zero of=a6700.hif bs=1 seek=4096 count=98304 conv=notrunc
tail -c 163840 DSC00273.HIF >> a6700.hif
printf '\x00\x01\xf0\x00' | dd of=a6700.hif bs=1 seek=1888 conv=notrunc
printf '\x00\x04\x60\x08' | dd of=a6700.hif bs=1 seek=4088 conv=notrunc
```

## grade-reference.txt

What each of the 38 built-in looks (`crates/core/src/grade/looks.rs`) makes of
150 colors, at full strength and at 150%. A line is a look's name, the amount,
and the graded colors as `rrggbb`, in the order of `reference_colors` in
`looks.rs`: a 5×5×5 grid of the levels 0, 64, 128, 191 and 255, red slowest,
then saturated colors, skin, sky, foliage, brick and greys. No photo went into
it.

It was made with the JavaScript prototype the looks were tuned with, its
`grade.js` and `looks.js`, kept outside the repo in
`~/.opencode/plan/color-grading-prototype/`: each color graded directly, not
through a table, and rounded to a whole level. The Rust engine has to come
within half a level of each, which only the rounding allows.

After a change meant to change what the looks make, check the looks on photos,
then write it again from the engine:

```bash
IMANGOE_WRITE_GRADE_REFERENCE=1 cargo test -p imangoe-core reference
```

## Adding a fixture

- Keep it small: cut the file after the last part the tests read.
- Check its metadata first. Leave out GPS positions, owner and copyright
  names and serial numbers, and blank the MakerNote of a Sony file, or a
  HEIF file's Exif item.
- Say here how it was made and what was removed.
- `*.arw` and `*.hif` are git-ignored everywhere else; the root `.gitignore`
  lets them through for this folder.
