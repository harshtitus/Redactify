// Draws the four diagrams in docs/assets from this file, so they can be
// corrected and regenerated when the product changes.
//
//   node docs/assets/source/render.mjs            (from the repository root)
//
// Needs the Playwright Chromium already used by the UI tests. No network.
// Facts shown here come from the code and docs/REDACTIFY_TRD_1_4.md.
// Rendering fails if any line of text runs outside the box it belongs to.

import { chromium } from "playwright";

const FONT = "Inter, 'Segoe UI', Arial, sans-serif";
const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

function canvas(width, height, scale, background) {
  const parts = [];
  const api = {
    width,
    height,
    scale,
    raw: (s) => parts.push(s),
    box(x, y, w, h, { fill = "none", stroke = "none", r = 14, dash = false, sw = 2 } = {}) {
      parts.push(
        `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${fill}" stroke="${stroke}" stroke-width="${sw}"${dash ? ' stroke-dasharray="9 7"' : ""}/>`,
      );
      return { x, y, w, h };
    },
    // `limit` is the x coordinate the text must not pass.
    text(
      x,
      y,
      s,
      { size = 16, fill = "#1d2430", bold = false, italic = false, anchor = "start", limit } = {},
    ) {
      parts.push(
        `<text x="${x}" y="${y}" font-size="${size}" fill="${fill}" font-weight="${bold ? 700 : 400}"${italic ? ' font-style="italic"' : ""} text-anchor="${anchor}"${limit ? ` data-limit="${limit}"` : ""} xml:space="preserve">${esc(s)}</text>`,
      );
    },
    // Lines of body text inside `box`, from baseline `y` down.
    lines(box, y, list, { pad = 18, step = 23, ...options } = {}) {
      list.forEach((entry, index) => {
        const line = typeof entry === "string" ? { s: entry } : entry;
        api.text(box.x + pad, y + index * step, line.s, {
          limit: box.x + box.w - 8,
          ...options,
          ...line,
        });
      });
    },
    path(d, { stroke = "#4a5568", sw = 2.5, arrow = true, dash = false } = {}) {
      const id = `a${stroke.slice(1)}`;
      parts.push(
        `<defs><marker id="${id}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="${stroke}"/></marker></defs>`,
      );
      parts.push(
        `<path d="${d}" fill="none" stroke="${stroke}" stroke-width="${sw}"${dash ? ' stroke-dasharray="9 7"' : ""}${arrow ? ` marker-end="url(#${id})"` : ""}/>`,
      );
    },
    svg() {
      return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" font-family="${FONT}"><rect width="100%" height="100%" fill="${background}"/>${parts.join("")}</svg>`;
    },
  };
  return api;
}

