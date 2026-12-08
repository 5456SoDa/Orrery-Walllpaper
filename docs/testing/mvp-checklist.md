# MVP acceptance checklist

This is the gate for declaring the Orrery MVP done. Every item must pass on a
real machine before the MVP is announced.

Record each run in a dated results file next to this one (for example
[`mvp-results-2026-12-07.md`](mvp-results-2026-12-07.md)) with one of:

- **PASS** - the item was executed and met its expectation.
- **FAIL** - the item was executed and did not meet its expectation.
- **BLOCKED** - the item could not be executed on that machine; give the
  reason (missing hardware, missing `mpv-2.dll`, ...).

Never mark an item PASS without running it. Items that need hardware the test
machine does not have stay BLOCKED until such a machine is available; they are
not silently skipped.

## Environment to record

- Windows version and architecture, monitor count and resolutions, DPI scale
- `mpv-2.dll` present or missing (`orrery diagnose` shows `mpv dll:`)
- Whether a game, RDP session, battery and a second monitor were available

## Checklist

### 1. Multi-monitor

- [ ] With two or more monitors attached, a wallpaper window is created on
      every monitor and a wallpaper is visible on each.
- [ ] A different wallpaper can be selected per monitor
      (`orrery set <file> --monitor \\.\DISPLAY2`, and the settings UI).

How to check: `orrery diagnose` lists every monitor; `%APPDATA%\Orrery\config.json`
keeps one wallpaper id per monitor device; both screens show the expected
wallpaper, also after unplugging/replugging.

### 2. Explorer restart

- [ ] After `taskkill /f /im explorer.exe` and starting Explorer again, the app
      recovers by itself within 5 seconds: the wallpaper comes back, the tray
      icon returns and the desktop icons are still visible.

How to check: with the app running, kill Explorer, run `Start-Process explorer.exe`,
then read `%APPDATA%\Orrery\logs\orrery.<date>.log` for
`the desktop changed; rebuilding the wallpaper windows` and measure the time
from the kill to that line. Killing Explorer briefly hides the taskbar; it is
safe otherwise.

### 3. Monitor unplug/replug

- [ ] Unplugging a monitor and plugging it back recreates its wallpaper window
      and the window stays behind the desktop icons (never covers them).

How to check: on a multi-monitor machine, unplug one display, wait, plug it back;
the log shows a rebuild and the icons stay clickable on both screens.

### 4. Fullscreen game

- [ ] Launching a fullscreen game pauses playback; leaving the game resumes it
      at the same position.

How to check: play a video wallpaper, start a fullscreen game with
`pause_on_fullscreen` enabled, confirm the video stops (CPU/GPU drop, frame
frozen), exit the game and confirm the video continues from where it stopped.

### 5. Power and remote-desktop rules

- [ ] Unplugging the charger pauses playback when `pause_on_battery` is on, and
      plugging it back resumes.
- [ ] An RDP session pauses playback when `pause_on_remote_desktop` is on.

How to check: `orrery diagnose` shows `power:` and `remote desktop:`; toggle the
rules in the settings UI and observe playback on a notebook (battery) or over an
RDP connection.

### 6. Idle CPU while paused

- [ ] With playback paused, the average CPU stays below 1%:

  ```powershell
  orrery pause
  powershell -ExecutionPolicy Bypass -File scripts\measure-idle.ps1 -ProcessName orrery -Seconds 30
  ```

  The script exits 0 below 1% and 1 at or above 1% (it also exits 1 with a clear
  message when the process is not running). It measures `TotalProcessorTime`
  across all logical processors over the requested window.

### 7. Thai-named paths

- [ ] A video file and an HTML wallpaper folder placed under a Thai-named path
      (for example `C:\วอลเปเปอร์\ทะเล.mp4`) load and play normally.

How to check: copy a wallpaper to such a path, set it (`orrery set ...` or the
settings UI) and confirm playback. HTML wallpapers need the web engine (see
the roadmap).

### 8. Missing mpv DLL

- [ ] With `mpv-2.dll` deleted or renamed, the app still starts and warns
      clearly; video wallpapers are skipped instead of crashing the app.

How to check: rename `vendor\mpv\x64\mpv-2.dll`, start the app, read the log
(`running without video engines: ...`) and `orrery diagnose` (`mpv dll: missing: ...`).
Restore the DLL afterwards.

### 9. 32-bit build and other environments (deferred)

- [ ] 32-bit build on an x86 VM: deferred out of the MVP.
- [ ] Windows 10 and second-monitor results: add them when such a machine is
      available.

These are not failures: the MVP supports x64 Windows 10/11 only, and the
results file records them as deferred.

### 10. 100 pause/resume cycles

- [ ] 100 pause/resume cycles do not grow memory indefinitely. Record the
      Working Set before and after (ideally with a video wallpaper playing so
      the engines are exercised):

  ```powershell
  $before = (Get-Process orrery).WorkingSet64
  1..100 | ForEach-Object { orrery pause; orrery resume }
  Start-Sleep -Seconds 2
  $after = (Get-Process orrery).WorkingSet64
  "{0:N1} MB -> {1:N1} MB" -f ($before / 1MB), ($after / 1MB)
  ```

  A one-off warm-up increase is fine; the Working Set (and private bytes)
  must not keep growing linearly with every further batch of cycles.

### 11. Display scaling (DPI)

- [ ] At 100%, 125% and 150% display scaling the wallpaper window covers the
      whole monitor (no uncovered strip), and the resolution the app logs at
      startup matches the monitor's real resolution.

