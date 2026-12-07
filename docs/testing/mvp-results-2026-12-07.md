# MVP acceptance results - 2026-12-07

Recorded on **2026-12-08 00:25 local time** (2026-12-07 17:25 UTC) - the file
keeps the plan's date; the machine runs in UTC+7. Checklist:
[`mvp-checklist.md`](mvp-checklist.md).

## Environment

- Windows 11, x64 notebook, single monitor `\\.\DISPLAY1` 1920x1080 at 125% DPI
  (1536x864 in DPI-unaware coordinates)
- AMD Ryzen 7 170 (8 cores / 16 logical processors), PowerShell 5.1.26100,
  Rust 1.99.1
- `mpv-2.dll`: **missing** on this machine (`vendor\mpv\x64\mpv-2.dll` does not
  exist). It is a software dependency, not hardware: no trusted copy was
  available offline, so it was not obtained for this run and **no untrusted DLL
  was downloaded**. Engine-backed video acceptance therefore stays OPEN.
- No second monitor, no Windows 10 / x86 machine, no game, no RDP session,
  no way to unplug power from software
- App under test: debug build `target\debug\orrery.exe` at commit `995c064`

## Summary

| # | Item | Status | Reason |
|---|------|--------|--------|
| 1 | Multi-monitor | BLOCKED | Only one monitor attached; per-monitor selection cannot be exercised |
| 2 | Explorer restart | PASS | App rebuilt the desktop 3.09 s after Explorer was killed (limit 5 s) |
| 3 | Monitor unplug/replug | BLOCKED | No second monitor to unplug |
| 4 | Fullscreen game pause/resume | BLOCKED | No fullscreen game and no mpv engine to observe pause/resume |
| 5 | Power / RDP rules | BLOCKED | Cannot unplug power or open an RDP session from this run |
| 6 | Idle CPU while paused | PASS (baseline) | 0.052% over 30 s with no engine loaded; engine-backed video acceptance OPEN |
| 7 | Thai-named path | BLOCKED | No mpv DLL (video) and no HTML engine in the MVP |
| 8 | Missing mpv DLL | PASS | App started and warned clearly; video engines skipped |
| 9 | 32-bit x86 VM | DEFERRED | Explicitly out of the MVP scope per the plan |
| 10 | 100 pause/resume cycles | PASS (baseline) | Working Set settles, private bytes flat; engines absent, video acceptance OPEN |
| 11 | Display scaling (HiDPI) | PASS (re-checked) | Fixed: process is PerMonitorV2-aware before any window/monitor call; `OrreryWallpaper` now measures 1920x1080 at 125% |

## Details

### 1. Multi-monitor - BLOCKED

`orrery diagnose` reports `monitors: 1` (`\\.\DISPLAY1 1920x1080 (primary)`), so
"wallpaper on every monitor" and per-monitor selection cannot be tested.

What was verified on the single monitor:

- `cargo test --test desktop_attach -- --ignored` passes: one wallpaper window
  per monitor, child of the desktop host.
- While the app ran, `OrreryWallpaper` (HWND 24054530) existed and was visible
  under `Progman`. Z-order of `Progman`'s children (top first):
  `SHELLDLL_DefView`, `mpv`, `WorkerW`, `OrreryWallpaper` - the wallpaper window
  is at the bottom, so the desktop icons stay above it.
- Note: `workerw: not found` even while the app runs on this Windows 11 build;
  the app falls back to `Progman`.
- No wallpaper is rendered at all on this machine because no engine can be
  created without `mpv-2.dll`.

### 2. Explorer restart - PASS

With the app running (PID 34876):

```powershell
taskkill /f /im explorer.exe
Start-Process explorer.exe
```

Second, precisely timed run: the log line
`the desktop changed; rebuilding the wallpaper windows` was written
**3.09 s** after the kill (first run measured ~5.0 s including Explorer's own
startup and 200 ms polling). No rebuild error was logged, the app process
survived and kept answering IPC (`pause`/`resume`/`quit` all worked
afterwards). Explorer PID changed 8884 -> 7420 -> 16864.

