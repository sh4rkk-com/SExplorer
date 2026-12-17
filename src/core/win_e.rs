/* Decides which E presses are Win+E. */

/* Win+E, seen before Windows handles it. Windows may answer it with a File Explorer window it
keeps loaded and then never reads the command set for it. Windows can skip a hook that is
slow to answer, so a missed release must not block the next press: a held key repeats at
least once a second, and a longer silence means it was let go. */
#[derive(Debug, Default)]
pub struct WinE {
    last_press: Option<u32>,
}

const LONGEST_REPEAT_MS: u32 = 1100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyVerdict {
    Pass,
    Swallow,
    Open,
}

impl WinE {
    /* `wanted`: Win is the only modifier held and SExplorer is the default. */
    pub fn e_pressed(&mut self, time_ms: u32, wanted: impl FnOnce() -> bool) -> KeyVerdict {
        let held = self
            .last_press
            .is_some_and(|last| time_ms.wrapping_sub(last) < LONGEST_REPEAT_MS);
        self.last_press = None;
        if !held && !wanted() {
            return KeyVerdict::Pass;
        }
        self.last_press = Some(time_ms);
        if held {
            KeyVerdict::Swallow
        } else {
            KeyVerdict::Open
        }
    }

    pub fn e_released(&mut self) -> KeyVerdict {
        if self.last_press.take().is_some() {
            KeyVerdict::Swallow
        } else {
            KeyVerdict::Pass
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/win_e.rs"]
mod tests;