// ------------------------------------------------------------ architecture --
function architecture() {
  const c = canvas(2000, 1775, 1.6, "#ffffff");
  const blue = "#3b6fd4",
    teal = "#1b8a9e",
    orange = "#d9701a",
    purple = "#7c4dc4",
    green = "#2e8b3e",
    grey = "#7a8292",
    red = "#c0392b",
    amber = "#cc8a00";
  c.text(50, 62, "Redactify: architecture and file flow", { size: 36, bold: true });
  c.text(
    50,
    95,
    "Offline desktop app for Windows. No network connection, cloud service or external API is used at any point.",
    { size: 18, fill: "#5b6472" },
  );
  c.text(50, 147, "1 Redact", { size: 26, bold: true, fill: teal });
  c.path("M50 160H1950", { stroke: "#d5d9e0", arrow: false });

  const card = (x, y, w, h, colour, fill, title, body, extra = {}) => {
    const b = c.box(x, y, w, h, { fill, stroke: colour, dash: extra.dash });
    c.text(x + 18, y + 33, title, {
      size: extra.titleSize ?? 19,
      bold: true,
      fill: extra.titleFill ?? colour,
      limit: x + w - 8,
    });
    c.lines(b, y + 66, body, { size: extra.size ?? 16.5, step: extra.step ?? 23 });
    return b;
  };

  card(50, 185, 438, 130, blue, "#eef4ff", "Source document", [
    "PDF, DOCX, XLSX, PPTX",
    "TXT, CSV, JSON, Markdown, HTML",
    "PNG, JPEG, TIFF, BMP, GIF (local OCR)",
  ]);
  card(50, 340, 438, 152, blue, "#eef4ff", "Redaction rules", [
    "Presets: PII, Financial, Credentials, Legal, Project",
    "Custom: literal, phrase, regex; reference lists",
    "Auto-Detect suggestions you select",
    "Analyse the document to review matches",
  ]);
  card(50, 517, 438, 153, blue, "#eef4ff", "Options", [
    "Replacement: Fixed, Labelled or Blank",
    "(PDF uses Blank unless you choose)",
    "Irreversible (default) or reversible",
    "Recovery password (12+ characters)",
  ]);
  card(
    50,
    695,
    438,
    295,
    grey,
    "#f4f5f7",
    "Python reference engine (redactify/)",
    [
      "Independent second engine with its own",
      "CLI (python -m redactify).",
      "Used by the pytest suite. Not shipped.",
      { s: "Not called by the GUI or the Rust backend.", fill: red, bold: true },
      "Its recovery container is JSON-encoded,",
      "a different encoding from the Rust",
      "binary envelope.",
    ],
    { dash: true, titleFill: "#4a5568" },
  );
  c.path("M488 250H562");
  c.path("M488 416H517V250", { arrow: false });
  c.path("M488 582H517V416", { arrow: false });

  card(
    562,
    185,
    700,
    165,
    teal,
    "#e6f6f9",
    "Frontend: TypeScript + React (Vite), in a Tauri WebView window",
    [
      "Panels: rules, preview, matches, redaction options, verification, restore",
      "Services call the backend with typed invoke calls",
      {
        s: "No filesystem permission. Matched values are masked in the source",
        bold: true,
        fill: "#0f6272",
      },
      {
        s: "preview; the rest of the document text is shown for review.",
        bold: true,
        fill: "#0f6272",
      },
    ],
    { titleSize: 18 },
  );
  c.path("M862 355V403", {});
  c.path("M862 400V353", {});
  c.text(880, 385, "Tauri IPC: typed commands and results", {
    size: 16,
    bold: true,
    fill: "#4a5568",
  });

  c.box(562, 405, 700, 755, { fill: "#fff5ea", stroke: orange });
  c.text(582, 437, "Backend: Rust (Tauri v2, crate redactify_lib)", {
    size: 18,
    bold: true,
    fill: "#b35a0e",
  });
  const inner = (x, y, w, h, title, body) =>
    card(x, y, w, h, "#e6a56a", "#ffffff", title, body, { titleFill: "#8a470c", size: 16 });
  inner(582, 460, 318, 160, "commands/ then service/", [
    "Check paths and requests",
    "Session: open document, rules,",
    "jobs and written tags",
    "Native file dialogs pick files",
  ]);
  inner(925, 460, 318, 160, "engine/", [
    "Rule matcher, overlap resolver",
    "Replacement and labelling",
    "Pipeline: progress, cancel",
    "Writes to the path you choose",
  ]);
  inner(582, 640, 318, 183, "formats/ adapters", [
    "One adapter per format",
    "PDF, DOCX, XLSX, PPTX edited",
    "in place, not rebuilt",
    "Images and scanned PDFs go",
    "through local OCR",
  ]);
  inner(925, 640, 318, 183, "verification/", [
    "Re-opens the finished output",
    "Re-runs the rules against it",
    "Reports remaining matches,",
    "layout and font changes and",
    "uninspected content",
  ]);
  inner(582, 842, 660, 188, "crypto/ + recovery/ (reversible mode only)", [
    "Argon2id turns the password into a 256-bit key",
    "AES-256-GCM encrypts the recovery payload:",
    "original values, replacement tags, locations,",
    "SHA-256 of the original and of the redacted file",
    "The password is never stored or logged",
  ]);
  c.path("M741 620V638");
  c.path("M1083 620V638");
  c.path("M900 540H923");
  c.path("M900 731H923");
  c.path("M1083 823V830H975V840");
  c.text(582, 1065, "Rust also performs the restore and rehydration in section 2.", {
    size: 16,
    italic: true,
    fill: "#5b6472",
  });
  c.text(582, 1100, "Flow: match, replace in the format adapter, verify, then (if reversible)", {
    size: 16,
    fill: "#5b6472",
  });
  c.text(582, 1123, "encrypt the mapping into the recovery file and drop it from memory.", {
    size: 16,
    fill: "#5b6472",
  });

  card(1337, 185, 613, 140, green, "#ecf7ec", "Redacted document", [
    "Same format as the input; the source file is never modified",
    "Text: tags such as [RDT] or [RDT-SSN-0001], or blank space",
    "Images: matched areas are painted out",
  ]);
  card(1337, 352, 613, 315, purple, "#f3edfc", ".rcpt recovery file (reversible mode only)", [
    { s: "Written beside the output as <name>.<ext>.rcpt", bold: true, fill: "#5b2e9e" },
    "Binary envelope:",
    "   magic REDACTIFY, version, Argon2id parameters,",
    "   salt, nonce, AES-256-GCM ciphertext and tag",
    "Encrypted payload (JSON):",
    "   original value, replacement tag, rule and location",
    "   for every redaction, plus SHA-256 of both files;",
    "   a placeholder map when tags are Labelled",
    "The original values are only inside the ciphertext.",
    "Keep it private; it is the only way back.",
  ]);
  card(
    1337,
    695,
    613,
    160,
    grey,
    "#eef1f6",
    "Verification report (shown in the GUI)",
    [
      "Verified, verified with warnings, or failed",
      "Remaining matches and what was inspected",
      "Warnings: layout, fonts, uninspected content",
    ],
    { titleFill: "#4a5568" },
  );
  card(
    1337,
    882,
    613,
    163,
    "#9aa1ad",
    "#ffffff",
    "Irreversible mode (default)",
    [
      "No recovery file is written. The app asks you to",
      "confirm, and says restoration will not be possible.",
    ],
    { dash: true, titleFill: "#5b6472" },
  );
  c.path("M1262 818H1292V250H1335");
  c.path("M1292 465H1335", { stroke: purple });
  c.path("M1292 775H1335");
  c.path("M1292 818V1025H1335");

  c.text(50, 1210, "2 Use the redacted file with another tool or AI, then restore", {
    size: 26,
    bold: true,
    fill: purple,
  });
  c.path("M50 1222H1950", { stroke: "#d5d9e0", arrow: false });
  card(50, 1290, 362, 170, green, "#ecf7ec", "Redacted document", [
    "Contains tags or blanks,",
    "not the values.",
    "Keep this exact file for",
    "an exact restore.",
  ]);
  card(
    500,
    1290,
    362,
    137,
    grey,
    "#f4f5f7",
    "Another tool or AI",
    ["You upload or paste the", "redacted file. It sees tags", "or blanks, not the values."],
    { titleFill: "#4a5568" },
  );
  c.path("M412 1356H498");
  c.text(423, 1340, "copy", { size: 16, bold: true, fill: "#4a5568" });
  card(
    500,
    1500,
    362,
    200,
    amber,
    "#fff8e6",
    "Edited copy comes back",
    [
      "Its SHA-256 differs, so exact",
      "restore is refused. If the job was",
      "Labelled + reversible in a rated",
      "format, Redactify offers",
      "rehydration instead.",
    ],
    { dash: true, titleFill: "#9a6a00" },
  );
  c.path("M681 1427V1498", { stroke: amber, dash: true });
  card(
    975,
    1290,
    425,
    190,
    purple,
    "#f3edfc",
    "Exact restore (Rust, offline)",
    [
      "Needs: redacted file, .rcpt, password",
      "1 Decrypt and authenticate the container",
      "2 Redacted file's SHA-256 must match",
      "3 Write original text back, verify",
      "Painted-out image pixels do not return",
    ],
    { size: 16, step: 22 },
  );
  card(
    975,
    1510,
    425,
    190,
    purple,
    "#f3edfc",
    "Rehydration (edited copy)",
    [
      "Match placeholders in the returned file",
      "You approve categories and conflicts",
      "DOCX, TXT, MD, CSV, JSON, HTML,",
      "PPTX, XLSX, PDF. Not images.",
    ],
    { size: 16 },
  );
  c.path("M231 1290V1268H1187V1288", { stroke: green });
  c.text(710, 1258, "unchanged file: exact restore", {
    size: 16,
    bold: true,
    fill: green,
    anchor: "middle",
  });
  c.path("M862 1600H973", { stroke: purple });
  card(1487, 1290, 463, 137, green, "#ecf7ec", "Restored document", [
    "Saved to the path you choose",
    "(Browse opens in the redacted file's folder)",
  ]);
  card(1487, 1450, 463, 105, purple, "#f3edfc", "Needed for either path", [
    ".rcpt file and its recovery password",
  ]);
  card(
    1487,
    1578,
    463,
    122,
    red,
    "#fdeeee",
    "Refused",
    ["Wrong password or tampered container;", "unrated returned file; standalone images"],
    { dash: true },
  );
  c.path("M1400 1356H1485");
  c.path("M1400 1580H1442V1392H1485");
  const key = [
    ["Your inputs", "#eef4ff", blue],
    ["Frontend (TypeScript)", "#e6f6f9", teal],
    ["Backend (Rust)", "#fff5ea", orange],
    ["Encrypted recovery / restore", "#f3edfc", purple],
    ["Documents", "#ecf7ec", green],
    ["Not in the GUI path / external", "#f4f5f7", grey],
  ];
  c.text(50, 1747, "Key:", { size: 16, bold: true });
  let x = 110;
  for (const [label, fill, stroke] of key) {
    c.box(x, 1732, 20, 18, { fill, stroke, r: 4 });
    c.text(x + 28, 1747, label, { size: 16, fill: "#4a5568" });
    x += 62 + label.length * 8.6;
  }
  return c;
}

