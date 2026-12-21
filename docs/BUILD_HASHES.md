# Build hashes — 15 Nov 2026

> Historical: these are the 0.1.0 builds. Each release from the next one on carries its own
> `SHA256SUMS.txt`, written by the release workflow (D-167).

Release build from `tauri build` (STANDALONE_BUILD_PLAN Phase 0), built 2026-11-15 18:52.
SHA256 computed with `Get-FileHash` on 2026-11-15.

| Artifact | Path (under `src-tauri/target/release/`) | Bytes | SHA256 |
|---|---|---|---|
| App binary | `redactify.exe` | 15,825,408 | `29BEECBA1CC2F9C3AF10EF041476368E391648526CCBD30FEB11399B224F313E` |
| MSI installer | `bundle/msi/Redactify_0.1.0_x64_en-US.msi` | 18,239,488 | `DEF3C0593CDBC74FDBA91D7E19E127E0F5B33488DBCD42C14506A247331B0F7D` |
| NSIS installer | `bundle/nsis/Redactify_0.1.0_x64-setup.exe` | 15,966,309 | `54C46E6C43F373E1029C7762306C540C62E73740777102A9341B8F4D12A7EF48` |

Sample inputs used by the real-document tests at the same date:

| File | Bytes | SHA256 |
|---|---|---|
| `test.pdf` | 891,779 | `BDDB934BE6C308C66EBD7C7BB5006627A9F2A7D7BF0261C2E6129C7E927155E3` |
| `test.docx` | 112,406 | `4C51056742BE55A37ABAACEF2BCE29A9BB8E7D1794053A1615EE6F680FC27913` |

Not done: installers are unsigned; no clean-machine offline test (Phase 4).
