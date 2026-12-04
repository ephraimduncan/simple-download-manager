#!/usr/bin/env node
/**
 * Single-codebase builder for Haul's browser extension:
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

const BASE_MANIFEST = {
  manifest_version: 3,
  name: "Haul",
  version: "0.1.0",
  description: "Catch downloads, inspect page files, and send videos to Haul on macOS.",
  permissions: ["downloads", "cookies", "nativeMessaging", "storage", "tabs", "activeTab", "webRequest"],
  host_permissions: ["<all_urls>"],
  action: {
    default_title: "Haul",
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
    m.background = { service_worker: "background.js", type: "module" };
  } else if (target === "firefox") {
    m.background = { scripts: ["background.js"], type: "module" };
    m.browser_specific_settings = {
      gecko: {
        id: "haul@haul.app",
        strict_min_version: "121.0",
      },
    };
  } else if (target === "safari") {
    m.background = { service_worker: "background.js", type: "module", persistent: false };
    m.permissions = ["downloads", "cookies", "nativeMessaging", "storage", "tabs", "activeTab"];
  }
  return m;
}

// Generate crisp PNG icons (Haul evergreen rounded square with white download tray glyph) using minimal PNG encoder.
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

function renderIconPng(size) {
  const rgba = Buffer.alloc(size * size * 4);
  const s = size;
  for (let y = 0; y < s; y++) {
    for (let x = 0; x < s; x++) {
      const nx = (x + 0.5) / s;
      const ny = (y + 0.5) / s;
      // Draw minimalist Haul download arrow + tray in #131715
      const inStem = Math.abs(nx - 0.5) < 0.065 && ny >= 0.14 && ny <= 0.62;
      const dyArrow = ny - 0.45;
      const inChevron =
        dyArrow >= 0 &&
        dyArrow <= 0.22 &&
        Math.abs(Math.abs(nx - 0.5) - (0.22 - dyArrow)) < 0.075;
      const inTrayBottom = ny >= 0.78 && ny <= 0.88 && nx >= 0.14 && nx <= 0.86;
      const inTrayLeft = nx >= 0.14 && nx <= 0.24 && ny >= 0.60 && ny <= 0.88;
      const inTrayRight = nx >= 0.76 && nx <= 0.86 && ny >= 0.60 && ny <= 0.88;
      const on = inStem || inChevron || inTrayBottom || inTrayLeft || inTrayRight;
      const idx = (y * s + x) * 4;
      if (on) {
        rgba[idx] = 0x13;
        rgba[idx + 1] = 0x17;
        rgba[idx + 2] = 0x15;
        rgba[idx + 3] = 0xff;
      }
    }
  }
  return encodePng(s, s, rgba);
}

function bundleEntry(entry, outfile) {
  execFileSync("bun", ["build", entry, "--outfile", outfile, "--target", "browser", "--format", "esm"], {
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
  bundleEntry(path.join(ROOT, "src/content.ts"), path.join(resRoot, "content.js"));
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