// ---------------------------------------------------------------- workflow --
function workflow() {
  const c = canvas(1500, 2000, 4 / 3, "#ffffff");
  const blue = "#3b6fd4",
    orange = "#d9701a",
    purple = "#7c4dc4",
    green = "#2e8b3e";
  c.text(750, 85, "Redactify", { size: 52, bold: true, anchor: "middle" });
  c.text(750, 132, "Offline document redaction. Redactify never sends your document anywhere.", {
    size: 22,
    fill: "#5b6472",
    anchor: "middle",
  });
  const step = (y, h, n, title, colour, fill) => {
    const b = c.box(90, y, 1324, h, { fill, stroke: colour });
    c.raw(`<circle cx="141" cy="${y + 54}" r="25" fill="${colour}"/>`);
    c.text(141, y + 62, String(n), { size: 22, bold: true, fill: "#fff", anchor: "middle" });
    c.text(190, y + 64, title, {
      size: 29,
      bold: true,
      fill: colour === blue ? blue : colour === orange ? "#b35a0e" : purple,
    });
    return b;
  };
  const body = { size: 22, step: 37, pad: 100 };
  c.lines(
    step(186, 156, 1, "Choose a document", blue, "#eef4ff"),
    286,
    [
      "PDF, DOCX, XLSX, PPTX, TXT, CSV, JSON, Markdown, HTML",
      "PNG, JPEG, TIFF, BMP, GIF (read with local OCR)",
    ],
    body,
  );
  c.path("M752 342V392");
  c.lines(
    step(394, 202, 2, "Say what to redact", blue, "#eef4ff"),
    495,
    [
      "Built-in presets: Personally Identifiable Information, Financial, Credentials, Legal, Project",
      "Your own words, phrases or regular expressions, and imported reference lists",
      "Auto-Detect suggestions you choose; Analyse Document to review the matches",
    ],
    body,
  );
  c.path("M752 596V646");
  step(648, 282, 3, "Choose how to replace it", blue, "#eef4ff");
  const a = c.box(126, 746, 602, 160, { fill: "#fff", stroke: "#b7ccf0", r: 12 });
  c.text(150, 782, "Replacement style", { size: 21, bold: true });
  [
    ["Fixed", "[RDT]  (the tag is configurable)"],
    ["Labelled", "[RDT-SSN-0001]"],
    ["Blank", "spaces, same length (PDF default)"],
  ].forEach(([k, v], i) => {
    c.text(150, 819 + i * 31, k, { size: 20, bold: true });
    c.text(270, 819 + i * 31, v, { size: 20, limit: a.x + a.w - 8 });
  });
  const r = c.box(776, 746, 602, 160, { fill: "#fff", stroke: "#b7ccf0", r: 12 });
  c.text(800, 782, "Reversibility", { size: 21, bold: true });
  c.text(800, 819, "Irreversible", { size: 20, bold: true });
  c.text(948, 819, "default: no way back, no recovery file", { size: 20, limit: r.x + r.w - 8 });
  c.text(800, 850, "Reversible", { size: 20, bold: true });
  c.text(948, 850, "encrypted recovery file; password", { size: 20, limit: r.x + r.w - 8 });
  c.text(948, 881, "of 12+ characters", { size: 20 });
  c.path("M752 930V978");
  step(980, 162, 4, "Redactify processes it, entirely offline", orange, "#fff5ea");
  [
    [150, 249, "Match the rules"],
    [511, 352, "Replace in the document"],
    [932, 288, "Re-open and verify"],
  ].forEach(([x, w, s]) => {
    c.box(x, 1076, w, 46, { fill: "#fff", stroke: "#e6a56a", r: 23 });
    c.text(x + w / 2, 1106, s, {
      size: 20,
      bold: true,
      fill: "#8a470c",
      anchor: "middle",
      limit: x + w - 6,
    });
  });
  c.path("M399 1099H509", { stroke: orange });
  c.path("M863 1099H930", { stroke: orange });
  c.box(60, 1212, 1384, 415, { stroke: "#9aa1ad", dash: true, r: 22 });
  c.path("M752 1142V1182", { arrow: false });
  c.path("M406 1182H1098", { arrow: false });
  c.path("M406 1182V1252", { stroke: green, arrow: false });
  c.path("M1098 1182V1252", { stroke: purple, arrow: false });
  c.box(553, 1198, 400, 28, { fill: "#fff", r: 0 });
  c.text(753, 1219, "saved side by side in the folder you choose", {
    size: 18.5,
    bold: true,
    fill: "#5b6472",
    anchor: "middle",
  });
  const out = c.box(96, 1254, 632, 337, { fill: "#ecf7ec", stroke: green });
  c.text(126, 1301, "Redacted output", { size: 28, bold: true, fill: green });
  c.text(126, 1341, "report-redacted.docx", { size: 22, bold: true });
  c.lines(
    out,
    1375,
    [
      "Same format as the input. Safe to hand on only as far",
      "as your rules reach: check the verification report.",
    ],
    { size: 20, step: 27, pad: 30 },
  );
  c.box(126, 1428, 572, 140, { fill: "#fff", stroke: "#b5dcb9", r: 12 });
  c.text(147, 1465, "before  SSN 123-45-6789", { size: 20, fill: "#5b6472" });
  c.text(147, 1501, "after    SSN [RDT-SSN-0001]   (Labelled mode)", {
    size: 20,
    bold: true,
    limit: 690,
  });
  c.text(147, 1541, "The source file is never changed.", {
    size: 18,
    italic: true,
    fill: "#5b6472",
  });
  const rec = c.box(776, 1254, 632, 337, { fill: "#f3edfc", stroke: purple });
  c.text(806, 1301, "Recovery file", { size: 28, bold: true, fill: purple });
  c.text(806, 1341, "report-redacted.docx.rcpt", { size: 22, bold: true });
  c.lines(
    rec,
    1375,
    [
      "Encrypted with AES-256-GCM; key from your",
      "password via Argon2id. Holds the original values",
      "and a fingerprint of the redacted file.",
    ],
    { size: 20, step: 27, pad: 30 },
  );
  c.lines(
    rec,
    1475,
    [
      "Reversible mode only. Keep it and the password",
      "private; never share them with the redacted file.",
    ],
    { size: 20, step: 27, pad: 30, bold: true, fill: "#5b2e9e" },
  );
  c.text(806, 1541, "No password, no way back.", { size: 18, italic: true, fill: "#5b6472" });
  c.path("M406 1591V1680", { stroke: green });
  c.path("M1098 1591V1680", { stroke: purple });
  const five = step(1682, 226, 5, "Restore later (optional)", purple, "#f3edfc");
  c.lines(
    five,
    1788,
    [
      "Unchanged redacted file + its .rcpt file + password: the original values go back exactly.",
      "Edited copy (for example from an AI): exact restore is refused. Labelled, reversible jobs in",
      "DOCX, TXT, Markdown, CSV, JSON, HTML, PPTX, XLSX or PDF can rehydrate it after you approve.",
      {
        s: "Standalone images cannot be restored: painted-out pixels are not recovered.",
        bold: true,
        fill: "#9b2c2c",
      },
    ],
    { size: 21, step: 33, pad: 100 },
  );
  c.text(
    750,
    1962,
    "No network access | Windows 10/11 | AES-256-GCM + Argon2id | TXT, CSV, JSON, MD, HTML, PDF, DOCX, XLSX, PPTX, images",
    { size: 17, fill: "#5b6472", anchor: "middle" },
  );
  return c;
}

