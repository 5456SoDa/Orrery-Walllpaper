# Web engine acceptance results - 2026-12-08

Recorded on 2026-12-08 (local time, UTC+7). Checklist:
[`mvp-checklist.md`](mvp-checklist.md), section 12 (web wallpapers). This file
records the web-engine items only; every other checklist item keeps its status
from [`mvp-results-2026-12-07.md`](mvp-results-2026-12-07.md).

## Environment

- Windows 11, x64 notebook, single monitor `\\.\DISPLAY1` 1920x1080 (primary),
  125% display scaling, 16 logical processors
- WebView2 Runtime installed; `mpv-2.dll` **missing** (irrelevant here: web
  wallpapers use WebView2, no mpv is loaded)
- App under test: debug build `target\debug\orrery.exe`, commit `fc988c0`
  (branch `feat/web-engine`); this results file is committed separately and
  does not change the binary
- Test wallpaper: `C:\Users\ASUS\AppData\Local\Temp\opencode\orrery-web-t8`
  (a folder with `index.html`): a 100 ms tick counter written to
  `document.title`, an external `fetch`, an external `<img>` and a `WebSocket`,
  all aimed at a local TCP listener on `127.0.0.1:47321`
- The listener records every TCP connection, so "no network" is observed from
  outside the web view, not only from the page's own report

## Summary

| # | Item (section 12) | Status | Reason |
|---|-------------------|--------|--------|
| 1 | Imported/shown/applied from `orrery set` and the settings UI, served from `https://wallpaper.local`, external network blocked | PASS | `orrery list` + config show the entry; page origin is `https://wallpaper.local`; the listener saw zero connections from the page; the UI was driven through UI Automation and changed the binding back to the web wallpaper |
| 2 | Pause really suspends WebView2 | PASS | Log `web view suspended`; title frozen; `measure-idle` 0.036%; WebView2 tree 0.013%, 6 processes with identical PIDs before/after |
| 3 | Resume brings JavaScript back | PASS | Log `web view resumed`; tick 516 -> 523 -> 530 -> 537 |
| 4 | WebView2 profile under `%LOCALAPPDATA%\Orrery\webview2` | PASS | `EBWebView` exists in that folder; no profile was created next to the executable |
| 5 | DevTools stay unavailable | PASS | F12 and Ctrl+Shift+I (delivery proven by an F5 reload control) opened no DevTools window in the `orrery.exe` process tree; the backend sets `SetAreDevToolsEnabled(false)` |
| 6 | 100 open/close cycles do not leak | PASS | 100 cycles in 89.8 s, a distinct WebView2 HWND every cycle, `orrery.exe` 98.9 -> 99.1 MB Working Set / 118.4 MB private bytes, 6 `msedgewebview2.exe` processes throughout |

## Details

### 1. Web wallpaper in the library and applied from CLI and UI - PASS

CLI: with the app running (`orrery.exe --minimized`), `orrery set
<web folder>` exited 0 and the library listed it:

```text
> target\debug\orrery.exe list
700a73cc-db7c-40f6-8a92-60b37173c93c  orrery-web-t8  \\?\C:\Users\ASUS\AppData\Local\Temp\opencode\orrery-web-t8

> %APPDATA%\Orrery\config.json
"monitors": { "\\\\.\\DISPLAY1": { "wallpaper_id": "700a73cc-db7c-40f6-8a92-60b37173c93c" } }
```

The page (title read with `GetWindowText` from the WebView2 window under
`OrreryWallpaper`) reports its origin and the sandbox's effect:

```text
t8|origin:https://wallpaper.local|tick:348|fetch:rejected:TypeError|img:error|ws:threw:SecurityError
t8|origin:https://wallpaper.local|tick:354|fetch:rejected:TypeError|img:error|ws:threw:SecurityError
t8|origin:https://wallpaper.local|tick:361|fetch:rejected:TypeError|img:error|ws:threw:SecurityError
```

Network: the local listener was reachable - a control connection from
PowerShell was recorded - but the page's fetch, image and WebSocket produced
**no connection at all**:

```text
connections.log:
listening on 127.0.0.1:47321
connection at 15:14:50.262 from 127.0.0.1:58988     <- the control connection
(nothing from the page)
```

