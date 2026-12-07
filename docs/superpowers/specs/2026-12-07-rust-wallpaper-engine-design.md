# Orrery — เอกสารออกแบบ

- วันที่: 2026-12-07
- สถานะ: รออนุมัติ
- แนวทางที่เลือก: A — Rust ล้วน + engine แยกส่วน

> **ข้อตกลงกระบวนการ:** ผู้ใช้กำหนดให้ต้องขออนุมัติก่อนเริ่มลงมือทุกครั้ง
> เอกสารนี้ต้องได้รับอนุมัติก่อนเริ่มเขียนโค้ดหรือ scaffolding ใด ๆ

## 1. ความตั้งใจและเหตุผล

สร้างโปรแกรมวอลเปเปอร์เคลื่อนไหวสำหรับ Windows ที่ "ทำงานได้แบบ Lively Wallpaper"
แต่พัฒนาด้วยภาษา Rust ทั้งตัว เพื่อให้ได้โปรแกรมที่เบา เสถียร และจัดการทรัพยากร
(CPU/GPU/RAM) ได้ดี โดยผู้ใช้ให้เหตุผลหลักว่าต้องการข้อดีด้านประสิทธิภาพและการ
จัดการทรัพยากรของ Rust

เพิ่มความต้องการล่าสุดจากผู้ใช้:

- ต้องรองรับ **Windows 10/11 แบบ 64-bit (x64)** ก่อน; ส่วน 32-bit เลื่อนออกไป (ผู้ใช้ยืนยันว่ายังไม่ต้องมี)
- ต้องมีฟีเจอร์ **ค้นหา/ดาวน์โหลดวอลเปเปอร์เคลื่อนไหวจากในโปรแกรม แล้วติดตั้งให้อัตโนมัติ**
  โดยใช้แหล่งแจกฟรีเท่านั้น
- ต้องมีการทดสอบหาบั๊ก/ข้อผิดพลาด/บั๊กข้างเคียง และตรวจช่องโหว่ก่อนส่งมอบ

โฟลเดอร์โปรเจกต์: `C:\BigProject\lively wallpaper` (ปัจจุบันว่าง)

## 2. เป้าหมาย (Goals)

- ตั้งวอลเปเปอร์เคลื่อนไหวได้: วิดีโอ/GIF และเว็บเพจ (HTML/Shadertoy)
- ฝังหลังไอคอนเดสก์ท็อปได้อย่างถูกต้อง (ไม่บังไอคอน, ไม่บังหน้าต่างแอป)
- รองรับหลายจอ พร้อมเลือกวอลเปเปอร์แยกต่อจอ (อยู่ใน v1)
- หยุดเล่นอัตโนมัติเมื่อ: มีแอป/เกมเต็มจอ, ใช้แบตเตอรี่, remote desktop, และตามกฎแอปที่ผู้ใช้ตั้ง
- นำเข้าวอลเปเปอร์เดิมของ Lively ได้เท่าที่เป็นไปได้ (ไฟล์วิดีโอ, โฟลเดอร์ HTML พร้อม `LivelyInfo.json`)
- **Explore:** ค้นหา ดาวน์โหลด และติดตั้งวอลเปเปอร์จากแหล่งแจกฟรีภายในโปรแกรม
- **แจกจ่ายฟรีให้ทุกคนผ่าน GitHub (โอเพนซอร์ส)** พร้อมไฟล์ release สำหรับ x64
- หน้าตั้งค่า (UI) เขียนด้วย Rust, tray icon, autostart, CLI สำหรับสั่งงาน
- **รองรับ x64 (64-bit)** บน Windows 10/11 (32-bit เป็นงานในอนาคต)
- คืนทรัพยากรจริงเมื่อหยุด: หยุด engine ไม่ใช่แค่ซ่อนหน้าต่าง

## 3. ไม่ใช่เป้าหมาย (Non-goals) ใน v1

- ไม่รองรับ macOS/Linux (วอลเปเปอร์แบบนี้ผูกกับ Win32 อยู่แล้ว)
- ไม่รองรับ plugin .NET DLL ของ Lively หรือ Lively API เต็มรูปแบบ
  (`LivelyProperties`/audio graph/music API)
