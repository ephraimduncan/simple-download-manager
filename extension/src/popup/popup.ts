/**
 * Simple Download Manager browser extension popup controller.
 */

import { ext } from "../shared/browser.ts";
import {
  formatBytes,
  matchesPopupTab,
  type PopupFilterTab,
} from "../shared/classifier.ts";
import type { DetectedFile, ExtensionSettings, FileCategory } from "../shared/protocol.ts";
import { svgElement } from "../shared/svg.ts";

const ICONS: Record<FileCategory | "gear", string> = {
  gear: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M6.786 0L6.87 0.007C7.063 0.04 7.222 0.184 7.271 0.379L7.603 1.705L7.903 1.83L9.076 1.127L9.152 1.089C9.335 1.018 9.546 1.06 9.688 1.202L10.798 2.313C10.96 2.475 10.991 2.727 10.873 2.924L10.169 4.096L10.294 4.396L11.621 4.729C11.844 4.785 12 4.985 12 5.214V6.786C12 7.015 11.844 7.215 11.621 7.271L10.294 7.603L10.169 7.903L10.873 9.076C10.991 9.273 10.96 9.525 10.798 9.688L9.688 10.798C9.525 10.96 9.273 10.991 9.076 10.873L7.903 10.169L7.603 10.294L7.271 11.621C7.215 11.844 7.015 12 6.786 12H5.214C4.985 12 4.785 11.844 4.729 11.621L4.396 10.294L4.096 10.169L2.924 10.873C2.727 10.991 2.475 10.96 2.313 10.798L1.202 9.688C1.04 9.525 1.009 9.273 1.127 9.076L1.83 7.903L1.705 7.603L0.379 7.271C0.156 7.215 0 7.015 0 6.786V5.214C0 4.985 0.156 4.785 0.379 4.729L1.705 4.396L1.83 4.096L1.127 2.924C1.009 2.727 1.04 2.475 1.202 2.313L2.313 1.202L2.378 1.147C2.538 1.034 2.752 1.024 2.924 1.127L4.096 1.83L4.396 1.705L4.729 0.379L4.757 0.299C4.835 0.12 5.013 0 5.214 0H6.786ZM5.307 2.192C5.268 2.346 5.159 2.473 5.013 2.533L4.247 2.851C4.101 2.911 3.934 2.899 3.798 2.817L2.744 2.185L2.185 2.744L2.817 3.798C2.899 3.934 2.911 4.101 2.851 4.247L2.533 5.013C2.473 5.159 2.346 5.268 2.192 5.307L1 5.604V6.395L2.192 6.693C2.346 6.732 2.473 6.841 2.533 6.987L2.851 7.753C2.911 7.899 2.899 8.066 2.817 8.202L2.185 9.255L2.744 9.814L3.798 9.183C3.934 9.101 4.101 9.089 4.247 9.149L5.013 9.467C5.159 9.527 5.268 9.654 5.307 9.808L5.604 11H6.396L6.693 9.808C6.732 9.654 6.841 9.527 6.987 9.467L7.753 9.149C7.899 9.089 8.066 9.101 8.202 9.183L9.255 9.814L9.814 9.255L9.183 8.202C9.101 8.066 9.089 7.899 9.149 7.753L9.467 6.987C9.527 6.841 9.654 6.732 9.808 6.693L11 6.395V5.604L9.808 5.307C9.654 5.268 9.527 5.159 9.467 5.013L9.149 4.247C9.089 4.101 9.101 3.934 9.183 3.798L9.814 2.744L9.255 2.185L8.202 2.817C8.066 2.899 7.899 2.911 7.753 2.851L6.987 2.533C6.841 2.473 6.732 2.346 6.693 2.192L6.396 1H5.604L5.307 2.192Z" fill="currentColor"/><path d="M7.071 6C7.071 5.408 6.592 4.928 6 4.928C5.408 4.929 4.929 5.408 4.929 6C4.929 6.591 5.408 7.071 6 7.071C6.592 7.071 7.071 6.591 7.071 6ZM8.071 6C8.071 7.144 7.144 8.071 6 8.071C4.856 8.071 3.929 7.144 3.929 6C3.929 4.856 4.856 3.929 6 3.928C7.144 3.928 8.071 4.856 8.071 6Z" fill="currentColor"/></svg>`,
  video: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path fill-rule="evenodd" d="M3 1.5H9A2.5 2.5 0 0 1 11.5 4V8A2.5 2.5 0 0 1 9 10.5H3A2.5 2.5 0 0 1 0.5 8V4A2.5 2.5 0 0 1 3 1.5ZM3 2.5A1.5 1.5 0 0 0 1.5 4V8A1.5 1.5 0 0 0 3 9.5H9A1.5 1.5 0 0 0 10.5 8V4A1.5 1.5 0 0 0 9 2.5Z" fill="currentColor"/><path d="M4.75 4.38C4.75 3.99 5.17 3.75 5.5 3.95L8.06 5.57C8.37 5.77 8.37 6.23 8.06 6.43L5.5 8.05C5.17 8.25 4.75 8.01 4.75 7.62Z" fill="currentColor"/></svg>`,
  music: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M6 1C4.895 1 4 1.895 4 3V6C4 7.105 4.895 8 6 8C7.105 8 8 7.105 8 6V3C8 1.895 7.105 1 6 1ZM3 3C3 1.343 4.343 0 6 0C7.657 0 9 1.343 9 3V6C9 7.657 7.657 9 6 9C4.343 9 3 7.657 3 6V3ZM2.5 5.5C2.5 7.433 4.067 9 6 9C7.933 9 9.5 7.433 9.5 5.5H10.5C10.5 7.801 8.768 9.696 6.5 9.969V11.5H5.5V9.969C3.232 9.696 1.5 7.801 1.5 5.5H2.5Z" fill="currentColor"/></svg>`,
  documents: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M7.369 0.01C7.827 0.055 8.258 0.256 8.586 0.584L10.414 2.412C10.789 2.787 11 3.296 11 3.826V10C11 11.105 10.105 12 9 12H3C1.895 12 1 11.105 1 10V2C1 0.895 1.895 0 3 0H7.172L7.369 0.01ZM3 1C2.448 1 2 1.448 2 2V10C2 10.552 2.448 11 3 11H9C9.552 11 10 10.552 10 10V4H8C7.448 4 7 3.552 7 3V1H3Z" fill="currentColor"/><path d="M4 5.5H8V6.5H4V5.5ZM4 7.5H8V8.5H4V7.5Z" fill="currentColor"/></svg>`,
  compressed: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M7.369 0.01C7.827 0.055 8.258 0.256 8.586 0.584L10.414 2.412C10.789 2.787 11 3.296 11 3.826V10C11 11.105 10.105 12 9 12H3C1.895 12 1 11.105 1 10V2C1 0.895 1.895 0 3 0H7.172L7.369 0.01ZM3 1C2.448 1 2 1.448 2 2V10C2 10.552 2.448 11 3 11H9C9.552 11 10 10.552 10 10V4H8C7.448 4 7 3.552 7 3V1H3ZM5 2H6V3H5V2ZM6 3H7V4H6V3ZM5 4H6V5H5V4ZM6 5H7V6H6V5ZM5 6H7V8H5V6Z" fill="currentColor"/></svg>`,
  programs: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path fill-rule="evenodd" d="M2 0.75H4A1.25 1.25 0 0 1 5.25 2V4A1.25 1.25 0 0 1 4 5.25H2A1.25 1.25 0 0 1 0.75 4V2A1.25 1.25 0 0 1 2 0.75ZM2.25 1.75A0.5 0.5 0 0 0 1.75 2.25V3.75A0.5 0.5 0 0 0 2.25 4.25H3.75A0.5 0.5 0 0 0 4.25 3.75V2.25A0.5 0.5 0 0 0 3.75 1.75ZM8 0.75H10A1.25 1.25 0 0 1 11.25 2V4A1.25 1.25 0 0 1 10 5.25H8A1.25 1.25 0 0 1 6.75 4V2A1.25 1.25 0 0 1 8 0.75ZM8.25 1.75A0.5 0.5 0 0 0 7.75 2.25V3.75A0.5 0.5 0 0 0 8.25 4.25H9.75A0.5 0.5 0 0 0 10.25 3.75V2.25A0.5 0.5 0 0 0 9.75 1.75ZM2 6.75H4A1.25 1.25 0 0 1 5.25 8V10A1.25 1.25 0 0 1 4 11.25H2A1.25 1.25 0 0 1 0.75 10V8A1.25 1.25 0 0 1 2 6.75ZM2.25 7.75A0.5 0.5 0 0 0 1.75 8.25V9.75A0.5 0.5 0 0 0 2.25 10.25H3.75A0.5 0.5 0 0 0 4.25 9.75V8.25A0.5 0.5 0 0 0 3.75 7.75ZM8 6.75H10A1.25 1.25 0 0 1 11.25 8V10A1.25 1.25 0 0 1 10 11.25H8A1.25 1.25 0 0 1 6.75 10V8A1.25 1.25 0 0 1 8 6.75ZM8.25 7.75A0.5 0.5 0 0 0 7.75 8.25V9.75A0.5 0.5 0 0 0 8.25 10.25H9.75A0.5 0.5 0 0 0 10.25 9.75V8.25A0.5 0.5 0 0 0 9.75 7.75Z" fill="currentColor"/></svg>`,
  images: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M10.5 1C11.328 1 12 1.672 12 2.5V9.5C12 10.328 11.328 11 10.5 11H1.5C0.672 11 0 10.328 0 9.5V2.5C0 1.672 0.672 1 1.5 1H10.5ZM1.5 2C1.224 2 1 2.224 1 2.5V8.5L3.5 6L5.5 8L8 5L11 8V2.5C11 2.224 10.776 2 10.5 2H1.5Z" fill="currentColor"/></svg>`,
  other: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M3 1C2.448 1 2 1.448 2 2V10C2 10.552 2.448 11 3 11H9C9.552 11 10 10.552 10 10V4H8C7.448 4 7 3.552 7 3V1H3ZM3 0H7.172L11 3.826V10C11 11.105 10.105 12 9 12H3C1.895 12 1 11.105 1 10V2C1 0.895 1.895 0 3 0Z" fill="currentColor"/></svg>`,
};

