# Redactify — discoverability plan and feature roadmap

Written 2026-12-12. Not a requirements document: the TRD (`docs/REDACTIFY_TRD_1_4.md`) is normative. Items marked **owner decision** are not mine to take (AGENTS.md rule 10).

## Part 1 — Discoverability plan (steps 1, 2, 3)

Facts behind it: the repository was created 2026-11-30, has 0 stars, no website, and shares its name with three older repositories (`rushilpatel21/Redactify`, `jadhavswapnil01/Redact_app`, `miffins/redactify`). Source: GitHub REST API, 2026-12-12.

### Step 1 — Get links from other sites (weeks 1–4)

Google indexes a young repository mainly through links from established pages. Do these in order, one per few days, so each post can be answered.

| # | Action | Notes |
|---|---|---|
| 1 | Fix the release first (see Part 2, blocker B1) | A visitor who verifies the checksum and sees a mismatch will leave. |
| 2 | Submit to AlternativeTo (listed as an alternative to Adobe Acrobat redaction, CoverUP) | Free; gives a durable link and a search listing. |
| 3 | Pull requests to curated lists: awesome-tauri, awesome-privacy, awesome-rust (apps section), awesome-selfhosted is **not** a fit (desktop app) | Each list has its own entry rules; read them first. |
| 4 | "Show HN" post and a post in r/privacy, r/rust, r/tauri | Lead with the offline guarantee and the true-removal point, not with features. Be present for questions. |
| 5 | One technical write-up (dev.to or your own site): "Why black boxes don't redact PDFs, and what Redactify does instead" | Links back to the repo; ranks for problem searches rather than the name. |
| 6 | winget package (manifests drafted in `docs/packaging/winget/`) | Submitting is a pull request to `microsoft/winget-pkgs`: outward-facing, so owner action. |
| 7 | Chocolatey package | Needs an account and moderation; unsigned installers slow it. Do after winget. |

Measure: stars, GitHub Insights → Traffic → Referrers, and whether `site:github.com/harshtitus/Redactify` returns in Google.

### Step 2 — A free website (week 1–2)

- GitHub Pages from a `site/` folder or a `gh-pages` branch, one page: headline, the screenshot, three claims (offline, true removal, reversible), download button, link to the repo and the security model.
- Add the address to the repository's **Website** field and to the README.
- Add the site in Google Search Console and submit its sitemap.
- Keep every claim the same as the README. Do not claim certification: the README states the ISM alignment is not certified.
- A custom domain is optional and costs money; owner decision.

### Step 3 — A name that can be found (decide before step 1 posts)

"Redactify" alone loses to older repositories. Options, five lines:

1. Keep the name, always pair it with a descriptor: "Redactify — offline document redaction for Windows" (done in the README heading; use it everywhere).
2. Keep the name and add a distinct suffix for search: "Redactify Desktop".
3. Rename the repository (for example `redactify-desktop`): GitHub redirects old links, but the app, installer identifier (`au.redactify.desktop`) and docs all say Redactify.
4. Rename the product: highest cost, cleanest search, breaks every existing reference.

Recommendation: option 1 now, revisit after the first posts show whether the name collides in practice. **Owner decision.**

## Part 2 — Findings from this session

| ID | Finding | Evidence |
|---|---|---|
| B1 | **The 1.0.0 release assets are not the files `SHA256SUMS.txt` describes.** Cause found: the release was built and uploaded on 2026-12-02 (asset timestamps 15:10 and 15:14 UTC). The local bundles were rebuilt on 2026-12-03 23:36 (+1000), and `SHA256SUMS.txt` was written the next minute from that rebuild; its two hashes equal the local bundles exactly. The rebuild is a different binary (NSIS 317,948,780 bytes vs 317,827,488 on the release), so the two builds are not reproducible byte for byte. Also, `SHA256SUMS.txt` is in `.gitignore` (line 29), so it is not on GitHub, and it is not attached to the release either. A user following the README has no sums file to compare. | Release API timestamps and `digest` fields; `sha256sum` of `src-tauri/target/release/bundle/*`; file mtime; `git check-ignore`; raw.githubusercontent.com returns 404 for the file. Fix options in Part 4. |
| B2 | Installers are about 300 MB each. | 317,827,488 bytes (setup), 317,288,448 bytes (MSI). The README says they bundle the offline WebView2 installer; I did not measure what else adds to it. Large downloads cost conversions. |
| B3 | Installers are unsigned (owner decision D-5). | README "SmartScreen warning". The warning is the biggest trust barrier for a security tool. |
| B4 | The release workflow has never run. Rewritten 2026-12-21 to build, hash and draft the release (D-167); still not run. | Comment in `.github/workflows/release.yml`. The shipped tag is `1.0.0`, but the workflow triggers on `v*`. |
| B5 | `redactify` topic could not be added from this machine. | No `gh` and no token. Add it in the repository's About box. |