- ไม่รองรับไฟล์ `.pkg` ของ Wallpaper Engine
- ไม่ใช่ระบบ widget บนเดสก์ท็อป
- ไม่มีระบบ marketplace ที่มีระบบซื้อขาย/จ่ายเงิน
- **ไม่ดึงไฟล์จากคอลเลกชัน Lively โดยตรง** เพราะเว็บทางการไม่มีลิงก์ดาวน์โหลด
  (หน้าวอลเปเปอร์ชี้กลับไปที่ Microsoft Store) และข้อกำหนดการใช้งานของเว็บไม่ได้
  อนุญาตให้แอปอื่นดึงคอลเลกชันไปใช้

## 4. Anti-goals

- ไม่ควรกิน CPU/GPU ขณะไม่มีอะไรแสดง (ต้องหยุด playback จริงเมื่อมีเกมเต็มจอ)
- ไม่ควรพังทั้งโปรแกรมเพราะวอลเปเปอร์ตัวเดียว (v1: best-effort; เฟส 3: แยก process)
- ไม่ควรยึดติดกับ Web UI สำหรับหน้าตั้งค่าหลัก (ผู้ใช้ต้องการ Rust)
- ไม่ควรต้องติดตั้ง runtime หนัก ๆ เพิ่ม (เช่น .NET host)
- **ไม่ควรรันโค้ดวอลเปเปอร์ที่ดาวน์โหลดมาโดยไม่มีมาตรการป้องกัน**
  (HTML/JS ที่ดาวน์โหลดมาคือโค้ดที่ไม่น่าไว้วางใจ)

## 5. ข้อจำกัด (Constraints)

- Windows 10 1903+ / Windows 11 แบบ **x64 เท่านั้น**
  - Rust target: `x86_64-pc-windows-msvc`
  - 32-bit (x86) เลื่อนออกไปก่อน: mpv x86 หา build ที่น่าเชื่อถือยาก
    และ Windows 11 ไม่มีรุ่น 32-bit อยู่แล้ว
- ต้องมี WebView2 Runtime สำหรับวอลเปเปอร์เว็บ (มีในเครื่องส่วนใหญ่แล้ว)
- วิดีโอต้องมี mpv/libmpv DLL แถมมากับโปรแกรม (เครื่องนี้ยังไม่มี mpv)
- Rust 1.99.1 + MSVC toolchain พร้อมใช้; ffmpeg 8.1.1 มีในเครื่องแต่ใช้เฉพาะตอนพัฒนา
- เรื่องสัญญาอนุญาต:
  - libmpv มาตรฐานเป็น GPL-2.0+ และ Slint เป็น GPL-3.0 หรือ commercial
  - **ตัดสินใจแล้ว: โปรเจกต์นี้ใช้ GPL-3.0 และแจกจ่ายฟรีบน GitHub**
    (ลงตัวกับ mpv มาตรฐานและ Slint แบบโอเพนซอร์ส; ต้องแถม LICENSE,
    third-party notices และลิงก์ source ของ mpv)
  - WebView2 เป็น proprietary แต่ redistributable
- เราจะไม่ copy โค้ด Lively (GPL-3.0) เพื่อให้เลือกสัญญาอนุญาตของเราเองได้
- **แหล่งดาวน์โหลดฟรีที่ใช้ได้จริง** (ต้องเคารพ ToS/attribution/rate limit ของแต่ละเจ้า):
  - คาตาล็อก JSON ของ Orrery ที่โฮสต์บน GitHub (รายการวอลเปเปอร์ฟรี + ที่มา + sha256)
  - Wallhaven public API (ค้นหาแบบ SFW ไม่ต้องใช้ key)
  - วาง URL ตรง (ลิงก์วิดีโอ/GIF หรือโฟลเดอร์ HTML ที่โฮสต์ไว้)
  - **ไม่ใช้ API key ใน v1**: แหล่งที่บังคับให้มี key (Pexels, Pixabay, Giphy)
    จะไม่ถูกนำมาใช้จนกว่าจะมีทางเข้าถึงที่เหมาะสม

## 6. แนวทางที่พิจารณา

