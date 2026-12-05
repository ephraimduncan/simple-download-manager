/**
 * Simple Download Manager content script:
 * 1. Scans the current page for downloadable links, videos, audio, and embedded media sources,
 *    reporting them to the background script so the toolbar badge & popup list stay current.
 * 2. Injects a "Download | quality" pill in the top-right corner of <video> players, isolated
 *    inside a Shadow DOM.
 */

import { ext } from "./shared/browser.ts";
import { classifyFile, filenameFromUrl, isDownloadableUrl } from "./shared/classifier.ts";
import type { DetectedFile } from "./shared/protocol.ts";
import { svgElement } from "./shared/svg.ts";

interface VideoQualityOption {
  label: string;
  url: string;
  mimeType: string | null;
}

const DOWNLOAD_ICON_SVG = `<svg width="13" height="13" viewBox="0 0 12 12" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M0.5 10V7C0.5 6.724 0.724 6.5 1 6.5C1.276 6.5 1.5 6.724 1.5 7V10C1.5 10.276 1.724 10.5 2 10.5H10C10.276 10.5 10.5 10.276 10.5 10V7C10.5 6.724 10.724 6.5 11 6.5C11.276 6.5 11.5 6.724 11.5 7V10C11.5 10.828 10.828 11.5 10 11.5H2C1.172 11.5 0.5 10.828 0.5 10ZM5.5 1C5.5 0.724 5.724 0.5 6 0.5C6.276 0.5 6.5 0.724 6.5 1V6.793L8.146 5.146C8.342 4.951 8.658 4.951 8.854 5.146C9.049 5.342 9.049 5.658 8.854 5.854L6.354 8.354C6.158 8.549 5.842 8.549 5.646 8.354L3.146 5.854C2.951 5.658 2.951 5.342 3.146 5.146C3.342 4.951 3.658 4.951 3.854 5.146L5.5 6.793V1Z" fill="#FFFFFF"/></svg>`;
const CHEVRON_SVG = `<svg width="10" height="10" viewBox="0 0 12 12" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M8.646 4.146C8.842 3.951 9.158 3.951 9.354 4.146C9.549 4.342 9.549 4.658 9.354 4.854L6.354 7.854C6.158 8.049 5.842 8.049 5.646 7.854L2.646 4.854C2.451 4.658 2.451 4.342 2.646 4.146C2.842 3.951 3.158 3.951 3.354 4.146L6 6.793L8.646 4.146Z" fill="rgba(255,255,255,0.8)"/></svg>`;

const attachedVideos = new WeakMap<HTMLVideoElement, HTMLElement>();
let showVideoButton = true;

function inferQualityLabel(video: HTMLVideoElement, url: string, idx: number): string {
  const m = url.match(/(2160|1440|1080|720|480|360)p?/i);
  if (m) return `${m[1]}p`;
  if (video.videoHeight >= 2000) return "4K";
  if (video.videoHeight >= 1000) return "1080p";
  if (video.videoHeight >= 700) return "720p";
  if (video.videoHeight >= 400) return "480p";
  return idx === 0 ? "Default" : `Stream ${idx + 1}`;
}

function collectVideoSources(video: HTMLVideoElement): VideoQualityOption[] {
  const seen = new Set<string>();
  const out: VideoQualityOption[] = [];
  const push = (src: string | null | undefined, mime: string | null, explicitLabel?: string) => {
    if (!src || src.startsWith("blob:") || src.startsWith("data:")) return;
    let abs: string;
    try {
      abs = new URL(src, location.href).href;
    } catch {
      return;
    }
    if (seen.has(abs)) return;
    seen.add(abs);
    out.push({
      label: explicitLabel || inferQualityLabel(video, abs, out.length),
      url: abs,
      mimeType: mime,
    });
  };

  push(video.currentSrc, null);
  push(video.getAttribute("src"), null);
  for (const source of Array.from(video.querySelectorAll("source"))) {
    const label = source.getAttribute("label") || source.getAttribute("size") || undefined;
    push(source.getAttribute("src"), source.getAttribute("type"), label);
  }
  return out;
}

