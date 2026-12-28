# cpz-beam

Beam for the **M5Stack CardputerZero**, written in Rust on **Gh0st SDK v1**.
It shares a folder's videos, music and photos with TVs, phones and computers on
the local network, and keeps sharing behind other apps and while the screen is
off.

![Home](store/home.png)
![Folders](store/folders.png)
![Server](store/server.png)

## What it does

- Adds one or more folders from Files. Videos, music and photos inside them
  appear to other devices; other file types are ignored.
- Announces itself as a DLNA/UPnP MediaServer over SSDP, so TVs, consoles,
  Kodi, VLC and phone DLNA apps list **Beam** in their media sources.
- Serves the same files to any browser on the same network at the address on
  the Server page (or its QR code).
- Supports HTTP Range requests, seeking and resuming for large files.
- Runs in the background (`X-Gh0st-Background=true`), so playback continues
  when another app is in front or the screen turns off. Closing Beam stops the
  server.
- Lets the device name and port (default 8500) be changed in Settings.
- Needs no root, no accounts and no internet. Only the local network is used.

## Keys

On the home screen:

| Key | Does |
|---|---|
| Up, Down | Move the selection |
| Enter | Toggle Sharing, or open Folders, Server, Settings |
| 5 or a | Add a folder |
| 7 or i | Open the Server page (QR code and address) |
| Space | Toggle Sharing |
| s | Settings |
| 8 | App menu (Help on Fn+H) |

On Folders:

| Key | Does |
|---|---|
| Up, Down | Move the selection |
| Enter | Open the picker on Add folder |
| 5 or a | Add a folder |
| 7 or r | Remove the selected folder (asks first; files stay) |

On Settings, Enter edits Device name or Port.

## How it works

`src/server.rs` is the helper: the app starts the same binary with `--serve`,
and the helper speaks SSDP on UDP 1900, HTTP on the chosen port, and the DLNA
ContentDirectory and ConnectionManager SOAP services. It uses one `poll` loop
and streams files from disk in 64 KB chunks, so large films do not sit in RAM.
A parent-death signal stops the helper if the app ends without a clean stop.

`src/dlna.rs` builds the device description, service descriptions, DIDL-Lite
catalog and SOAP replies. `src/router.rs` maps HTTP requests to XML, the web
file page and file and Range replies. `src/ssdp.rs` handles discovery and the
periodic alive announcement.

`src/app.rs` is the SDK page: a list of screens for sharing, folders, server
address and settings. `src/backend.rs` runs the helper process, reads its
`ready`/`error` lines and gives the UI its state. `tests/` and the example use
`FakeBackend`, so UI tests never touch the network.

## Data and permissions

Data lives in `~/.local/share/cpz-beam/config`:

```text
version=1
name=Beam
port=8500
enabled=1
uuid=...
folder=/home/user/Videos
```

The desktop entry asks for the `network` permission and declares
`X-Gh0st-Background=true` and `X-Gh0st-Screen=any`. The server child binds
UDP 1900 and the chosen TCP port and runs as the app user.

## Tests and mockups

```sh
cargo test --all-targets
cargo run --example mockups    # writes mockups/cpz-beam
python3 ../gh0st-app-check . cpz-beam_0.1.0_arm64.deb
```

The unit tests cover config, HTTP parsing and ranges, SSDP replies, DLNA XML
and SOAP faults, the web page, a real localhost HTTP server, and the SDK flows
with the fake backend. The mockup example doubles as a design-lint test across
every palette.

## Build

Rust 1.98 or newer:

```sh
rustup target add aarch64-unknown-linux-musl
cargo build --release --target aarch64-unknown-linux-musl
./build-deb.sh
sudo apt install ./cpz-beam_0.1.0_arm64.deb
```

The package installs `/usr/share/APPLaunch/bin/cpz-beam` (the app and its
`--serve` helper), the desktop entry, the icon and the licences under
`/usr/share/doc/cpz-beam/`.

## Builds and releases

`.github/workflows/ci.yml` formats, lints and tests the workspace, builds the
static arm64 binary, packages the `.deb` and uploads it as the
`cpz-beam-arm64-deb` artifact.

`.github/workflows/release.yml` runs on a `v*` tag or manual dispatch. It
checks the version in `Cargo.toml`, `DEBIAN/control` and `app-builder.json`,
tests, builds and packages the `.deb`, writes `SHA256SUMS` and publishes the
GitHub release.

Cut a release from clean `main`:

```sh
python3 scripts/release.py 0.1.0 --push
```

## Licences

The app is MIT. The Gh0st SDK fonts, icons and code are covered by
`gh0st-app-NOTICES.txt`.
