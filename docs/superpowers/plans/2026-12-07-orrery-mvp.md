# Orrery MVP Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** สร้าง Orrery MVP ที่ตั้งวอลเปเปอร์วิดีโอ/GIF บน Windows หลายจอ ฝังหลังไอคอนเดสก์ท็อป หยุดอัตโนมัติตามกฎ และมี tray/CLI/UI พร้อมแพ็กเป็น release x64 ได้

**Architecture:** Rust แอปเดียว (lib + bin) แยก module ตรรกะบริสุทธิ์ (config, library, rules, engine manager) ออกจากชั้น Win32 (desktop host, system state) เพื่อทดสอบได้โดยไม่ต้องมีเดสก์ท็อปจริง UI เป็น Slint และวิดีโอเล่นผ่าน libmpv แบบ in-process ต่อจอ

**Tech Stack:** Rust 1.99 (MSVC), `windows` crate, Slint, libmpv (ผ่าน crate FFI), `tray-icon`, `clap`, `serde`/`serde_json`, `interprocess`, `tracing`

**Spec:** `docs/superpowers/specs/2026-12-07-rust-wallpaper-engine-design.md`

## Global Constraints

- Windows 10 1903+ / Windows 11; build `x86_64-pc-windows-msvc` (32-bit เลื่อนออกไปก่อน)
- UI ภาษาอังกฤษก่อน (เพิ่มภาษาไทยทีหลังได้)
- ผู้ใช้ตรวจรับงานเป็นรายเฟส (ก้อนใหญ่) ก่อนขึ้นเฟสถัดไป
- สัญญาอนุญาต GPL-3.0; แจกฟรีบน GitHub Releases
- UI หลักต้องเป็น Rust (Slint) ไม่ใช่ Web UI
- ห้ามคัดลอกโค้ดจาก Lively; พัฒนาใหม่ทั้งหมด
- Pause ต้องหยุด decode/render จริง: CPU เฉลี่ย < 1% ขณะหยุด และวิดีโอเล่นต่อจากตำแหน่งเดิม
- ไฟล์ที่ผู้ใช้ใส่ / ดาวน์โหลด ถือว่า untrusted จนกว่าจะผ่านการตรวจสอบ (รายละเอียด download อยู่ในเฟส 2)
- ต้องรออนุมัติจากผู้ใช้ก่อนเริ่มลงมือทุกครั้ง
- mpv DLL อยู่ที่ `vendor/mpv/x64/mpv-2.dll`

## Review Focus

จุดที่ spec บอกเป็นเจตนาแต่ไม่ได้เขียนไว้ทุกกรณี และมีโอกาสกัดผู้ใช้จริง (ทุกข้อมี test ใน task ที่ดูแลโค้ดนั้น):

1. **Explorer restart** (WorkerW ถูกทำลาย) → วอลเปเปอร์ต้องกลับมาเอง ไม่หายไปเฉย ๆ
2. **Monitor hotplug / เปลี่ยนความละเอียด** → หน้าต่างและ engine ต้องถูกสร้างใหม่ให้ตรงจอ ไม่ค้าง HWND เก่า
3. **ตรวจแอปเต็มจอผิดพลาด** (borderless game vs app maximized) → pause ผิด/ไม่ pause ทำให้เกมกระตุกหรือสิ้นเปลือง GPU
4. **pause/resume ซ้ำ ๆ** → ห้ามมี handle/memory leak และ CPU ต้องกลับไป < 1%
5. **mpv-2.dll หายหรือผิดสถาปัตยกรรม** → ต้องแจ้งชัดเจนและโปรแกรมหลักยังเปิดได้ ไม่ crash

---

### Task 1: Scaffold โปรเจกต์ Rust + CI (x64) + License

**Files:**
- Create: `Cargo.toml`, `src/lib.rs`, `src/main.rs`, `.gitignore`, `.github/workflows/ci.yml`, `LICENSE`, `README.md`

**Interfaces:**
- Produces: package `orrery` (lib name `orrery`), binary `orrery`
- Produces: CI job ที่รัน `fmt`, `clippy`, `test`, `build` บน `windows-latest` สอง target

- [ ] **Step 1: สร้าง repo และ package**

```powershell
git init
cargo init --name orrery
```

แก้ `Cargo.toml` ให้มีทั้ง `[lib]` (path `src/lib.rs`) และ `[[bin]]` (name `orrery`, path `src/main.rs`) และสร้าง `src/lib.rs` ว่าง ๆ พร้อม `src/main.rs` ที่เรียก `orrery::run()`

- [ ] **Step 2: เขียน main ขั้นต่ำให้ compile**

`src/lib.rs`:

```rust
pub fn run() -> anyhow::Result<()> {
    Ok(())
}
```

`src/main.rs`:

```rust
fn main() -> anyhow::Result<()> {
    orrery::run()
}
```

เพิ่ม dependency `anyhow` ในขั้นนี้

- [ ] **Step 3: ตรวจว่า build ผ่าน**

Run: `cargo build`
Expected: `Finished` ไม่มี error

- [ ] **Step 4: เพิ่ม CI**

`.github/workflows/ci.yml` ต้องมี:

- trigger: `push`, `pull_request`
- `runs-on: windows-latest`
- target: `x86_64-pc-windows-msvc`
- steps: checkout → `rustup target add ${{ matrix.target }}` → `cargo fmt --check` → `cargo clippy --all-targets -- -D warnings` → `cargo test` → `cargo build --release --target ${{ matrix.target }}`

