# Orrery Web Engine Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** เล่นวอลเปเปอร์เว็บ (HTML/JS) เป็นวอลเปเปอร์เดสก์ท็อปผ่าน WebView2 โดยอยู่ใน sandbox และนำเข้าโฟลเดอร์วอลเปเปอร์แบบ Lively ได้

**Architecture:** เพิ่ม `WebEngine` ที่ implement `Engine` trait เดิม โดยแยก `WebViewApi` trait เป็น seam สำหรับทดสอบ state machine ด้วย fake, มี module `policy` ที่เป็น pure function สำหรับตัดสินใจ URL/permission, และ `backend` จริงที่ผูก WebView2 เข้ากับ HWND ของหน้าต่างวอลเปเปอร์ (WorkerW child) ใช้ virtual host mapping ให้เข้าถึงเฉพาะโฟลเดอร์ของวอลเปเปอร์ตัวเอง

**Tech Stack:** Rust, `wry` (WebView2) หรือ `webview2-com` เป็น fallback, `url`, `serde`/`serde_json`, `windows`

**Spec:** `docs/superpowers/specs/2026-12-07-rust-wallpaper-engine-design.md`

## Global Constraints

- Windows 10 1903+ / Windows 11, x64 เท่านั้น; UI ภาษาอังกฤษก่อน
- GPL-3.0; แจกฟรีบน GitHub Releases
- ห้ามคัดลอกโค้ดจาก Lively
- วอลเปเปอร์ที่โหลดมาเป็น **untrusted code**: ห้ามให้เข้าถึงไฟล์นอกโฟลเดอร์ตัวเอง, ห้ามเปิด network โดยค่าเริ่มต้น, ห้ามเปิด permission ของเบราว์เซอร์โดยไม่ถาม
- Pause ต้องหยุด render จริง: CPU < 1% ขณะหยุด (WebView2 ต้อง suspend ไม่ใช่แค่ซ่อน)
- ต้องรออนุมัติจากผู้ใช้ก่อนเริ่มลงมือ

## Review Focus

1. **Navigation escape** - วอลเปเปอร์ HTML พยายาม `window.open` หรือ navigate ออกนอกโดเมนของตัวเอง → ต้องถูกบล็อกและไม่ทำให้ทั้งแอปพัง
2. **Network leakage** - JS พยายาม fetch/โหลดภาพจากภายนอกทั้งที่ผู้ใช้ยังไม่เปิด network → ต้องไม่มี request ออกนอกเครื่อง
3. **Permission abuse** - กล้อง/ไมค์/ตำแหน่ง/clipboard ถูกขอจากวอลเปเปอร์ → ต้องถูกปฏิเสธตาม default
4. **COM apartment / thread affinity** - WebView2 สร้าง/ใช้ข้าม thread ไม่ได้ → ต้องสร้างและใช้บน main thread เดียวกับ HWND
5. **Suspend จริง** - ซ่อนแล้วแต่ JS timer ยังวิ่ง → CPU ขณะ pause ต้อง < 1%
6. **ไฟล์ path แปลก ๆ (ไทย, ยาว, `..`)** - virtual host mapping ต้องไม่หลุดออกนอกโฟลเดอร์วอลเปเปอร์

---

### Task 1: Spike - พิสูจน์ว่า WebView2 เป็น child ของ HWND วอลเปเปอร์ได้

**Files:**
- Create: `docs/spikes/2026-12-08-webview2-embedding.md` (บันทึกผลและข้อสรุป)
- Create: `examples/webview_probe.rs` (โค้ดทดลองชั่วคราว ไม่ใช่ production)

**Interfaces:**
- Produces: ข้อสรุปว่าใช้ `wry` หรือ `webview2-com` (บันทึกใน spike doc และจะถูกอ้างใน Task 5)

- [ ] **Step 1: เขียน probe ที่สร้างหน้าต่าง Win32 ธรรมดา แล้วฝัง WebView2 เป็น child**