function scanPageFiles(): DetectedFile[] {
  const byUrl = new Map<string, DetectedFile>();

  const add = (
    rawUrl: string,
    source: DetectedFile["source"],
    mimeType: string | null = null,
    explicitName?: string | null,
    quality: string | null = null,
  ) => {
    let abs: string;
    try {
      abs = rawUrl.startsWith("magnet:?") ? rawUrl : new URL(rawUrl, location.href).href;
    } catch {
      return;
    }
    if (!abs.startsWith("http://") && !abs.startsWith("https://") && !abs.startsWith("magnet:?")) {
      return;
    }
    if (source === "link" && !isDownloadableUrl(abs)) return;
    if (byUrl.has(abs)) return;
    const filename = explicitName?.trim() || filenameFromUrl(abs);
    byUrl.set(abs, {
      id: abs,
      url: abs,
      filename,
      category: classifyFile(abs, mimeType),
      sizeBytes: null,
      mimeType,
      quality,
      source,
    });
  };

  // Scan <video> elements.
  for (const video of Array.from(document.querySelectorAll("video"))) {
    for (const opt of collectVideoSources(video)) {
      const title = video.getAttribute("title") || document.title;
      const base = filenameFromUrl(opt.url);
      const name = base.includes(".") ? base : `${title || "video"}.mp4`;
      add(opt.url, "video", opt.mimeType || "video/mp4", name, opt.label);
    }
  }

  // Scan <audio> elements.
  for (const audio of Array.from(document.querySelectorAll("audio"))) {
    const src = audio.currentSrc || audio.getAttribute("src");
    if (src) add(src, "audio", "audio/mpeg");
    for (const s of Array.from(audio.querySelectorAll("source"))) {
      const sSrc = s.getAttribute("src");
      if (sSrc) add(sSrc, "audio", s.getAttribute("type") || "audio/mpeg");
    }
  }

  // Scan <a> links with downloadable extensions, download attribute, or magnet links.
  for (const a of Array.from(document.querySelectorAll<HTMLAnchorElement>("a[href]"))) {
    // The resolved URL, so relative links such as "/files/report.pdf" are classified too.
    const href = a.href;
    if (!href) continue;
    const dlAttr = a.getAttribute("download");
    if (dlAttr !== null || isDownloadableUrl(href)) {
      add(href, "link", null, dlAttr || null);
    }
  }

  return Array.from(byUrl.values());
}