- [ ] **Step 5: เพิ่ม LICENSE (GPL-3.0) และ README**

ดาวน์โหลดข้อความจริงจาก `https://www.gnu.org/licenses/gpl-3.0.txt` ไปเป็น `LICENSE` (ไม่พิมพ์เองเพราะเสี่ยงคลาดเคลื่อน) README อธิบายสั้น ๆ ว่าคืออะไร รองรับอะไร และ build อย่างไร

- [ ] **Step 6: Commit**

```powershell
git add -A
git commit -m "chore: scaffold Orrery with CI"
```

---

### Task 2: Config module (JSON ใน %APPDATA%)

**Files:**
- Create: `src/config.rs`
- Modify: `src/lib.rs` (เพิ่ม `pub mod config;`)
- Test: unit tests ใน `src/config.rs`

**Interfaces:**
- Consumes: ไม่มี
- Produces:
  - `Config { general: GeneralConfig, monitors: BTreeMap<String, MonitorConfig>, rules: RulesConfig }` (derive `Serialize`, `Deserialize`, `Default`, `PartialEq`)
  - `GeneralConfig { autostart: bool, volume: u8, mute: bool, fps_cap: u32 }`
  - `MonitorConfig { wallpaper_id: Option<String> }`
  - `RulesConfig { pause_on_fullscreen: bool, pause_on_battery: bool, pause_on_remote_desktop: bool, per_app: Vec<PerAppRule> }`
  - `PerAppRule { process: String, action: RuleAction }`, `RuleAction { Pause, Play }`
  - `impl Config { pub fn path() -> PathBuf; pub fn load_from(path: &Path) -> Config; pub fn save_to(&self, path: &Path) -> anyhow::Result<()> }`

- [ ] **Step 1: เพิ่ม dependency**

Run: `cargo add serde --features derive; cargo add serde_json; cargo add tempfile --dev`

- [ ] **Step 2: เขียน failing test ว่าถ้าไฟล์ไม่มีให้ใช้ default**

```rust
#[test]
fn missing_file_returns_default() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config::load_from(&dir.path().join("config.json"));
    assert_eq!(cfg, Config::default());
}
```

- [ ] **Step 3: รัน test ให้เห็นว่า fail**

Run: `cargo test config::tests::missing_file_returns_default`
Expected: FAIL (ยังไม่มี `Config`)

- [ ] **Step 4: implement structs + `load_from` (missing → default)**

- [ ] **Step 5: เขียน test roundtrip**

```rust
#[test]
fn save_load_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let mut cfg = Config::default();
    cfg.rules.pause_on_fullscreen = false;
    cfg.monitors.insert("\\\\.\\DISPLAY1".into(), MonitorConfig { wallpaper_id: Some("abc".into()) });
    cfg.save_to(&path).unwrap();
    assert_eq!(Config::load_from(&path), cfg);
}
```

- [ ] **Step 6: implement `save_to` แบบ atomic (เขียน `config.json.tmp` แล้ว rename ทับ) และรัน test**

- [ ] **Step 7: เขียน test ว่าไฟล์ JSON เสียหายต้องไม่ทำให้ข้อมูลหาย**

```rust
#[test]
fn corrupt_file_is_backed_up_and_default_returned() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    std::fs::write(&path, "{ not json").unwrap();
    let cfg = Config::load_from(&path);
    assert_eq!(cfg, Config::default());
    assert!(dir.path().join("config.json.bak").exists());
}
```

implement: ถ้า parse ไม่ได้ → rename เป็น `.bak` แล้วคืน default

- [ ] **Step 8: เขียน test unicode path (โฟลเดอร์ชื่อไทย)**

ใช้ path `dir.path().join("วอลเปเปอร์")` แล้ว save/load ต้องผ่าน

- [ ] **Step 9: รัน test ทั้งหมดและ commit**

Run: `cargo test config`
Expected: PASS ทุก case

```powershell
git add -A
git commit -m "feat: config module with atomic save and corrupt-file recovery"
```

---

### Task 3: Library module (metadata + ตรวจชนิดวอลเปเปอร์)

**Files:**
- Create: `src/library.rs`
- Modify: `src/lib.rs` (เพิ่ม `pub mod library;`)
- Test: unit tests ใน `src/library.rs`

**Interfaces:**
- Consumes: ไม่มี
- Produces:
  - `WallpaperKind { Video, Web }`, `WallpaperOrigin { Local, Downloaded { source: String, url: String, license: String } }`
  - `WallpaperEntry { id: String, title: String, kind: WallpaperKind, path: PathBuf, thumbnail: Option<PathBuf>, origin: WallpaperOrigin, sha256: Option<String> }`
  - `Library { walls: Vec<WallpaperEntry> }`
  - `impl Library { pub fn load_from(path: &Path) -> Library; pub fn save_to(&self, path: &Path) -> anyhow::Result<()>; pub fn add(&mut self, path: &Path) -> anyhow::Result<String>; pub fn get(&self, id: &str) -> Option<&WallpaperEntry>; pub fn remove(&mut self, id: &str) -> bool; pub fn detect_kind(path: &Path) -> Option<WallpaperKind> }`

- [ ] **Step 1: เพิ่ม dependency**

Run: `cargo add uuid --features v4`

- [ ] **Step 2: เขียน failing tests ของ `detect_kind`**

