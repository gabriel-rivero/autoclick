//! The HUD: a frameless always-on-top card with the state and the controls.
//!
//! The window is deliberately thin. All run state lives in [`Control`]; the HUD
//! only reads a [`Snapshot`] and issues requests. While the macro runs the window
//! becomes click-through, so the macro's own left click cannot land on it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::config::Config;
use crate::engine::{spawn_run, Control, Mode, Snapshot};
use crate::hotkey::{Action, Hotkeys};

/// A requested start: the lead-in must elapse before the macro begins.
struct LeadIn {
    started: Instant,
    secs: u32,
}

pub struct Hud {
    control: Arc<Control>,
    hotkeys: Hotkeys,
    config: Config,
    snapshot: Snapshot,
    /// Set between pressing Start and the macro actually beginning.
    lead_in: Option<LeadIn>,
    /// Whether the window is currently click-through.
    passthrough: bool,
    /// Debounced config write.
    save_due: Option<Instant>,
}

impl Hud {
    pub fn new(control: Arc<Control>, hotkeys: Hotkeys, config: Config) -> Self {
        Self { snapshot: control.snapshot(), control, hotkeys, config, lead_in: None, passthrough: false, save_due: None }
    }

    fn busy(&self) -> bool {
        matches!(self.snapshot.mode, Mode::Running | Mode::Paused)
    }

    fn request_start(&mut self) {
        if self.busy() {
            return;
        }
        self.lead_in = Some(LeadIn { started: Instant::now(), secs: self.config.lead_in_secs });
    }

    fn toggle(&mut self) {
        match self.snapshot.mode {
            Mode::Running => self.control.pause(),
            Mode::Paused => self.control.resume(),
            Mode::Idle | Mode::Failed(_) => self.request_start(),
        }
    }

    fn request_stop(&mut self) {
        self.lead_in = None;
        self.control.stop();
    }

    /// Advance the lead-in; returns `true` when it just completed.
    fn tick_lead_in(&mut self) -> bool {
        let Some(lead_in) = &self.lead_in else { return false };
        if lead_in.started.elapsed() >= Duration::from_secs(u64::from(lead_in.secs)) {
            self.lead_in = None;
            return true;
        }
        false
    }

    fn act_on_hotkeys(&mut self) {
        while let Some(action) = self.hotkeys.try_recv() {
            match action {
                Action::Toggle => self.toggle(),
                Action::Stop => self.request_stop(),
            }
        }
    }

    fn sync_passthrough(&mut self, ctx: &egui::Context) {
        let want = self.snapshot.mode == Mode::Running;
        if want != self.passthrough {
            ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(want));
            self.passthrough = want;
        }
    }

    fn status(&self) -> (&'static str, egui::Color32, String) {
        if let Some(lead_in) = &self.lead_in {
            let remaining = u64::from(lead_in.secs).saturating_sub(lead_in.started.elapsed().as_secs());
            return ("STARTING", egui::Color32::from_rgb(0x5a, 0x8f, 0xc8), format!("{remaining}s"));
        }
        match &self.snapshot.mode {
            Mode::Idle => ("IDLE", egui::Color32::from_gray(150), String::new()),
            Mode::Running => {
                let total = self.config.active_macro().steps.len();
                let detail = match self.snapshot.step {
                    Some(step) => format!("{}/{} · pass {}", step + 1, total, self.snapshot.passes + 1),
                    None => format!("pass {}", self.snapshot.passes + 1),
                };
                ("RUNNING", egui::Color32::from_rgb(0x6c, 0xc2, 0x6c), detail)
            }
            Mode::Paused => ("PAUSED", egui::Color32::from_rgb(0xe0, 0xa0, 0x30), String::new()),
            Mode::Failed(message) => ("ERROR", egui::Color32::from_rgb(0xdc, 0x5a, 0x5a), message.clone()),
        }
    }

    fn primary_label(&self) -> &'static str {
        match self.snapshot.mode {
            Mode::Running => "Pause",
            Mode::Paused => "Resume",
            Mode::Idle | Mode::Failed(_) => "Start",
        }
    }

    fn flush_save(&mut self) {
        if self.save_due.take().is_some() {
            self.config.save();
        }
    }
}

