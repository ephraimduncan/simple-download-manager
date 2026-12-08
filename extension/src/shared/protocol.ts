/**
 * Shared native messaging protocol and types for the Simple Download Manager WebExtension
 * (Chrome MV3, Firefox MV3, and Safari Web Extension).
 */

export const NATIVE_HOST_NAME = "com.ephraimduncan.simpledownloadmanager";
export const PROTOCOL_VERSION = 1;
export const EXTENSION_VERSION = "0.1.0";

export type BrowserKind = "chrome" | "firefox" | "safari";

export type FileCategory =
  | "video"
  | "music"
  | "documents"
  | "compressed"
  | "programs"
  | "images"
  | "other";

export interface DetectedFile {
  id: string;
  url: string;
  filename: string;
  category: FileCategory;
  sizeBytes: number | null;
  mimeType: string | null;
  quality: string | null;
  source: "link" | "video" | "audio" | "media_request";
}

export interface ExtensionSettings {
  catch_downloads: boolean;
  min_file_size_bytes: number;
  show_video_button: boolean;
  ignored_hosts: string[];
}

export const DEFAULT_EXTENSION_SETTINGS: ExtensionSettings = {
  catch_downloads: true,
  min_file_size_bytes: 1_048_576, // 1 MB
  show_video_button: true,
  ignored_hosts: [],
};

export interface AddDownloadItem {
  url: string;
  filename?: string;
  referrer?: string;
  cookies?: string;
  user_agent?: string;
  source_browser: string;
  page_title?: string;
  mime_type?: string;
  size_bytes?: number;
}

export type HostRequest =
  | {
      type: "hello";
      protocol_version: number;
      browser: BrowserKind;
      extension_version: string;
      attempt: number;
    }
  | { type: "ping"; ts: number }
  | { type: "add_downloads"; items: AddDownloadItem[]; show_dialog: boolean }
  | { type: "get_status" }
  | { type: "open_app"; open_settings: boolean };

export type HostResponse =
  | {
      type: "hello_ack";
      protocol_version: number;
      app_version: string;
      attempt: number;
      accepted: boolean;
      settings?: ExtensionSettings;
    }
  | { type: "pong"; ts: number }
  | { type: "downloads_queued"; ids: string[] }
  | {
      type: "status";
      active_count: number;
      total_speed_bps: number;
      paused_all: boolean;
    }
  | { type: "error"; code: string; message: string };