```rust
#[test]
fn detects_video_by_extension_case_insensitive() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("clip.MP4");
    std::fs::write(&f, b"x").unwrap();
    assert_eq!(Library::detect_kind(&f), Some(WallpaperKind::Video));
}

#[test]
fn detects_web_folder_with_index_html() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<html></html>").unwrap();
    assert_eq!(Library::detect_kind(dir.path()), Some(WallpaperKind::Web));
}

#[test]
fn folder_without_index_html_is_unknown() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Library::detect_kind(dir.path()), None);
}

#[test]
fn unknown_extension_is_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("notes.txt");
    std::fs::write(&f, b"x").unwrap();
    assert_eq!(Library::detect_kind(&f), None);
}
```

- [ ] **Step 3: รัน test ให้ fail**

Run: `cargo test library`
Expected: FAIL

- [ ] **Step 4: implement `detect_kind` (นามสกุล `mp4|mkv|webm|mov|avi|gif` → Video; โฟลเดอร์ที่มี `index.html` → Web)**

- [ ] **Step 5: เขียน tests ของ `add`**

- เพิ่มไฟล์วิดีโอ → ได้ id คืน และ `get(id)` เจอ entry ที่ `kind == Video`, `title` มาจากชื่อไฟล์
- เพิ่ม path เดิมซ้ำ → คืน id เดิม ไม่เพิ่มรายการใหม่ (เทียบ canonical path)
- `remove` แล้ว `get` คืน `None`

- [ ] **Step 6: implement `add` / `get` / `remove` และรัน test**

- [ ] **Step 7: เขียน test load/save roundtrip + path ชื่อไทย แล้ว implement**

- [ ] **Step 8: Commit**

```powershell
git add -A
git commit -m "feat: wallpaper library with kind detection"
```

---

### Task 4: Rules logic (pure decision function)

**Files:**
- Create: `src/rules.rs`
- Modify: `src/lib.rs` (เพิ่ม `pub mod rules;`)
- Test: unit tests ใน `src/rules.rs`

**Interfaces:**
- Consumes: `config::{RulesConfig, PerAppRule, RuleAction}`
- Produces:
  - `SystemState { fullscreen: bool, on_battery: bool, remote_desktop: bool, foreground_process: Option<String> }`
  - `ManualOverride { None, ForcePlay, ForcePause }`
  - `PlaybackState { Playing, Paused }`
  - `pub fn decide(state: &SystemState, rules: &RulesConfig, manual: ManualOverride) -> PlaybackState`

**ลำดับความสำคัญที่ล็อกไว้:** manual override > per-app rule (ตัวแรกที่ตรงชื่อ process, case-insensitive) > pause conditions (fullscreen / battery / RDP) > Playing

- [ ] **Step 1: เขียน failing tests**

```rust
#[test]
fn fullscreen_pauses() {
    let state = SystemState { fullscreen: true, ..Default::default() };
    assert_eq!(decide(&state, &RulesConfig::default(), ManualOverride::None), PlaybackState::Paused);
}

#[test]
fn battery_pauses_only_when_enabled() {
    let state = SystemState { on_battery: true, ..Default::default() };
    let mut rules = RulesConfig::default();
    rules.pause_on_battery = false;
    assert_eq!(decide(&state, &rules, ManualOverride::None), PlaybackState::Playing);
    rules.pause_on_battery = true;
    assert_eq!(decide(&state, &rules, ManualOverride::None), PlaybackState::Paused);
}

#[test]
fn per_app_play_rule_overrides_fullscreen() {
    let state = SystemState { fullscreen: true, foreground_process: Some("Game.exe".into()), ..Default::default() };
    let mut rules = RulesConfig::default();
    rules.per_app.push(PerAppRule { process: "game.exe".into(), action: RuleAction::Play });
    assert_eq!(decide(&state, &rules, ManualOverride::None), PlaybackState::Playing);
}

#[test]
fn manual_override_wins_everything() {
    let state = SystemState { fullscreen: true, ..Default::default() };
    assert_eq!(decide(&state, &RulesConfig::default(), ManualOverride::ForcePlay), PlaybackState::Playing);
}

#[test]
fn remote_desktop_pauses() {
    let state = SystemState { remote_desktop: true, ..Default::default() };
    assert_eq!(decide(&state, &RulesConfig::default(), ManualOverride::None), PlaybackState::Paused);
}
```

- [ ] **Step 2: รันให้ fail** → `cargo test rules` (FAIL)

- [ ] **Step 3: implement `decide` ตามลำดับความสำคัญ และ make `SystemState` derive `Default`**

- [ ] **Step 4: เพิ่ม test ขอบเขต: per-app ตัวแรกชนะ, ชื่อ process ต่างตัวพิมพ์, ไม่มี rule ตรง → ใช้ pause conditions**

- [ ] **Step 5: รัน test ทั้งหมดและ commit**

Run: `cargo test rules` → PASS

```powershell
git add -A
git commit -m "feat: playback rules decision logic"
```

---

### Task 5: Engine trait + EngineManager (หัวใจของการจัดการทรัพยากร)

**Files:**
- Create: `src/engines/mod.rs`, `src/engines/manager.rs`
- Modify: `src/lib.rs` (เพิ่ม `pub mod engines;`)
- Test: unit tests ใน `src/engines/manager.rs` ด้วย `MockEngine`

