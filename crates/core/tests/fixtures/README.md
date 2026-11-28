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

## Adding a fixture

- Keep it small: cut the file after the last part the tests read.
- Check its metadata first. Leave out GPS positions, owner and copyright
  names and serial numbers, and blank the MakerNote of a Sony file.
- Say here how it was made and what was removed.
- `*.arw` and `*.hif` are git-ignored everywhere else; the root `.gitignore`
  lets `*.arw` through for this folder.