// ------------------------------------------------------------ social cards --
const CYAN = "#22d3ee",
  VIOLET = "#a78bfa",
  PINK = "#f472b6",
  AMBER = "#fbbf24",
  LIME = "#a3e635",
  SOFT = "#cdd5ff";

function socialBase(badge, badgeWidth) {
  const c = canvas(1080, 1350, 1, "#0a0e2a");
  c.raw(
    `<defs><linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#0a0e2a"/><stop offset=".5" stop-color="#26106a"/><stop offset="1" stop-color="#5b1a8a"/></linearGradient><radialGradient id="glow"><stop offset="0" stop-color="#2778b8" stop-opacity=".85"/><stop offset="1" stop-color="#2778b8" stop-opacity="0"/></radialGradient><linearGradient id="pill" x1="0" x2="1"><stop offset="0" stop-color="${CYAN}"/><stop offset="1" stop-color="${VIOLET}"/></linearGradient></defs><rect width="1080" height="1350" fill="url(#bg)"/><circle cx="1020" cy="120" r="430" fill="url(#glow)"/>`,
  );
  c.box(60, 56, badgeWidth, 46, { fill: "url(#pill)", r: 23 });
  c.text(60 + badgeWidth / 2, 87, badge, {
    size: 21,
    bold: true,
    fill: "#0a0e2a",
    anchor: "middle",
  });
  return c;
}