## Part 3 — Feature roadmap for a tool anyone can use

Grounding: README, `docs/STATUS.md` and the TRD §72.1 deferrals, and the five repositories compared. Items I did not confirm in the code are marked *not verified*.

### What the current product lacks for a general audience

| Gap | Why it matters | Evidence it is missing |
|---|---|---|
| **Windows only** | Most reviewers and many users are on macOS or Linux. CoverUP ships Linux (Snap, AppImage) and pip. | README: "Windows 10/11"; owner decision D-1/D-5a. |
| **No batch or folder mode** | A user with 200 files must open each one. | `src-tauri/src/commands/` has no batch command; one document open at a time in the UI. |
| **No command line in the shipped app** | Scripting, CI and server use. The Python CLI is a reference engine and is not shipped (D-3). | STATUS "not shipped". |
| **Rules must be written by the user** | Most people cannot write regular expressions. Auto-Detect and presets help, but person names, amounts and quotations are deferred (DEF-6). | STATUS "Open work". |
| **No draw-a-box redaction** (redact a region, signature or photo by hand) | The most common thing people expect from a redaction tool. | Built 2026-12-12 as D-143 (PDF and images, irreversible only). |
| **Images inside PPTX and XLSX are not read by OCR** | Text in an embedded picture survives. | TRD §37.4: reported as unsupported content. |
| **PDF rehydration does not restore painted pixels; images cannot be rehydrated** | Limits the AI round trip to text. | README Known limitations. |
| **English-only interface and OCR default** | *not verified*: OCR language is a setting (`ocr_language`), interface strings were not checked. | Settings schema. |
| **Unsigned, large installer, no portable build** | Trust and IT-policy barriers. | B2, B3. |
| **No accessibility statement** | Public bodies and many companies require one. | *not verified*: not searched. |

### Proposed order

Effort: S under a week, M a few weeks, L a release of its own. All need owner approval of the requirement first (rule 10); each would also need a TRD change (rule 1).

**Release 1.1 — trust and basics**
1. Resolve B1 and publish a checksum workflow so the sums are produced by the release, not typed. (S)
2. Code-signing for the installers, for example through SignPath's free open-source programme or Azure Trusted Signing; availability and eligibility not checked. Needs owner decision on the certificate. (M)
3. Portable (no-install) zip and a winget listing. (S)
4. Manual region redaction on PDFs and images, with the same verification step. (M)
5. Batch mode: pick a folder, a preset and a destination, get a report of counts and failures. (M)

**Release 1.2 — reach**
6. Shipped command-line binary that calls the same command path as the GUI (`commands::redaction`), not `run_pipeline` directly (AGENTS.md). Exit codes for CI. (M)
7. Rule packs users can share, signed (DEF-17). Add regional packs: Australian TFN/Medicare/ABN, US SSN/EIN, UK NI/NHS, EU IBAN/VAT, since a general audience is not only Australian. Check which already exist in presets before building. (M)
8. Person-name, amount and quotation detection (DEF-6), and label-context rules (DEF-2). (L)
9. Embedded images in PPTX and XLSX through OCR (closes the §37.4 limitation). (M)
10. Interface translations; start with the strings file, then Spanish, French, German. (M)

**Release 2.0 — platforms and intelligence**
11. macOS and Linux builds (Tauri supports both). The pdfium and OCR bundling, the installer and the CI matrix all need work. Owner decision: D-1 and D-5a currently say Windows-only. (L)
12. Local model suggestions (DEF-16; feasibility shown in D-131, not built). Must stay offline. (L)
13. Redaction report export (counts per category, rules used, verification result, no values) for audit and compliance users. (S–M)
14. Accessibility pass against WCAG 2.2 AA and a published statement. (M)

### What not to build
- Anything that adds a network call, telemetry or an update check. It removes the product's main advantage over every repository compared.
- Cloud or "sync" features. Same reason.
- A claim of ISM certification or "fully secure". The README correctly avoids it.

## Part 4 — Fixing B1, and what makes Redactify the strongest option

