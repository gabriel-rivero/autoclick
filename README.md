# autoclick

An always-on-top floating HUD for Windows that runs a repeating input macro: keys,
mouse movement and clicks. The HUD shows whether it is running and offers minimal
controls. The release binary has **no console window**.

## Default macro

Space → `f` → `1` → left click (at the cursor) → 50 ms pause → repeat.

## Build and run

```sh
cargo run                 # debug: keeps a console for diagnostics
cargo build --release     # target/release/autoclick.exe (no console)
```

## Using it

- **Start / Pause / Resume / Stop** with the HUD buttons, or the global hotkeys
  (**F5** toggle, **F6** stop) from any application.
- Pressing Start runs a **lead-in countdown** (default 3 s) so the click you used
  to press Start does not land in the app you are driving.
- While running, the window becomes **click-through**, so the macro's own left
  click passes through to the window beneath instead of hitting the HUD.
- Drag the **status row** to move the card. Its position is remembered.

## Configuration

`%APPDATA%\autoclick\config.json` is created on first exit:

| Field | Meaning |
|---|---|
| `hotkey_toggle` / `hotkey_stop` | Global chords, e.g. `F5`, `ctrl+shift+f6`. |
| `lead_in_secs` | Countdown before a run begins (1–5). |
| `loop_delay_ms` | Pause between passes (0–1000). Editable in the HUD. |
| `macros` | The macro list. MVP uses the first entry. |
| `window_pos` | Where the card was last placed. |

Diagnostics go to `%APPDATA%\autoclick\autoclick.log` (there is no console in
release builds, so the log is the only channel).

## Design

- `model` — pure data: `Macro`, `Step`, `Key`, `ClickTarget`.
- `engine` — the runner. OS-free: it drives a `Sink` and a `Clock`, so the loop
  and its pause/stop semantics are unit-tested with a recording sink. Control is
  checked only at step boundaries, and anything pressed is always released.
- `input_enigo` — a `Sink` on top of `enigo`.
- `hotkey` — global chords via `global-hotkey`.
- `ui` — the egui HUD.
- `config` — settings and the log file.

Tests: `cargo test`. Lint gate: `cargo clippy --all-targets -- -D warnings`.

## Roadmap

- **M1** — already in place: hotkeys, config persistence, click-through, lead-in.
- **M2** — multiple named macros and a step editor (add/remove/reorder keys with
  hold times, clicks at cursor or a coordinate, pointer moves, delays); per-macro
  `repeat` and a hotkey per macro. `ClickTarget::At` and `Macro::repeat` already
  exist in the model for this.
- **M3** — tray icon, start with Windows, macro import/export, recording mode.
- **M4** — HUD themes, opacity, per-monitor placement.
- **M5** — Linux (X11) and macOS support via another `Sink` implementation.

## Note

This is general desktop automation, the same class of tool as AutoHotkey. Some
games' terms of service forbid automation; that is the operator's responsibility.
This project has no detection-evasion features and will not add any.
