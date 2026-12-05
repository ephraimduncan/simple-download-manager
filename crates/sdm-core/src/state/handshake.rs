//! Explicit state machine for the app-side browser extension native messaging handshake.

use rune_core::machine::{Attempt, Effects, Seq};

use crate::protocol::{BrowserKind, PROTOCOL_VERSION};

pub const HELLO_TIMEOUT_SECS: f64 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub enum HandshakeState {
    Disconnected,
    AwaitingHello {
        attempt: Attempt,
        due: f64,
    },
    Connected {
        browser: BrowserKind,
        extension_version: String,
        last_seen: f64,
    },
    Rejected {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum HandshakeEvent {
    ClientAttached {
        now: f64,
    },
    HelloReceived {
        protocol_version: u32,
        browser: BrowserKind,
        extension_version: String,
        client_attempt: u32,
        now: f64,
    },
    Heartbeat {
        now: f64,
    },
    Timeout {
        attempt: Attempt,
        now: f64,
    },
    ClientDetached,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandshakeEffect {
    ScheduleTimeout { attempt: Attempt, due_ms: u64 },
    SendHelloAck { accepted: bool, client_attempt: u32 },
    CloseConnection,
}

pub fn step(seq: &mut Seq, state: &mut HandshakeState, event: HandshakeEvent) -> Effects<HandshakeEffect> {
    match (&*state, event) {
        (HandshakeState::Disconnected, HandshakeEvent::ClientAttached { now }) => {
            let attempt = seq.next();
            let due = now + HELLO_TIMEOUT_SECS;
            *state = HandshakeState::AwaitingHello { attempt, due };
            Effects::one(HandshakeEffect::ScheduleTimeout {
                attempt,
                due_ms: (due * 1000.0) as u64,
            })
        }
        (
            HandshakeState::AwaitingHello { .. } | HandshakeState::Disconnected | HandshakeState::Connected { .. },
            HandshakeEvent::HelloReceived {
                protocol_version,
                browser,
                extension_version,
                client_attempt,
                now,
            },
        ) => {
            if protocol_version != PROTOCOL_VERSION {
                *state = HandshakeState::Rejected {
                    reason: format!("Unsupported protocol version {protocol_version}"),
                };
                return Effects::two(
                    HandshakeEffect::SendHelloAck { accepted: false, client_attempt },
                    HandshakeEffect::CloseConnection,
                );
            }
            *state = HandshakeState::Connected { browser, extension_version, last_seen: now };
            Effects::one(HandshakeEffect::SendHelloAck { accepted: true, client_attempt })
        }
        (HandshakeState::Connected { browser, extension_version, .. }, HandshakeEvent::Heartbeat { now }) => {
            *state = HandshakeState::Connected {
                browser: *browser,
                extension_version: extension_version.clone(),
                last_seen: now,
            };
            Effects::none()
        }
        (HandshakeState::AwaitingHello { attempt, due }, HandshakeEvent::Timeout { attempt: a, now })
            if *attempt == a && now >= *due =>
        {
            *state = HandshakeState::Disconnected;
            Effects::one(HandshakeEffect::CloseConnection)
        }
        (_, HandshakeEvent::ClientDetached) => {
            *state = HandshakeState::Disconnected;
            Effects::none()
        }
        _ => Effects::none(),
    }
}