let allFiles: DetectedFile[] = [];
let activeTab: PopupFilterTab = "all";
const selectedUrls = new Set<string>();
let currentTabUrl: string | undefined;
let currentTabTitle: string | undefined;

const titleEl = document.getElementById("title")!;
const settingsBtn = document.getElementById("settings-btn")!;
const settingsDrawer = document.getElementById("settings-drawer")!;
const optCatch = document.getElementById("opt-catch") as HTMLInputElement;
const optVideo = document.getElementById("opt-video") as HTMLInputElement;
const hostStatus = document.getElementById("host-status")!;
const openAppSettings = document.getElementById("open-app-settings")!;
const fileListEl = document.getElementById("file-list")!;
const summaryEl = document.getElementById("summary")!;
const downloadBtn = document.getElementById("download-btn") as HTMLButtonElement;

settingsBtn.append(svgElement(ICONS.gear));

function render(): void {
  const n = allFiles.length;
  titleEl.textContent = n === 0 ? "No files on this page" : `${n} ${n === 1 ? "file" : "files"} on this page`;

  const visible = allFiles.filter((f) => matchesPopupTab(f, activeTab));
  fileListEl.replaceChildren();

  if (visible.length === 0) {
    fileListEl.appendChild(emptyState());
  } else {
    for (const file of visible) {
      const row = document.createElement("label");
      row.className = "file-row";
      row.setAttribute("role", "listitem");
      row.title = file.url;

      const input = document.createElement("input");
      input.type = "checkbox";
      input.className = "check-input";
      input.checked = selectedUrls.has(file.url);
      input.addEventListener("change", () => {
        if (input.checked) {
          selectedUrls.add(file.url);
        } else {
          selectedUrls.delete(file.url);
        }
        renderSummary();
      });

      const box = document.createElement("span");
      box.className = "check";
      box.setAttribute("aria-hidden", "true");

      const cat = document.createElement("span");
      cat.className = "cat-icon";
      cat.setAttribute("aria-hidden", "true");
      cat.append(svgElement(ICONS[file.category] ?? ICONS.other));

      const name = document.createElement("span");
      name.className = "file-name";
      name.textContent = file.filename;

      const size = document.createElement("span");
      size.className = "file-size";
      size.textContent = formatBytes(file.sizeBytes);

      row.append(input, box, cat, name, size);
      fileListEl.appendChild(row);
    }
  }

  renderSummary();
}

