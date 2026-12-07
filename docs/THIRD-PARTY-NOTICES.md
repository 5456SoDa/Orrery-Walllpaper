# Third-Party Notices

Orrery is licensed under the GNU General Public License v3.0 (see `LICENSE`).
Release archives also include or depend on the third-party components listed
below. This file is packaged into every release zip.

## mpv / libmpv

- Component: `mpv-2.dll` (libmpv), bundled in the release archive
- Project: <https://mpv.io> - source: <https://github.com/mpv-player/mpv>
- License: GPL-2.0-or-later by default (mpv can also be built as
  LGPL-2.1-or-later when GPL-only parts are disabled). Orrery is distributed
  under GPL-3.0, which is compatible with GPL-2.0-or-later.

## FFmpeg

- Component: the FFmpeg libraries (avcodec, avformat, avutil, swscale, ...)
  linked into the distributed mpv build
- Project: <https://ffmpeg.org>
- License: LGPL-2.1-or-later by default; some optional parts are GPL. The exact
  terms depend on how the distributed mpv build was configured.

## WebView2 Runtime

- Component: Microsoft Edge WebView2 Runtime (planned for web wallpapers; not
  bundled with Orrery)
- Vendor: Microsoft Corporation
- License: proprietary but redistributable; the runtime is installed by Microsoft
- Link: <https://developer.microsoft.com/microsoft-edge/webview2/>

## Slint

- Component: Slint UI toolkit
- Project: <https://slint.dev>
- License: GPL-3.0-only, the Slint Royalty-free Desktop License, or a
  commercial license. Orrery uses Slint under GPL-3.0.

## Other Rust dependencies

Orrery also builds on open-source Rust crates (for example `windows`,
`tray-icon`, `clap`, `serde` and `tracing`). Their license metadata is recorded
in `Cargo.lock`; most are MIT or Apache-2.0. Run `cargo metadata` to list every
dependency and its declared license.
