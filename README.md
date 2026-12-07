# Orrery

Orrery is a live wallpaper engine for Windows, written entirely in Rust. It embeds
animated wallpapers behind the desktop icons, in the spirit of Lively Wallpaper,
while keeping CPU, GPU and memory use under control.

## Support

- Windows 10/11, 64-bit (x64) only for now.

## Status

Early development: the repository currently contains the project scaffold.

## Building

Prerequisites: a Rust toolchain (stable) with the MSVC target and the Visual
Studio C++ build tools.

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

## License

Orrery is licensed under the GNU General Public License v3.0. See [LICENSE](LICENSE).
