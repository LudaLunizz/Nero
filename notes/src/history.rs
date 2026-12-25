//! Step back and forward (Ctrl+Z, Ctrl+Shift+Z / Ctrl+Y) through the last states of a
//! note or a board. A step is the state once it has been still for `QUIET`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How many steps back are kept.
pub const STEPS: usize = 100;
/// How long a state must stay unchanged (no mouse button held) to become a step.
const QUIET: Duration = Duration::from_secs(1);

pub struct History<T> {
    /// The last step: what an undo goes back to while edits since are pending.
    base: T,
    /// The state seen last, and since when.
    last: T,
    since: Instant,
    undo: VecDeque<T>,
    redo: Vec<T>,
}

impl<T: Clone + PartialEq> History<T> {
    pub fn new(now: &T) -> Self {
        Self {
            base: now.clone(),
            last: now.clone(),
            since: Instant::now(),
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }

    /// Call each frame with the current state; `hold` (a drag) keeps the step open.
    /// True while a step is pending: the caller repaints so it gets made.
    pub fn track(&mut self, now: &T, hold: bool) -> bool {
        self.track_at(now, hold, Instant::now())
    }

    fn track_at(&mut self, now: &T, hold: bool, t: Instant) -> bool {
        if self.last != *now {
            self.last = now.clone();
            self.since = t;
        }
        if self.last == self.base {
            return false;
        }
        if hold || t.saturating_duration_since(self.since) < QUIET {
            return true;
        }
        self.settle();
        false
    }

    /// A new action begins (call before it changes `now`): what came before is a step.
    pub fn commit(&mut self, now: &T) {
        if self.last != *now {
            self.last = now.clone();
        }
        if self.last != self.base {
            self.settle();
        }
    }

    fn settle(&mut self) {
        let old = std::mem::replace(&mut self.base, self.last.clone());
        self.undo.push_back(old);
        if self.undo.len() > STEPS {
            self.undo.pop_front();
        }
        self.redo.clear();
    }

    /// The state one step back (pending edits count as a step), or None.
    pub fn undo(&mut self, now: &T) -> Option<T> {
        let to = if *now != self.base {
            // a new edit, only not a step yet: it ends the steps forward too
            self.redo.clear();
            self.base.clone()
        } else {
            self.undo.pop_back()?
        };
        self.redo.push(now.clone());
        self.base = to.clone();
        self.last = to.clone();
        Some(to)
    }

    /// The state one step forward, or None (also after new edits).
    pub fn redo(&mut self, now: &T) -> Option<T> {
        if *now != self.base {
            self.redo.clear();
            return None;
        }
        let to = self.redo.pop()?;
        self.undo
            .push_back(std::mem::replace(&mut self.base, to.clone()));
        // (an undone pending edit made the steps one longer)
        if self.undo.len() > STEPS {
            self.undo.pop_front();
        }
        self.last = to.clone();
        Some(to)
    }

    /// Every state held, so what they need is kept (a board's picture files).
    pub fn states(&self) -> impl Iterator<Item = &T> {
        [&self.base, &self.last]
            .into_iter()
            .chain(self.undo.iter())
            .chain(self.redo.iter())
    }
}

/// Whether this frame starts a new action: a paste, cut, drop, click, or a new word
/// (a space or Enter). Each is its own step; typing within a word is one.
pub fn new_action(ctx: &eframe::egui::Context) -> bool {
    use eframe::egui::{Event, Key};
    ctx.input(|i| {
        i.pointer.any_pressed()
            || !i.raw.dropped_files.is_empty()
            || i.events.iter().any(|e| match e {
                Event::Paste(_) | Event::Cut => true,
                Event::Text(t) => t.chars().any(char::is_whitespace),
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    ..
                } => true,
                _ => false,
            })
    })
}

/// Takes a step key pressed this frame: Some(false) back (Ctrl+Z), Some(true) forward
/// (Ctrl+Shift+Z, Ctrl+Y). Taken, so a text field does not also undo.
pub fn take_key(ctx: &eframe::egui::Context) -> Option<bool> {
    use eframe::egui::{Key, Modifiers};
    ctx.input_mut(|i| {
        // Shift+Z first: a Ctrl-only match also takes Ctrl+Shift+Z
        if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
            || i.consume_key(Modifiers::COMMAND, Key::Y)
        {
            Some(true)
        } else if i.consume_key(Modifiers::COMMAND, Key::Z) {
            Some(false)
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(h: &mut History<i32>, v: i32, t: &mut Instant) {
        h.track_at(&v, false, *t);
        *t += QUIET;
        h.track_at(&v, false, *t);
    }

    #[test]
    fn back_and_forward_through_the_steps() {
        let mut t = Instant::now();
        let mut h = History::new(&0);
        let n = STEPS as i32;
        for v in 1..=n + 2 {
            step(&mut h, v, &mut t);
        }
        let mut now = n + 2;
        let mut back = vec![];
        while let Some(v) = h.undo(&now) {
            back.push(v);
            now = v;
        }
        // the oldest went: STEPS steps back
        assert_eq!(back, (2..=n + 1).rev().collect::<Vec<_>>());
        assert_eq!(h.redo(&now), Some(3));
        assert_eq!(h.redo(&3), Some(4));
        // a new edit ends the steps forward
        step(&mut h, 99, &mut t);
        assert_eq!(h.redo(&99), None);
        assert_eq!(h.undo(&99), Some(4));
    }

    #[test]
    fn pending_and_held_edits_are_one_step() {
        let mut t = Instant::now();
        let mut h = History::new(&0);
        assert!(h.track_at(&1, true, t));
        t += QUIET * 3;
        assert!(h.track_at(&2, true, t)); // held: still open
        // undone before it settled: back to where it began, and forward again
        assert_eq!(h.undo(&2), Some(0));
        assert_eq!(h.redo(&0), Some(2));
        assert_eq!(h.undo(&2), Some(0));
        assert_eq!(h.undo(&0), None);
    }

    #[test]
    fn a_pending_edit_ends_the_steps_forward() {
        let mut t = Instant::now();
        let mut h = History::new(&0);
        for v in 1..=3 {
            step(&mut h, v, &mut t);
        }
        assert_eq!(h.undo(&3), Some(2));
        assert_eq!(h.undo(&2), Some(1));
        h.track_at(&50, false, t); // pending
        assert_eq!(h.undo(&50), Some(1));
        assert_eq!(h.redo(&1), Some(50));
        // not 3, which came after the 2 that was undone
        assert_eq!(h.redo(&50), None);
    }

    #[test]
    fn redo_after_undoing_a_pending_edit_keeps_the_limit() {
        let mut t = Instant::now();
        let mut h = History::new(&0);
        let n = STEPS as i32;
        for v in 1..=n {
            step(&mut h, v, &mut t);
        }
        h.track_at(&(n + 1), false, t); // pending
        assert_eq!(h.undo(&(n + 1)), Some(n));
        assert_eq!(h.redo(&n), Some(n + 1));
        assert_eq!(h.undo.len(), STEPS);
        assert!(h.states().count() <= 2 * STEPS + 3);
    }

    #[test]
    fn quick_actions_are_steps_of_their_own() {
        let t = Instant::now();
        let mut h = History::new(&0);
        // ten pastes, no pause between them
        for v in 1..=10 {
            h.commit(&(v - 1));
            h.track_at(&v, false, t);
        }
        let mut now = 10;
        for want in (0..10).rev() {
            now = h.undo(&now).unwrap();
            assert_eq!(now, want);
        }
    }
}
