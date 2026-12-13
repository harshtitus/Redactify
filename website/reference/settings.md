---
title: "Settings and file locations"
description: "Where Redactify keeps its settings, custom presets and preset word files on Windows, and the limits on preset files."
---

# Settings and files

All files are in `%APPDATA%\Redactify\`:

| File | Holds |
|---|---|
| `settings.json` | Your settings |
| `custom-presets.json` | Presets you saved |
| `presets\*.txt` | Your own words for each built-in preset |
| `preset-words.json` | The last preset words read without a problem |

Recovery files are never stored here; they are written beside your output.

## Preset word files

One word or phrase per line. Blank lines and lines starting with `#` are
ignored. Each word matches as a whole word, ignoring case, and characters such
as `.` or `*` mean themselves, not a pattern.

A file is not used, and the Presets tab says why, if it is over 1 MiB, has more
than 1000 words, has a word over 100 characters or a tab, or is not UTF-8. If
you break a file, the app keeps using the last good copy. If you delete one, it
is recreated; to remove your words, empty the file instead.

Uninstalling keeps this folder.
