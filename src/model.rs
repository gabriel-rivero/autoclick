//! The macro data model: pure data, no UI and no OS input.
//!
//! Everything the runner needs is a [`Macro`]. The type carries the roadmap's
//! shape from day one (`ClickTarget::At`, `Repeat::Times`, `Step::MovePointer`,
//! `Step::Delay`) so later milestones extend behaviour without migrating files.

use serde::{Deserialize, Serialize};

/// A keyboard key a step can press.
///
/// `Char` goes through the keyboard layout-independent `Key::Unicode` path, so
/// `'f'` types `f` on any layout. `Named` is the physical/functional keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value")]
pub enum Key {
    Char(char),
    Space,
    Enter,
    Tab,
    Escape,
    Backspace,
    Up,
    Down,
    Left,
    Right,
}

impl Key {
    /// The label the HUD shows in the step list.
    pub fn label(self) -> String {
        match self {
            Key::Char(' ') => "space".to_string(),
            Key::Char(c) => c.to_string(),
            Key::Space => "space".to_string(),
            Key::Enter => "enter".to_string(),
            Key::Tab => "tab".to_string(),
            Key::Escape => "esc".to_string(),
            Key::Backspace => "backspace".to_string(),
            Key::Up => "up".to_string(),
            Key::Down => "down".to_string(),
            Key::Left => "left".to_string(),
            Key::Right => "right".to_string(),
        }
    }
}

/// A mouse button a step can press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

impl MouseButton {
    pub fn label(self) -> &'static str {
        match self {
            MouseButton::Left => "left click",
            MouseButton::Right => "right click",
            MouseButton::Middle => "middle click",
        }
    }
}

/// Where a click lands.
///
/// MVP uses [`ClickTarget::Cursor`] only; `At` is what the roadmap's
/// coordinate clicking needs and is kept here so the file format never changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value")]
pub enum ClickTarget {
    Cursor,
    At(i32, i32),
}

/// One action in a macro.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step")]
pub enum Step {
    /// Press and release a key, held for `hold_ms`.
    Key { key: Key, hold_ms: u64 },
    /// Press and release a mouse button, held for `hold_ms`.
    Click { button: MouseButton, at: ClickTarget, hold_ms: u64 },
    /// Move the pointer to an absolute screen position.
    MovePointer { x: i32, y: i32 },
    /// Wait without pressing anything.
    Delay { ms: u64 },
}

impl Step {
    /// One-line description for the HUD.
    pub fn label(&self) -> String {
        match self {
            Step::Key { key, hold_ms } => format!("key {} ({} ms)", key.label(), hold_ms),
            Step::Click { button, at, hold_ms } => {
                let where_ = match at {
                    ClickTarget::Cursor => "at cursor".to_string(),
                    ClickTarget::At(x, y) => format!("at {x},{y}"),
                };
                format!("{} {where_} ({} ms)", button.label(), hold_ms)
            }
            Step::MovePointer { x, y } => format!("move to {x},{y}"),
            Step::Delay { ms } => format!("wait {ms} ms"),
        }
    }
}

/// How many times a macro repeats per start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value")]
pub enum Repeat {
    Forever,
    Times(u32),
}

/// A named list of steps plus its loop behaviour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Macro {
    pub name: String,
    pub steps: Vec<Step>,
    /// Pause between the end of one pass and the start of the next.
    pub loop_delay_ms: u64,
    pub repeat: Repeat,
}

impl Default for Macro {
    /// The MVP sequence: space, f, 1, left click at the cursor, 50 ms, repeat.
    fn default() -> Self {
        Self {
            name: "Default".to_string(),
            steps: vec![
                Step::Key { key: Key::Space, hold_ms: 20 },
                Step::Key { key: Key::Char('f'), hold_ms: 20 },
                Step::Key { key: Key::Char('1'), hold_ms: 20 },
                Step::Click { button: MouseButton::Left, at: ClickTarget::Cursor, hold_ms: 40 },
            ],
            loop_delay_ms: 50,
            repeat: Repeat::Forever,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_macro_is_the_requested_sequence() {
        let macro_ = Macro::default();
        assert_eq!(
            macro_.steps,
            vec![
                Step::Key { key: Key::Space, hold_ms: 20 },
                Step::Key { key: Key::Char('f'), hold_ms: 20 },
                Step::Key { key: Key::Char('1'), hold_ms: 20 },
                Step::Click { button: MouseButton::Left, at: ClickTarget::Cursor, hold_ms: 40 },
            ]
        );
        assert_eq!(macro_.loop_delay_ms, 50);
        assert_eq!(macro_.repeat, Repeat::Forever);
    }

    #[test]
    fn a_macro_round_trips_through_json() {
        let macro_ = Macro::default();
        let json = serde_json::to_string(&macro_).expect("serialize");
        let back: Macro = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(macro_, back);
    }
}