| แนวทาง | ข้อดี | ข้อเสีย | สรุป |
|---|---|---|---|
| **A. Rust ล้วน + engine แยกส่วน (เลือก)** | เบา, เสถียร, ทั้งแอปเป็น Rust, ควบคุมได้หมด, นำเข้าของเดิมได้เกือบหมด | ต้องเขียนเองเยอะ | **เลือก** |
| B. Tauri (Rust core + UI เว็บ) | UI สวยเร็ว | UI ไม่ใช่ Rust แท้, โปรแกรมหนักขึ้น | ตัดออก เพราะขัดกับเหตุผลหลักของผู้ใช้ |
| C. Port Lively ทั้งโปรเจกต์ | ครบทุกฟีเจอร์ต้นฉบับ | งานมหึมา, UI ต้องเขียนใหม่, ติด GPL, plugin .NET ยังใช้ไม่ได้ | ตัดออก |

## 7. การออกแบบ

### 7.1 ภาพรวมสถาปัตยกรรม

โปรเซสเดียว (MVP) ประกอบด้วย:

```
main (tray + CLI + single-instance)
 ├── ui (Slint settings window)
 ├── core
 │    ├── library   (วอลเปเปอร์ที่นำเข้า + metadata)
 │    ├── config    (JSON ใน %APPDATA%)
 │    ├── rules     (fullscreen / battery / RDP / per-app)
 │    └── desktop   (WorkerW + window ต่อจอ)
 ├── explore
 │    ├── sources   (Orrery catalog, Wallhaven, URL)
 │    ├── downloader (HTTP + progress + resume)
 │    └── installer  (ตรวจไฟล์, แตกไฟล์ปลอดภัย, ลง library)
 └── engines (หนึ่งตัวต่อจอ)
      ├── engine_mpv  (วิดีโอ/GIF)
      └── engine_web  (wry + WebView2)   [เฟส 2]
```

- หนึ่งหน้าต่างวอลเปเปอร์ต่อหนึ่งจอ แยกตาม monitor
- engine แต่ละตัวมี lifecycle: `start / pause / resume / stop / set_volume`
- การแยกโปรเซสต่อ engine เป็นเรื่องของเฟส 3

### 7.2 การฝังหลังเดสก์ท็อป (desktop embedding)

- ใช้เทคนิค Win32 มาตรฐานผ่าน `windows` crate:
  1. ส่งข้อความ `0x052C` ให้ `Progman` เพื่อให้ Explorer สร้าง `WorkerW`
  2. หา `WorkerW` ที่อยู่ใต้ `SHELLDLL_DefView` (จุดที่อยู่หลังไอคอน)
  3. สร้างหน้าต่างของเรา (`WS_CHILD`) แล้ว `SetParent` เข้ากับ `WorkerW`
- รับมือ Explorer restart: ฟังข้อความ `TaskbarCreated` แล้วสร้างใหม่
- รับมือจอเปลี่ยนแปลง: `WM_DISPLAYCHANGE` → สร้างหน้าต่างใหม่ให้ตรงจอ
- ตั้ง `WS_EX_NOACTIVATE` และไม่รับ focus

### 7.3 Video/GIF engine

- ใช้ **libmpv** (in-process) ผ่าน crate FFI ที่ maintained (เช่น `libmpv2`)
- ตั้งค่า: `wid=<hwnd ของจอ>`, `loop=inf`, `no-audio` (หรือ audio ตามค่า),
  `hwdec=auto-safe`, ปิด OSC/input ที่ไม่จำเป็น
- GIF เล่นผ่าน mpv ได้เลย ไม่ต้องเขียน decoder เอง
- คำสั่ง: load, pause/resume, stop, volume, mute ผ่าน mpv command API
- แถม `mpv-2.dll` ไว้ข้าง exe (โฟลเดอร์ x64); โหลด dynamic ตอน runtime
  พร้อมข้อความแจ้งถ้าไม่พบ
- เหตุผลที่เลือก libmpv แทน ffmpeg+wgpu: รองรับฟอร์แมตครบ, hardware decode พร้อม,
  งานน้อยกว่ามาก

### 7.4 Web engine (เฟส 2)

