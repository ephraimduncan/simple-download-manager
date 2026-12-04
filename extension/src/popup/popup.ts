/**
 * Haul browser extension popup controller.
 */

import { ext } from "../shared/browser.ts";
import {
  formatBytes,
  matchesPopupTab,
  type PopupFilterTab,
} from "../shared/classifier.ts";
import type { DetectedFile, ExtensionSettings, FileCategory } from "../shared/protocol.ts";

const ICONS: Record<FileCategory | "gear", string> = {
  gear: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M6.786 0L6.87 0.007C7.063 0.04 7.222 0.184 7.271 0.379L7.603 1.705L7.903 1.83L9.076 1.127L9.152 1.089C9.335 1.018 9.546 1.06 9.688 1.202L10.798 2.313C10.96 2.475 10.991 2.727 10.873 2.924L10.169 4.096L10.294 4.396L11.621 4.729C11.844 4.785 12 4.985 12 5.214V6.786C12 7.015 11.844 7.215 11.621 7.271L10.294 7.603L10.169 7.903L10.873 9.076C10.991 9.273 10.96 9.525 10.798 9.688L9.688 10.798C9.525 10.96 9.273 10.991 9.076 10.873L7.903 10.169L7.603 10.294L7.271 11.621C7.215 11.844 7.015 12 6.786 12H5.214C4.985 12 4.785 11.844 4.729 11.621L4.396 10.294L4.096 10.169L2.924 10.873C2.727 10.991 2.475 10.96 2.313 10.798L1.202 9.688C1.04 9.525 1.009 9.273 1.127 9.076L1.83 7.903L1.705 7.603L0.379 7.271C0.156 7.215 0 7.015 0 6.786V5.214C0 4.985 0.156 4.785 0.379 4.729L1.705 4.396L1.83 4.096L1.127 2.924C1.009 2.727 1.04 2.475 1.202 2.313L2.313 1.202L2.378 1.147C2.538 1.034 2.752 1.024 2.924 1.127L4.096 1.83L4.396 1.705L4.729 0.379L4.757 0.299C4.835 0.12 5.013 0 5.214 0H6.786ZM5.307 2.192C5.268 2.346 5.159 2.473 5.013 2.533L4.247 2.851C4.101 2.911 3.934 2.899 3.798 2.817L2.744 2.185L2.185 2.744L2.817 3.798C2.899 3.934 2.911 4.101 2.851 4.247L2.533 5.013C2.473 5.159 2.346 5.268 2.192 5.307L1 5.604V6.395L2.192 6.693C2.346 6.732 2.473 6.841 2.533 6.987L2.851 7.753C2.911 7.899 2.899 8.066 2.817 8.202L2.185 9.255L2.744 9.814L3.798 9.183C3.934 9.101 4.101 9.089 4.247 9.149L5.013 9.467C5.159 9.527 5.268 9.654 5.307 9.808L5.604 11H6.396L6.693 9.808C6.732 9.654 6.841 9.527 6.987 9.467L7.753 9.149C7.899 9.089 8.066 9.101 8.202 9.183L9.255 9.814L9.814 9.255L9.183 8.202C9.101 8.066 9.089 7.899 9.149 7.753L9.467 6.987C9.527 6.841 9.654 6.732 9.808 6.693L11 6.395V5.604L9.808 5.307C9.654 5.268 9.527 5.159 9.467 5.013L9.149 4.247C9.089 4.101 9.101 3.934 9.183 3.798L9.814 2.744L9.255 2.185L8.202 2.817C8.066 2.899 7.899 2.911 7.753 2.851L6.987 2.533C6.841 2.473 6.732 2.346 6.693 2.192L6.396 1H5.604L5.307 2.192Z" fill="currentColor"/><path d="M7.071 6C7.071 5.408 6.592 4.928 6 4.928C5.408 4.929 4.929 5.408 4.929 6C4.929 6.591 5.408 7.071 6 7.071C6.592 7.071 7.071 6.591 7.071 6ZM8.071 6C8.071 7.144 7.144 8.071 6 8.071C4.856 8.071 3.929 7.144 3.929 6C3.929 4.856 4.856 3.929 6 3.928C7.144 3.928 8.071 4.856 8.071 6Z" fill="currentColor"/></svg>`,
  video: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M11 6C11 4.788 10.934 3.882 10.781 3.195C10.631 2.52 10.411 2.12 10.146 1.854C9.88 1.589 9.48 1.369 8.805 1.219C8.118 1.066 7.212 1 6 1C4.788 1 3.882 1.066 3.195 1.219C2.52 1.369 2.12 1.589 1.854 1.854C1.589 2.12 1.369 2.52 1.219 3.195C1.066 3.882 1 4.788 1 6C1 7.212 1.066 8.118 1.219 8.805C1.369 9.48 1.589 9.88 1.854 10.146C2.12 10.411 2.52 10.631 3.195 10.781C3.882 10.934 4.788 11 6 11C7.212 11 8.118 10.934 8.805 10.781C9.48 10.631 9.88 10.411 10.146 10.146C10.411 9.88 10.631 9.48 10.781 8.805C10.934 8.118 11 7.212 11 6ZM12 6C12 9.476 11.482 12 6 12C0.518 12 0 9.476 0 6C0 2.524 0.518 0 6 0C11.482 0 12 2.524 12 6Z" fill="currentColor"/><path d="M5.619 3.938C5.935 3.748 6.322 3.978 6.322 4.351V5.221L8.145 4.027C8.458 3.822 8.875 4.047 8.875 4.422V7.578C8.875 7.953 8.458 8.178 8.145 7.973L6.322 6.779V7.649C6.322 8.022 5.935 8.252 5.619 8.062L3.249 6.64C2.948 6.46 2.948 6.024 3.249 5.844L5.619 3.938Z" fill="currentColor"/></svg>`,
  music: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M6 1C4.895 1 4 1.895 4 3V6C4 7.105 4.895 8 6 8C7.105 8 8 7.105 8 6V3C8 1.895 7.105 1 6 1ZM3 3C3 1.343 4.343 0 6 0C7.657 0 9 1.343 9 3V6C9 7.657 7.657 9 6 9C4.343 9 3 7.657 3 6V3ZM2.5 5.5C2.5 7.433 4.067 9 6 9C7.933 9 9.5 7.433 9.5 5.5H10.5C10.5 7.801 8.768 9.696 6.5 9.969V11.5H5.5V9.969C3.232 9.696 1.5 7.801 1.5 5.5H2.5Z" fill="currentColor"/></svg>`,
  documents: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M7.369 0.01C7.827 0.055 8.258 0.256 8.586 0.584L10.414 2.412C10.789 2.787 11 3.296 11 3.826V10C11 11.105 10.105 12 9 12H3C1.895 12 1 11.105 1 10V2C1 0.895 1.895 0 3 0H7.172L7.369 0.01ZM3 1C2.448 1 2 1.448 2 2V10C2 10.552 2.448 11 3 11H9C9.552 11 10 10.552 10 10V4H8C7.448 4 7 3.552 7 3V1H3Z" fill="currentColor"/><path d="M4 5.5H8V6.5H4V5.5ZM4 7.5H8V8.5H4V7.5Z" fill="currentColor"/></svg>`,
  compressed: `<svg width="13" height="13" viewBox="0 0 12 12" fill="none"><path d="M7.369 0.01C7.827 0.055 8.258 0.256 8.586 0.584L10.414 2.412C10.789 2.787 11 3.296 11 3.826V10C11 11.105 10.105 12 9 12H3C1.895 12 1 11.105 1 10V2C1 0.895 1.895 0 3 0H7.172L7.369 0.01ZM3 1C2.448 1 2 1.448 2 2V10C2 10.552 2.448 11 3 11H9C9.552 11 10 10.552 10 10V4H8C7.448 4 7 3.552 7 3V1H3ZM5 2H6V3H5V2ZM6 3H7V4H6V3ZM5 4H6V5H5V4ZM6 5H7V6H6V5ZM5 6H7V8H5V6Z" fill="currentColor"/></svg>`,
  programs: `<svg width="13" height="13" viewBox="0 0 16 16" fill="none"><path d="M3 4.5C3.276 4.5 3.5 4.276 3.5 4C3.5 3.724 3.276 3.5 3 3.5C2.724 3.5 2.5 3.724 2.5 4C2.5 4.276 2.724 4.5 3 4.5ZM5 4.5C5.276 4.5 5.5 4.276 5.5 4C5.5 3.724 5.276 3.5 5 3.5C4.724 3.5 4.5 3.724 4.5 4C4.5 4.276 4.724 4.5 5 4.5ZM2.5 2H13.5C14.328 2 15 2.672 15 3.5V12.5C15 13.328 14.328 14 13.5 14H2.5C1.672 14 1 13.328 1 12.5V3.5C1 2.672 1.672 2 2.5 2ZM2.25 6V12.5C2.25 12.638 2.362 12.75 2.5 12.75H13.5C13.638 12.75 13.75 12.638 13.75 12.5V6H2.25Z" fill="currentColor"/></svg>`,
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

settingsBtn.innerHTML = ICONS.gear;

function render(): void {
  const n = allFiles.length;
  titleEl.textContent = n === 0 ? "No files on this page" : `${n} ${n === 1 ? "file" : "files"} on this page`;

  const visible = allFiles.filter((f) => matchesPopupTab(f, activeTab));
  fileListEl.innerHTML = "";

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
      cat.innerHTML = ICONS[file.category] ?? ICONS.other;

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
    hint.textContent = "Haul lists the videos, documents and archives a page links to.";
    empty.append(hint);
  }
  return empty;
}

const HOST_STATUS: Record<string, string> = {
  connected: "Connected to Haul",
  awaiting_ack: "Connecting to Haul…",
  backoff: "Can't reach Haul. Retrying…",
  rejected: "Update Haul or the extension to connect.",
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
  ext?.runtime?.sendMessage({ kind: "open_haul_settings" });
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
      hostStatus.textContent = HOST_STATUS[state] ?? "Haul isn't running. Open it to connect.";
      render();
    },
  );
}

load();
