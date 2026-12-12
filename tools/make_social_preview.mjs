// Renders docs/assets/social-preview.png (1280x640, GitHub's recommended size)
// from the banner. Development aid; needs the Playwright Chromium. No network.
//   node tools/make_social_preview.mjs
import { chromium } from "playwright";
import { readFileSync } from "node:fs";

const banner = readFileSync("src-tauri/icons/redactify-banner.png").toString("base64");
const html = `<body style="margin:0;width:1280px;height:640px;background:#0f2a43;display:flex;flex-direction:column;
align-items:center;justify-content:center;font-family:'Segoe UI',Arial,sans-serif;color:#fff">
<img src="data:image/png;base64,${banner}" style="width:1100px;border-radius:16px">
<div style="margin-top:36px;font-size:40px;font-weight:700">Offline document redaction for Windows</div>
<div style="margin-top:14px;font-size:26px;color:#a9c4dc">PDF · DOCX · XLSX · PPTX · images with OCR · reversible AES-256-GCM recovery · no network</div></body>`;
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1280, height: 640 } });
await page.setContent(html);
await page.screenshot({ path: "docs/assets/social-preview.png" });
await browser.close();