- ใช้ `wry` แบบ `new_as_child` บน HWND ที่เราสร้าง (WebView2)
- โหลด `index.html` จากโฟลเดอร์วอลเปเปอร์ หรือ URL (เช่น Shadertoy)
- **Sandbox สำหรับวอลเปเปอร์ที่ดาวน์โหลดมา:**
  - เสิร์ฟไฟล์ผ่าน virtual host เฉพาะโฟลเดอร์วอลเปเปอร์ (`SetVirtualHostNameToFolderMapping`)
  - ปิด host objects / web messages ที่ไม่จำเป็น
  - บล็อก navigation ออกนอกโดเมนของวอลเปเปอร์ (ยกเว้นผู้ใช้อนุญาต)
  - ค่าเริ่มต้น: ไม่ให้เข้าถึง network จาก JS เว้นแต่ผู้ใช้เปิด (Shadertoy ต้องเปิด)
  - แสดงคำเตือนก่อนติดตั้งวอลเปเปอร์ HTML จากบุคคลที่สาม
- หยุดเมื่อ pause: ซ่อน controller (`IsVisible=false`) + suspend (ไม่ใช่แค่ซ่อน)

### 7.5 หลายจอ

- `EnumDisplayMonitors` เพื่อสร้างหนึ่งหน้าต่างต่อจอ
- เก็บการตั้งค่า "วอลเปเปอร์ต่อจอ" (จอหลัก + จออื่นตาม device name) — **อยู่ใน v1**
- จอถูกถอด/เสียบใหม่ → rebuild หน้าต่างและ engine

### 7.6 กฎหยุดชั่วคราว (pause rules)

- **Fullscreen app:** ตรวจ `GetForegroundWindow` ว่าครอบคลุมพื้นที่จอทั้งหมด
  และไม่มี caption/ขอบ → pause ทุก engine
- **Battery:** `GetSystemPowerStatus` → pause ได้ตามค่า
- **Remote desktop:** `GetSystemMetrics(SM_REMOTESESSION)` → pause
- **Per-app rules:** ผู้ใช้ตั้งชื่อ process ที่ต้องการให้ pause/play
- **สัญญาของ pause (acceptance):**
  - หยุด decode/render จริง (ไม่ใช่แค่ซ่อนหน้าต่าง)
  - วิดีโอจำตำแหน่งเล่นไว้แล้วเล่นต่อจากเดิมเมื่อ resume
  - เว็บถูก suspend ไม่ใช่แค่ซ่อน (เพื่อให้ได้ CPU < 1% ขณะหยุด)
  - เกณฑ์วัด: CPU เฉลี่ย < 1% ขณะ pause ต่อเนื่อง

### 7.7 UI (Slint)

- แท็บ "คลัง": grid วอลเปเปอร์พร้อม thumbnail, ปุ่มเพิ่ม (drag & drop ไฟล์/โฟลเดอร์)
- แท็บ "Explore": ค้นหา/กรองตามแหล่ง, ปุ่มดาวน์โหลด+ติดตั้ง, แสดง license/ที่มา
- แท็บ "จอ": เลือกวอลเปเปอร์ต่อจอ
- แท็บ "ตั้งค่า": กฎ pause, ประสิทธิภาพ (fps cap, คุณภาพ), autostart
  (UI เป็นภาษาอังกฤษก่อน; เพิ่มภาษาไทยทีหลังได้)
- Tray menu (`tray-icon` crate): pause/play, next wallpaper, open settings, exit
- Single instance ด้วย named mutex + named pipe; CLI คุยกับ instance ที่รันอยู่

### 7.8 CLI

`orrery set <path> [--monitor N]`, `orrery pause|resume|next|list|import <path>`,
`orrery download <source>:<id>` ใช้ `clap`; ถ้าโปรแกรมยังไม่รัน สั่งให้สตาร์ทเอง

### 7.9 Library และการนำเข้า

- Metadata เก็บที่ `%APPDATA%\Orrery\library.json` (serde)
- นำเข้า:
  - ไฟล์วิดีโอ/GIF → video engine
  - โฟลเดอร์ที่มี `index.html` → web engine; อ่าน `LivelyInfo.json` ถ้ามี
  - URL (เช่น Shadertoy) → web engine
  - แอป/เกม (Unity/Godot) → ยังไม่รองรับ (เฟส 3)
- Thumbnail: ใช้ mpv สั่ง `screenshot-raw` ตอนโหลดครั้งแรก แล้ว cache เป็น PNG

### 7.10 Explore: ดาวน์โหลดและติดตั้งอัตโนมัติ

