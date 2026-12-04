/**
 * File extension & MIME classifier shared between content script, background worker, and popup.
 */

import type { DetectedFile, FileCategory } from "./protocol.ts";

const CATEGORY_EXTENSIONS: Record<Exclude<FileCategory, "other">, string[]> = {
  video: ["mp4", "mov", "mkv", "webm", "avi", "m4v", "ts", "m3u8", "flv", "wmv", "ogv", "mpg"],
  music: ["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus", "aiff", "alac", "wma"],
  documents: [
    "pdf", "epub", "docx", "doc", "xlsx", "xls", "pptx", "ppt",
    "txt", "md", "rtf", "csv", "pages", "numbers", "key",
  ],
  compressed: ["zip", "rar", "7z", "tar.gz", "tgz", "tar.xz", "tar.bz2", "tar", "gz", "xip", "bz2", "xz"],
  programs: ["dmg", "pkg", "iso", "exe", "msi", "appimage", "deb", "rpm", "apk"],
  images: ["jpg", "jpeg", "png", "heic", "webp", "gif", "svg", "raw", "tiff", "avif"],
};

export function filenameFromUrl(rawUrl: string): string {
  try {
    const u = new URL(rawUrl);
    const seg = u.pathname.split("/").filter(Boolean).pop() ?? "";
    const decoded = decodeURIComponent(seg);
    return decoded || u.hostname;
  } catch {
    return rawUrl;
  }
}

export function extensionOf(filename: string): string {
  const lower = filename.toLowerCase();
  for (const compound of ["tar.gz", "tar.xz", "tar.bz2"]) {
    if (lower.endsWith(`.${compound}`)) return compound;
  }
  const dot = lower.lastIndexOf(".");
  return dot > 0 && dot < lower.length - 1 ? lower.slice(dot + 1) : "";
}

export function classifyFile(url: string, mimeType?: string | null): FileCategory {
  const name = filenameFromUrl(url);
  const ext = extensionOf(name);
  if (ext) {
    for (const [cat, exts] of Object.entries(CATEGORY_EXTENSIONS)) {
      if (exts.includes(ext)) return cat as FileCategory;
    }
  }
  const mime = (mimeType ?? "").toLowerCase();
  if (mime.startsWith("video/") || mime.includes("mpegurl")) return "video";
  if (mime.startsWith("audio/")) return "music";
  if (mime.includes("pdf") || mime.includes("document") || mime.includes("spreadsheet")) return "documents";
  if (mime.includes("zip") || mime.includes("compressed") || mime.includes("gzip") || mime.includes("tar")) {
    return "compressed";
  }
  if (mime.includes("apple-diskimage") || mime.includes("octet-stream") || mime.includes("x-msdownload")) {
    return "programs";
  }
  if (mime.startsWith("image/")) return "images";
  return "other";
}

export function isDownloadableUrl(rawUrl: string): boolean {
  if (rawUrl.startsWith("magnet:?")) return true;
  let u: URL;
  try {
    u = new URL(rawUrl);
  } catch {
    return false;
  }
  if (u.protocol !== "http:" && u.protocol !== "https:") return false;
  const ext = extensionOf(filenameFromUrl(rawUrl));
  if (!ext) return false;
  if (ext === "torrent") return true;
  return classifyFile(rawUrl) !== "other";
}

export type PopupFilterTab = "all" | "video" | "documents" | "archives";

export function matchesPopupTab(file: DetectedFile, tab: PopupFilterTab): boolean {
  switch (tab) {
    case "all":
      return true;
    case "video":
      return file.category === "video";
    case "documents":
      return file.category === "documents";
    case "archives":
      return file.category === "compressed" || file.category === "programs";
  }
}

export function formatBytes(bytes: number | null): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes <= 0) return "—";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let val = bytes;
  let i = 0;
  while (val >= 1000 && i < units.length - 1) {
    val /= 1000;
    i += 1;
  }
  if (i === 0) return `${Math.round(val)} B`;
  return val >= 100 ? `${Math.round(val)} ${units[i]}` : `${val.toFixed(1)} ${units[i]}`;
}
