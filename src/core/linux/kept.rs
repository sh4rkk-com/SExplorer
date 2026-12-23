/* Answers that the window asks for in every frame but that take a disk, or another computer,
to find out. A thread finds them; the window gets the last one it found. A drive that no
longer answers so keeps a thread waiting and never the window. */

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/* How long the window waits where it has nothing to show yet, or only what is wrong. */
const PATIENCE: Duration = Duration::from_millis(250);

pub struct Kept<T: 'static> {
    state: Mutex<State<T>>,
    found: Condvar,
    fresh: Duration,
    find: fn() -> T,
}

struct State<T> {
    last: Option<T>,
    found_at: Option<Instant>,
    /* The look at the disk that is under way, if any, and the number of the next one. */
    looking: Option<u64>,
    next: u64,
    /* The last answer is known to be wrong. */
    wrong: bool,
}

impl<T: Clone + Default + PartialEq + Send> Kept<T> {
    pub const fn new(fresh: Duration, find: fn() -> T) -> Self {
        Self {
            state: Mutex::new(State {
                last: None,
                found_at: None,
                looking: None,
                next: 0,
                wrong: false,
            }),
            found: Condvar::new(),
            fresh,
            find,
        }
    }

    pub fn get(&'static self, changed: impl FnOnce() + Send + 'static) -> T {
        let Ok(mut state) = self.state.lock() else {
            return T::default();
        };
        let is_fresh = state.found_at.is_some_and(|at| at.elapsed() < self.fresh);
        if !is_fresh && state.looking.is_none() {
            self.look(&mut state, changed);
        }
        if state.last.is_none() || state.wrong {
            state = match self.wait(state) {
                Some(state) => state,
                None => return T::default(),
            };
            /* Waited for once; from here on the thread tells when it is done. */
            state.wrong = false;
            if state.last.is_none() {
                state.last = Some(T::default());
            }
        }
        state.last.clone().unwrap_or_default()
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State<T>>) -> Option<MutexGuard<'a, State<T>>> {
        self.found
            .wait_timeout_while(state, PATIENCE, |state| state.looking.is_some())
            .ok()
            .map(|(state, _)| state)
    }

    fn look(&'static self, state: &mut State<T>, changed: impl FnOnce() + Send + 'static) {
        let number = state.next;
        state.next += 1;
        state.looking = Some(number);
        std::thread::spawn(move || {
            let answer = (self.find)();
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            /* Something changed since; another look is under way or will be. */
            if state.looking != Some(number) {
                return;
            }
            state.looking = None;
            state.found_at = Some(Instant::now());
            state.wrong = false;
            let differs = state.last.as_ref() != Some(&answer);
            state.last = Some(answer);
            drop(state);
            self.found.notify_all();
            if differs {
                changed();
            }
        });
    }

    /* The answer has changed: the next one who asks waits a moment for the new one. */
    pub fn expire(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.found_at = None;
            state.looking = None;
            state.wrong = true;
        }
    }

    /* The last answer as it is, without ever looking or waiting. */
    pub fn peek<R>(&self, read: impl FnOnce(&T) -> R) -> Option<R> {
        self.state.lock().ok()?.last.as_ref().map(read)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/linux_kept.rs"]
mod tests;