- `WallpaperSource` trait: `search(query, page)`, `details(id)`, `download(id)`
- แต่ละแหล่งเป็น adapter แยก (Orrery catalog, Wallhaven, URL)
  - เก็บ metadata: ชื่อ, ผู้สร้าง, license, หน้าเว็บต้นทาง, ไฟล์ที่ดาวน์โหลด
  - แสดง attribution ใน UI ตามที่แต่ละแหล่งกำหนด
- Downloader: `reqwest` (rustls), timeout, จำกัดขนาดไฟล์, progress bar, ยกเลิกได้
- Installer (ติดตั้งอัตโนมัติ):
  1. ดาวน์โหลดลงโฟลเดอร์ temp
  2. **ตรวจชนิดไฟล์จาก magic bytes ไม่ใช่แค่นามสกุล**
  3. คำนวณ SHA-256 เก็บไว้ใน metadata
  4. ถ้าเป็น archive: แตกไฟล์อย่างปลอดภัย
     - ปฏิเสธ absolute path, `..`, symlink/hardlink
     - จำกัดจำนวนไฟล์, ขนาดรวม, อัตราการบีบอัด (กัน zip bomb)
  5. ย้ายเข้า library ด้วยชื่อที่ sanitize แล้ว
  6. สร้าง thumbnail และลงทะเบียนใน library
  7. มีตัวเลือก "ตั้งเป็นวอลเปเปอร์ทันทีหลังติดตั้ง" (ค่าเริ่มต้น: เปิด)
- ไม่ใช้ API key: ค้นหาจากคาตาล็อกของ Orrery และ Wallhaven; ผู้ใช้เพิ่ม catalog URL ของตัวเองได้
- ไม่มี server ของเราเองใน v1 (ไม่ต้องดูแล backend)

### 7.11 Config และ autostart

- `%APPDATA%\Orrery\config.json` (serde + default ทุกฟิลด์)
- Autostart ผ่าน `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`

### 7.12 ประสิทธิภาพ

- เมื่อ pause: หยุด engine จริง (`mpv pause + stop render` / WebView2 suspend)
- `hwdec=auto-safe` ให้ GPU ถอดรหัสวิดีโอ
- ตัวเลือกจำกัด fps สำหรับวอลเปเปอร์เว็บ
- Thumbnail โหลดแบบ lazy และไม่ decode ทั้งหมดพร้อมกัน
- วัดผล: CPU idle < 1% เมื่อ pause, RAM ต่อจอไม่โตเมื่อรันยาว

### 7.13 ความปลอดภัย

- ไฟล์ที่ดาวน์โหลด = ไม่น่าไว้วางใจ (untrusted) จนกว่าจะผ่านการตรวจสอบ
- HTTPS เท่านั้น; ตรวจ TLS ผ่าน rustls
- ตรวจ magic bytes, hash, และขนาดก่อนติดตั้ง
- Web wallpaper อยู่ใน sandbox ตาม 7.4
- ไม่รัน executable ที่ดาวน์โหลดมา (ไฟล์ .exe/.dll ไม่รับติดตั้งใน Explore)
- Dependency audit: `cargo-audit`, `cargo-deny`
- Fuzzing: ตัวแตก archive และตัวอ่าน metadata (cargo-fuzz)
- ตรวจช่องโหว่ด้วยสกิล `security-audit` ก่อนส่งมอบ

### 7.14 การแจกจ่าย

- **แจกจ่ายฟรีบน GitHub** แบบโอเพนซอร์ส ภายใต้สัญญาอนุญาต GPL-3.0
- Build target: `x86_64-pc-windows-msvc` (32-bit เลื่อนออกไปก่อน)
- GitHub Releases: zip แบบ portable สำหรับ x64 พร้อม mpv DLL ที่ตรงกัน
- ไฟล์ที่ต้องแถมใน release: `LICENSE` (GPL-3.0), third-party notices,
  สัญญาอนุญาต/ลิงก์ source ของ mpv และ WebView2
- installer (Inno Setup) เป็นเฟสถัดไป
- ตรวจ WebView2 runtime ตอนเริ่ม และแนะนำติดตั้งถ้าไม่มี
- CI บน GitHub Actions: build + test x64, สร้าง release artifacts
- Code signing: v1 ยอมให้ SmartScreen เตือน (อธิบายใน README) แล้วค่อยเซ็นทีหลัง