Caveat: the wallpaper itself cannot be seen coming back because no engine
renders one; the verified part is the app-side recovery and window rebuild.

### 3. Monitor unplug/replug - BLOCKED

There is only one monitor; unplugging it would end the session. Needs a
two-monitor machine.

### 4. Fullscreen game - BLOCKED

No fullscreen game is available, and without `mpv-2.dll` there is no playback
to observe pausing or resuming at the same position. The DLL is a software
dependency that was not obtained (no untrusted DLL was downloaded), so video
acceptance for this item is OPEN.

Observed indirectly: `orrery diagnose` reported `fullscreen: yes` while a
fullscreen foreground app (`steamwebhelper.exe`) was active and
`fullscreen: no` with the Orrery window in front, so fullscreen detection
works. The pause/resume action itself is covered by unit tests
(`rules::decide`) only.

### 5. Power / RDP rules - BLOCKED

`orrery diagnose` reports `power: plugged in` and `remote desktop: no`.
Unplugging the charger or opening an RDP session is not possible from this run.
The rule decisions are covered by unit tests.

### 6. Idle CPU while paused - PASS (baseline; video acceptance OPEN)

```text
orrery pause
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\measure-idle.ps1 -ProcessName orrery -Seconds 30

Measuring 'orrery' (PID 34876) for 30 s across 16 logical processor(s)...
  CPU time used: 0.250 s over 30.0 s wall time
  Average CPU:   0.052 %
  Below the 1.0% MVP idle budget. PASS.
measure exit=0
```

The script's other paths were also exercised:

- Not running: `ERROR: Process 'orrery' is not running. ...` and exit 1.
- Busy process (`-ProcessName powershell -Seconds 3` against a spinning
  PowerShell): `Average CPU: 6.374 %` -> `ERROR: Average CPU 6.374% is at or
  above the 1.0% MVP idle budget. FAIL.` and exit 1.

Caveat: no mpv engines are loaded on this machine, so this measures the
app/tray/UI/IPC baseline, not a paused video wallpaper. The "< 1% while a video
is paused" acceptance remains OPEN until a real `mpv-2.dll` is present.

### 7. Thai-named path - BLOCKED

Video playback needs `mpv-2.dll` (missing), and HTML wallpapers need the web
engine, which is not part of the MVP (it is in the roadmap). Nothing could be
played from a Thai-named path. The DLL was not obtained (no trusted copy
offline; no untrusted DLL downloaded), so this item stays BLOCKED.

### 8. Missing mpv DLL - PASS

The DLL is absent on this machine, which is exactly the delete/rename scenario.
The app started normally and warned clearly:

```text
WARN orrery::app: running without video engines: mpv-2.dll (64-bit) not found at
  C:\BigProject\lively wallpaper\target\debug\vendor\mpv\x64\mpv-2.dll or
  C:\BigProject\lively wallpaper\vendor\mpv\x64\mpv-2.dll
```

`orrery diagnose` reports `mpv dll: missing: mpv-2.dll (64-bit) not found ...`.
The app stayed usable: tray, settings window, `pause`/`resume`/`quit` all
worked. This item deliberately tests the missing-DLL behaviour; it does not
demonstrate video playback.

### 9. 32-bit build on x86 VM - DEFERRED

Explicitly deferred out of the MVP by the plan. This x64 machine cannot run an
x86 VM build. Also note there is no Windows 10 machine and no second monitor
for additional results.

### 10. 100 pause/resume cycles - PASS (baseline; video acceptance OPEN)

Two batches of `orrery pause` + `orrery resume` (200 cycles total), zero CLI
failures, app PID 34876 throughout:

