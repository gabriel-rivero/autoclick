//! autoclick: an always-on-top HUD that runs a repeating input macro.
//!
//! Default sequence: space, f, 1, left click at the cursor, 50 ms, repeat.

// No console window in release builds; debug builds keep one so `cargo run`
// still prints. Nothing in this program writes to stdout, which would panic
// without a console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod engine;
mod hotkey;
mod input_enigo;
mod model;
mod ui;

use std::sync::{Arc, Mutex};

use eframe::egui;

use crate::config::Config;
use crate::engine::Control;
use crate::hotkey::Hotkeys;
use crate::ui::Hud;

fn main() -> eframe::Result<()> {
    let config = Config::load();

    // The runner notifies the HUD to repaint through this slot: the context does
    // not exist until `run_native` builds it, so the slot starts empty and is
    // filled from inside the app creator.
    let ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let notify = {
        let slot = Arc::clone(&ctx_slot);
        Arc::new(move || {
            let ctx = slot.lock().ok().and_then(|guard| guard.clone());
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        })
    };

    let control = Arc::new(Control::new(notify));
    let hotkeys = Hotkeys::start(&config.hotkey_toggle, &config.hotkey_stop);
    for warning in hotkeys.warnings() {
        config::log_line(&format!("hotkey: {warning}"));
    }

    let hud = Hud::new(Arc::clone(&control), hotkeys, config.clone());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("autoclick")
            .with_inner_size([320.0, 108.0])
            .with_min_inner_size([280.0, 100.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_position(config.window_pos)
            .with_active(false),
        ..Default::default()
    };

    eframe::run_native(
        "autoclick",
        options,
        Box::new(move |cc| {
            if let Ok(mut slot) = ctx_slot.lock() {
                *slot = Some(cc.egui_ctx.clone());
            }
            Ok(Box::new(hud))
        }),
    )
}
