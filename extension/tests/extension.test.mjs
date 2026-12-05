import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

import {
  classifyFile,
  formatBytes,
  isDownloadableUrl,
  matchesPopupTab,
} from "../src/shared/classifier.ts";
import {
  initialHandshakeState,
  stepHandshake,
} from "../src/shared/handshake.ts";
import { PROTOCOL_VERSION } from "../src/shared/protocol.ts";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

test("handshake state machine: connect -> ack -> flush queued -> heartbeat -> disconnect backoff", () => {
  let seq = 0;
  const next = () => ++seq;
  let state = initialHandshakeState();

  // Sending while disconnected opens port, sends hello, and queues the request
  const r1 = stepHandshake(
    state,
    {
      tag: "send",
      request: { type: "get_status" },
      nowMs: 1000,
      browser: "chrome",
    },
    next,
  );
  state = r1.state;
  assert.equal(state.tag, "awaiting_ack");
  assert.equal(state.attempt, 1);
  assert.equal(state.queued.length, 1);
  assert.equal(r1.effects[0].tag, "open_port");
  assert.equal(r1.effects[1].tag, "post_message");

  // Stale hello_ack with wrong attempt is ignored
  const stale = stepHandshake(
    state,
    {
      tag: "host_message",
      nowMs: 1200,
      message: {
        type: "hello_ack",
        protocol_version: PROTOCOL_VERSION,
        app_version: "0.1.0",
        attempt: 99,
        accepted: true,
      },
    },
    next,
  );
  assert.equal(stale.state.tag, "awaiting_ack");
  assert.equal(stale.effects.length, 0);

  // Matching hello_ack transitions to connected and flushes queued request
  const r2 = stepHandshake(
    state,
    {
      tag: "host_message",
      nowMs: 1250,
      message: {
        type: "hello_ack",
        protocol_version: PROTOCOL_VERSION,
        app_version: "0.1.0",
        attempt: 1,
        accepted: true,
      },
    },
    next,
  );
  state = r2.state;
  assert.equal(state.tag, "connected");
  assert.ok(r2.effects.some((e) => e.tag === "post_message" && e.message.type === "get_status"));

  // Disconnect moves to backoff with timer
  const r3 = stepHandshake(
    state,
    { tag: "host_disconnected", reason: "eof", nowMs: 2000 },
    next,
  );
  state = r3.state;
  assert.equal(state.tag, "backoff");
  assert.equal(r3.effects[0].tag, "schedule_timer");

  // Timer fires and reconnects
  const r4 = stepHandshake(
    state,
    { tag: "timer", attempt: state.attempt, nowMs: 3100, browser: "chrome" },
    next,
  );
  assert.equal(r4.state.tag, "awaiting_ack");
  assert.equal(r4.effects[0].tag, "open_port");
});

test("classifier maps extensions, compound archives, MIME types, and popup filter tabs", () => {
  assert.equal(classifyFile("https://example.com/talk.mov"), "video");
  assert.equal(classifyFile("https://example.com/archive.tar.gz"), "compressed");
  assert.equal(classifyFile("https://sec.gov/2025-annual-report.pdf"), "documents");
  assert.equal(classifyFile("https://github.com/org/repo/releases/app.dmg"), "programs");
  assert.equal(classifyFile("https://example.com/stream", "video/mp4"), "video");
  assert.equal(isDownloadableUrl("magnet:?xt=urn:btih:123456"), true);
  assert.equal(isDownloadableUrl("https://example.com/index.html"), false);

  const zipFile = {
    id: "1",
    url: "https://example.com/code.zip",
    filename: "code.zip",
    category: "compressed",
    sizeBytes: 18_000_000,
    mimeType: null,
    quality: null,
    source: "link",
  };
  assert.equal(matchesPopupTab(zipFile, "all"), true);
  assert.equal(matchesPopupTab(zipFile, "archives"), true);
  assert.equal(matchesPopupTab(zipFile, "video"), false);
  assert.equal(formatBytes(421_000_000), "421 MB");
});

test("build produces valid Chrome MV3, Firefox MV3, and Safari Web Extension outputs", () => {
  const chromeManifest = JSON.parse(
    fs.readFileSync(path.join(ROOT, "dist/chrome/manifest.json"), "utf8"),
  );
  assert.equal(chromeManifest.manifest_version, 3);
  assert.equal(chromeManifest.background.service_worker, "background.js");

  const ffManifest = JSON.parse(
    fs.readFileSync(path.join(ROOT, "dist/firefox/manifest.json"), "utf8"),
  );
  assert.equal(ffManifest.manifest_version, 3);
  assert.equal(ffManifest.browser_specific_settings.gecko.id, "simple-download-manager@ephraimduncan");

  const safariManifest = JSON.parse(
    fs.readFileSync(path.join(ROOT, "dist/safari/Resources/manifest.json"), "utf8"),
  );
  assert.equal(safariManifest.manifest_version, 3);
  assert.ok(fs.existsSync(path.join(ROOT, "dist/safari/SafariWebExtensionHandler.swift")));
  assert.ok(fs.existsSync(path.join(ROOT, "dist/safari/Info.plist")));

  // Content scripts load as classic scripts in every browser, so the bundle must parse as one.
  for (const dir of ["chrome", "firefox", "safari/Resources"]) {
    const code = fs.readFileSync(path.join(ROOT, `dist/${dir}/content.js`), "utf8");
    assert.doesNotThrow(() => new vm.Script(code), `dist/${dir}/content.js is not a classic script`);
  }
});