function attachVideoOverlay(video: HTMLVideoElement): void {
  if (!showVideoButton || attachedVideos.has(video)) return;
  const rect = video.getBoundingClientRect();
  if (rect.width < 180 || rect.height < 110) return;

  const sources = collectVideoSources(video);
  const host = document.createElement("div");
  host.dataset.sdmVideoOverlay = "1";
  host.style.position = "fixed";
  host.style.zIndex = "2147483640";
  host.style.pointerEvents = "auto";
  host.style.display = "none";

  const shadow = host.attachShadow({ mode: "open" });
  let selectedIdx = 0;
  let menuOpen = false;

  const style = document.createElement("style");
  style.textContent = `
    :host { all: initial; font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif; }
    .pill {
      display: flex; align-items: center; gap: 8px; height: 30px;
      padding: 0 6px 0 10px; border-radius: 8px;
      background: rgba(14, 17, 16, 0.66);
      backdrop-filter: blur(12px); -webkit-backdrop-filter: blur(12px);
      box-shadow: 0 0 0 0.5px rgba(255, 255, 255, 0.14);
      color: #FFFFFF; font-size: 13px; font-weight: 500;
      letter-spacing: -0.08px; line-height: 18px;
      font-feature-settings: "tnum"; user-select: none; cursor: pointer;
    }
    .pill:hover { background: rgba(14, 17, 16, 0.80); }
    .dl-btn { display: flex; align-items: center; gap: 6px; border: 0; background: none; color: inherit; font: inherit; padding: 0; cursor: pointer; }
    .qual {
      display: flex; align-items: center; gap: 4px; height: 22px;
      padding: 0 4px 0 7px; border-radius: 5px;
      background: rgba(255, 255, 255, 0.12);
      color: rgba(255, 255, 255, 0.80); font-size: 12px; font-weight: 400; line-height: 16px;
      border: 0; cursor: pointer; font-family: inherit;
    }
    .qual:hover { background: rgba(255, 255, 255, 0.20); }
    .menu {
      position: absolute; top: 34px; right: 0; min-width: 112px;
      padding: 4px; border-radius: 8px;
      background: rgba(14, 17, 16, 0.90);
      backdrop-filter: blur(12px); -webkit-backdrop-filter: blur(12px);
      box-shadow: 0 0 0 0.5px rgba(255, 255, 255, 0.16), 0 10px 24px rgba(0,0,0,0.45);
      display: none; flex-direction: column; gap: 2px;
    }
    .menu.open { display: flex; }
    .opt {
      border: 0; background: none; color: #ECEFED; font-size: 12px; text-align: left;
      padding: 5px 8px; border-radius: 5px; cursor: pointer; font-family: inherit;
    }
    .opt:hover, .opt.active { background: rgba(255, 255, 255, 0.12); }
  `;

  const wrap = document.createElement("div");
  wrap.className = "pill";

  const dlBtn = document.createElement("button");
  dlBtn.className = "dl-btn";
  const dlLabel = document.createElement("span");
  dlLabel.textContent = "Download";
  dlBtn.append(svgElement(DOWNLOAD_ICON_SVG), dlLabel);

  const qualBtn = document.createElement("button");
  qualBtn.className = "qual";

  const menu = document.createElement("div");
  menu.className = "menu";

  const syncLabels = () => {
    const opts = collectVideoSources(video);
    const list = opts.length > 0 ? opts : sources;
    const current = list[selectedIdx] ?? list[0];
    const qualLabel = document.createElement("span");
    qualLabel.textContent = current?.label ?? "Default";
    qualBtn.replaceChildren(qualLabel, svgElement(CHEVRON_SVG));
    menu.replaceChildren();
    list.forEach((opt, i) => {
      const b = document.createElement("button");
      b.className = `opt${i === selectedIdx ? " active" : ""}`;
      b.textContent = opt.label;
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        selectedIdx = i;
        menuOpen = false;
        menu.classList.remove("open");
        syncLabels();
      });
      menu.appendChild(b);
    });
  };

  dlBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    const list = collectVideoSources(video);
    const chosen = list[selectedIdx] ?? list[0];
    const url = chosen?.url ?? location.href;
    const base = filenameFromUrl(url);
    ext?.runtime?.sendMessage({
      kind: "download_items",
      items: [
        {
          url,
          filename: base.includes(".") ? base : `${document.title || "video"}.mp4`,
          mimeType: chosen?.mimeType ?? "video/mp4",
        },
      ],
      pageTitle: document.title,
      referrer: location.href,
    });
  });

  qualBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    menuOpen = !menuOpen;
    syncLabels();
    menu.classList.toggle("open", menuOpen);
  });

  wrap.append(dlBtn, qualBtn);
  shadow.append(style, wrap, menu);
  document.documentElement.appendChild(host);
  attachedVideos.set(video, host);
  syncLabels();

  const position = () => {
    const r = video.getBoundingClientRect();
    if (r.width < 180 || r.height < 110 || r.bottom < 0 || r.top > window.innerHeight) {
      host.style.display = "none";
      return;
    }
    host.style.display = "block";
    host.style.top = `${Math.round(r.top + 12)}px`;
    host.style.right = `${Math.round(window.innerWidth - r.right + 12)}px`;
  };

  position();
  const ro = new ResizeObserver(position);
  ro.observe(video);
  window.addEventListener("scroll", position, { passive: true });
  window.addEventListener("resize", position, { passive: true });
}

function scanAndReport(): void {
  const files = scanPageFiles();
  ext?.runtime?.sendMessage(
    { kind: "page_files", files },
    (resp: { showVideoButton?: boolean } | undefined) => {
      if (resp && typeof resp.showVideoButton === "boolean") {
        showVideoButton = resp.showVideoButton;
      }
      if (showVideoButton) {
        for (const v of Array.from(document.querySelectorAll("video"))) {
          attachVideoOverlay(v);
        }
      }
    },
  );
}

if (typeof document !== "undefined") {
  scanAndReport();
  const mo = new MutationObserver(() => {
    scanAndReport();
  });
  mo.observe(document.documentElement, { childList: true, subtree: true });
}