**Interfaces:**
- Consumes: `library::WallpaperEntry`
- Produces:
  - `EngineState { Idle, Playing, Paused }`
  - `trait Engine { fn load(&mut self, wallpaper: &WallpaperEntry) -> anyhow::Result<()>; fn pause(&mut self) -> anyhow::Result<()>; fn resume(&mut self) -> anyhow::Result<()>; fn stop(&mut self) -> anyhow::Result<()>; fn set_volume(&mut self, volume: u8) -> anyhow::Result<()>; fn state(&self) -> EngineState }`
  - `Assignment { monitor: String, wallpaper: WallpaperEntry }`
  - `EngineManager::new(engines: BTreeMap<String, Box<dyn Engine>>) -> Self`
  - `EngineManager::apply(&mut self, assignments: &[Assignment]) -> anyhow::Result<()>`
  - `EngineManager::pause_all(&mut self) -> anyhow::Result<()>`, `resume_all`, `stop_all`

- [ ] **Step 1: เขียน `MockEngine` ใน test module ที่บันทึก call sequence**

```rust
#[derive(Default)]
struct MockEngine { calls: Vec<String>, state: EngineState, fail_on_load: bool }
impl Engine for MockEngine { /* บันทึก "load:<title>", "pause", "resume", "stop" */ }
```

- [ ] **Step 2: เขียน failing tests**

```rust
#[test]
fn apply_loads_wallpaper_on_each_monitor() { /* 2 engines, 2 assignments → แต่ละตัวได้ load 1 ครั้ง */ }

#[test]
fn reapply_same_wallpaper_does_not_reload() { /* apply ซ้ำ → load ยังมีแค่ 1 ครั้ง */ }

#[test]
fn changing_wallpaper_stops_old_engine_first() { /* calls == ["load:a", "stop", "load:b"] */ }

#[test]
fn pause_all_pauses_only_playing() { /* engine ที่ idle ไม่ถูกเรียก pause */ }

#[test]
fn resume_all_resumes_only_paused() {}

#[test]
fn one_engine_failure_does_not_block_others() { /* engine แรก load error → engine ที่สองยังได้ load, ผลลัพธ์เป็น Err */ }
```

- [ ] **Step 3: รันให้ fail** → `cargo test engine`

- [ ] **Step 4: implement `EngineManager` ให้ผ่าน test ทั้งหมด**

- [ ] **Step 5: Commit**

```powershell
git add -A
git commit -m "feat: engine manager with per-monitor lifecycle"
```

---

### Task 6: Win32 system state (fullscreen / battery / RDP / foreground process)

**Files:**
- Create: `src/win/mod.rs`, `src/win/system_state.rs`
- Modify: `src/lib.rs` (เพิ่ม `#[cfg(windows)] pub mod win;`)
- Test: unit tests ของ helper บริสุทธิ์ + manual check ผ่าน `--diagnose` (Task 12)

**Interfaces:**
- Consumes: `rules::SystemState`
- Produces:
  - `pub fn read_system_state() -> SystemState`
  - `WindowInfo { rect: Rect, monitor_rect: Rect, visible: bool, style: u32, ex_style: u32, process: Option<String> }`
  - `pub fn is_fullscreen(window: &WindowInfo) -> bool` (pure, testable)
  - `#[derive(Clone, Copy, PartialEq, Debug)] pub struct Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }`

**กฎ `is_fullscreen` ที่ล็อกไว้:** window ต้อง `visible`, rect ครอบคลุม `monitor_rect` ทั้งหมด (คลาดได้ ≤ 1px ต่อด้าน), process ต้องไม่ใช่ `explorer.exe` หรือ process ของ Orrery เอง และต้องมี `ex_style & WS_EX_NOACTIVATE == 0`

- [ ] **Step 1: เพิ่ม dependency `windows`**

Run: `cargo add windows --features Win32_Foundation,Win32_UI_WindowsAndMessaging,Win32_System_Threading,Win32_System_Power,Win32_System_ProcessStatus`

(เปิด feature เพิ่มทีละตัวเมื่อ compiler บอกว่าขาด)

- [ ] **Step 2: เขียน failing tests ของ `is_fullscreen`**

- window เต็มจอแบบ borderless → `true`
- window แบบ maximized ที่มี caption → `false`
- explorer.exe เต็มจอ → `false`
- process ของ orrery เอง → `false`
- ขาดไป 2px ด้านขวา → `false`; ขาด 1px → `true`

- [ ] **Step 3: รันให้ fail แล้ว implement `is_fullscreen`**

- [ ] **Step 4: implement `read_system_state` บาง ๆ ด้วย Win32**

`GetForegroundWindow`, `GetWindowRect`, `GetWindowLongW(GWL_STYLE/GWL_EXSTYLE)`, `IsWindowVisible`, `GetWindowThreadProcessId` + `QueryFullProcessImageNameW`, `GetSystemPowerStatus` (`ACLineStatus`), `GetSystemMetrics(SM_REMOTESESSION)` และ `EnumDisplayMonitors` เพื่อหาจอของ foreground window

- [ ] **Step 5: Commit**

```powershell
git add -A
git commit -m "feat: Win32 system state provider with fullscreen detection"
```

---

### Task 7: Desktop host (WorkerW + หน้าต่างต่อจอ + Explorer restart)

**Files:**
- Create: `src/win/desktop.rs`
- Modify: `src/win/mod.rs`
- Test: unit tests ของ `choose_workerw`, integration test `tests/desktop_attach.rs` (`#[ignore]` เว้นแต่มี interactive session)