How to check: on a scaled display, start the app and compare the
`OrreryWallpaper` window rect (measured from a DPI-aware process) with the
monitor rect. The 125% failure from the 2026-12-07 results (1536x864 physical
on a 1920x1080 monitor) is fixed: the process now declares PerMonitorV2
awareness before creating any window, and the re-check measured 1920x1080.
100% and 150% scaling are still unchecked.

### 12. Web wallpapers (WebView2)

- [ ] A web wallpaper (a folder containing `index.html`) is imported and shown
      by the web engine, both from `orrery set <folder>` and from the settings
      UI, and the page is served from `https://wallpaper.local` (external
      network requests blocked unless enabled). The settings UI has no import
      control: it lists the library (with the `Web` kind label) and applies the
      selected wallpaper from the Library or Monitors tab.
- [ ] Pausing a web wallpaper really suspends its WebView2 instead of only
      hiding it: the log shows `web view suspended`, `measure-idle.ps1` stays
      below 1%, and the `msedgewebview2.exe` processes below `orrery.exe` stay
      near 0% with a stable process count.
- [ ] Resuming brings the page's JavaScript back: its animation continues and
      a `document.title` tick counter keeps growing (read the WebView2 window
      title with Spy++ or any `GetWindowText` tool).
- [ ] The WebView2 profile lives under `%LOCALAPPDATA%\Orrery\webview2`, so a
      bundled app never tries to write next to its executable and the large
      cache stays out of the roaming profile.
- [ ] DevTools stay unavailable: sending F12 and Ctrl+Shift+I to the WebView2
      window opens no DevTools window (the keystroke path itself is proven
      first with F5, which reloads the page), matching
      `SetAreDevToolsEnabled(false)` in the backend.
- [ ] 100 open/close cycles of the web view do not leak: repeatedly switching
      the monitor between the web wallpaper and a video wallpaper recreates the
      WebView2 100 times, while `orrery.exe` Working Set/private bytes and the
      `msedgewebview2.exe` process count and memory stay flat.

How to check:

Network access and permissions: external requests are blocked by default.
Enabling network is config-only for now: set `"network_enabled": true` under
`general` in `%APPDATA%\Orrery\config.json` and restart Orrery (the Settings
tab has no control for it). Browser permissions (camera, microphone, ...)
stay denied by default and there is no UI to grant them yet - that is
deferred. The Settings volume slider only affects video wallpapers: a web
wallpaper controls its own audio.

```powershell
orrery set C:\path\to\html-wallpaper     # a folder with index.html
# let it play, then pause and measure:
orrery pause
powershell -ExecutionPolicy Bypass -File scripts\measure-idle.ps1 -ProcessName orrery -Seconds 30
```

`measure-idle.ps1` sums `orrery.exe` only: the WebView2 processes are separate
(`msedgewebview2.exe`). Other apps on the machine run WebView2 too (Windows
Search, PC Manager, ...), so measure only the descendants of `orrery.exe` with
the same `TotalProcessorTime / (elapsed x logical processors)` formula:

```powershell
$all = Get-CimInstance Win32_Process; $queue = @((Get-Process orrery).Id); $tree = @()
while ($queue) { $parent = $queue[0]; $queue = @($queue | Select-Object -Skip 1)
  $kids = @($all | Where-Object ParentProcessId -eq $parent)
  $tree += $kids; $queue += $kids.ProcessId }
$targets = @($tree | Where-Object Name -eq 'msedgewebview2.exe')
$before = ($targets | ForEach-Object { (Get-Process -Id $_.ProcessId).TotalProcessorTime.Ticks } | Measure-Object -Sum).Sum
Start-Sleep -Seconds 30
$after = ($targets | ForEach-Object { (Get-Process -Id $_.ProcessId).TotalProcessorTime.Ticks } | Measure-Object -Sum).Sum
'WebView2 CPU: {0:N3} %' -f ((($after - $before) / [TimeSpan]::TicksPerSecond) / (30 * [Environment]::ProcessorCount) * 100)
'WebView2 processes: {0}' -f $targets.Count
```

Resume (`orrery resume`) and watch the page: a paused tick counter must start
growing again and the log must show `web view resumed`.

DevTools: post `WM_KEYDOWN`/`WM_KEYUP` for F5, F12 and Ctrl+Shift+I to the
`Chrome_WidgetWin_1` window under `OrreryWallpaper` (F5 must reload the page -
the tick counter restarts - proving the keys are delivered), then enumerate the
windows of the `orrery.exe` process tree: no DevTools window may appear.

100 open/close cycles: alternate `orrery set <web folder>` and
`orrery set <video file>` 100 times. Each switch changes the engine kind, so
the app stops and closes the web view and creates a fresh one (the WebView2
child HWND changes every cycle; without `mpv-2.dll` the video set exits 1 with
`no engine for monitor`, which is expected). Sample `orrery.exe`
WorkingSet64/PrivateMemorySize64 and the `msedgewebview2.exe` descendants
(count and summed Working Set) every 10 cycles: none may grow with the cycle
count.

## Sign-off

- [ ] Every item above is PASS, or explicitly deferred by the MVP scope.
- [ ] No open FAIL: the HiDPI window-size bug (item 11) is fixed or explicitly
      accepted.
- [ ] Engine-backed video items were run with a real `mpv-2.dll`; without it
      they count as OPEN, not PASS.
- [ ] Every BLOCKED item has a reason and a plan (hardware needed, task fix).
- [ ] The results file is committed next to this checklist.
