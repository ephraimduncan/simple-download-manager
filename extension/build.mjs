#!/usr/bin/env node
/**
 * Single-codebase builder for the Simple Download Manager browser extension:
 * - dist/chrome/   (Chrome MV3 WebExtension)
 * - dist/firefox/  (Firefox MV3 WebExtension)
 * - dist/safari/   (Safari Web Extension resources + Swift native handler)
 */

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.dirname(fileURLToPath(import.meta.url));
const DIST = path.join(ROOT, "dist");

// Public key that fixes the Chrome and Edge extension ID at bcbahoblgdghhnkloclmlbgfgbjkjkca, so the
// native messaging host manifest can name it in allowed_origins.
const CHROME_PUBLIC_KEY =
  "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAjErsMxVZMtiXOVGuGOq2EKYFZdZRhTrktmszsezvZq4qlL3kVTbM1PDJJoKREeNyQTj74ORpXK3JO5Cg9GDfQJMUNmT+dgEgX8CgMCOZ/tualGVmfik5szRJHzhCga38x1x8osSGdi0wYLygUM5AlnJFHgNWNNFEZSnLLRoxK0rWZdiSdA8/dugEggwOrcVmi5EuIBtYqi2RjWKgpDWyKuZ7lY7mQeB2gogw7NlpRWNG5v9srCdGdIv/ZJuRAm/Lvw8dYapHg5CkUthKbIagW+1Q3pY14jDtsOrCFlT4aiRQO2lzfj1i7zl/ztRdRE33qtAbhOZUjbUxpIBZCFj5/QIDAQAB";

const BASE_MANIFEST = {
  manifest_version: 3,
  name: "Simple Download Manager",
  version: "0.1.0",
  description: "Send downloads, page files and videos to Simple Download Manager on your Mac.",
  permissions: ["downloads", "cookies", "nativeMessaging", "storage", "tabs", "activeTab", "webRequest"],
  host_permissions: ["<all_urls>"],
  action: {
    default_title: "Simple Download Manager",
    default_popup: "popup/popup.html",
    default_icon: {
      "16": "icons/icon-16.png",
      "32": "icons/icon-32.png",
    },
  },
  icons: {
    "16": "icons/icon-16.png",
    "32": "icons/icon-32.png",
    "48": "icons/icon-48.png",
    "128": "icons/icon-128.png",
  },
  content_scripts: [
    {
      matches: ["http://*/*", "https://*/*"],
      js: ["content.js"],
      run_at: "document_idle",
    },
  ],
};

function makeManifest(target) {
  const m = structuredClone(BASE_MANIFEST);
  if (target === "chrome") {
    m.key = CHROME_PUBLIC_KEY;
    m.background = { service_worker: "background.js", type: "module" };
  } else if (target === "firefox") {
    m.background = { scripts: ["background.js"], type: "module" };
    m.browser_specific_settings = {
      gecko: {
        id: "simple-download-manager@ephraimduncan",
        strict_min_version: "142.0",
        // Page links and cookies go only to the app on this Mac, never to a server.
        data_collection_permissions: { required: ["none"] },
      },
    };
  } else if (target === "safari") {
    m.background = { service_worker: "background.js", type: "module", persistent: false };
    m.permissions = ["downloads", "cookies", "nativeMessaging", "storage", "tabs", "activeTab"];
  }
  return m;
}

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c ^= buf[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (c & 1 ? 0xedb88320 : 0);
  }
  return (c ^ 0xffffffff) >>> 0;
}

import zlib from "node:zlib";