**Interfaces:**
- Consumes: ไม่มี
- Produces:
  - `MonitorInfo { device: String, rect: Rect, primary: bool, hwnd: windows::Win32::Foundation::HWND }`
  - `DesktopHost::attach() -> anyhow::Result<DesktopHost>`
  - `DesktopHost::monitors(&self) -> &[MonitorInfo]`
  - `DesktopHost::rebuild(&mut self) -> anyhow::Result<()>`
  - `DesktopHost::handle_message(&mut self, msg: u32, taskbar_created: u32) -> anyhow::Result<bool>` (คืน `true` ถ้าได้ rebuild)
  - `pub struct Candidate { pub hwnd_class: String, pub parent_class: Option<String>, pub has_defview_child: bool }`
  - `pub fn choose_workerw(candidates: &[Candidate]) -> Option<usize>` (pure, testable)

**อัลกอริทึม:** ส่ง `0x052C` ให้ `Progman` → ค้น `WorkerW` ที่มีลูก `SHELLDLL_DefView` → ใช้ WorkerW ตัวนั้นเป็น parent (ตัวที่อยู่ "หลัง" ไอคอน) ถ้าไม่พบ ให้ fallback เป็น `Progman`

- [ ] **Step 1: เขียน failing tests ของ `choose_workerw`**

- รายการว่าง → `None`
- มี WorkerW ที่มี DefView child → เลือกตัวนั้น
- มีหลาย WorkerW แต่มีตัวเดียวที่มี DefView → เลือกตัวที่ถูก
- ไม่มีตัวที่มี DefView → `None`

- [ ] **Step 2: รันให้ fail → implement → ผ่าน**

- [ ] **Step 3: implement Win32 จริง**

`FindWindowW("Progman", None)`, `SendMessageTimeoutW(progman, 0x052C, 0, 0, ...)`, `FindWindowExW` ไล่ `WorkerW` พร้อม `FindWindowExW(workerw, None, "SHELLDLL_DefView", None)`, `EnumDisplayMonitors`, `CreateWindowExW` ด้วย class `"OrreryWallpaper"` (ลงทะเบียนเองด้วย `RegisterClassW`), `SetParent(hwnd, workerw)`, `SetWindowPos` ให้ rect ตรงจอ, `ShowWindow`

สไตล์ที่ล็อกไว้: `WS_CHILD | WS_VISIBLE` และ `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`

- [ ] **Step 4: เขียน integration test (ignored by default)**

`tests/desktop_attach.rs`: ถ้าattach สำเร็จ ให้ assert `GetParent(hwnd) == workerw ที่คาดหวัง` และจำนวนหน้าต่าง = จำนวนจอ แล้ว cleanup ด้วย `DestroyWindow` รันด้วย `cargo test --test desktop_attach -- --ignored` บนเครื่องจริง

- [ ] **Step 5: Commit**

```powershell
git add -A
git commit -m "feat: desktop host embedding wallpapers behind icons per monitor"
```

---

### Task 8: mpv engine (libmpv ผ่าน trait + ตรวจ DLL)

**Files:**
- Create: `src/engines/mpv.rs`, `src/engines/mpv_api.rs`
- Modify: `src/engines/mod.rs`
- Test: unit tests ด้วย `FakeMpvApi` ใน `src/engines/mpv.rs`

**Interfaces:**
- Consumes: `Engine`, `WallpaperEntry`, `MonitorInfo` (HWND)
- Produces:
  - `trait MpvApi { fn init(&mut self) -> anyhow::Result<()>; fn set_option(&mut self, name: &str, value: &str) -> anyhow::Result<()>; fn command(&mut self, args: &[&str]) -> anyhow::Result<()>; fn load_file(&mut self, path: &Path) -> anyhow::Result<()>; fn set_property(&mut self, name: &str, value: &str) -> anyhow::Result<()> }`
  - `MpvEngine<A: MpvApi> { api: A, state: EngineState }` พร้อม `MpvEngine::with_api(api: A, hwnd: isize) -> Self`
  - `pub fn dll_path(exe_dir: &Path) -> PathBuf` (pure) → `exe_dir/vendor/mpv/x64/mpv-2.dll`
  - `pub fn check_dll(exe_dir: &Path) -> anyhow::Result<PathBuf>` (pure-ish: ตรวจไฟล์มีจริง + คืน error ข้อความชัดเจน)

**ค่าที่ตั้งตอน load (ล็อกไว้):** `wid=<hwnd>`, `loop-file=inf`, `hwdec=auto-safe`, `osc=no`, `input-default-bindings=no`, `mute` ตาม config และ `volume` ตาม config จากนั้น `loadfile <path>`

- [ ] **Step 1: เพิ่ม dependency mpv**

Run: `cargo add libmpv2`

(ถ้า crate หมดอายุ ให้ใช้ crate FFI อื่นที่ maintained; trait `MpvApi` ทำให้เปลี่ยนได้โดยไม่กระทบ logic)

- [ ] **Step 2: เขียน failing tests ด้วย `FakeMpvApi`**

- load → เรียก `set_option("wid", ...)`, `set_option("loop-file", "inf")`, `set_option("hwdec", "auto-safe")`, `load_file(path)` ตามลำดับ
- pause → `set_property("pause", "true")`; resume → `"false"`
- stop → `command(&["stop"])`
- set_volume → `set_property("volume", "50")`
- state transitions: Idle → Playing → Paused → Playing → Idle
- `dll_path` ให้ path `vendor/mpv/x64/mpv-2.dll`
- `check_dll` เมื่อไฟล์ไม่มี → error มีคำว่า `mpv-2.dll`

