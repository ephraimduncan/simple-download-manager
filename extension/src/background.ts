/**
 * Simple Download Manager MV3 background service worker / event page.
 *
 * Responsibilities:
 * - Maintains the explicit native-messaging handshake state machine to com.ephraimduncan.simpledownloadmanager
 * - Intercepts browser downloads (downloads.onCreated) and routes them to the app with cookies + referrer
 * - Tracks detected downloadable & media files per tab and updates the badge count
 * - Serves popup requests (list files, start selected downloads, open settings, toggle capture)
 */

import { browserDisplayName, detectBrowserKind, ext } from "./shared/browser.ts";
import { classifyFile, filenameFromUrl } from "./shared/classifier.ts";
import {
  type HandshakeEffect,
  type HandshakeState,
  initialHandshakeState,
  stepHandshake,
} from "./shared/handshake.ts";
import {
  type AddDownloadItem,
  DEFAULT_EXTENSION_SETTINGS,
  type DetectedFile,
  type ExtensionSettings,
  type HostRequest,
  type HostResponse,
  NATIVE_HOST_NAME,
} from "./shared/protocol.ts";

const browserKind = detectBrowserKind();
const browserLabel = browserDisplayName(browserKind);

let attemptSeq = 0;
let handshake: HandshakeState = initialHandshakeState();
// eslint-disable-next-line @typescript-eslint/no-explicit-any
let nativePort: any = null;
let settings: ExtensionSettings = { ...DEFAULT_EXTENSION_SETTINGS };

const tabFiles = new Map<number, Map<string, DetectedFile>>();
const activeTimers = new Map<number, ReturnType<typeof setTimeout>>();

function nextAttempt(): number {
  attemptSeq += 1;
  return attemptSeq;
}

function clearTimers(): void {
  for (const t of activeTimers.values()) clearTimeout(t);
  activeTimers.clear();
}

function dispatchHandshake(
  event: Parameters<typeof stepHandshake>[1],
): void {
  const res = stepHandshake(handshake, event, nextAttempt);
  handshake = res.state;
  for (const eff of res.effects) {
    runEffect(eff);
  }
}

function runEffect(eff: HandshakeEffect): void {
  switch (eff.tag) {
    case "open_port": {
      if (nativePort) {
        try {
          nativePort.disconnect();
        } catch {
          // Ignore already disconnected port.
        }
        nativePort = null;
      }
      if (ext?.runtime?.connectNative) {
        try {
          nativePort = ext.runtime.connectNative(NATIVE_HOST_NAME);
          nativePort.onMessage.addListener((msg: HostResponse) => {
            dispatchHandshake({ tag: "host_message", message: msg, nowMs: Date.now() });
          });
          nativePort.onDisconnect.addListener(() => {
            const err = ext?.runtime?.lastError?.message ?? "disconnected";
            nativePort = null;
            dispatchHandshake({ tag: "host_disconnected", reason: err, nowMs: Date.now() });
          });
        } catch (err) {
          nativePort = null;
          dispatchHandshake({
            tag: "host_disconnected",
            reason: String(err),
            nowMs: Date.now(),
          });
        }
      }
      break;
    }
    case "post_message": {
      if (nativePort) {
        try {
          nativePort.postMessage(eff.message);
          return;
        } catch {
          nativePort = null;
        }
      }
      // Safari Web Extension fallback uses sendNativeMessage per request when persistent port isn't open.
      if (ext?.runtime?.sendNativeMessage) {
        try {
          const maybePromise = ext.runtime.sendNativeMessage(
            NATIVE_HOST_NAME,
            eff.message,
            (resp: HostResponse) => {
              if (resp) {
                dispatchHandshake({ tag: "host_message", message: resp, nowMs: Date.now() });
              }
            },
          );
          if (maybePromise && typeof maybePromise.then === "function") {
            maybePromise
              .then((resp: HostResponse) => {
                if (resp) {
                  dispatchHandshake({ tag: "host_message", message: resp, nowMs: Date.now() });
                }
              })
              .catch((err: unknown) => {
                dispatchHandshake({
                  tag: "host_disconnected",
                  reason: String(err),
                  nowMs: Date.now(),
                });
              });
          }
        } catch {
          // Handled by timeout timer.
        }
      }
      break;
    }
    case "schedule_timer": {
      clearTimers();
      const handle = setTimeout(() => {
        activeTimers.delete(eff.attempt);
        dispatchHandshake({
          tag: "timer",
          attempt: eff.attempt,
          nowMs: Date.now(),
          browser: browserKind,
        });
      }, eff.delayMs);
      activeTimers.set(eff.attempt, handle);
      break;
    }
    case "apply_settings": {
      settings = { ...eff.settings };
      if (ext?.storage?.local) {
        ext.storage.local.set({ extensionSettings: settings }).catch?.(() => {});
      }
      break;
    }
    case "drop_queued":
      break;
  }
}

