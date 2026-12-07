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
monitor rect. Known bug on the 125% test machine (see the 2026-12-07 results):
the window measures 1536x864 physical on a 1920x1080 monitor because the
wallpaper windows are created before Slint sets DPI awareness. It is tracked for
the final branch review and this item stays red until it is fixed.

## Sign-off

- [ ] Every item above is PASS, or explicitly deferred by the MVP scope.
- [ ] No open FAIL: the HiDPI window-size bug (item 11) is fixed or explicitly
      accepted.
- [ ] Engine-backed video items were run with a real `mpv-2.dll`; without it
      they count as OPEN, not PASS.
- [ ] Every BLOCKED item has a reason and a plan (hardware needed, task fix).
- [ ] The results file is committed next to this checklist.