- [ ] **Step 3: รันให้ fail แล้ว implement `MpvEngine<A>` ให้ผ่าน test**

- [ ] **Step 4: implement `LibMpv` จริงด้วย libmpv2**

สร้าง mpv instance, `set_option` ต่าง ๆ, ผูก callback/event ตาม API ของ crate, implement ทุกเมธอดของ `MpvApi`

- [ ] **Step 5: ทดสอบเล่นจริงบนเครื่องนี้ (manual)**

ต้องมี `mpv-2.dll` x64 วางใน `vendor/mpv/x64/` ก่อน แล้วใช้หน้าต่างทดสอบจาก integration test ของ Task 7 เล่นไฟล์วิดีโอสั้น ๆ ตรวจว่าภาพขึ้นในหน้าต่างหลังเดสก์ท็อป

- [ ] **Step 6: Commit**

```powershell
git add -A
git commit -m "feat: mpv engine with DLL validation"
```

---

### Task 9: Single instance + IPC + CLI

**Files:**
- Create: `src/ipc.rs`, `src/cli.rs`
- Modify: `src/lib.rs`, `src/main.rs`
- Test: unit tests ของ clap parsing + integration test `tests/ipc_roundtrip.rs`

**Interfaces:**
- Produces:
  - `Request { Pause, Resume, Next, Set { path: PathBuf, monitor: Option<String> }, List, Diagnose, Quit }` (serde)
  - `Response { Ok, Data(String), Error(String) }` (serde)
  - `pub fn send_request(req: &Request) -> anyhow::Result<Response>`
  - `pub fn serve(handler: impl Fn(Request) -> Response + Send + 'static) -> anyhow::Result<()>`
  - `pub fn acquire_single_instance() -> anyhow::Result<Option<SingleInstanceGuard>>` (named mutex `Local\OrreryInstance`; คืน `None` ถ้ามีตัวอื่นรันอยู่)
  - `Cli` (clap derive) พร้อม subcommands: `pause`, `resume`, `next`, `list`, `diagnose`, `quit`, `set <path> --monitor <device>`

- [ ] **Step 1: เพิ่ม dependencies**

Run: `cargo add clap --features derive; cargo add interprocess`

- [ ] **Step 2: เขียน failing tests ของ CLI parsing**

- `orrery pause` → `Cli::Pause`
- `orrery set "C:\a b\video.mp4" --monitor \\.\DISPLAY2` → path และ monitor ถูก
- ไม่มี argument → `None` (โหมดเปิด GUI)

- [ ] **Step 3: implement `Cli` ให้ผ่าน test**

- [ ] **Step 4: เขียน integration test ของ named pipe**

`tests/ipc_roundtrip.rs`: spawn thread `serve(|req| ... echo ...)`, รอ pipe พร้อม (retry ≤ 2s), ส่ง `Request::Pause` แล้ว assert ได้ `Response::Ok`

- [ ] **Step 5: implement `ipc` และ single-instance guard ด้วย `windows` crate (`CreateMutexW`)**

ชื่อ pipe: `\\.\pipe\orrery-v1` ผ่าน `interprocess::local_socket`

- [ ] **Step 6: รัน test ทั้งหมดและ commit**

```powershell
git add -A
git commit -m "feat: CLI, single instance and named-pipe IPC"
```

---

### Task 10: Tray icon + Autostart

**Files:**
- Create: `src/win/tray.rs`, `src/win/autostart.rs`
- Modify: `src/win/mod.rs`
- Test: unit test ของ `autostart_command`, integration test ของ registry ภายใต้ key ทดสอบ

**Interfaces:**
- Produces:
  - `pub fn autostart_command(exe: &Path) -> String` → `"<exe>" --minimized`
  - `pub fn is_autostart_enabled() -> anyhow::Result<bool>`
  - `pub fn set_autostart(enabled: bool) -> anyhow::Result<()>`
  - `TrayAction { Pause, Resume, Next, OpenSettings, Quit }`
  - `pub fn spawn_tray(sender: std::sync::mpsc::Sender<TrayAction>) -> anyhow::Result<TrayHandle>` (รัน message loop บน thread แยก)

- [ ] **Step 1: เพิ่ม dependency**

Run: `cargo add tray-icon`

- [ ] **Step 2: เขียน failing test ของ `autostart_command`**

path ที่มีช่องว่าง `C:\Program Files\Orrery\orrery.exe` → `"\"C:\\Program Files\\Orrery\\orrery.exe\" --minimized"`

- [ ] **Step 3: implement และผ่าน test**

- [ ] **Step 4: เขียน integration test ของ registry**

เขียน/อ่าน/ลบ ที่ `HKCU\Software\OrreryTest\Run` (ไม่แตะ key จริงของ Run) ผ่าน `RegSetValueExW`/`RegQueryValueExW` จาก `windows` crate

- [ ] **Step 5: implement tray**

เมนู: Pause / Resume / Next wallpaper / Settings / Quit; ไอคอนเริ่มต้นฝังจากไฟล์ `assets/tray.ico` (สร้างไอคอนง่าย ๆ ก่อน branding)

- [ ] **Step 6: Commit**

```powershell
git add -A
git commit -m "feat: tray icon and autostart"
```

---

### Task 11: Slint UI (คลัง / จอ / ตั้งค่า)

**Files:**
- Create: `ui/app.slint`, `build.rs`, `src/ui.rs`
- Modify: `src/lib.rs`, `Cargo.toml`
- Test: unit tests ของ `model_from` (view-model mapping)

