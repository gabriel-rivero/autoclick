//! The macro runner.
//!
//! This module knows nothing about egui or Windows: it drives a [`Macro`] against
//! the [`Sink`] and [`Clock`] traits, so the whole loop is unit-testable with a
//! recording sink and a fake clock.
//!
//! Two rules make the runner safe to stop at any time:
//!
//! 1. **Control is checked only at step boundaries.** A step (`down`, hold, `up`)
//!    always runs to completion, so a key or button is never observed stuck down.
//!    A pause or stop that arrives mid-hold is honoured at the next boundary.
//! 2. **Everything pressed is released.** A [`Held`] tracker records what is down;
//!    on an error or a stop, whatever is still down gets a best-effort release.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::input_enigo::EnigoSink;
use crate::model::{ClickTarget, Key, Macro, MouseButton, Repeat, Step};

/// A failure from the input backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputError(pub String);

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InputError {}

/// The OS input backend. Down/up primitives (not a fused "click") so hold time,
/// drags and coordinate clicks all fall out of the same trait.
pub trait Sink {
    fn key_down(&mut self, key: Key) -> Result<(), InputError>;
    fn key_up(&mut self, key: Key) -> Result<(), InputError>;
    fn button_down(&mut self, button: MouseButton) -> Result<(), InputError>;
    fn button_up(&mut self, button: MouseButton) -> Result<(), InputError>;
    fn move_pointer(&mut self, x: i32, y: i32) -> Result<(), InputError>;
}

/// Time source, so tests can record instead of waiting.
pub trait Clock {
    fn sleep(&mut self, d: Duration);
}

/// The real clock.
pub struct RealClock;

impl Clock for RealClock {
    fn sleep(&mut self, d: Duration) {
        if !d.is_zero() {
            std::thread::sleep(d);
        }
    }
}

/// Whether the runner may take the next step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permit {
    Run,
    Stop,
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stopped { passes: u32 },
    Finished { passes: u32 },
    Failed(String),
}

/// The pause/stop boundary the runner consults between steps.
///
/// `&self` because the real implementation is shared with the UI thread through
/// a mutex.
pub trait Gate {
    /// Called before each step. May block while paused; returns `Stop` to unwind.
    fn permit(&self) -> Permit;
    /// Record the step about to run (or `None` once idle).
    fn set_step(&self, index: Option<usize>);
    /// Record that a full pass completed.
    fn on_pass(&self, passes: u32);
    /// Sleep between passes, returning early on a stop request.
    fn delay(&self, d: Duration) -> Permit;
    /// Record the final mode once the run ends.
    fn finish(&self, outcome: &Outcome);
}

/// Tracks what is currently held down, so it can always be released.
#[derive(Default)]
struct Held {
    keys: Vec<Key>,
    buttons: Vec<MouseButton>,
}

fn execute<S: Sink, C: Clock>(step: &Step, sink: &mut S, clock: &mut C, held: &mut Held) -> Result<(), InputError> {
    match step {
        Step::Key { key, hold_ms } => {
            sink.key_down(*key)?;
            held.keys.push(*key);
            clock.sleep(Duration::from_millis(*hold_ms));
            sink.key_up(*key)?;
            held.keys.pop();
            Ok(())
        }
        Step::Click { button, at, hold_ms } => {
            if let ClickTarget::At(x, y) = at {
                sink.move_pointer(*x, *y)?;
            }
            sink.button_down(*button)?;
            held.buttons.push(*button);
            clock.sleep(Duration::from_millis(*hold_ms));
            sink.button_up(*button)?;
            held.buttons.pop();
            Ok(())
        }
        Step::MovePointer { x, y } => sink.move_pointer(*x, *y),
        Step::Delay { ms } => {
            clock.sleep(Duration::from_millis(*ms));
            Ok(())
        }
    }
}

/// Release anything still held after an error or a stop. Best effort: a release
/// that itself fails must not turn into a panic or hide the original outcome.
fn release_all<S: Sink>(held: &mut Held, sink: &mut S) {
    for button in held.buttons.drain(..) {
        let _ = sink.button_up(button);
    }
    for key in held.keys.drain(..) {
        let _ = sink.key_up(key);
    }
}