impl eframe::App for Hud {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(100));

        self.snapshot = self.control.snapshot();
        self.act_on_hotkeys();

        if self.tick_lead_in() {
            spawn_run(Arc::clone(&self.control), self.config.active_macro());
        }

        self.sync_passthrough(ctx);

        // Remember where the user dragged the card, debounced with the rest.
        if let Some(rect) = ctx.input(|input| input.viewport().outer_rect) {
            let pos = [rect.left(), rect.top()];
            if pos != self.config.window_pos {
                self.config.window_pos = pos;
                self.save_due = Some(Instant::now());
            }
        }

        if self.save_due.is_some_and(|at| at.elapsed() >= Duration::from_millis(300)) {
            self.flush_save();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        let frame = egui::Frame::NONE
            .fill(egui::Color32::from_black_alpha(210))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .corner_radius(egui::CornerRadius::same(10));

        frame.show(ui, |ui| {
            // Dragging the status row moves the window. It is a dedicated handle so
            // a button or drag-value press is never mistaken for a window drag.
            let (label, color, detail) = self.status();
            let drag = ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 5.0, color);
                ui.label(egui::RichText::new(label).color(color).strong().size(13.0).monospace());
                if !detail.is_empty() {
                    ui.label(egui::RichText::new(detail).color(egui::Color32::from_gray(170)).size(12.0).monospace());
                }
            });
            if !self.passthrough && drag.response.interact(egui::Sense::drag()).dragged() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            ui.add_space(4.0);

            ui.horizontal(|ui| {
                let busy = self.busy() || self.lead_in.is_some();
                // Start is only usable when idle; Pause/Resume always are.
                let primary_enabled = !busy || self.snapshot.mode == Mode::Paused;
                if ui.add_enabled(primary_enabled, egui::Button::new(self.primary_label())).clicked() {
                    self.toggle();
                }
                if ui.add_enabled(busy || self.snapshot.mode == Mode::Paused, egui::Button::new("Stop")).clicked() {
                    self.request_stop();
                }
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let mut loop_delay = self.config.loop_delay_ms;
                ui.label(egui::RichText::new("loop").color(egui::Color32::from_gray(150)).size(11.0));
                if ui.add(egui::DragValue::new(&mut loop_delay).range(0..=1000).speed(1.0).suffix(" ms")).changed() {
                    self.config.loop_delay_ms = loop_delay;
                    self.save_due = Some(Instant::now());
                }

                ui.add_space(8.0);
                let mut lead_in = self.config.lead_in_secs;
                ui.label(egui::RichText::new("lead-in").color(egui::Color32::from_gray(150)).size(11.0));
                if ui.add(egui::DragValue::new(&mut lead_in).range(1..=5).speed(0.1).suffix(" s")).changed() {
                    self.config.lead_in_secs = lead_in;
                    self.save_due = Some(Instant::now());
                }
            });

            ui.add_space(2.0);
            let mut notes: Vec<String> = self.hotkeys.warnings().to_vec();
            let active = self.config.active_macro();
            if let Some(step) = self.snapshot.step.and_then(|i| active.steps.get(i)) {
                notes.push(step.label());
            }
            let hint = format!("{} toggle · {} stop", self.config.hotkey_toggle, self.config.hotkey_stop);
            let (line, color) =
                if notes.is_empty() { (hint, egui::Color32::from_gray(128)) } else { (notes.join(" · "), egui::Color32::from_rgb(0xe0, 0xa0, 0x30)) };
            ui.label(egui::RichText::new(line).color(color).size(10.5).monospace());
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Persist on the way out even if nothing changed this session, so the
        // first run creates `config.json` and later runs have something to read.
        self.save_due = Some(Instant::now());
        self.flush_save();
    }
}