function encodePng(w, h, rgba) {
  const raw = Buffer.alloc((w * 4 + 1) * h);
  for (let y = 0; y < h; y++) {
    raw[y * (w * 4 + 1)] = 0;
    rgba.copy(raw, y * (w * 4 + 1) + 1, y * w * 4, (y + 1) * w * 4);
  }
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length, 0);
    const t = Buffer.from(type, "ascii");
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([t, data])), 0);
    return Buffer.concat([len, t, data, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  return Buffer.concat([
    sig,
    chunk("IHDR", ihdr),
    chunk("IDAT", zlib.deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** The toolbar icon: a white arrow dropping into a tray on a clay rounded square, 4x4 supersampled. */
function renderIconPng(size) {
  const rgba = Buffer.alloc(size * size * 4);
  const inSquare = (x, y) => {
    const r = 0.22;
    const lo = 0.04;
    const hi = 0.96;
    const cx = Math.min(Math.max(x, lo + r), hi - r);
    const cy = Math.min(Math.max(y, lo + r), hi - r);
    return x >= lo && x <= hi && y >= lo && y <= hi && (x - cx) ** 2 + (y - cy) ** 2 <= r * r;
  };
  const inGlyph = (x, y) => {
    const stem = Math.abs(x - 0.5) < 0.055 && y >= 0.2 && y <= 0.6;
    const dy = y - 0.42;
    const chevron = dy >= 0 && dy <= 0.2 && Math.abs(Math.abs(x - 0.5) - (0.2 - dy)) < 0.06;
    const trayBottom = y >= 0.71 && y <= 0.79 && x >= 0.24 && x <= 0.76;
    const trayLeft = x >= 0.24 && x <= 0.32 && y >= 0.57 && y <= 0.79;
    const trayRight = x >= 0.68 && x <= 0.76 && y >= 0.57 && y <= 0.79;
    return stem || chevron || trayBottom || trayLeft || trayRight;
  };
  const clay = [0xa4, 0x4c, 0x26];
  const n = 4;
  for (let py = 0; py < size; py++) {
    for (let px = 0; px < size; px++) {
      let square = 0;
      let glyph = 0;
      for (let sy = 0; sy < n; sy++) {
        for (let sx = 0; sx < n; sx++) {
          const x = (px + (sx + 0.5) / n) / size;
          const y = (py + (sy + 0.5) / n) / size;
          if (inSquare(x, y)) {
            square++;
            if (inGlyph(x, y)) glyph++;
          }
        }
      }
      const idx = (py * size + px) * 4;
      if (square === 0) continue;
      const w = glyph / square;
      for (let c = 0; c < 3; c++) rgba[idx + c] = Math.round(clay[c] * (1 - w) + 255 * w);
      rgba[idx + 3] = Math.round((255 * square) / (n * n));
    }
  }
  return encodePng(size, size, rgba);
}

function bundleEntry(entry, outfile, format = "esm") {
  execFileSync("bun", ["build", entry, "--outfile", outfile, "--target", "browser", "--format", format], {
    stdio: "inherit",
  });
}

function buildTarget(target) {
  const out = path.join(DIST, target);
  const resRoot = target === "safari" ? path.join(out, "Resources") : out;
  fs.rmSync(out, { recursive: true, force: true });
  fs.mkdirSync(path.join(resRoot, "popup"), { recursive: true });
  fs.mkdirSync(path.join(resRoot, "icons"), { recursive: true });

  bundleEntry(path.join(ROOT, "src/background.ts"), path.join(resRoot, "background.js"));
  // Browsers run content scripts as classic scripts, where an ES module export is a syntax error.
  bundleEntry(path.join(ROOT, "src/content.ts"), path.join(resRoot, "content.js"), "iife");
  bundleEntry(path.join(ROOT, "src/popup/popup.ts"), path.join(resRoot, "popup/popup.js"));

  fs.copyFileSync(path.join(ROOT, "src/popup/popup.html"), path.join(resRoot, "popup/popup.html"));
  fs.copyFileSync(path.join(ROOT, "src/popup/popup.css"), path.join(resRoot, "popup/popup.css"));

  for (const sz of [16, 32, 48, 128]) {
    fs.writeFileSync(path.join(resRoot, `icons/icon-${sz}.png`), renderIconPng(sz));
  }

  fs.writeFileSync(
    path.join(resRoot, "manifest.json"),
    JSON.stringify(makeManifest(target), null, 2) + "\n",
  );

  if (target === "safari") {
    fs.copyFileSync(
      path.join(ROOT, "safari/SafariWebExtensionHandler.swift"),
      path.join(out, "SafariWebExtensionHandler.swift"),
    );
    fs.copyFileSync(
      path.join(ROOT, "safari/Info.plist"),
      path.join(out, "Info.plist"),
    );
  }
  console.log(`Built ${target} extension -> ${out}`);
}

for (const target of ["chrome", "firefox", "safari"]) {
  buildTarget(target);
}