/// Run one macro: stopped, finished its repeat count, or failed.
pub fn run_macro<G: Gate + ?Sized, S: Sink, C: Clock>(macro_: &Macro, gate: &G, sink: &mut S, clock: &mut C) -> Outcome {
    let mut held = Held::default();
    let mut passes: u32 = 0;

    'run: loop {
        for (index, step) in macro_.steps.iter().enumerate() {
            if gate.permit() == Permit::Stop {
                break 'run;
            }
            gate.set_step(Some(index));
            if let Err(error) = execute(step, sink, clock, &mut held) {
                release_all(&mut held, sink);
                let outcome = Outcome::Failed(error.0);
                gate.finish(&outcome);
                return outcome;
            }
        }

        passes = passes.saturating_add(1);
        gate.on_pass(passes);
        gate.set_step(None);

        if let Repeat::Times(limit) = macro_.repeat {
            if passes >= limit {
                let outcome = Outcome::Finished { passes };
                gate.finish(&outcome);
                return outcome;
            }
        }

        if gate.delay(Duration::from_millis(macro_.loop_delay_ms)) == Permit::Stop {
            break 'run;
        }
    }

    release_all(&mut held, sink);
    let outcome = Outcome::Stopped { passes };
    gate.finish(&outcome);
    outcome
}

/// What the UI reads to draw the HUD.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Idle,
    Running,
    Paused,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub mode: Mode,
    pub step: Option<usize>,
    pub passes: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Run,
    Pause,
    Stop,
}

struct Inner {
    mode: Mode,
    step: Option<usize>,
    passes: u32,
    request: Request,
}

/// Called whenever the visible state changes, so the HUD can repaint. A plain
/// closure so the engine never depends on egui.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// Shared pause/stop control between the HUD thread and a run.
pub struct Control {
    inner: Mutex<Inner>,
    cv: Condvar,
    notify: Notify,
}