const EMPTY_TITLES: Record<PopupFilterTab, string> = {
  all: "No files to download on this page",
  video: "No videos on this page",
  documents: "No documents on this page",
  archives: "No archives on this page",
};

function emptyState(): HTMLElement {
  const empty = document.createElement("div");
  empty.className = "empty";
  const title = document.createElement("div");
  title.className = "empty-title";
  title.textContent = EMPTY_TITLES[activeTab];
  empty.append(title);
  if (activeTab === "all") {
    const hint = document.createElement("div");
    hint.className = "empty-hint";
    hint.textContent = "The extension lists the videos, documents and archives a page links to.";
    empty.append(hint);
  }
  return empty;
}

const HOST_STATUS: Record<string, string> = {
  connected: "Connected to Simple Download Manager",
  awaiting_ack: "Connecting to Simple Download Manager…",
  backoff: "Can't reach Simple Download Manager. Retrying…",
  rejected: "Update the app or the extension to connect.",
};

function renderSummary(): void {
  const chosen = allFiles.filter((f) => selectedUrls.has(f.url));
  const totalBytes = chosen.reduce((acc, f) => acc + (f.sizeBytes ?? 0), 0);
  const count = `${chosen.length} ${chosen.length === 1 ? "file" : "files"}`;
  if (chosen.length === 0) {
    summaryEl.textContent = "No files selected";
  } else if (totalBytes > 0) {
    summaryEl.textContent = `${count} · ${formatBytes(totalBytes)}`;
  } else {
    summaryEl.textContent = count;
  }
  downloadBtn.disabled = chosen.length === 0;
  downloadBtn.textContent = chosen.length > 1 ? `Download ${chosen.length}` : "Download";
}