ลอง `wry::WebViewBuilder::new_as_child` กับ window wrapper ที่ implement `HasWindowHandle` จาก HWND (ถ้า wry บังคับให้มี tao/winit event loop ให้ลอง `webview2-com` แทน)

- [ ] **Step 2: โหลด HTML ท้องถิ่นที่มี `<script>` นับเวลา แล้วบันทึกลง log**

- [ ] **Step 3: รันบนเครื่องนี้และบันทึกหลักฐาน**

รัน `cargo run --example webview_probe` เป็นเวลา 10 วินาที บันทึก: มี process `msedgewebview2.exe` เกิดจริง, ไม่มี panic, และ log แสดง navigation completed
Expected: WebView2 ถูกสร้างเป็น child ได้บน main thread ที่มี message pump

- [ ] **Step 4: ทดลอง suspend แล้ววัด CPU**

เรียก `IsVisible(false)` + `TrySuspend` แล้ววัดด้วย `scripts/measure-idle.ps1` หรือ Stopwatch
Expected: CPU < 1% ขณะ suspend

- [ ] **Step 5: เขียนข้อสรุปใน spike doc แล้ว commit**

ระบุ: crate ที่เลือก, ข้อจำกัดที่เจอ, และ API ที่ Task 5 ต้องใช้

```powershell
git add docs/spikes examples/webview_probe.rs
git commit -m "spike: validate WebView2 embedding on a wallpaper window"
```

---

### Task 2: Sandbox policy module (pure functions)

**Files:**
- Create: `src/engines/web/mod.rs`, `src/engines/web/policy.rs`
- Modify: `src/engines/mod.rs`, `src/lib.rs`
- Test: unit tests ใน `src/engines/web/policy.rs`

**Interfaces:**
- Produces:
  - `pub enum NavigationDecision { Allow, Block }`
  - `pub fn decide_navigation(target: &url::Url, wallpaper_root_url: &url::Url) -> NavigationDecision` (อนุญาตเฉพาะ origin เดียวกันกับ wallpaper_root_url)
  - `pub struct Permissions { pub camera: bool, pub microphone: bool, pub geolocation: bool, pub notifications: bool, pub clipboard_read: bool }` พร้อม `Permissions::default()` ที่ปิดทั้งหมด
  - `pub fn permission_allowed(kind: PermissionKind, perms: &Permissions) -> bool`

- [ ] **Step 1: เพิ่ม dependency `url`** (Run: `cargo add url`)

- [ ] **Step 2: เขียน failing tests**

- URL origin เดียวกัน → Allow
- origin ต่างกัน (แม้ subdomain) → Block
- `file://` → Block
- `javascript:` / `data:` URL ที่ navigate → Block
- permission ทุกชนิดกับ default → false; เปิด `camera = true` แล้วกล้องผ่าน แต่ไมค์ยังปิด

- [ ] **Step 3: รันให้ fail → implement → ผ่าน**

- [ ] **Step 4: Commit**

```powershell
git add -A
git commit -m "feat: web wallpaper sandbox policy"
```

---

### Task 3: LivelyInfo.json import + รับ web wallpaper เข้า library

**Files:**
- Create: `src/lively_info.rs`
- Modify: `src/library.rs`, `src/app.rs` (เลิกปฏิเสธ web wallpaper, เปลี่ยนเป็น route ไป web engine)
- Test: unit tests ใน `src/lively_info.rs` และ `src/library.rs`

**Interfaces:**
- Produces:
  - `pub struct LivelyInfo { pub title: Option<String>, pub description: Option<String>, pub thumbnail: Option<PathBuf>, pub wallpaper_type: Option<String> }`
  - `pub fn parse_lively_info(dir: &Path) -> Option<LivelyInfo>` (อ่าน `LivelyInfo.json`, ไม่ error ถ้าไม่มี/พัง)
  - `Library::add` ใช้ title จาก LivelyInfo ถ้ามี

