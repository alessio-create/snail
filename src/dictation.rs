//! When a dictation starts, ends or is thrown away. Pure: it is told the time and what happened, and says what to do.

use crate::hotkey::Press;
use crate::store::Mode;
use std::time::Duration;

/// Held for less than this, a key was brushed, not used.
const BRUSH: Duration = Duration::from_millis(350);
pub const LONGEST: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    /// `by_hold`: letting the key go ends it.
    Listening { since: Duration, by_hold: bool },
    /// Writing down, then typing.
    Working,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Key(Press),
    /// Some time has passed.
    Tick,
    /// The work is over, well or badly.
    Done,
    /// The owner changed their mind while speaking.
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Listen,
    WriteDown,
    Discard,
    SayBusy,
}

pub struct Dictation {
    mode: Mode,
    state: State,
}

impl Dictation {
    pub fn new(mode: Mode) -> Self {
        Dictation { mode, state: State::Idle }
    }

    pub fn listening(&self) -> bool {
        matches!(self.state, State::Listening { .. })
    }

    pub fn idle(&self) -> bool {
        self.state == State::Idle
    }

    pub fn step(&mut self, event: Event, now: Duration) -> Option<Do> {
        let (state, action) = match (self.state, event) {
            (State::Idle, Event::Key(press @ (Press::Down | Press::Tap))) => {
                let by_hold = press == Press::Down && self.mode == Mode::Hold;
                (State::Listening { since: now, by_hold }, Do::Listen)
            }
            (State::Listening { by_hold: false, .. }, Event::Key(Press::Down | Press::Tap)) => (State::Working, Do::WriteDown),
            (State::Listening { by_hold: true, since }, Event::Key(Press::Up)) if now - since < BRUSH => (State::Idle, Do::Discard),
            (State::Listening { by_hold: true, .. }, Event::Key(Press::Up)) => (State::Working, Do::WriteDown),
            (State::Listening { since, .. }, Event::Tick) if now - since >= LONGEST => (State::Working, Do::WriteDown),
            (State::Listening { .. }, Event::Cancel) => (State::Idle, Do::Discard),
            (State::Working, Event::Key(Press::Down | Press::Tap)) => (State::Working, Do::SayBusy),
            (_, Event::Done) => {
                self.state = State::Idle;
                return None;
            }
            _ => return None,
        };
        self.state = state;
        Some(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Event::*;
    use Press::*;

    fn play(mode: Mode, events: &[(u64, Event)]) -> Vec<Option<Do>> {
        let mut d = Dictation::new(mode);
        events.iter().map(|&(ms, e)| d.step(e, Duration::from_millis(ms))).collect()
    }

    #[test]
    fn toggle_ignores_the_release_and_holds_off_while_working() {
        let events = [(0, Key(Down)), (90, Key(Up)), (5000, Key(Down)), (5100, Key(Up)), (5200, Key(Tap)), (5900, Done), (6000, Key(Tap))];
        assert_eq!(play(Mode::Toggle, &events), [Some(Do::Listen), None, Some(Do::WriteDown), None, Some(Do::SayBusy), None, Some(Do::Listen)]);
    }

    #[test]
    fn hold_ends_on_release_and_forgets_a_brushed_key() {
        let events = [(0, Key(Down)), (200, Key(Up)), (1000, Key(Down)), (1350, Key(Up))];
        assert_eq!(play(Mode::Hold, &events), [Some(Do::Listen), Some(Do::Discard), Some(Do::Listen), Some(Do::WriteDown)]);
        // Ctrl+Win cannot be held: it starts and stops in either mode.
        assert_eq!(play(Mode::Hold, &[(0, Key(Tap)), (100, Key(Tap))]), [Some(Do::Listen), Some(Do::WriteDown)]);
    }

    #[test]
    fn stops_by_itself_after_ten_minutes_and_recovers_from_a_microphone_that_would_not_open() {
        assert_eq!(play(Mode::Toggle, &[(0, Tick), (0, Key(Down)), (599_999, Tick), (600_000, Tick)]), [None, Some(Do::Listen), None, Some(Do::WriteDown)]);
        assert_eq!(play(Mode::Toggle, &[(0, Key(Down)), (50, Done), (99, Key(Down))]), [Some(Do::Listen), None, Some(Do::Listen)]);
    }

    #[test]
    fn cancel_throws_away_what_is_being_said_and_nothing_else() {
        let events = [(0, Cancel), (10, Key(Tap)), (900, Cancel), (1000, Key(Tap)), (2000, Key(Tap)), (2100, Cancel), (2200, Key(Tap)), (3000, Done), (3100, Key(Tap))];
        let expected = [None, Some(Do::Listen), Some(Do::Discard), Some(Do::Listen), Some(Do::WriteDown), None, Some(Do::SayBusy), None, Some(Do::Listen)];
        assert_eq!(play(Mode::Toggle, &events), expected);
    }
}