function sendToHost(request: HostRequest): void {
  dispatchHandshake({
    tag: "send",
    request,
    nowMs: Date.now(),
    browser: browserKind,
  });
}

async function cookiesForUrl(rawUrl: string): Promise<string | undefined> {
  if (!ext?.cookies?.getAll) return undefined;
  try {
    const list = await ext.cookies.getAll({ url: rawUrl });
    if (!Array.isArray(list) || list.length === 0) return undefined;
    return list.map((c: { name: string; value: string }) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return undefined;
  }
}

function isIgnoredHost(rawUrl: string): boolean {
  try {
    const host = new URL(rawUrl).hostname.toLowerCase();
    return settings.ignored_hosts.some(
      (h) => host === h.toLowerCase() || host.endsWith(`.${h.toLowerCase()}`),
    );
  } catch {
    return false;
  }
}

function updateBadge(tabId: number): void {
  const count = tabFiles.get(tabId)?.size ?? 0;
  if (!ext?.action) return;
  const text = count > 0 ? String(count) : "";
  try {
    ext.action.setBadgeText({ tabId, text });
    ext.action.setBadgeBackgroundColor({ tabId, color: "#A44C26" });
    ext.action.setBadgeTextColor?.({ tabId, color: "#FFFFFF" });
  } catch {
    // Tab may have closed.
  }
}

function mergeTabFiles(tabId: number, files: DetectedFile[]): void {
  let map = tabFiles.get(tabId);
  if (!map) {
    map = new Map();
    tabFiles.set(tabId, map);
  }
  for (const f of files) {
    const existing = map.get(f.url);
    map.set(f.url, {
      ...f,
      sizeBytes: f.sizeBytes ?? existing?.sizeBytes ?? null,
      quality: f.quality ?? existing?.quality ?? null,
    });
  }
  updateBadge(tabId);
}

// 1. Restore saved settings and initiate native handshake.
if (ext?.storage?.local) {
  Promise.resolve(ext.storage.local.get("extensionSettings"))
    .then((stored: { extensionSettings?: ExtensionSettings } | undefined) => {
      if (stored?.extensionSettings) {
        settings = { ...DEFAULT_EXTENSION_SETTINGS, ...stored.extensionSettings };
      }
    })
    .catch(() => {});
}
dispatchHandshake({ tag: "connect", nowMs: Date.now(), browser: browserKind });

// 2. Intercept browser downloads (Chrome & Firefox MV3; Safari exposes downloads when supported).
if (ext?.downloads?.onCreated) {
  ext.downloads.onCreated.addListener(async (item: {
    id: number;
    url?: string;
    finalUrl?: string;
    filename?: string;
    referrer?: string;
    mime?: string;
    fileSize?: number;
    totalBytes?: number;
  }) => {
    if (!settings.catch_downloads) return;
    const url = item.finalUrl || item.url;
    if (!url || (!url.startsWith("http://") && !url.startsWith("https://"))) return;
    if (isIgnoredHost(url)) return;

    const total = item.totalBytes && item.totalBytes > 0 ? item.totalBytes : item.fileSize ?? -1;
    if (total > 0 && total < settings.min_file_size_bytes) return;

    try {
      await ext.downloads.cancel(item.id);
      ext.downloads.erase?.({ id: item.id });
    } catch {
      // Download may have already finished.
    }

    const cookies = await cookiesForUrl(url);
    const payload: AddDownloadItem = {
      url,
      filename: item.filename ? item.filename.split(/[/\\]/).pop() : filenameFromUrl(url),
      referrer: item.referrer || undefined,
      cookies,
      user_agent: navigator.userAgent,
      source_browser: browserLabel,
      mime_type: item.mime || undefined,
      size_bytes: total > 0 ? total : undefined,
    };
    sendToHost({ type: "add_downloads", items: [payload], show_dialog: false });
  });
}

// 3. Sniff media responses (MP4, WebM, HLS m3u8, PDF, ZIP, DMG) via webRequest headers when available.
if (ext?.webRequest?.onHeadersReceived) {
  ext.webRequest.onHeadersReceived.addListener(
    (details: {
      tabId: number;
      url: string;
      responseHeaders?: Array<{ name: string; value?: string }>;
    }) => {
      if (details.tabId < 0) return;
      const headers = details.responseHeaders ?? [];
      const ct = headers.find((h) => h.name.toLowerCase() === "content-type")?.value ?? "";
      const clRaw = headers.find((h) => h.name.toLowerCase() === "content-length")?.value;
      const sizeBytes = clRaw ? Number.parseInt(clRaw, 10) : null;
      const category = classifyFile(details.url, ct);
      if (category === "video" || category === "music") {
        if (sizeBytes !== null && sizeBytes < 256_000 && !details.url.includes(".m3u8")) return;
        const filename = filenameFromUrl(details.url);
        mergeTabFiles(details.tabId, [
          {
            id: details.url,
            url: details.url,
            filename,
            category,
            sizeBytes: Number.isFinite(sizeBytes) ? sizeBytes : null,
            mimeType: ct || null,
            quality: null,
            source: "media_request",
          },
        ]);
      }
    },
    { urls: ["<all_urls>"] },
    ["responseHeaders"],
  );
}

// 4. Reset per-tab file list on navigation / tab close.
if (ext?.tabs?.onRemoved) {
  ext.tabs.onRemoved.addListener((tabId: number) => {
    tabFiles.delete(tabId);
  });
}
if (ext?.tabs?.onUpdated) {
  ext.tabs.onUpdated.addListener((tabId: number, changeInfo: { status?: string }) => {
    if (changeInfo.status === "loading") {
      tabFiles.delete(tabId);
      updateBadge(tabId);
    }
  });
}

// 5. Message bridge with content scripts and popup UI.
if (ext?.runtime?.onMessage) {
  ext.runtime.onMessage.addListener(
    (
      msg: {
        kind: string;
        files?: DetectedFile[];
        items?: Array<{ url: string; filename?: string; mimeType?: string | null; sizeBytes?: number | null }>;
        tabId?: number;
        pageTitle?: string;
        referrer?: string;
        settings?: Partial<ExtensionSettings>;
      },
      sender: { tab?: { id?: number; url?: string; title?: string } },
      sendResponse: (resp: unknown) => void,
    ) => {
      if (msg.kind === "page_files" && sender.tab?.id != null && Array.isArray(msg.files)) {
        mergeTabFiles(sender.tab.id, msg.files);
        sendResponse({ ok: true, showVideoButton: settings.show_video_button });
        return false;
      }

      if (msg.kind === "get_tab_files") {
        const tabId = msg.tabId ?? sender.tab?.id;
        const list = tabId != null ? Array.from(tabFiles.get(tabId)?.values() ?? []) : [];
        sendResponse({
          files: list,
          settings,
          connected: handshake.tag === "connected",
          handshakeState: handshake.tag,
        });
        return false;
      }

      if (msg.kind === "download_items" && Array.isArray(msg.items)) {
        (async () => {
          const referrer = msg.referrer ?? sender.tab?.url;
          const pageTitle = msg.pageTitle ?? sender.tab?.title;
          const items: AddDownloadItem[] = [];
          for (const raw of msg.items ?? []) {
            const cookies = await cookiesForUrl(raw.url);
            items.push({
              url: raw.url,
              filename: raw.filename ?? filenameFromUrl(raw.url),
              referrer,
              cookies,
              user_agent: navigator.userAgent,
              source_browser: browserLabel,
              page_title: pageTitle,
              mime_type: raw.mimeType ?? undefined,
              size_bytes: raw.sizeBytes ?? undefined,
            });
          }
          sendToHost({ type: "add_downloads", items, show_dialog: false });
          sendResponse({ ok: true, count: items.length });
        })();
        return true;
      }

      if (msg.kind === "update_settings" && msg.settings) {
        settings = { ...settings, ...msg.settings };
        ext?.storage?.local?.set({ extensionSettings: settings }).catch?.(() => {});
        sendResponse({ ok: true, settings });
        return false;
      }

      if (msg.kind === "open_app_settings") {
        sendToHost({ type: "open_app", open_settings: true });
        sendResponse({ ok: true });
        return false;
      }

      return false;
    },
  );
}
