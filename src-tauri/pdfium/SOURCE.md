# Bundled PDFium (D-138)

`pdfium.dll` is loaded at run time by `src/formats/pdf_rehydrate.rs` to read and
edit PDFs returned by an external AI tool. It is not linked into the executable.

| | |
|---|---|
| Source | https://github.com/bblanchon/pdfium-binaries (release `chromium/8193`, PDFium 160.0.8193.0) |
| Archive | `pdfium-win-x64.tgz`, SHA-256 `7af887b8d1644395b5b2f536c67e58c8901e6cd5d3ae78b6d1aa94e6cb92017f` |
| `bin/pdfium.dll` | SHA-256 `c77f05e64e9f096bf2f1259cb0223510463c895232e4aa4eca210a4f5c972341` |
| Licence | PDFium: BSD-3-Clause / Apache-2.0 with the third-party notices in `THIRD-PARTY-LICENSES.txt`, which ships beside the DLL |

To update it, download the new archive into an empty directory, record both
hashes here, replace `pdfium.dll` and the notices, and run the PDF rehydration
tests.