- [ ] **Step 1: เขียน failing tests**

- โฟลเดอร์มี `LivelyInfo.json` ที่ถูกต้อง → ได้ title/thumbnail
- ไฟล์พัง → `None` ไม่ panic
- ไม่มีไฟล์ → `None`
- `Library::add` บนโฟลเดอร์ web ที่มี LivelyInfo → entry title = ชื่อจาก LivelyInfo

- [ ] **Step 2: รันให้ fail → implement → ผ่าน**

- [ ] **Step 3: แก้ `src/app.rs` ให้ web wallpaper ถูก route ไป web engine แทนการถูกปฏิเสธ** (การสร้าง engine จริงอยู่ใน Task 6)

- [ ] **Step 4: Commit**

```powershell
git add -A
git commit -m "feat: import Lively web wallpapers"
```

---

### Task 4: WebViewApi trait + WebEngine state machine

**Files:**
- Create: `src/engines/web/api.rs`, `src/engines/web/engine.rs`
- Modify: `src/engines/web/mod.rs`
- Test: unit tests ด้วย `FakeWebViewApi`

**Interfaces:**
- Produces:
  - `pub trait WebViewApi { fn create(&mut self, hwnd: isize) -> anyhow::Result<()>; fn navigate(&mut self, url: &str) -> anyhow::Result<()>; fn set_visible(&mut self, visible: bool) -> anyhow::Result<()>; fn suspend(&mut self) -> anyhow::Result<()>; fn resume(&mut self) -> anyhow::Result<()>; fn close(&mut self) -> anyhow::Result<()> }`
  - `pub struct WebEngine<A: WebViewApi> { /* api, state, hwnd */ }` พร้อม `WebEngine::with_api(api, hwnd)`
  - implement `Engine` trait เดิม

- [ ] **Step 1: เขียน failing tests ด้วย fake**

- load → `create(hwnd)` ตามด้วย `navigate("https://wallpaper.local/index.html")`
- pause → `set_visible(false)` แล้ว `suspend()`
- resume → `resume()` แล้ว `set_visible(true)`
- stop → `close()` และ state กลับ Idle
- create error → load คืน Err และ state เป็น Idle

- [ ] **Step 2: รันให้ fail → implement → ผ่าน**

- [ ] **Step 3: Commit**

```powershell
git add -A
git commit -m "feat: web engine state machine"
```

---

### Task 5: Backend จริง (wry หรือ webview2-com ตามผล spike)

**Files:**
- Create: `src/engines/web/backend.rs`
- Modify: `src/engines/web/mod.rs`, `src/app.rs`
- Test: integration test `tests/webview_attach.rs` (`#[ignore]` ถ้าต้องมีเดสก์ท็อป)

**Interfaces:**
- Consumes: ข้อสรุปจาก Task 1, `WebViewApi`
- Produces: `pub struct WebView2 { /* controller, environment */ }` ที่ implement `WebViewApi`

- [ ] **Step 1: implement `create(hwnd)`**

สร้าง environment, controller ผูกกับ HWND, ตั้งค่า sandbox:
- `AreDevToolsEnabled(false)`, `AreDefaultContextMenusEnabled(false)`, `AreHostObjectsAllowed(false)`, `IsWebMessageEnabled(false)`, `IsStatusBarEnabled(false)`
- virtual host mapping `wallpaper.local` → โฟลเดอร์วอลเปเปอร์
- event handlers: `NavigationStarting` → ใช้ `policy::decide_navigation`; `NewWindowRequested` → cancel; `PermissionRequested` → deny ตาม `Permissions::default()`

- [ ] **Step 2: กัน network โดยค่าเริ่มต้น**

ใช้ `WebResourceRequested` filter บล็อก `http(s)` ทั้งหมดยกเว้น host `wallpaper.local` จนกว่าจะมี setting เปิด

- [ ] **Step 3: implement navigate/set_visible/suspend/resume/close**