const panel = (c, x, y, w, h, stroke, fill = "rgba(255,255,255,0.08)") =>
  c.box(x, y, w, h, { fill, stroke, r: 26, sw: 2.5 });

function twoOutputs(c, top, leftLines, rightLines) {
  c.path(`M540 ${top - 70}V${top - 48}`, { stroke: "#cdd5ff", arrow: false });
  c.path(`M290 ${top - 48}H790`, { stroke: "#cdd5ff", arrow: false });
  c.path(`M290 ${top - 48}V${top - 8}`, { stroke: LIME });
  c.path(`M790 ${top - 48}V${top - 8}`, { stroke: PINK });
  const left = panel(c, 60, top, 460, 150, LIME),
    right = panel(c, 560, top, 460, 150, PINK);
  c.text(92, top + 52, "Redacted file", { size: 32, bold: true, fill: LIME });
  c.text(592, top + 52, ".rcpt file", { size: 32, bold: true, fill: PINK });
  c.lines(left, top + 94, leftLines, { size: 21, step: 29, pad: 32, fill: "#fff" });
  c.lines(right, top + 94, rightLines, { size: 21, step: 29, pad: 32, fill: "#fff" });
}

function footer(c) {
  c.text(540, 1330, "No cloud. No network. Your files stay on your PC.", {
    size: 23,
    bold: true,
    fill: SOFT,
    anchor: "middle",
  });
}