| Point | Working Set | Private bytes |
|-------|-------------|---------------|
| before | 188.7 MB | 170.2 MB |
| 100 cycles | 195.0 MB | 171.4 MB |
| 200 cycles | 196.4 MB | 171.5 MB |

Per-batch trend: the first 100 cycles grew the Working Set by 6.3 MB (warm-up
allocation), the second 100 by only 1.4 MB, while private bytes were flat
(+0.1 MB in the second batch). No sustained growth.

Caveat: no mpv engines are loaded on this machine, so engine-side memory is
not exercised; this covers the app, UI and IPC paths. The engine-memory
acceptance remains OPEN until a real `mpv-2.dll` is present.

### 11. Display scaling (HiDPI) - PASS (re-checked after the fix)

Original run: on the 1920x1080 monitor at 125% DPI the `OrreryWallpaper` window
measured **1536x864** physical pixels (measured with a DPI-aware process;
`Progman` is 1920x1080), so a wallpaper would cover only 64% of the screen
area. Evidence that the app changed DPI awareness mid-process: the startup log
said `monitor: \\.\DISPLAY1 1536x864`, while an in-process `orrery diagnose`
afterwards said 1920x1080. The wallpaper windows were created before Slint made
the process DPI-aware.

Re-check on the same machine (1920x1080, 125%), after declaring
`DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` as the first thing in `main`:

- Startup log: `monitor: \\.\DISPLAY1 1920x1080 (primary)` - physical pixels
  from the very first enumeration.
- `orrery diagnose` in a fresh process: `\\.\DISPLAY1 1920x1080 (primary)`.
- `OrreryWallpaper` HWND measured from a DPI-aware measuring process:
  **1920x1080 at (0,0)**, parent `Progman` - it covers the whole monitor.
- Closing the settings window (WM_CLOSE) leaves the app running and IPC
  answering (`run_event_loop_until_quit` + hide-on-close).

Re-run on other scales (150%) and multi-monitor layouts when available.

## Sign-off

**Verdict: MVP not fully declarable from this machine.**

- Engine-backed video acceptance (items 4, 6, 7, 10) is **OPEN**: `mpv-2.dll`
  is absent and no untrusted DLL was downloaded. Plan: install the real 64-bit
  mpv build and re-run with a video wallpaper.
- 1 Multi-monitor - plan: re-test on a machine with 2+ monitors (wallpaper on
  each, per-monitor selection).
- 3 Monitor unplug/replug - plan: re-test with a second monitor.
- 4 Fullscreen game - plan: re-test with a fullscreen game and a video
  wallpaper (needs mpv).
- 5 Power / RDP - plan: re-test on a notebook on battery and over an RDP
  session with the rules enabled.
- 7 Thai-named path - plan: re-test with mpv; HTML needs the web engine
  roadmap.
- 9 32-bit x86 VM - plan: deferred by the MVP scope; add x86 VM results if it
  stays in scope.
- 11 Display scaling - fixed and re-verified at 125% (1920x1080 wallpaper window);
  re-test at 150% and on multi-monitor layouts when available.
- 2 and 8 pass; 6 and 10 pass as baselines only.

## Commands run for the record

- `cargo test` - all suites pass (105 unit tests + integration tests; 5 extra
  full-suite runs also exited 0)
- `cargo test --test desktop_attach -- --ignored` - pass (interactive desktop)
- `cargo test --test tray_lifecycle -- --ignored` - pass (interactive desktop)
- `scripts\measure-idle.ps1` - PASS / FAIL / not-running paths all exercised
- DPI check: DPI-aware `GetWindowRect` of `OrreryWallpaper` vs `Progman` (see item 11)
- DPI re-check after the fix: start `orrery.exe --minimized`, then a PMv2-aware
  PowerShell `EnumChildWindows`/`GetWindowRect` shows `OrreryWallpaper` 1920x1080
  on the 1920x1080 monitor; `WM_CLOSE` on the settings window keeps the app and
  its IPC server alive
