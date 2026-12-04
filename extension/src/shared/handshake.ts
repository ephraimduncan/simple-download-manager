/**
 * Explicit state machine for the extension <-> native messaging handshake.
 * Pure step(state, event) -> effects; no clusters of booleans or hidden timers.
 */

import {
  type BrowserKind,
  EXTENSION_VERSION,
  type ExtensionSettings,
  type HostRequest,
  type HostResponse,
  PROTOCOL_VERSION,
} from "./protocol.ts";

export type HandshakeState =
  | { tag: "disconnected" }
  | { tag: "awaiting_ack"; attempt: number; deadlineMs: number; queued: HostRequest[] }
  | {
      tag: "connected";
      attempt: number;
      appVersion: string;
      settings: ExtensionSettings;
      lastPongMs: number;
    }
  | { tag: "backoff"; attempt: number; retries: number; retryAtMs: number; queued: HostRequest[] }
  | { tag: "rejected"; reason: string };

export type HandshakeEvent =
  | { tag: "connect"; nowMs: number; browser: BrowserKind }
  | { tag: "send"; request: HostRequest; nowMs: number; browser: BrowserKind }
  | { tag: "host_message"; message: HostResponse; nowMs: number }
  | { tag: "host_disconnected"; reason: string; nowMs: number }
  | { tag: "timer"; attempt: number; nowMs: number; browser: BrowserKind };

export type HandshakeEffect =
  | { tag: "open_port" }
  | { tag: "post_message"; message: HostRequest }
  | { tag: "schedule_timer"; attempt: number; delayMs: number }
  | { tag: "apply_settings"; settings: ExtensionSettings }
  | { tag: "drop_queued"; reason: string };

const HANDSHAKE_TIMEOUT_MS = 4_000;
const HEARTBEAT_INTERVAL_MS = 30_000;
const MAX_BACKOFF_MS = 30_000;

export function initialHandshakeState(): HandshakeState {
  return { tag: "disconnected" };
}

export function stepHandshake(
  state: HandshakeState,
  event: HandshakeEvent,
  nextAttempt: () => number,
): { state: HandshakeState; effects: HandshakeEffect[] } {
  switch (event.tag) {
    case "connect": {
      if (state.tag === "connected" || state.tag === "awaiting_ack") {
        return { state, effects: [] };
      }
      const attempt = nextAttempt();
      const queued = state.tag === "backoff" ? state.queued : [];
      return {
        state: {
          tag: "awaiting_ack",
          attempt,
          deadlineMs: event.nowMs + HANDSHAKE_TIMEOUT_MS,
          queued,
        },
        effects: [
          { tag: "open_port" },
          {
            tag: "post_message",
            message: {
              type: "hello",
              protocol_version: PROTOCOL_VERSION,
              browser: event.browser,
              extension_version: EXTENSION_VERSION,
              attempt,
            },
          },
          { tag: "schedule_timer", attempt, delayMs: HANDSHAKE_TIMEOUT_MS },
        ],
      };
    }

    case "send": {
      if (state.tag === "connected") {
        return {
          state,
          effects: [{ tag: "post_message", message: event.request }],
        };
      }
      if (state.tag === "awaiting_ack") {
        return {
          state: { ...state, queued: [...state.queued, event.request] },
          effects: [],
        };
      }
      const attempt = nextAttempt();
      const prevQueued = state.tag === "backoff" ? state.queued : [];
      return {
        state: {
          tag: "awaiting_ack",
          attempt,
          deadlineMs: event.nowMs + HANDSHAKE_TIMEOUT_MS,
          queued: [...prevQueued, event.request],
        },
        effects: [
          { tag: "open_port" },
          {
            tag: "post_message",
            message: {
              type: "hello",
              protocol_version: PROTOCOL_VERSION,
              browser: event.browser,
              extension_version: EXTENSION_VERSION,
              attempt,
            },
          },
          { tag: "schedule_timer", attempt, delayMs: HANDSHAKE_TIMEOUT_MS },
        ],
      };
    }

    case "host_message": {
      const msg = event.message;
      if (msg.type === "hello_ack") {
        if (state.tag !== "awaiting_ack" || state.attempt !== msg.attempt) {
          return { state, effects: [] };
        }
        if (!msg.accepted || msg.protocol_version !== PROTOCOL_VERSION) {
          return {
            state: {
              tag: "rejected",
              reason: `Protocol mismatch (v${msg.protocol_version})`,
            },
            effects: [{ tag: "drop_queued", reason: "protocol mismatch" }],
          };
        }
        const settings: ExtensionSettings = msg.settings ?? {
          catch_downloads: true,
          min_file_size_bytes: 1_048_576,
          show_video_button: true,
          ignored_hosts: [],
        };
        const effects: HandshakeEffect[] = [
          { tag: "apply_settings", settings },
          ...state.queued.map((message) => ({ tag: "post_message" as const, message })),
          { tag: "schedule_timer", attempt: state.attempt, delayMs: HEARTBEAT_INTERVAL_MS },
        ];
        return {
          state: {
            tag: "connected",
            attempt: state.attempt,
            appVersion: msg.app_version,
            settings,
            lastPongMs: event.nowMs,
          },
          effects,
        };
      }
      if (msg.type === "pong" && state.tag === "connected") {
        return {
          state: { ...state, lastPongMs: event.nowMs },
          effects: [],
        };
      }
      return { state, effects: [] };
    }

    case "host_disconnected": {
      if (state.tag === "rejected") {
        return { state, effects: [] };
      }
      const retries = state.tag === "backoff" ? state.retries + 1 : 1;
      const delayMs = Math.min(1000 * 2 ** (retries - 1), MAX_BACKOFF_MS);
      const attempt = nextAttempt();
      const queued = state.tag === "awaiting_ack" || state.tag === "backoff" ? state.queued : [];
      return {
        state: {
          tag: "backoff",
          attempt,
          retries,
          retryAtMs: event.nowMs + delayMs,
          queued,
        },
        effects: [{ tag: "schedule_timer", attempt, delayMs }],
      };
    }

    case "timer": {
      if (state.tag === "awaiting_ack" && state.attempt === event.attempt) {
        const attempt = nextAttempt();
        const delayMs = 2_000;
        return {
          state: {
            tag: "backoff",
            attempt,
            retries: 1,
            retryAtMs: event.nowMs + delayMs,
            queued: state.queued,
          },
          effects: [{ tag: "schedule_timer", attempt, delayMs }],
        };
      }
      if (state.tag === "backoff" && state.attempt === event.attempt) {
        const attempt = nextAttempt();
        return {
          state: {
            tag: "awaiting_ack",
            attempt,
            deadlineMs: event.nowMs + HANDSHAKE_TIMEOUT_MS,
            queued: state.queued,
          },
          effects: [
            { tag: "open_port" },
            {
              tag: "post_message",
              message: {
                type: "hello",
                protocol_version: PROTOCOL_VERSION,
                browser: event.browser,
                extension_version: EXTENSION_VERSION,
                attempt,
              },
            },
            { tag: "schedule_timer", attempt, delayMs: HANDSHAKE_TIMEOUT_MS },
          ],
        };
      }
      if (state.tag === "connected" && state.attempt === event.attempt) {
        return {
          state,
          effects: [
            { tag: "post_message", message: { type: "ping", ts: Math.floor(event.nowMs / 1000) } },
            { tag: "schedule_timer", attempt: state.attempt, delayMs: HEARTBEAT_INTERVAL_MS },
          ],
        };
      }
      return { state, effects: [] };
    }
  }
}