function howItWorks() {
  const c = socialBase("REDACTIFY", 206);
  c.text(60, 176, "Redact it.", { size: 70, bold: true, fill: "#fff" });
  c.text(60, 248, "Share it.", { size: 70, bold: true, fill: CYAN });
  c.text(60, 320, "Restore it.", { size: 70, bold: true, fill: PINK });
  c.text(60, 366, "Offline document redaction for Windows", { size: 27, fill: SOFT });
  const step = (y, h, n, colour, title, lines) => {
    const b = panel(c, 60, y, 960, h, colour);
    c.raw(`<circle cx="128" cy="${y + 65}" r="36" fill="${colour}"/>`);
    c.text(128, y + 78, String(n), { size: 38, bold: true, fill: "#0a0e2a", anchor: "middle" });
    c.text(190, y + 60, title, { size: 36, bold: true, fill: "#fff" });
    c.lines(b, y + 98, lines, { size: 23, step: 31, pad: 130, fill: SOFT });
  };
  step(404, 128, 1, CYAN, "Pick a document", [
    "PDF, Office, text, CSV, JSON, Markdown, HTML, images",
  ]);
  c.path("M540 534V562", { stroke: CYAN });
  step(566, 150, 2, VIOLET, "Say what to hide", [
    "Built-in presets, your own words or regex.",
    "Analyse to review the matches first.",
  ]);
  c.path("M540 718V746", { stroke: VIOLET });
  step(750, 184, 3, AMBER, "Redact. Offline. Checked.", [
    "The output is re-opened and re-checked against your rules.",
  ]);
  c.box(190, 862, 790, 56, { fill: "#0a0e2a", stroke: AMBER, r: 16 });
  c.text(214, 898, "SSN 123-45-6789  →  SSN [RDT-SSN-0001]", {
    size: 24,
    bold: true,
    fill: "#fff",
    limit: 970,
  });
  twoOutputs(
    c,
    1004,
    ["Same format as the input.", "This is the one you share."],
    ["Encrypted recovery file.", "Reversible mode only."],
  );
  const last = panel(c, 60, 1172, 960, 130, CYAN);
  c.text(92, 1214, "Restore later: unchanged file + .rcpt + password", {
    size: 28,
    bold: true,
    fill: CYAN,
    limit: 1012,
  });
  c.lines(
    last,
    1250,
    [
      "Edited copy? Labelled reversible jobs can rehydrate it after",
      "you approve (text, Office, PDF). Images cannot be restored.",
    ],
    { size: 22, step: 29, pad: 32, fill: SOFT },
  );
  footer(c);
  return c;
}

