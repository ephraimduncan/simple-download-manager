# Simple Download Manager

A download manager for macOS, with a browser extension for Chrome, Edge, Firefox and Safari.

![Simple Download Manager in light mode](docs/images/main-light.png)

| Dark mode | Add a download |
| --- | --- |
| ![The main window in dark mode, with torrent details](docs/images/main-dark.png) | ![The add download sheet](docs/images/add-download.png) |

## Features

- Splits each HTTP download over as many as 16 connections, and continues it after an interruption.
- Asks for a new link when a link expires, then continues from where the download stopped.
- Downloads magnet links and `.torrent` files. You select the files and set when seeding stops.
- Saves videos, music, documents, archives, apps and images to their own folders, with site rules for exceptions.
- Runs queues on a schedule. An overnight queue can start large downloads at 1:00 and make the Mac sleep after them.
- Catches downloads that start in Chrome, Edge and Firefox, lists the files on a page, and adds a Download button to videos.
- Shows the active downloads and the total speed in the menu bar.

## Requirements

- macOS
- Rust 1.96 or later
- Bun and Node.js 22 or later, for the browser extension

## Build and run the app

```sh
git clone https://github.com/ephraimduncan/simple-download-manager.git
cd simple-download-manager
cargo build --release
./target/release/simple-download-manager
```

`cargo build` builds the app and `sdm-native-host`, the helper that connects the browser extension to the app. The app keeps its data in `~/Library/Application Support/Simple Download Manager`.

## Set up the browser extension

### 1. Build the extension

```sh
cd extension
bun install
bun run package
```

This writes the unpacked extensions to `extension/dist/` and two packages to `extension/dist/artifacts/`:

| File | Browsers |
| --- | --- |
| `simple-download-manager-chrome-<version>.zip` | Chrome and Edge |
| `simple-download-manager-firefox-<version>.zip` | Firefox 142 or later |

### 2. Connect the browsers to the app

In the app, open **Settings > Browsers** and click **Set up browsers**. This installs the native messaging manifests for Chrome, Edge, Chromium, Brave, Arc and Firefox. You can also run the helper directly:

```sh
./target/release/sdm-native-host --install-manifests
```

### 3. Load the extension

**Chrome and Edge:** Open `chrome://extensions` or `edge://extensions`, select **Developer mode**, click **Load unpacked**, and select `extension/dist/chrome`. The extension ID is `bcbahoblgdghhnkloclmlbgfgbjkjkca` in both browsers.

**Firefox:** Open `about:debugging#/runtime/this-firefox`, click **Load Temporary Add-on**, and select `extension/dist/firefox/manifest.json`.

**Safari:** In **Settings > Advanced**, select **Show features for web developers**. Then, in **Settings > Developer**, click **Add Temporary Extension** and select `extension/dist/safari/Resources`. The Safari extension connects to the app only from inside an Xcode app that contains it, and this repository does not include that app yet. Without it, the popup and the video button work, but downloads do not reach the app.

To open a browser with the extension already loaded, run `bun run start:chrome`, `bun run start:edge` or `bun run start:firefox` in `extension/`.

## How it works

The app and the download engine run in one process. The browser extension connects to the app through `sdm-native-host`, which sends each message to the app over a local socket.

```mermaid
flowchart LR
  ext[Browser extension] -->|native messaging| host[sdm-native-host]
  host -->|local socket| engine[sdm-engine]
  app[sdm-app: the macOS UI] <--> engine
  engine --> http[HTTP downloads]
  engine --> bt[BitTorrent through librqbit]
```

| Folder | Contents |
| --- | --- |
| `crates/sdm-core` | Data model, settings, download rules and state machines |
| `crates/sdm-engine` | HTTP and BitTorrent downloads, storage and the local socket |
| `crates/sdm-app` | The macOS app, built with the [Rune](https://github.com/anomalyco/rune) UI framework |
| `crates/sdm-native-host` | The native messaging helper for the browser extensions |
| `extension/` | One extension source for Chrome, Edge, Firefox and Safari |

## Development

```sh
cargo test --workspace          # Rust tests
cd extension && bun run test    # extension tests
cd extension && bun run lint    # web-ext lint of the Firefox build
```

To render every screen of the app in light and dark mode, run `bash scripts/snap-all.sh <output folder>`.