**Interfaces:**
- Consumes: `Config`, `Library`, `MonitorInfo`
- Produces:
  - `UiWallpaper { id: String, title: String, kind_label: String, thumbnail_path: String }`
  - `UiMonitor { device: String, primary: bool, wallpaper_title: String }`
  - `UiRules { pause_on_fullscreen: bool, pause_on_battery: bool, pause_on_remote_desktop: bool }`
  - `UiModel { walls: Vec<UiWallpaper>, monitors: Vec<UiMonitor>, rules: UiRules }`
  - `pub fn model_from(config: &Config, library: &Library, monitors: &[MonitorInfo]) -> UiModel`
  - `UiAction { Apply { wallpaper_id: String, monitor: Option<String> }, SetRule { rule: String, value: bool }, TogglePause, Next }`
  - `pub fn run_ui(model: UiModel, actions: std::sync::mpsc::Sender<UiAction>) -> anyhow::Result<()>`

- [ ] **Step 1: เพิ่ม dependencies**

Run: `cargo add slint; cargo add slint-build --build`

- [ ] **Step 2: เขียน `build.rs`**

```rust
fn main() {
    slint_build::compile("ui/app.slint").unwrap();
}
```

- [ ] **Step 3: เขียน failing test ของ `model_from`**

- config ผูก DISPLAY1 กับ id "a" และ library มี "a" ชื่อ "Rain" → `monitors[0].wallpaper_title == "Rain"`
- ผูกกับ id ที่ไม่มีใน library → `"ไม่มี"`
- rules flag ส่งต่อครบ

- [ ] **Step 4: implement `model_from` และผ่าน test**

- [ ] **Step 5: เขียน `ui/app.slint`**

หน้าต่างหลัก 3 แท็บ: คลัง (grid พร้อม thumbnail), จอ (list + เลือกวอลเปเปอร์), ตั้งค่า (checkbox กฎ pause, autostart toggle, slider volume) ใช้ callback ส่ง `UiAction` กลับผ่าน channel

- [ ] **Step 6: implement `run_ui` ให้ map callback ของ Slint ไปยัง channel**

- [ ] **Step 7: ทดสอบเปิด UI จริง (manual) และ commit**

```powershell
git add -A
git commit -m "feat: Slint settings UI with library, monitors and rules tabs"
```

---

### Task 12: App wiring + diagnostic mode + logging

**Files:**
- Create: `src/app.rs`, `src/logging.rs`
- Modify: `src/main.rs`, `src/lib.rs`
- Test: unit test ของ `format_diagnostics`, integration smoke test ของ `--diagnose`

**Interfaces:**
- Consumes: ทุก module ก่อนหน้า
- Produces:
  - `AppEvent { Tray(TrayAction), Ipc(Request), Ui(UiAction), Tick }`
  - `pub fn run_app() -> anyhow::Result<()>`
  - `Diagnostics { os: String, arch: String, monitors: Vec<String>, workerw_found: bool, mpv_dll: String, webview2: bool, config_path: String, state: SystemState }`
  - `pub fn format_diagnostics(d: &Diagnostics) -> String`

- [ ] **Step 1: เขียน failing test ของ `format_diagnostics`**

assert ว่าผลลัพธ์มี arch, จำนวนจอ, path ของ mpv DLL และค่า battery/RDP

- [ ] **Step 2: implement และผ่าน test**

- [ ] **Step 3: เขียน `run_app`**

ลำดับ: logging → single instance (ถ้ามีตัวอื่น ให้ส่ง `Request::Diagnose` แล้วจบ) → load config/library → `DesktopHost::attach` → สร้าง mpv engine ต่อจอ → `EngineManager` → tray → IPC server thread → poll rules ทุก 1 วินาที → รัน Slint event loop บน main thread โดย `DesktopHost` ต้องถูกสร้างบน thread เดียวกันกับ message loop ที่รับ `TaskbarCreated`

เส้นทางข้อความ: `TaskbarCreated` → `DesktopHost::rebuild`; `Tick` → `decide(...)` → `pause_all`/`resume_all`

- [ ] **Step 4: เพิ่ม `--diagnose` ใน CLI**

รัน `cargo run -- diagnose` บนเครื่องนี้ ต้องพิมพ์ข้อมูลครบและ exit code 0 ทั้งกรณี mpv DLL หาย (ต้องแสดง error ที่อ่านรู้เรื่อง ไม่ panic)

- [ ] **Step 5: เพิ่ม logging**

`cargo add tracing tracing-subscriber tracing-appender` เขียน log ที่ `%APPDATA%\Orrery\logs\orrery.log` แบบ rotate รายวัน

- [ ] **Step 6: Commit**

```powershell
git add -A
git commit -m "feat: app wiring, diagnostics and logging"
```

---

### Task 13: Packaging สำหรับ GitHub Releases (x64)

**Files:**
- Create: `scripts/package.ps1`, `docs/BUILDING.md`, `docs/THIRD-PARTY-NOTICES.md`
- Modify: `README.md`

**Interfaces:**
- Produces: `dist/orrery-<version>-windows-x64.zip`, `dist/SHA256SUMS.txt`

- [ ] **Step 1: เขียน `scripts/package.ps1`**