### Fixing B1 (owner action; needs a GitHub token)
Pick one, five lines:
1. Attach the sums for the files that are on the release now: `f311d0a3…cb7f` (setup) and `831f264f…f14f` (MSI). Quickest, honest, but the sums file stays out of git.
2. Replace the release assets with the 2026-12-03 rebuild so they match the local `SHA256SUMS.txt`, then attach it.
3. Cut `1.0.1` through `release.yml` (it generates and uploads the sums itself, lines 90–105). It triggers on `v*` while the existing tag is `1.0.0`, and it has never run; expect to fix it.
4. Whichever you pick: `SHA256SUMS.txt` may stay gitignored, but the README "Verify" step must say it is a release asset, not a file in the repository.
Recommendation: option 3 with tag `v1.0.1`, so the sums come from the build that shipped. Also record why the two builds differ (reproducible builds are a trust feature for a security tool; not investigated).

### What the competitors actually offer (from their READMEs, 2026-12-12)

| Capability | Redactify (this repo) | CoverUP | rushilpatel21 | Obscurix | jadhavswapnil01 |
|---|---|---|---|---|---|
| Runs fully offline | **Yes** | Yes | No (server) | No (cloud, Gemini) | Yes (mobile) |
| True text removal | **Yes** | Rasterises pages | Text only | Text only | Not stated |
| Formats | **PDF, DOCX, XLSX, PPTX, HTML, CSV, JSON, MD, TXT, images** | PDF, PNG, JPG | Text | Text, screenshots | PDF, images, text |
| Reversible, encrypted | **Yes (AES-256-GCM)** | No | No | No | No |
| Draw boxes by hand | **Yes** (PDF and images) | **Yes** | No | No | No |
| Undo and session resume | Not verified | **Yes** | No | No | No |
| Password-protected PDFs | Not verified | **Yes** | No | No | No |
| Batch | No | No | Yes | No | **Yes** |
| Names and organisations (NER) | No (DEF-6) | No | **Yes** | **Yes** | **Yes** |
| Masking modes (partial, pseudonym, full) | Fixed, labelled, blank | Bars | **Yes** (`Jo****th`) | Strict/creative | No |
| Audit log or report | Verification report | No | No | **Yes** | **Yes** |
| Interface languages | Not verified | **25** | English | 3 | Indian languages |
| Other platforms | Windows only | **Linux, pip, Windows** | Web | Web, browser extension | Mobile |
| Installer trust | Unsigned | Snap Store, PyPI | Hosted | Hosted | Not stated |

Redactify already leads on offline guarantee, format coverage, true removal and reversibility. It loses on **ease** (rules must be written), **names** (no NER), **platform reach** and **installer trust**. Those four decide whether a stranger tries it.

### The alluring features, ranked by what a new user sees in the first five minutes
1. **Find the sensitive things without writing rules.** Local name, organisation and address detection (DEF-6, DEF-16) plus regional ID packs. One click, review, convert. Every competitor with NER does this; Redactify does not yet.
2. **Draw-a-box, undo, zoom on PDFs and images,** with session resume. This is CoverUP's whole appeal; matching it removes the reason to pick CoverUP. Check first whether any of it already exists (not verified).
3. **Batch folder run with a report** (counts per category, no values). Serves the compliance user and the person with 200 files.
4. **More masking styles:** partial mask (`Jo****th`), consistent pseudonyms across a whole folder, format-preserving fakes for dates and numbers. rushilpatel21 sells these; the labelled mode is close, so this is small.
5. **Trust:** signed installer, reproducible build, hashes on the release, winget, a portable zip, a smaller download (B2).
6. **Reach:** macOS and Linux (Tauri supports both), a shipped command-line binary, 25-language interface, Indian and other OCR languages (jadhavswapnil01 shows demand for Hindi and Marathi OCR).
7. **Safety nets nobody else has:** a "paranoid scan" that reports what the rules did not match (hidden text, comments, tracked changes, metadata, embedded files), shown before export. Redactify already removes PDF attachments and XMP; extending to DOCX comments and revisions, XLSX hidden sheets and PPTX notes is a cheap, visible win. Check which are already handled in `docs/FORMAT_SUPPORT.md` first.

### Do not copy
Cloud AI rewriting (Obscurix), browser extensions that read the screen, and hosted services. They break the one claim only Redactify and CoverUP can make.

## Sources

- GitHub REST API (`api.github.com/repos/...`, releases, readme), fetched 2026-12-12: found.
- Competitor feature lists: their README feature sections, fetched 2026-12-12; claims are theirs, not tested.
- Repository files read: README.md, docs/STATUS.md, TRD §72.1 and §37.4 (via grep), `.github/workflows/release.yml`, `src-tauri/tauri.conf.json`, `SHA256SUMS.txt`: found.
- Winget manifest schema 1.6.0: written from memory of the schema URL pattern, **not validated**. Run `winget validate` on a Windows machine before submitting.
- SignPath, Azure Trusted Signing, list-submission rules: **not researched**; owner to confirm eligibility and current terms.
- Search-ranking advice is general practice, not measured here.