UI: the settings window (real Slint window, read and driven through UI
Automation) shows the web wallpaper in the library with its kind label:

```text
Library [Pane]
  orrery-web-t8 [Text]
   [Image]
  orrery-web-t8 [Text]
  Web [Text]
```

To prove Apply, the monitor was first bound to a video entry over IPC, then the
window's "Apply to all" button was invoked through UI Automation:

```text
web id before: 700a73cc-db7c-40f6-8a92-60b37173c93c
video set exit: 1                       (expected: no mpv-2.dll)
config after video set: 698e5cfe-ea37-4d82-86cd-e1f971525fbb
combo value: 'orrery-web-t8'
invoked: Apply to all
config after UI apply: 700a73cc-db7c-40f6-8a92-60b37173c93c
t8|origin:https://wallpaper.local|tick:40|fetch:rejected:TypeError|img:error|ws:threw:SecurityError
t8|origin:https://wallpaper.local|tick:46|fetch:rejected:TypeError|img:error|ws:threw:SecurityError
t8|origin:https://wallpaper.local|tick:54|fetch:rejected:TypeError|img:error|ws:threw:SecurityError
```

The UI has no import control (only the library list and Apply), so importing
is `orrery set <folder>` / Lively import; the UI path is select + apply.

### 2. Pause suspends for real - PASS

```text
> target\debug\orrery.exe pause
pause exit: 0
log: 2026-12-08T08:14:50.702835Z  INFO orrery::engines::web::backend: web view suspended

title samples while paused (4 x 700 ms): tick:489, 489, 489, 489   (frozen)
```

CPU of `orrery.exe` while paused:

```text
> powershell -ExecutionPolicy Bypass -File scripts\measure-idle.ps1 -ProcessName orrery -Seconds 30
Measuring 'orrery' (PID 26196) for 30 s across 16 logical processor(s)...
  CPU time used: 0.172 s over 30.0 s wall time
  Average CPU:   0.036 %
  Below the 1.0% MVP idle budget. PASS.
measure-idle exit: 0
```

CPU of the `msedgewebview2.exe` descendants while paused (the checklist snippet,
verbatim, plus PID lists):

```text
WebView2 PIDs before: 30036, 15668, 23272, 13392, 41612, 34536
WebView2 CPU: 0.013 %
WebView2 processes: 6
WebView2 PIDs after:  30036, 15668, 23272, 13392, 41612, 34536
PIDs identical: True
```

### 3. Resume brings JavaScript back - PASS

```text
> target\debug\orrery.exe resume
resume exit: 0
log: 2026-12-08T08:16:37.834941Z  INFO orrery::engines::web::backend: web view resumed

tick after resume: 516 -> 523 -> 530 -> 537
```

### 4. WebView2 profile location - PASS

After the app had run with the web wallpaper:

```text
> Get-ChildItem %LOCALAPPDATA%\Orrery\webview2
EBWebView
```

`create_engines` passes `local_data_dir()\webview2` to
`WebView2::with_data_directory`, and no WebView2 profile appeared next to
`target\debug\orrery.exe`. The profile is a machine-local cache, so it lives
in `%LOCALAPPDATA%` while the config and library stay in `%APPDATA%`.

The original acceptance run created the profile under the old
`%APPDATA%\Orrery\webview2` path. After the move, a portable run with
`APPDATA` and `LOCALAPPDATA` pointed at temp folders re-checked it:
`EBWebView` appeared under `%LOCALAPPDATA%\Orrery\webview2` and
`%APPDATA%\Orrery\webview2` did not exist.

### 5. DevTools unavailable - PASS (keystroke probe)

The web view window is `Chrome_WidgetWin_1` below `OrreryWallpaper`. Keys are
posted to it; an F5 control proves delivery (the page reloads and the tick
counter restarts):

```text
F5 control: before [t8|origin:https://wallpaper.local|tick:411|fetch:rejected:TypeError|img:error|ws:threw:SecurityError]
F5 control: after  [t8|origin:https://wallpaper.local|tick:18|fetch:rejected:TypeError|img:error|ws:threw:SecurityError]
windows in tree before: 18
windows in tree after F12 and Ctrl+Shift+I: 18
no new window appeared in the Orrery/WebView2 process tree
title after shortcuts: t8|origin:https://wallpaper.local|tick:72|fetch:rejected:TypeError|img:error|ws:threw:SecurityError
```

