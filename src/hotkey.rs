//! Global hotkeys, via `global-hotkey`.
//!
//! The manager must outlive registration — dropping it unregisters the chords —
//! so it is owned by the app. Events arrive on a process-wide channel that a
//! listener thread forwards over an `mpsc`, filtered by this program's hotkey ids.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

/// What a registered chord asks the HUD to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Start when idle, pause when running, resume when paused.
    Toggle,
    /// Stop and return to idle.
    Stop,
}

/// A live registration. Hold onto it for as long as the chords should work.
pub struct Hotkeys {
    /// Kept only so the chords stay registered; never read.
    _manager: Option<GlobalHotKeyManager>,
    events: Receiver<Action>,
    stop: Arc<AtomicBool>,
    warnings: Vec<String>,
}

impl Hotkeys {
    /// Register the toggle and stop chords. Chords that fail are reported in
    /// `warnings` and skipped; the HUD buttons still work.
    pub fn start(toggle: &str, stop: &str) -> Self {
        let mut warnings = Vec::new();
        let manager = match GlobalHotKeyManager::new() {
            Ok(manager) => manager,
            Err(error) => {
                warnings.push(format!("hotkey manager unavailable: {error}"));
                let (_tx, rx) = mpsc::channel();
                return Self { _manager: None, events: rx, stop: Arc::new(AtomicBool::new(false)), warnings };
            }
        };

        let mut bindings: Vec<(u32, Action)> = Vec::new();
        for (chord, action) in [(toggle, Action::Toggle), (stop, Action::Stop)] {
            match parse(chord) {
                Some(hotkey) => {
                    let id = hotkey.id();
                    if let Err(error) = manager.register(hotkey) {
                        warnings.push(format!("{chord}: not available ({error})"));
                    } else {
                        bindings.push((id, action));
                    }
                }
                None => warnings.push(format!("{chord}: not a usable chord")),
            }
        }

        let (tx, rx) = mpsc::channel();
        let stop_flag = Arc::new(AtomicBool::new(false));
        if !bindings.is_empty() {
            let stop_flag = Arc::clone(&stop_flag);
            let spawned = std::thread::Builder::new().name("autoclick-hotkeys".to_string()).spawn(move || {
                let receiver = GlobalHotKeyEvent::receiver();
                while !stop_flag.load(Ordering::Relaxed) {
                    // A timeout just re-checks the stop flag; the process-wide
                    // receiver is never disconnected while we hold the manager.
                    let event = match receiver.recv_timeout(Duration::from_millis(200)) {
                        Ok(event) => event,
                        Err(_) => continue,
                    };
                    if event.state != HotKeyState::Pressed {
                        continue;
                    }
                    if let Some((_, action)) = bindings.iter().find(|(id, _)| *id == event.id) {
                        if tx.send(*action).is_err() {
                            break;
                        }
                    }
                }
            });
            if let Err(error) = spawned {
                warnings.push(format!("hotkey listener: {error}"));
            }
        }

        Self { _manager: Some(manager), events: rx, stop: stop_flag, warnings }
    }

    /// Non-blocking check for the next hotkey action.
    pub fn try_recv(&self) -> Option<Action> {
        self.events.try_recv().ok()
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Parse a chord like `F5`, `ctrl+shift+f6`, `cmd+space` into a `HotKey`.
pub fn parse(chord: &str) -> Option<HotKey> {
    let parts: Vec<&str> = chord.split('+').map(str::trim).filter(|part| !part.is_empty()).collect();
    let key = parts.last()?;
    let mut modifiers = Modifiers::empty();
    for part in &parts[..parts.len().saturating_sub(1)] {
        match part.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "super" | "meta" => modifiers |= Modifiers::META,
            "ctrl" | "control" => modifiers |= Modifiers::CONTROL,
            "alt" | "opt" | "option" => modifiers |= Modifiers::ALT,
            "shift" => modifiers |= Modifiers::SHIFT,
            _ => return None,
        }
    }
    let mods = if modifiers.is_empty() { None } else { Some(modifiers) };
    Some(HotKey::new(mods, code(key)?))
}

fn code(key: &str) -> Option<Code> {
    let lower = key.to_ascii_lowercase();
    if let Some(digit) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return f_key(digit);
    }
    let upper = key.to_ascii_uppercase();
    if let Some(letter) = letter_code(&upper) {
        return Some(letter);
    }
    Some(match lower.as_str() {
        "space" => Code::Space,
        "enter" | "return" => Code::Enter,
        "tab" => Code::Tab,
        "escape" | "esc" => Code::Escape,
        "backquote" | "`" => Code::Backquote,
        "minus" | "-" => Code::Minus,
        "equal" | "=" => Code::Equal,
        "slash" | "/" => Code::Slash,
        "left" => Code::ArrowLeft,
        "right" => Code::ArrowRight,
        "up" => Code::ArrowUp,
        "down" => Code::ArrowDown,
        _ => return None,
    })
}

fn f_key(n: u8) -> Option<Code> {
    Some(match n {
        1 => Code::F1,
        2 => Code::F2,
        3 => Code::F3,
        4 => Code::F4,
        5 => Code::F5,
        6 => Code::F6,
        7 => Code::F7,
        8 => Code::F8,
        9 => Code::F9,
        10 => Code::F10,
        11 => Code::F11,
        12 => Code::F12,
        _ => return None,
    })
}

fn letter_code(upper: &str) -> Option<Code> {
    Some(match upper {
        "A" => Code::KeyA,
        "B" => Code::KeyB,
        "C" => Code::KeyC,
        "D" => Code::KeyD,
        "E" => Code::KeyE,
        "F" => Code::KeyF,
        "G" => Code::KeyG,
        "H" => Code::KeyH,
        "I" => Code::KeyI,
        "J" => Code::KeyJ,
        "K" => Code::KeyK,
        "L" => Code::KeyL,
        "M" => Code::KeyM,
        "N" => Code::KeyN,
        "O" => Code::KeyO,
        "P" => Code::KeyP,
        "Q" => Code::KeyQ,
        "R" => Code::KeyR,
        "S" => Code::KeyS,
        "T" => Code::KeyT,
        "U" => Code::KeyU,
        "V" => Code::KeyV,
        "W" => Code::KeyW,
        "X" => Code::KeyX,
        "Y" => Code::KeyY,
        "Z" => Code::KeyZ,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_function_key_parses() {
        assert_eq!(parse("F5").expect("f5").key, Code::F5);
        assert_eq!(parse("f6").expect("f6").key, Code::F6);
    }

    #[test]
    fn a_modifier_chord_parses_with_its_modifiers() {
        let hotkey = parse("ctrl+shift+f7").expect("a chord");
        assert_eq!(hotkey.key, Code::F7);
        assert!(hotkey.mods.contains(Modifiers::CONTROL));
        assert!(hotkey.mods.contains(Modifiers::SHIFT));
    }

    #[test]
    fn a_letter_and_named_key_parse() {
        assert_eq!(parse("alt+j").expect("letter").key, Code::KeyJ);
        assert_eq!(parse("space").expect("space").key, Code::Space);
    }

    #[test]
    fn an_unknown_chord_is_rejected_rather_than_guessed() {
        assert!(parse("ctrl+not-a-key").is_none());
        assert!(parse("f99").is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn the_default_chords_parse() {
        assert!(parse("F5").is_some());
        assert!(parse("F6").is_some());
    }
}