### 7.15 เฟสงาน

- **เฟส 1 (MVP):** WorkerW embedding, video/GIF engine, หลายจอ + เลือกต่อจอ,
  pause rules (fullscreen/battery/RDP), tray, config, CLI, UI พื้นฐาน, นำเข้าวิดีโอ, x64
- **เฟส 2:** web engine (wry/WebView2) + sandbox, Explore (ดาวน์โหลด/ติดตั้ง),
  นำเข้า HTML/LivelyInfo.json, playlist, screensaver mode
- **เฟส 3:** ฝังแอป/เกม, shader wallpaper (wgpu), Lively API shim,
  แยก process ต่อ engine เพื่อ crash isolation

### 7.16 การทดสอบ

- Unit tests: config, library parsing, rules logic, การเลือก engine ตามชนิดไฟล์,
  installer (path traversal, zip bomb, magic bytes)
- Integration tests: สร้างหน้าต่างทดสอบและตรวจว่า SetParent สำเร็จ (ต้องรันบน Windows session จริง)
- Fuzz tests: archive extraction, metadata parsing
- Security: `cargo-audit`, `cargo-deny`, security audit ก่อนส่งมอบ
- Manual matrix:
  - Windows 11 x64 (เครื่องพัฒนา); Windows 10 x64 รอทดสอบ
  - หลายจอ/ถอดเสียบจอ: รอทดสอบ (เครื่องพัฒนามีจอเดียว) ใช้ test harness ช่วย
  - Explorer restart
  - เกมเต็มจอ, แบตเตอรี่, RDP
  - pause แล้ว CPU < 1%, resume ต่อจากตำแหน่งเดิม
  - ดาวน์โหลด/ติดตั้งวอลเปเปอร์จากทุกแหล่ง + ไฟล์เสีย/ไฟล์ปลอม
- CI: `cargo fmt`, `cargo clippy`, `cargo test` บน Windows runner x64

## 8. สิ่งที่มอบให้ผู้สร้างแผน (left to the builder)

- เวอร์ชันของ crate ทุกตัว และ crate FFI ของ mpv ที่ยัง maintained
- รายละเอียดหน้าตา UI และ layout
- วิธี bundle `mpv-2.dll` (x64) และการตรวจสอบเวอร์ชัน
- รายละเอียดการจัดการ focus/input ของหน้าต่างวอลเปเปอร์
- การออกแบบ IPC ล่วงหน้าสำหรับการแยก process ในอนาคต
- โลโก้และ branding ของชื่อ Orrery

## 9. สิ่งที่ผมตัดสินใจแทน (ตรวจได้)

1. UI ใช้ **Slint** (ไม่ใช่ egui) เพราะหน้าตาเป็นงานตั้งค่าที่มี gallery/thumbnail
2. Video ใช้ **libmpv in-process** (ไม่ใช่ mpv.exe child process) เพื่อ latency ต่ำและควบคุมง่าย
3. MVP เป็น **โปรเซสเดียว** ก่อน แล้วค่อยแยก process ในเฟส 3
   (anti-goal เรื่อง crash เป็น best-effort ใน v1)
4. Config เป็น **JSON** ใน `%APPDATA%\Orrery`
5. แบ่งงานเป็น 3 เฟสตาม 7.15; Explore อยู่เฟส 2 หลัง core ทำงานได้
6. **ไม่ใช้ API key เลยใน v1** ใช้คาตาล็อก JSON ของเราบน GitHub + Wallhaven + วาง URL ตรง
7. **ไม่ดึงคอลเลกชัน Lively โดยตรง** ตามเหตุผลในหัวข้อ 3
8. เรื่อง license: **GPL-3.0 แจกจ่ายฟรีบน GitHub** (ลงตัวกับ mpv และ Slint)
9. **UI ภาษาอังกฤษก่อน** ตามที่ผู้ใช้ระบุ แล้วค่อยเพิ่มภาษาไทย
10. **32-bit เลื่อนออกไป** ทำ x64 ก่อน (ผู้ใช้ยืนยัน)
11. **ตรวจรับเป็นรายเฟส (ก้อนใหญ่)** ตามที่ผู้ใช้กำหนด