The backend also sets `SetAreDevToolsEnabled(false)`
(`apply_sandbox_settings`, `src/engines/web/backend.rs`). Limitation of the
probe: it observes the absence of a DevTools window after a delivered
shortcut; it does not read the COM setting back.

### 6. 100 open/close cycles - PASS

Each cycle: `orrery set <video file>` (the app stops and closes the web engine;
exits 1 because `mpv-2.dll` is missing, as expected) followed by `orrery set
<web folder>` (the app creates a fresh web engine and WebView2). The WebView2
child HWND was recorded every cycle:

```text
100 cycles in 89.8 s, web-set failures: 0
distinct WebView2 child HWNDs observed: 100

Cycle OrreryWS_MB OrreryPrivate_MB WebViewProcesses WebViewWS_MB
    0        98.9            118.4                6        322.7
   10        99.0            118.4                6        292.2
   20        99.1            118.5                6        294.2
   30        99.1            118.5                6        292.1
   40        99.1            118.5                6        296.7
   50        99.1            118.5                6        297.5
   60        99.1            118.5                6        290.6
   70        99.1            118.4                6        292.5
   80        99.1            118.4                6        292.0
   90        99.1            118.4                6        292.6
  100        99.1            118.4                6        295.0
```

A new HWND every cycle means the web view was really destroyed and recreated,
not reused. Memory is flat after the first sample (the first WebView2 tree
Working Set is the warm-up); no growth with the cycle count.

## Open items

These are known and deliberately not fixed in this pass.

### Multiple monitors share one WebView2 user-data folder - OPEN

`create_engines` gives every web engine the same profile directory
(`%LOCALAPPDATA%\Orrery\webview2`). One WebView2 environment with several
controllers on different monitors is normally supported, but this machine has
a single monitor, so it was not tested and must not be changed blindly.

Manual test on a two-monitor machine: bind a web wallpaper to both monitors,
restart Orrery, and check that both views render, that no
`creating the web view ... failed` / `WebView2` error appears in
`%APPDATA%\Orrery\logs`, and that no `EBWebView` lock error is logged. If
sharing fails, give each monitor its own subfolder (for example
`webview2\<monitor-device>`).

### Permission granting UI - deferred

The backend denies every browser permission by default and only grants a kind
to the wallpaper origin when a `Permissions` flag is set. Nothing sets those
flags: a granting UI (and the config behind it) is deferred. The handler now
also refuses requests from any other origin and clears
`SetSavesInProfile`, so a denial is never remembered in the profile.

### WebSocket handshake from a worker scope - known gap

The injected guard blocks `WebSocket` in the document scope. Inside a worker
the guard never runs, and a `WebResourceRequested` filter for
`COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET` suppressed every resource event
on the tested runtime (145), while `ws(s)://` filters with the ALL context
never delivered the worker handshake. The ws/wss filters are therefore not
registered; worker `http(s)` fetches are still blocked (covered by the
all-source-kinds filter).

## Other commands run

```text
cargo test --test webview_attach -- --ignored
  test attaches_to_a_wallpaper_window_and_blocks_network ... ok
  test result: ok. 1 passed; 0 failed; 0 ignored

cargo test
  168 lib tests + 2 bin tests + integration tests (autostart_registry, diagnose_smoke,
  ipc_roundtrip): all pass; desktop_attach, tray_lifecycle and webview_attach stay
  ignored by default

cargo fmt --check          exit 0
cargo clippy --all-targets -- -D warnings   exit 0
```

## Sign-off for the web items

All six section-12 items PASS on this machine. The web items do not depend on
the missing `mpv-2.dll`, the missing second monitor, or RDP/battery hardware.
The remaining MVP gaps are the ones already recorded in
`mvp-results-2026-12-07.md` (multi-monitor, unplug/replug, fullscreen game,
power/RDP rules, video-engine acceptance, Thai-named video path).
