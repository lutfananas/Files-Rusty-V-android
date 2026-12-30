//! Decides how to get the screen back to its fastest while the camera runs. Android, and some
//! makers more so, slow the screen for an app that films. On the phone this was made for, asking
//! the window for the rate helps, but only if the asking comes after the slowing down: the same
//! wish, already there before, is not looked at again. So it is asked anew each time, a little
//! different from the time before.

/// 0 is the plain wish for a display mode that every start makes.
pub const ROOT: u8 = 4;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Do {
    /// Ask the window: 1 for a mode with least and most rate, 2 only for those two, 3 only for a
    /// rate. The number is another one each time.
    Ask(u8, u32),
    /// Hold it as root from now on. True if that never worked before, so that the owner is told.
    Root(bool),
    /// It is held as root and got slow all the same: hold it again.
    Again(u32),
    /// This way holds: worth keeping.
    Keep(u8),
}
pub struct Hold {
    way: u8,
    kept: u8,
    /// Attempts since the screen was last fast for good.
    tried: u32,
    count: u32,
    /// The screen has been fast before: only then is slow the doing of the system, not a setting
    /// of the owner.
    quick: bool,
    /// The state being judged, and since when it holds.
    state: (bool, bool),
    since: f64,
    root: bool,
    refused: bool,
    /// When the window was asked lately.
    asked: [f64; 3],
    /// The owner is known to give root.
    pub trusted: bool,
}
impl Hold {
    pub fn new(kept: u8) -> Self {
        Hold { way: 0, kept, tried: 0, count: 0, quick: false, state: (false, false), since: 0.0, root: false, refused: false, asked: [f64::MIN; 3], trusted: false }
    }
    /// To be asked with every picture drawn, at `t` seconds. `on` while the camera gives pictures.
    pub fn step(&mut self, t: f64, on: bool, fast: bool) -> Option<Do> {
        self.quick |= fast;
        if self.state != (on, fast) {
            (self.state, self.since) = ((on, fast), t);
        }
        let held = t - self.since;
        if !on || !self.quick {
            return None;
        }
        if fast {
            if held < 1.5 {
                return None;
            }
            self.tried = 0;
            // 0: it was fast without asking, which says nothing about the ways.
            if self.way != 0 && self.way != self.kept {
                self.kept = self.way;
                return Some(Do::Keep(self.way));
            }
            return None;
        }
        let patience = match self.tried {
            0 => 0.2,
            1..5 => 0.6,
            _ if self.root => 0.6,
            _ => 5.0,
        };
        if held < patience {
            return None;
        }
        (self.since, self.tried, self.count) = (t, self.tried + 1, self.count + 1);
        if self.root {
            return Some(Do::Again(self.tried));
        }
        // Where root was what helped before, the others are not tried at length.
        let ways: &[u8] = if self.kept == ROOT { &[1, 1, ROOT] } else { &[1, 1, 2, 3, ROOT] };
        let way = ways.get(self.tried as usize - 1).copied().filter(|w| *w != ROOT || !self.refused).unwrap_or(1);
        // The system slows it over and over: asking helps each time, but each time is seen.
        let often = self.trusted && !self.refused && t - self.asked[0] < 25.0;
        self.asked = [self.asked[1], self.asked[2], t];
        let way = if often { ROOT } else { way };
        self.way = way;
        if way == ROOT {
            self.root = true;
            return Some(Do::Root(self.kept != ROOT));
        }
        Some(Do::Ask(way, self.count))
    }
    /// No root, or it does not help.
    pub fn refuse(&mut self) {
        (self.root, self.refused, self.way) = (false, true, 1);
    }
    /// The app goes to the back.
    pub fn rest(&mut self) {
        (self.root, self.state, self.tried) = (false, (false, false), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Runs for some seconds at 60 calls a second; `rate` says how fast the screen is, given what
    /// was done last.
    fn run(h: &mut Hold, from: f64, secs: f64, mut fast: impl FnMut(f64, &[Do]) -> bool) -> Vec<Do> {
        let mut all = vec![];
        for i in 0..(secs * 60.0) as i32 {
            let t = from + i as f64 / 60.0;
            let f = fast(t, &all);
            all.extend(h.step(t, true, f));
        }
        all
    }
    #[test]
    fn asks_again_every_time_it_gets_slow() {
        let mut h = Hold::new(0);
        // Slowed at 1 s and at 5 s; an answer to asking comes at once.
        let mut slow_from = vec![1.0, 5.0];
        let mut seen = 0;
        let mut slow = false;
        let all = run(&mut h, 0.0, 9.0, |t, a| {
            if slow_from.first().is_some_and(|s| t >= *s) {
                slow_from.remove(0);
                slow = true;
            }
            if a.iter().filter(|d| matches!(d, Do::Ask(1, _))).count() > seen {
                seen += 1;
                slow = false;
            }
            !slow
        });
        assert_eq!(all, [Do::Ask(1, 1), Do::Keep(1), Do::Ask(1, 2)]);
    }
    #[test]
    fn root_comes_last_and_holds_again_at_once() {
        let mut h = Hold::new(0);
        run(&mut h, 0.0, 1.0, |_, _| true);
        let all = run(&mut h, 1.0, 3.0, |_, a| a.contains(&Do::Root(true)));
        assert_eq!(all, [Do::Ask(1, 1), Do::Ask(1, 2), Do::Ask(2, 3), Do::Ask(3, 4), Do::Root(true)]);
        assert_eq!(run(&mut h, 4.0, 2.0, |_, _| true), [Do::Keep(ROOT)]);
        assert_eq!(run(&mut h, 6.0, 0.5, |_, _| false), [Do::Again(1)]);
        // The next start gets there sooner, and says nothing.
        let mut h = Hold::new(ROOT);
        run(&mut h, 0.0, 1.0, |_, _| true);
        assert_eq!(run(&mut h, 1.0, 1.6, |_, _| false), [Do::Ask(1, 1), Do::Ask(1, 2), Do::Root(false)]);
    }
    #[test]
    fn slowed_over_and_over_root_holds_it() {
        for trusted in [false, true] {
            let mut h = Hold::new(1);
            h.trusted = trusted;
            // Slow for a moment every three seconds.
            let all = run(&mut h, 0.0, 15.0, |t, _| !(2.7..3.0).contains(&(t % 3.0)));
            assert_eq!(all[..3], [Do::Ask(1, 1), Do::Ask(1, 2), Do::Ask(1, 3)]);
            assert_eq!(all[3], if trusted { Do::Root(true) } else { Do::Ask(1, 4) });
        }
    }
    #[test]
    fn without_root_it_goes_on_asking_now_and_then() {
        let mut h = Hold::new(0);
        run(&mut h, 0.0, 1.0, |_, _| true);
        run(&mut h, 1.0, 3.0, |_, _| false);
        h.refuse();
        let all = run(&mut h, 4.0, 11.0, |_, _| false);
        assert!((1..=3).contains(&all.len()) && all.iter().all(|d| matches!(d, Do::Ask(1, _))), "{all:?}");
    }
    #[test]
    fn a_slow_screen_that_never_was_fast_is_left_alone() {
        assert_eq!(run(&mut Hold::new(1), 0.0, 5.0, |_, _| false), []);
        // Nor is one touched while the camera rests.
        let mut h = Hold::new(1);
        run(&mut h, 0.0, 1.0, |_, _| true);
        assert!((0..300).all(|i| h.step(1.0 + i as f64 / 60.0, false, false).is_none()));
    }
}
