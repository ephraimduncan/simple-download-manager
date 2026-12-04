# Simple Download Manager

A download manager for macOS. It downloads HTTP files over many connections at the same time, and it downloads BitTorrent magnet links and `.torrent` files. A browser extension sends downloads from Chrome, Firefox and Safari to the app.

The app is named Haul. It is written in Rust with the [Rune](https://github.com/anomalyco/rune) UI framework.

## Requirements

- macOS
- A current stable Rust toolchain
- Node.js 22 or later, for the browser extension

## Run the app

```sh
cargo run -p haul-app
```

## Build the browser extension

```sh
cd extension
node build.mjs
```

The build writes the Chrome, Firefox and Safari extensions to `extension/dist/`.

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