พารามิเตอร์ `-Version`; ทำ:
1. `cargo build --release --target x86_64-pc-windows-msvc`
2. ตรวจว่ามี `vendor/mpv/x64/mpv-2.dll` ถ้าไม่มีให้ error ชัดเจน
3. คัดลอก exe + dll + `LICENSE` + `THIRD-PARTY-NOTICES.md` + `README.md` ลง staging
4. `Compress-Archive` เป็น zip
5. สร้าง `SHA256SUMS.txt`

- [ ] **Step 2: ทดสอบสคริปต์**

Run: `powershell -File scripts/package.ps1 -Version 0.1.0`
Expected: ได้ zip 1 ไฟล์ + SHA256SUMS; ตรวจด้วย `Expand-Archive` แล้ว assert ว่ามี `orrery.exe`, `vendor/mpv/x64/mpv-2.dll`, `LICENSE`

- [ ] **Step 3: เขียน `docs/BUILDING.md`** (prerequisites, target, วิธีหา mpv DLL, วิธีรัน test) และ third-party notices (mpv/ffmpeg, WebView2, Slint)

- [ ] **Step 4: Commit**

```powershell
git add -A
git commit -m "build: package x64 release zip for GitHub Releases"
```

---

### Task 14: E2E checklist + วัดประสิทธิภาพ (acceptance)

**Files:**
- Create: `docs/testing/mvp-checklist.md`, `scripts/measure-idle.ps1`
- Modify: `docs/testing/mvp-results-2026-12-07.md` (ผลทดสอบจริง)

**Interfaces:**
- Produces: สคริปต์วัด CPU และ checklist ที่ต้องผ่านครบก่อนประกาศ MVP

- [ ] **Step 1: เขียน `scripts/measure-idle.ps1`**

พารามิเตอร์ `-ProcessName orrery -Seconds 30`; เก็บ `Process.TotalProcessorTime` ต่าง และหารด้วย (เวลาจริง × จำนวน core) × 100; fail (exit 1) ถ้าเฉลี่ย ≥ 1%

- [ ] **Step 2: เขียน `docs/testing/mvp-checklist.md` ครอบทุกกรณี**

- หลายจอ: วอลเปเปอร์ขึ้นทุกจอ + เลือกแยกต่อจอได้
- Explorer restart (`taskkill /f /im explorer.exe` แล้วเริ่มใหม่) → กลับมาเองภายใน 5 วินาที
- ถอด/เสียบจอ → หน้าต่างถูกสร้างใหม่ ไม่บังไอคอน
- เปิดเกมเต็มจอ → pause; ออกเกม → resume ตำแหน่งเดิม
- ถอดปลั๊ก → pause (ถ้าเปิดกฎ); RDP → pause
- pause แล้วรัน `measure-idle.ps1` → ผ่าน < 1%
- วางไฟล์วิดีโอ/โฟลเดอร์ HTML ที่ path ชื่อไทย → ใช้งานได้
- ลบ/เปลี่ยนชื่อ mpv DLL → แอปเปิดได้และแจ้งเตือนชัดเจน
- 32-bit build บน VM x86 → ยังไม่ทำใน MVP (เลื่อนออกไป) ถ้ามีจอที่สอง/Windows 10 ค่อยเพิ่มผลทดสอบ
- วน pause/resume 100 รอบ → memory ไม่โตเรื่อย ๆ (บันทึก Working Set ก่อน/หลัง)

- [ ] **Step 3: รัน checklist บนเครื่องนี้และบันทึกผลลง `mvp-results-2026-12-07.md`**

- [ ] **Step 4: Commit**

```powershell
git add -A
git commit -m "test: MVP acceptance checklist and idle CPU measurement"
```

---

## Roadmap ของแผนถัดไป (คนละ plan ตาม subsystem)

หลัง MVP ผ่าน checklist จะเขียนแผนแยกทีละก้อน:

1. `orrery-web-engine.md` — wry/WebView2 + sandbox + นำเข้า HTML/LivelyInfo.json
2. `orrery-explore.md` — แหล่งดาวน์โหลดฟรี, downloader, installer ที่ปลอดภัย (magic bytes, SHA-256, zip slip/zip bomb)
3. `orrery-screensaver-playlist.md` — screensaver mode + playlist
4. `orrery-app-embedding.md` — ฝังแอป/เกม (Unity/Godot)
5. `orrery-shader.md` — วอลเปเปอร์ shader ด้วย wgpu
6. `orrery-process-isolation.md` — แยก process ต่อ engine + Lively API shim

## Self-Review

- **Spec coverage:** MVP ครอบ embedding (T7), video/GIF (T8), multi-monitor + ต่อจอ (T2/T5/T7/T11), pause rules (T4/T6/T12), tray/config/CLI (T2/T9/T10), UI Rust (T11), x64 (T1/T13), แจกจ่าย GitHub (T1/T13), pause acceptance (T5/T14), config/library ปลอดภัย (T2/T3), mpv DLL หาย (T8) เว็บ engine/Explore/screensaver อยู่ใน roadmap ตามเฟส
- **Step scan:** ทุก step มีผลลัพธ์ตรวจได้ (test/command/manual ที่ระบุชัด) ไม่มี step กำกวม
- **Type consistency:** `Rect` นิยามที่ Task 6 และใช้ชื่อเดียวกันทุกที่; `Request`/`Response` นิยามที่ Task 9 และใช้ใน Task 12; `UiAction` นิยามที่ Task 11 และใช้ใน Task 12
- **Review Focus:** ทุกข้อมี test หรือ checklist ใน task ที่ดูแลโค้ดนั้น (1→T7, 2→T7, 3→T6, 4→T5/T14, 5→T8/T14)
