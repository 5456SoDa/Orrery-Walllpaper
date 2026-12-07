# Building Orrery

Orrery is a Windows live-wallpaper engine written in Rust. This page covers
the prerequisites, the supported target, supplying the mpv DLL, running the
tests, and packaging a release for GitHub Releases.

## Prerequisites

- Windows 10/11, 64-bit (x64)
- [Rust](https://rustup.rs/) stable with the MSVC toolchain
- Visual Studio Build Tools with the "Desktop development with C++" workload
  (MSVC linker and the Windows SDK)
- The x64 Rust target:

  ```powershell
  rustup target add x86_64-pc-windows-msvc
  ```

- The 64-bit `mpv-2.dll` placed at `vendor\mpv\x64\mpv-2.dll` (see below)
- PowerShell 5.1 or later for the packaging script

32-bit (x86) Windows is not supported yet. The only supported target is
`x86_64-pc-windows-msvc`.

## Getting mpv-2.dll

The video engine loads libmpv at runtime from
`<exe dir>\vendor\mpv\x64\mpv-2.dll`; debug builds also look in
`vendor\mpv\x64\mpv-2.dll` inside the source checkout.

1. Download a 64-bit Windows mpv build from the official mpv site
   (<https://mpv.io/installation/> links to current Windows builds).
2. Extract `mpv-2.dll` from the archive.
3. Copy it to `vendor\mpv\x64\mpv-2.dll` in the repository root.

The DLL is a large third-party binary and is not stored in this repository.
Without it the app still starts, but video wallpapers are skipped with a clear
message, and `scripts\package.ps1` refuses to package a release.

## Build

```powershell
cargo build
cargo build --release --target x86_64-pc-windows-msvc
```

The release executable is `target\x86_64-pc-windows-msvc\release\orrery.exe`.

## Test

```powershell
cargo test
```

The same checks CI runs:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Package a release

With `vendor\mpv\x64\mpv-2.dll` in place:

```powershell
powershell -File scripts\package.ps1 -Version 0.1.0
```

If PowerShell refuses to run the script ("running scripts is disabled on this
system"), pass `-ExecutionPolicy Bypass`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package.ps1 -Version 0.1.0
```

The script builds the x64 release, stages the executable, the mpv DLL,
`LICENSE`, `docs\THIRD-PARTY-NOTICES.md` and `README.md`, and writes:

- `dist\orrery-0.1.0-windows-x64.zip` - portable release archive
- `dist\SHA256SUMS.txt` - SHA-256 checksum of the archive

Unzip the archive anywhere and run `orrery.exe`; `mpv-2.dll` must stay at
`vendor\mpv\x64\mpv-2.dll` relative to the executable.
