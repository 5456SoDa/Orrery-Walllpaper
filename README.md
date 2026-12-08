# Orrery

[![CI](https://github.com/5456SoDa/Orrery-Walllpaper/actions/workflows/ci.yml/badge.svg)](https://github.com/5456SoDa/Orrery-Walllpaper/actions/workflows/ci.yml)

Orrery is a live wallpaper engine for Windows, written entirely in Rust. It embeds
animated wallpapers behind the desktop icons, in the spirit of Lively Wallpaper,
while keeping CPU, GPU and memory use under control.

## Support

- Windows 10/11, 64-bit (x64) only for now.

## Download

Portable x64 builds are published on the GitHub Releases page. Download
`orrery-<version>-windows-x64.zip`, unzip it anywhere and run `orrery.exe`.
The archive bundles the 64-bit mpv DLL at `vendor\mpv\x64\mpv-2.dll` next to
the executable, so no installation is needed.

The build is not code-signed yet, so Windows SmartScreen may warn on first
launch: choose "More info" and then "Run anyway" if you trust the download.

## Status

MVP (phase 1): video/GIF wallpapers behind the desktop icons, multi-monitor
assignment, pause rules, tray icon, settings window and CLI.
The web engine, the Explore catalog and the installer are later phases.

## Command line

Running `orrery` with no arguments opens the settings window. A running
instance can be controlled from a terminal:

```powershell
orrery set "C:\path\to\video.mp4" --monitor \\.\DISPLAY1
orrery pause
orrery resume
orrery next
orrery list
orrery diagnose
orrery quit
```

If no instance is running, the command starts one automatically. Use
`orrery --minimized` to start hidden in the tray (this is what autostart
uses).

## Configuration

Settings are JSON files under `%APPDATA%\Orrery`: `config.json` (settings)
and `library.json` (the wallpaper index). The settings window edits the
common options; a few keys are file-only for now:

- `general.network_enabled` (default `false`): lets web wallpapers reach the
  network. Web wallpapers are untrusted code and stay sandboxed by default:
  only their own folder is served, browser permissions are always denied
  (there is no UI to grant them yet), and WebSocket/WebRTC are disabled in
  the page. Restart Orrery after changing it.
- `general.volume` / `general.mute`: video wallpapers only. A web wallpaper
  controls its own audio inside the page, so the volume slider does not
  affect it.

The WebView2 profile of web wallpapers is a large machine-local cache and
lives in `%LOCALAPPDATA%\Orrery\webview2`, not in roaming `%APPDATA%`.

## Building

See [docs/BUILDING.md](docs/BUILDING.md) for prerequisites (Rust with the MSVC
target, Visual Studio C++ build tools, the mpv DLL), the supported target,
testing and packaging a release.

Quick start:

```powershell
cargo build
cargo test
```

Lint and format checks (the same ones CI runs):

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

Release build for the supported target:

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

Package a release zip and its checksum:

```powershell
powershell -File scripts\package.ps1 -Version 0.1.0
```

## License

Orrery is licensed under the GNU General Public License v3.0. See [LICENSE](LICENSE).
Release archives also include third-party notices; see
[docs/THIRD-PARTY-NOTICES.md](docs/THIRD-PARTY-NOTICES.md).
