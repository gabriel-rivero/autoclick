//! The real input backend, on top of `enigo`.
//!
//! This is the only module that touches the OS input API, and it is the only
//! place that names `enigo` types. The runner sees only [`Sink`].

use enigo::{Button, Coordinate, Direction, Enigo, Key as EnigoKey, Keyboard, Mouse, Settings};

use crate::engine::{InputError, Sink};
use crate::model::{Key, MouseButton};

/// An `enigo` connection. `Enigo::new` is cheap on Windows but fallible, so the
/// constructor returns a `Result` and the runner reports the failure in the HUD.
pub struct EnigoSink {
    enigo: Enigo,
}

impl EnigoSink {
    pub fn new() -> Result<Self, InputError> {
        let settings = Settings::default();
        let enigo = Enigo::new(&settings).map_err(|error| InputError(format!("init: {error}")))?;
        Ok(Self { enigo })
    }

    fn key(key: Key) -> EnigoKey {
        match key {
            Key::Char(c) => EnigoKey::Unicode(c),
            Key::Space => EnigoKey::Space,
            Key::Enter => EnigoKey::Return,
            Key::Tab => EnigoKey::Tab,
            Key::Escape => EnigoKey::Escape,
            Key::Backspace => EnigoKey::Backspace,
            Key::Up => EnigoKey::UpArrow,
            Key::Down => EnigoKey::DownArrow,
            Key::Left => EnigoKey::LeftArrow,
            Key::Right => EnigoKey::RightArrow,
        }
    }

    fn button(button: MouseButton) -> Button {
        match button {
            MouseButton::Left => Button::Left,
            MouseButton::Right => Button::Right,
            MouseButton::Middle => Button::Middle,
        }
    }
}

impl Sink for EnigoSink {
    fn key_down(&mut self, key: Key) -> Result<(), InputError> {
        self.enigo.key(Self::key(key), Direction::Press).map_err(|error| InputError(error.to_string()))
    }

    fn key_up(&mut self, key: Key) -> Result<(), InputError> {
        self.enigo.key(Self::key(key), Direction::Release).map_err(|error| InputError(error.to_string()))
    }

    fn button_down(&mut self, button: MouseButton) -> Result<(), InputError> {
        self.enigo.button(Self::button(button), Direction::Press).map_err(|error| InputError(error.to_string()))
    }

    fn button_up(&mut self, button: MouseButton) -> Result<(), InputError> {
        self.enigo.button(Self::button(button), Direction::Release).map_err(|error| InputError(error.to_string()))
    }

    fn move_pointer(&mut self, x: i32, y: i32) -> Result<(), InputError> {
        self.enigo.move_mouse(x, y, Coordinate::Abs).map_err(|error| InputError(error.to_string()))
    }
}
