# Simple Download Manager

A download manager for macOS. It downloads HTTP files over many connections at the same time, and it downloads BitTorrent magnet links and `.torrent` files. A browser extension sends downloads from Chrome, Firefox and Safari to the app.

The app is named Haul. It is written in Rust with the [Rune](https://github.com/anomalyco/rune) UI framework.

## Requirements

- macOS
- A current stable Rust toolchain
- Node.js 22 or later and Bun, for the browser extension

## Run the app

```sh
cargo run -p haul-app
```

## Build the browser extension

```sh
cd extension
bun install
bun run package
```

The package step builds the extensions in `extension/dist/`, and web-ext writes `haul-chrome-<version>.zip` (for Chrome and Edge) and `haul-firefox-<version>.zip` to `extension/dist/artifacts/`. The Safari build in `extension/dist/safari/` needs an Xcode app that contains it.

To open a browser with the extension loaded, use `bun run start:chrome`, `bun run start:edge` or `bun run start:firefox`.

## Project layout

- `crates/haul-core`: Data model, settings, download rules and state machines
- `crates/haul-engine`: HTTP and BitTorrent downloads, storage and the IPC socket
- `crates/haul-app`: The macOS app
- `crates/haul-native-host`: Native messaging host for the browser extensions
- `extension/`: Browser extension source for Chrome, Firefox and Safari
- `scripts/snap-all.sh`: Renders screenshots of every screen

## Tests

```sh
cargo test --workspace
cd extension && node --test tests/*.test.mjs
```