function underTheHood() {
  const c = socialBase("UNDER THE HOOD", 236);
  c.text(60, 176, "Built to keep", { size: 66, bold: true, fill: "#fff" });
  c.text(60, 246, "your data home.", { size: 66, bold: true, fill: CYAN });
  c.text(60, 296, "TypeScript on the surface. Rust underneath.", { size: 28, fill: SOFT });
  const front = panel(c, 60, 330, 960, 128, CYAN);
  c.text(92, 380, "Frontend  TypeScript + React", { size: 33, bold: true, fill: CYAN });
  c.lines(front, 420, ["The window you click. Matched values are masked in its preview."], {
    size: 23,
    pad: 32,
    fill: SOFT,
  });
  c.path("M540 458V528", { stroke: SOFT });
  c.text(570, 490, "typed Tauri IPC", { size: 22, bold: true, fill: SOFT });
  panel(c, 60, 532, 960, 346, AMBER);
  c.text(92, 580, "Backend  Rust, fully offline", { size: 34, bold: true, fill: AMBER });
  const module_ = (x, y, colour, title, lines) => {
    const b = c.box(x, y, 448, 100, { fill: "#0a0e2a", stroke: colour, r: 18 });
    c.text(x + 22, y + 38, title, { size: 25, bold: true, fill: colour });
    c.lines(b, y + 65, lines, { size: 18.5, step: 22, pad: 22, fill: SOFT });
  };
  module_(84, 610, CYAN, "Rule matcher", [
    "Literal, phrase and regex rules,",
    "presets and suggestions",
  ]);
  module_(548, 610, LIME, "Format adapters", [
    "PDF, DOCX, XLSX, PPTX, text,",
    "images and scans (local OCR)",
  ]);
  module_(84, 730, VIOLET, "Verifier", ["Re-opens the output and", "re-runs your rules on it"]);
  module_(548, 730, PINK, "Crypto", ["Argon2id key from your password,", "AES-256-GCM container"]);
  c.text(92, 862, "Python: a separate reference engine used for testing, not in this path", {
    size: 18,
    fill: "#aab3e6",
    limit: 1012,
  });
  twoOutputs(
    c,
    948,
    ["Same format. Tags like", { s: "[RDT-SSN-0001]", bold: true }],
    ["Encrypted, saved beside", "the output (reversible)"],
  );
  const ai = panel(c, 60, 1120, 960, 178, VIOLET);
  c.text(92, 1166, "Use it with any AI", { size: 32, bold: true, fill: VIOLET });
  c.lines(
    ai,
    1204,
    [
      "The AI sees tags, not the matched values. Exact restore needs the",
      "unchanged file + .rcpt + password. Images cannot be restored.",
    ],
    { size: 22, step: 29, pad: 32, fill: "#fff" },
  );
  c.lines(ai, 1270, ["AI-edited copy? Labelled reversible jobs: rehydrate after approval."], {
    size: 22,
    pad: 32,
    bold: true,
    fill: PINK,
  });
  footer(c);
  return c;
}

