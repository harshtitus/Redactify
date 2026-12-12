# Bundled PDFium (D-138)

`pdfium.dll` is loaded at run time by `src/formats/pdf_rehydrate.rs` to read and
edit PDFs returned by an external AI tool. It is not linked into the executable.

| | |
|---|---|
| Source | https://github.com/bblanchon/pdfium-binaries (release `chromium/8193`, PDFium 160.0.8193.0) |
| Archive | `pdfium-win-x64.tgz`, SHA-256 `7af887b8d1644395b5b2f536c67e58c8901e6cd5d3ae78b6d1aa94e6cb92017f` |
| `bin/pdfium.dll` | SHA-256 `c77f05e64e9f096bf2f1259cb0223510463c895232e4aa4eca210a4f5c972341` |
| Licence | PDFium: BSD-3-Clause / Apache-2.0 with the third-party notices in `THIRD-PARTY-LICENSES.txt`, which ships beside the DLL |

## macOS and Linux

Their libraries are not committed. `python tools/fetch_pdfium.py` downloads the
one for the machine from the same release, checks the archive's SHA-256 and
writes `libpdfium.dylib` or `libpdfium.so` here (git-ignored). They are for
running from source: no macOS or Linux package is released.

| Archive | SHA-256 |
|---|---|
| `pdfium-mac-univ.tgz` (Apple Silicon and Intel) | `e40e96682bb8bd022dcde0847a7dda10520ad10c69cf9c664c0db16377d95b61` |
| `pdfium-linux-x64.tgz` | `36c4e0662cd8189e43a67632dc39ed895ff80d68d51213058f17cc2d186845d3` |
| `pdfium-linux-arm64.tgz` | `b1277515589da87eff56325f56cbd2cf1c7e5a0cf9ab5ef82af46f3690d36792` |

To update it, download the new archive into an empty directory, record both
hashes here, replace `pdfium.dll` and the notices, and run the PDF rehydration
tests. Update the pins in `tools/fetch_pdfium.py` and the table above to the same
release.
