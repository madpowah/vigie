# Vigie

[![CI](https://github.com/madpowah/vigie/actions/workflows/ci.yml/badge.svg)](https://github.com/madpowah/vigie/actions/workflows/ci.yml)

Automatic capture of a screen area: whenever the content of that area really changes (new slide,
new page, new content), Vigie saves a PNG to the folder of your choice.

Originally built to grab the slides of a presentation shared in Teams, but usable for anything
that refreshes on screen: demos, video calls, dashboards, games, etc. **No burst captures**: mouse
movement, a blinking caret, a transition or a passing animation triggers nothing.

The interface is available in **English (default)** and **French**, switchable from the top bar.

```
┌──────────────────────────────────────────────────────────────────────────┐
│ Vigie  ● Watching   [English ▾]              Capture now  Refresh preview │
├───────────────────────┬──────────────────────────────────────────────────┤
│ Settings              │ 1. Area to watch                                 │
│  Screen   OMEN 32c    │ ┌──────────────────────────────────────────────┐ │
│  Output   …\Vigie     │ │            live preview of the screen        │ │
│  Sensitivity  0.80 %  │ │        ┌──────────────────────────┐          │ │
│  Confirmation  900 ms │ │        │      selected area       │          │ │
│  Min. interval 1500   │ │        └──────────────────────────┘          │ │
│  Ignored margin 0 %   │ └──────────────────────────────────────────────┘ │
│  ☑ Minimize on start  │ 2. Watching  · area 1348×661 px                  │
│                       │    Waiting for a new image…                       │
└───────────────────────┴──────────────────────────────────────────────────┘
```

## How it works

1. Pick a screen and drag a rectangle on a preview of that screen.
2. While watching, the area is captured 4 times per second and reduced to a 64 × 36 grid of
   luminance cells.
3. An image is considered "new" if enough cells changed (sensitivity threshold) or if the global
   brightness moved.
4. That new image must then stay **stable for the confirmation delay** (900 ms by default, i.e.
   3 consecutive measurements). This is what filters out mouse movement, animations and
   transitions.
5. If the new image is still there after the delay, it is saved as a full-resolution PNG. A
   minimum interval between two saves avoids duplicates.

Capture uses the Windows API through `xcap` (GDI). The system cursor is not included in saved
images.

## Run without installing anything

Download **`Vigie.exe`** from the [latest release](https://github.com/madpowah/vigie/releases/latest)
(Windows 64-bit, unsigned).

- Double-click to open the app.
- Windows may show a SmartScreen warning (unknown publisher): click "More info", then
  "Run anyway".
- `Vigie.exe --start` starts watching immediately with the last saved configuration.

## Build from source

Requirements: Windows 10/11 and [Rust](https://rustup.rs):

```powershell
winget install --id Rustlang.Rustup
```

If `cargo build` fails with a linker error (`link.exe not found`), install the C++ Build Tools:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools --override "--wait --quiet --add Microsoft.VisualStudio.Workload.VCTools"
```

Then, from this folder:

```powershell
cargo run --release
```

Or with the provided script:

```powershell
powershell -ExecutionPolicy Bypass -File .\run.ps1
```

The binary is produced in `target\release\vigie.exe`. Copy it anywhere (for example to your
Desktop) and create a shortcut.

## Usage

1. **Screen to watch**: pick the screen where the content is displayed.
2. Click **Refresh preview** if the preview is empty or stale.
3. **Drag on the preview** to frame the area (right-click to clear).
4. Check the **output folder**.
5. Click **Start**: the window minimizes automatically (the "Minimize on start" option) and
   watching continues in the background.
6. Restore the window from the taskbar to follow the status, capture manually or stop.

Useful controls:

- **Capture now**: save the current view immediately, even without a change.
- **Show** (in the capture list): opens the PNG in Explorer.
- **Stop**: stops watching (restore the window from the taskbar if needed).
- **Language selector** (top bar): English / Français.

Automatic start: `vigie.exe --start` opens the app and starts watching right away with the last
saved configuration (handy for a startup shortcut).

## Settings

| Setting | Default | Purpose |
| --- | --- | --- |
| Sensitivity | 0.8 % | Share of the area that must change to trigger a detection. Lower = more sensitive. |
| Confirmation | 900 ms | How long the new image must stay identical before it is saved. |
| Min. interval | 1500 ms | Minimum time between two saved captures. |
| Ignored margin | 0 % | Strip ignored on each side **for the analysis** (animated border, blinking caret). The saved capture stays complete. |
| Save on start | on | Saves the current view as soon as watching starts. |
| Minimize on start | on | Minimizes the app window so it does not end up in the captured area. Watching continues; restore it from the taskbar. |

Tips:

- If captures happen for no reason (animated banner, clock, a participant's video inside the
  area): raise the sensitivity to 2–3 %, add a 1–2 % ignored margin, or tighten the area.
- If a new slide is not captured: lower the sensitivity (0.3–0.5 %) or shorten the confirmation.
- For a presentation with many animations per slide, raise the confirmation to 1500 ms.

## Files

- Captures: `<chosen folder>\capture_YYYYMMDD_HH-MM-SS.png`
  (default: `%USERPROFILE%\Pictures\Vigie`)
- Configuration: `%APPDATA%\Vigie\config.json`

## Known limitations

- Avoid leaving this window over the watched area: it would appear in captures. The
  **Minimize on start** option (on by default) handles this, and a warning is shown when the
  window overlaps the area.
- The GDI capture (default) can render some GPU-accelerated surfaces as black (game video, Discord
  overlay…). Slides and regular windows are unaffected. If you capture video, enable the WGC
  backend of `xcap` in `Cargo.toml` (`xcap = { version = "0.9", features = ["wgc"] }`) and rebuild
  (Windows 10 1903+).
- A continuously playing video never stabilizes, so it is not captured automatically (by design).
  Use **Capture now** if needed.
- Captures are not sent to OneNote automatically: they stay in the local folder.

## Code structure

| File | Content |
| --- | --- |
| `src/main.rs` | egui interface: preview, area selection, settings, status. |
| `src/capture.rs` | Screen enumeration, area capture, thumbnails, PNG saving. |
| `src/detect.rs` | Visual fingerprint, thresholds, "stable before saving" state machine. |
| `src/worker.rs` | Capture thread (4 Hz), state shared with the UI. |
| `src/config.rs` | Configuration persisted as JSON. |
| `src/i18n.rs` | English / French strings. |

## Tests

Detection tests (cursor ignored, new slide detected, confirmation, interval) live in
`src/detect.rs`:

```powershell
cargo test
```

## License

MIT — see [LICENSE](LICENSE).