const diagrams = {
  redactify_architecture: architecture,
  workflow,
  redactify_social_how_it_works: howItWorks,
  redactify_social_under_the_hood: underTheHood,
};

const browser = await chromium.launch();
let overflows = 0;
for (const [name, draw] of Object.entries(diagrams)) {
  const c = draw();
  const page = await browser.newPage({
    viewport: { width: c.width, height: c.height },
    deviceScaleFactor: c.scale,
  });
  await page.setContent(`<body style="margin:0">${c.svg()}</body>`);
  const bad = await page.evaluate(
    (width) =>
      [...document.querySelectorAll("text")]
        .map((node) => ({ node, box: node.getBBox() }))
        .filter(
          ({ node, box }) =>
            box.x < 0 || box.x + box.width > Number(node.dataset.limit ?? width - 4),
        )
        .map(
          ({ node, box }) =>
            `${node.textContent} (+${Math.round(box.x + box.width - Number(node.dataset.limit ?? width - 4))}px)`,
        ),
    c.width,
  );
  for (const line of bad) console.log(`${name}: overflows: ${line}`);
  overflows += bad.length;
  await page.screenshot({ path: `docs/assets/${name}.png` });
  await page.close();
}
await browser.close();
console.log(
  overflows === 0
    ? "ok: 4 diagrams written, no overflowing text"
    : `FAILED: ${overflows} overflowing line(s)`,
);
process.exit(overflows === 0 ? 0 : 1);