- [ ] **Step 4: เขียน integration test**

สร้างหน้าต่างวอลเปเปอร์ ฝัง webview โหลด HTML ท้องถิ่น รอ event navigation completed (timeout 10s) แล้ว assert ว่าไม่มี request ออกนอกเครื่อง (ตรวจจาก handler counter) แล้ว close

รัน: `cargo test --test webview_attach -- --ignored`
Expected: PASS บนเครื่องนี้ (ไม่ต้องดูจอ)

- [ ] **Step 5: Commit**

```powershell
git add -A
git commit -m "feat: WebView2 backend with sandbox settings"
```

---

### Task 6: Engine factory + app integration

**Files:**
- Create: `src/engines/factory.rs`
- Modify: `src/app.rs`, `src/engines/mod.rs`
- Test: unit tests ของการเลือก engine

**Interfaces:**
- Produces: `pub enum EngineKind { Mpv, Web }`, `pub fn engine_kind_for(kind: &WallpaperKind) -> EngineKind`, และ `create_engines` ที่สร้าง engine ตาม kind ต่อจอ

- [ ] **Step 1: เขียน failing tests**

- `WallpaperKind::Video` → `EngineKind::Mpv`
- `WallpaperKind::Web` → `EngineKind::Web`

- [ ] **Step 2: implement + ต่อเข้ากับ `src/app.rs`** (web wallpaper ใช้งานได้จาก UI/CLI แล้ว)

- [ ] **Step 3: รัน suite เต็ม แล้ว commit**

```powershell
git add -A
git commit -m "feat: engine factory for video and web wallpapers"
```

---

### Task 7: Pause/Suspend จริง + วัด CPU

**Files:**
- Modify: `src/engines/web/backend.rs`, `docs/testing/mvp-checklist.md` (เพิ่มหัวข้อ web)
- Test: manual + `scripts/measure-idle.ps1`

- [ ] **Step 1: ตรวจว่า pause สั่ง `TrySuspend` จริง** (ไม่ใช่แค่ซ่อน)

- [ ] **Step 2: รันแอปด้วยวอลเปเปอร์เว็บ แล้วรัน `scripts/measure-idle.ps1 -Seconds 30` ขณะ pause**

Expected: CPU เฉลี่ย < 1% และมี process `msedgewebview2.exe` ไม่เพิ่มขึ้นเรื่อย ๆ

- [ ] **Step 3: resume แล้วตรวจว่า JS กลับมาทำงาน** (log จาก script ในวอลเปเปอร์)

- [ ] **Step 4: Commit**

---

### Task 8: UI/CLI + E2E checklist

**Files:**
- Modify: `src/ui.rs` (ถ้าต้องแสดงชนิด web), `docs/testing/mvp-checklist.md`

- [ ] **Step 1: ตรวจว่า web wallpaper แสดงในคลังและ Apply ได้ทั้งจาก UI และ `orrery set`**

- [ ] **Step 2: เพิ่ม checklist รายการ web wallpaper** (เล่นได้, pause, resume, ไม่มี network, ไม่เปิด devtools, เปิดปิดซ้ำ ๆ 100 รอบไม่ leak)

- [ ] **Step 3: รัน suite เต็ม + fmt + clippy แล้ว commit**

## Self-Review

- **Spec coverage:** web engine (T1/T4/T5/T6), sandbox (T2/T5), import LivelyInfo (T3), pause acceptance (T7), integration (T6/T8)
- **Step scan:** ทุก step มีผลลัพธ์ตรวจได้ ไม่มี step กำกวม
- **Type consistency:** `WebViewApi`, `NavigationDecision`, `PermissionKind`, `EngineKind` ถูกนิยามครั้งเดียวและอ้างชื่อเดิมทุก task
- **Review Focus:** navigation escape → T2/T5, network leakage → T5/T7, permission abuse → T2/T5, COM threading → T1/T5, suspend จริง → T7, path แปลก → T2/T3