for (const btn of Array.from(document.querySelectorAll<HTMLButtonElement>(".tab"))) {
  btn.addEventListener("click", () => {
    activeTab = (btn.dataset.tab as PopupFilterTab) || "all";
    for (const b of Array.from(document.querySelectorAll<HTMLButtonElement>(".tab"))) {
      const isActive = b === btn;
      b.classList.toggle("active", isActive);
      b.setAttribute("aria-pressed", String(isActive));
    }
    render();
  });
}

settingsBtn.addEventListener("click", () => {
  settingsDrawer.hidden = !settingsDrawer.hidden;
  settingsBtn.setAttribute("aria-expanded", String(!settingsDrawer.hidden));
});

optCatch.addEventListener("change", () => {
  ext?.runtime?.sendMessage({
    kind: "update_settings",
    settings: { catch_downloads: optCatch.checked },
  });
});

optVideo.addEventListener("change", () => {
  ext?.runtime?.sendMessage({
    kind: "update_settings",
    settings: { show_video_button: optVideo.checked },
  });
});

openAppSettings.addEventListener("click", () => {
  ext?.runtime?.sendMessage({ kind: "open_app_settings" });
  window.close();
});

downloadBtn.addEventListener("click", () => {
  const chosen = allFiles.filter((f) => selectedUrls.has(f.url));
  if (chosen.length === 0) return;
  ext?.runtime?.sendMessage(
    {
      kind: "download_items",
      items: chosen.map((f) => ({
        url: f.url,
        filename: f.filename,
        mimeType: f.mimeType,
        sizeBytes: f.sizeBytes,
      })),
      referrer: currentTabUrl,
      pageTitle: currentTabTitle,
    },
    () => window.close(),
  );
});

async function load(): Promise<void> {
  if (!ext?.tabs?.query) {
    render();
    return;
  }
  const tabs = await ext.tabs.query({ active: true, currentWindow: true });
  const tab = tabs?.[0];
  currentTabUrl = tab?.url;
  currentTabTitle = tab?.title;

  ext.runtime.sendMessage(
    { kind: "get_tab_files", tabId: tab?.id },
    (resp: {
      files?: DetectedFile[];
      settings?: ExtensionSettings;
      connected?: boolean;
      handshakeState?: string;
    } | undefined) => {
      allFiles = resp?.files ?? [];
      if (resp?.settings) {
        optCatch.checked = resp.settings.catch_downloads;
        optVideo.checked = resp.settings.show_video_button;
      }
      const state = resp?.connected ? "connected" : (resp?.handshakeState ?? "");
      hostStatus.textContent = HOST_STATUS[state] ?? "Simple Download Manager isn't running. Open it to connect.";
      render();
    },
  );
}

load();