impl Control {
    pub fn new(notify: Notify) -> Self {
        Self { inner: Mutex::new(Inner { mode: Mode::Idle, step: None, passes: 0, request: Request::Run }), cv: Condvar::new(), notify }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn snapshot(&self) -> Snapshot {
        let inner = self.lock();
        Snapshot { mode: inner.mode.clone(), step: inner.step, passes: inner.passes }
    }

    /// The current mode, for tests that assert on transitions.
    #[cfg(test)]
    pub fn mode(&self) -> Mode {
        self.lock().mode.clone()
    }

    /// Begin running a run that was just spawned.
    pub fn begin(&self) {
        {
            let mut inner = self.lock();
            inner.mode = Mode::Running;
            inner.step = None;
            inner.passes = 0;
            inner.request = Request::Run;
        }
        (self.notify)();
    }

    pub fn pause(&self) {
        let changed = {
            let mut inner = self.lock();
            if inner.mode == Mode::Running {
                inner.mode = Mode::Paused;
                inner.request = Request::Pause;
                true
            } else {
                false
            }
        };
        if changed {
            (self.notify)();
        }
    }

    pub fn resume(&self) {
        let changed = {
            let mut inner = self.lock();
            if inner.mode == Mode::Paused {
                inner.mode = Mode::Running;
                inner.request = Request::Run;
                true
            } else {
                false
            }
        };
        if changed {
            self.cv.notify_all();
            (self.notify)();
        }
    }

    pub fn stop(&self) {
        self.lock().request = Request::Stop;
        self.cv.notify_all();
        (self.notify)();
    }

    fn fail(&self, message: String) {
        {
            let mut inner = self.lock();
            inner.mode = Mode::Failed(message);
            inner.step = None;
            inner.request = Request::Stop;
        }
        self.cv.notify_all();
        (self.notify)();
    }
}

impl Gate for Control {
    fn permit(&self) -> Permit {
        let mut inner = self.lock();
        loop {
            match inner.request {
                Request::Stop => {
                    inner.mode = Mode::Idle;
                    inner.step = None;
                    drop(inner);
                    (self.notify)();
                    return Permit::Stop;
                }
                Request::Run => {
                    let changed = inner.mode != Mode::Running;
                    if changed {
                        inner.mode = Mode::Running;
                    }
                    drop(inner);
                    if changed {
                        (self.notify)();
                    }
                    return Permit::Run;
                }
                Request::Pause => {
                    if inner.mode != Mode::Paused {
                        inner.mode = Mode::Paused;
                        drop(inner);
                        (self.notify)();
                        inner = self.lock();
                        continue;
                    }
                    inner = self.cv.wait(inner).unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            }
        }
    }

    fn set_step(&self, index: Option<usize>) {
        let changed = {
            let mut inner = self.lock();
            if inner.step != index {
                inner.step = index;
                true
            } else {
                false
            }
        };
        if changed {
            (self.notify)();
        }
    }

    fn on_pass(&self, passes: u32) {
        self.lock().passes = passes;
        (self.notify)();
    }

    fn delay(&self, d: Duration) -> Permit {
        let deadline = Instant::now() + d;
        loop {
            if self.lock().request == Request::Stop {
                return Permit::Stop;
            }
            let now = Instant::now();
            if now >= deadline {
                return Permit::Run;
            }
            std::thread::sleep((deadline - now).min(Duration::from_millis(10)));
        }
    }

    fn finish(&self, outcome: &Outcome) {
        {
            let mut inner = self.lock();
            inner.step = None;
            inner.mode = match outcome {
                Outcome::Failed(message) => Mode::Failed(message.clone()),
                Outcome::Stopped { .. } | Outcome::Finished { .. } => Mode::Idle,
            };
        }
        (self.notify)();
    }
}

/// Spawn a thread that builds the real input backend and runs `macro_` under
/// `control`. Returns immediately; failures surface through the mode.
pub fn spawn_run(control: Arc<Control>, macro_: Macro) {
    let moved = Arc::clone(&control);
    let spawned = std::thread::Builder::new().name("autoclick-runner".to_string()).spawn(move || {
        moved.begin();
        let mut sink = match EnigoSink::new() {
            Ok(sink) => sink,
            Err(error) => {
                moved.fail(format!("input backend: {error}"));
                return;
            }
        };
        let mut clock = RealClock;
        run_macro(&macro_, moved.as_ref(), &mut sink, &mut clock);
    });
    if let Err(error) = spawned {
        control.fail(format!("spawn runner: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Records every callback in order.
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Event {
        Down(Key),
        Up(Key),
        ButtonDown(MouseButton),
        ButtonUp(MouseButton),
        Step(Option<usize>),
        Pass(u32),
    }

    #[derive(Default)]
    struct Recorder {
        events: Rc<RefCell<Vec<Event>>>,
        fail_up_once: Rc<RefCell<Option<Key>>>,
    }

    impl Recorder {
        fn events(&self) -> Vec<Event> {
            self.events.borrow().clone()
        }
        fn push(&self, event: Event) {
            self.events.borrow_mut().push(event);
        }
    }

    impl Sink for Recorder {
        fn key_down(&mut self, key: Key) -> Result<(), InputError> {
            self.push(Event::Down(key));
            Ok(())
        }
        fn key_up(&mut self, key: Key) -> Result<(), InputError> {
            if *self.fail_up_once.borrow() == Some(key) {
                *self.fail_up_once.borrow_mut() = None;
                return Err(InputError("injected".to_string()));
            }
            self.push(Event::Up(key));
            Ok(())
        }
        fn button_down(&mut self, button: MouseButton) -> Result<(), InputError> {
            self.push(Event::ButtonDown(button));
            Ok(())
        }
        fn button_up(&mut self, button: MouseButton) -> Result<(), InputError> {
            self.push(Event::ButtonUp(button));
            Ok(())
        }
        fn move_pointer(&mut self, _x: i32, _y: i32) -> Result<(), InputError> {
            Ok(())
        }
    }

    struct RecordingClock {
        sleeps: Rc<RefCell<Vec<u64>>>,
    }

    impl RecordingClock {
        fn new(sleeps: Rc<RefCell<Vec<u64>>>) -> Self {
            Self { sleeps }
        }
    }

    impl Clock for RecordingClock {
        fn sleep(&mut self, d: Duration) {
            self.sleeps.borrow_mut().push(d.as_millis() as u64);
        }
    }

    /// Stops before the step at boundary `stop_at` (counted across the run), and
    /// logs its callbacks into the same event list as the sink.
    struct ScriptedGate {
        boundaries: std::cell::Cell<usize>,
        stop_at: usize,
        events: Rc<RefCell<Vec<Event>>>,
    }

    impl ScriptedGate {
        fn new(stop_at: usize, events: Rc<RefCell<Vec<Event>>>) -> Self {
            Self { boundaries: std::cell::Cell::new(0), stop_at, events }
        }
    }

    impl Gate for ScriptedGate {
        fn permit(&self) -> Permit {
            let seen = self.boundaries.get();
            if seen >= self.stop_at {
                return Permit::Stop;
            }
            self.boundaries.set(seen + 1);
            Permit::Run
        }
        fn set_step(&self, index: Option<usize>) {
            self.events.borrow_mut().push(Event::Step(index));
        }
        fn on_pass(&self, passes: u32) {
            self.events.borrow_mut().push(Event::Pass(passes));
        }
        fn delay(&self, d: Duration) -> Permit {
            if self.stop_at <= self.boundaries.get() {
                return Permit::Stop;
            }
            let _ = d;
            Permit::Run
        }
        fn finish(&self, _outcome: &Outcome) {}
    }

    #[test]
    fn the_default_macro_emits_the_requested_sequence_then_loop_delay() {
        let mut sink = Recorder::default();
        let sleeps = Rc::new(RefCell::new(Vec::new()));
        let mut clock = RecordingClock::new(Rc::clone(&sleeps));
        let gate = ScriptedGate::new(4, Rc::clone(&sink.events));
        let outcome = run_macro(&Macro::default(), &gate, &mut sink, &mut clock);

        assert_eq!(
            sink.events(),
            vec![
                Event::Step(Some(0)),
                Event::Down(Key::Space),
                Event::Up(Key::Space),
                Event::Step(Some(1)),
                Event::Down(Key::Char('f')),
                Event::Up(Key::Char('f')),
                Event::Step(Some(2)),
                Event::Down(Key::Char('1')),
                Event::Up(Key::Char('1')),
                Event::Step(Some(3)),
                Event::ButtonDown(MouseButton::Left),
                Event::ButtonUp(MouseButton::Left),
                Event::Pass(1),
                Event::Step(None),
            ]
        );
        // Three key holds (20 ms each) and one click hold (40 ms). The 50 ms
        // loop delay is the gate's `delay()`, which blocks interruptibly rather
        // than going through the clock.
        assert_eq!(*sleeps.borrow(), vec![20, 20, 20, 40]);
        assert_eq!(outcome, Outcome::Stopped { passes: 1 });
    }

    #[test]
    fn a_stop_at_any_boundary_never_leaves_input_held() {
        for stop_at in 0..=4 {
            let mut sink = Recorder::default();
            let sleeps = Rc::new(RefCell::new(Vec::new()));
            let mut clock = RecordingClock::new(Rc::clone(&sleeps));
            let gate = ScriptedGate::new(stop_at, Rc::clone(&sink.events));
            run_macro(&Macro::default(), &gate, &mut sink, &mut clock);

            let (mut keys, mut buttons) = (0i32, 0i32);
            for event in sink.events() {
                match event {
                    Event::Down(_) => keys += 1,
                    Event::Up(_) => keys -= 1,
                    Event::ButtonDown(_) => buttons += 1,
                    Event::ButtonUp(_) => buttons -= 1,
                    _ => {}
                }
                assert!(keys >= 0 && buttons >= 0, "release before press at stop_at={stop_at}");
            }
            assert_eq!((keys, buttons), (0, 0), "unreleased input at stop_at={stop_at}");
        }
    }

    #[test]
    fn a_sink_error_releases_everything_and_reports_failure() {
        let mut sink = Recorder::default();
        *sink.fail_up_once.borrow_mut() = Some(Key::Char('f'));
        let sleeps = Rc::new(RefCell::new(Vec::new()));
        let mut clock = RecordingClock::new(Rc::clone(&sleeps));
        let gate = ScriptedGate::new(100, Rc::clone(&sink.events));

        let outcome = run_macro(&Macro::default(), &gate, &mut sink, &mut clock);

        assert_eq!(outcome, Outcome::Failed("injected".to_string()));
        // The injected failure fired once; the best-effort release then ran, so
        // `f` ends released and no key is left down.
        let events = sink.events();
        assert_eq!(events.iter().filter(|e| **e == Event::Up(Key::Char('f'))).count(), 1);
    }

    #[test]
    fn a_times_repeat_stops_after_the_limit() {
        let macro_ = Macro { repeat: Repeat::Times(2), ..Macro::default() };
        let mut sink = Recorder::default();
        let sleeps = Rc::new(RefCell::new(Vec::new()));
        let mut clock = RecordingClock::new(Rc::clone(&sleeps));
        let gate = ScriptedGate::new(1000, Rc::clone(&sink.events));

        let outcome = run_macro(&macro_, &gate, &mut sink, &mut clock);

        assert_eq!(outcome, Outcome::Finished { passes: 2 });
    }

    #[test]
    fn control_transitions_track_the_ui_modes() {
        let control = Control::new(Arc::new(|| {}));
        assert_eq!(control.mode(), Mode::Idle);
        control.begin();
        assert_eq!(control.mode(), Mode::Running);
        control.pause();
        assert_eq!(control.mode(), Mode::Paused);
        control.resume();
        assert_eq!(control.mode(), Mode::Running);
        // A stop is a request: the mode flips to Idle only when the runner's
        // permit() observes it.
        control.stop();
        assert_eq!(control.mode(), Mode::Running);
        assert_eq!(control.permit(), Permit::Stop);
        assert_eq!(control.mode(), Mode::Idle);
    }

    #[test]
    fn pause_blocks_the_runner_mid_run_and_resume_lets_it_finish() {
        let control = Arc::new(Control::new(Arc::new(|| {})));
        control.begin();
        control.pause();

        let worker = {
            let control = Arc::clone(&control);
            std::thread::spawn(move || {
                let mut sink = Recorder::default();
                let sleeps = Rc::new(RefCell::new(Vec::new()));
                let mut clock = RecordingClock::new(Rc::clone(&sleeps));
                run_macro(&Macro::default(), control.as_ref(), &mut sink, &mut clock)
            })
        };

        // The gate is paused, so the runner is parked at the first boundary.
        assert_eq!(control.mode(), Mode::Paused);
        control.resume();
        control.stop();

        let outcome = worker.join().expect("join");
        assert!(matches!(outcome, Outcome::Stopped { .. }), "got {outcome:?}");
        assert_eq!(control.mode(), Mode::Idle);
    }
}
