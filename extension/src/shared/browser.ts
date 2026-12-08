/**
 * Cross-browser WebExtension API facade for Chrome and Edge MV3, Firefox MV3, and Safari Web Extension.
 */

import type { BrowserKind } from "./protocol.ts";

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export const ext: any =
  typeof (globalThis as { browser?: unknown }).browser !== "undefined"
    ? (globalThis as { browser: unknown }).browser
    : (globalThis as { chrome?: unknown }).chrome;

export function detectBrowserKind(): BrowserKind {
  const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
  if (ua.includes("Firefox/")) return "firefox";
  if (ua.includes("Safari/") && !ua.includes("Chrome/") && !ua.includes("Chromium/")) {
    return "safari";
  }
  return "chrome";
}

/** The browser name shown in the app. Edge speaks the Chrome protocol but keeps its own name. */
export function browserDisplayName(kind: BrowserKind): string {
  switch (kind) {
    case "chrome":
      return typeof navigator !== "undefined" && navigator.userAgent.includes("Edg/") ? "Edge" : "Chrome";
    case "firefox":
      return "Firefox";
    case "safari":
      return "Safari";
  }
}
