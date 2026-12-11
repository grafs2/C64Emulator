//! The notice "other disk needed? F6" for games with several disks.
//!
//! There is no reliable way to tell from the screen whether a game is asking
//! for a disk (custom character sets, graphics). Its behavior counts instead:
//! the notice appears when loading has finished, and when the drive does not
//! start after fire/space/enter. If the last disk is already in the drive,
//! the notice stays hidden.

/// How long the notice stays visible (window updates, ~10 s)
const SHOW_FRAMES: u32 = 500;
/// How long to wait for the drive after a key press (~1 s)
const WAIT_FRAMES: u32 = 50;

#[derive(Default)]
pub struct DiskHint {
    frames_left: u32,
    waiting: Option<u32>,
    last_motor: bool,
    last_pressed: bool,
    /// The key press notice was already shown in this loading pause (only once,
    /// so that it does not pop up on every shot during the game)
    press_hint_used: bool,
}

impl DiskHint {
    /// Call once per window update. Returns whether the notice is visible.
    /// `pressed`: fire, space or enter is currently pressed.
    /// `more_disks`: there is another disk after the inserted one.
    pub fn update(&mut self, motor: bool, pressed: bool, more_disks: bool) -> bool {
        let stopped = self.last_motor && !motor;
        let new_press = pressed && !self.last_pressed;
        self.last_motor = motor;
        self.last_pressed = pressed;
        if !more_disks || motor {
            self.dismiss();
            self.press_hint_used = false;
            return false;
        }
        if stopped {
            self.frames_left = SHOW_FRAMES;
        }
        if new_press && self.waiting.is_none() && !self.press_hint_used {
            self.press_hint_used = true;
            self.waiting = Some(WAIT_FRAMES);
        }
        if let Some(w) = &mut self.waiting {
            *w -= 1;
            if *w == 0 {
                // Pressed, but nothing loaded: is the game waiting for a disk?
                self.waiting = None;
                self.frames_left = SHOW_FRAMES;
            }
        }
        self.frames_left = self.frames_left.saturating_sub(1);
        self.frames_left > 0
    }

    /// Hide the notice (e.g. after F6)
    pub fn dismiss(&mut self) {
        self.frames_left = 0;
        self.waiting = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(h: &mut DiskHint, frames: u32, motor: bool, pressed: bool, more: bool) -> bool {
        (0..frames).fold(false, |_, _| h.update(motor, pressed, more))
    }

    #[test]
    fn shows_after_load_and_hides_again() {
        let mut h = DiskHint::default();
        assert!(!run(&mut h, 10, true, false, true), "no notice while loading");
        assert!(h.update(false, false, true), "loading finished");
        assert!(run(&mut h, SHOW_FRAMES - 2, false, false, true));
        assert!(!h.update(false, false, true), "gone again after ~10 s");
    }

    #[test]
    fn shows_when_fire_does_not_start_the_drive() {
        let mut h = DiskHint::default();
        assert!(!run(&mut h, WAIT_FRAMES - 1, false, true, true));
        assert!(h.update(false, true, true));
        // If the drive starts in time, the wait is over
        let mut h = DiskHint::default();
        run(&mut h, 10, false, true, true);
        assert!(h.waiting.is_some());
        assert!(!run(&mut h, 5, true, false, true));
        assert!(h.waiting.is_none());
        // Only once per loading pause: a second shot without loading stays silent
        let mut h = DiskHint::default();
        run(&mut h, WAIT_FRAMES + 1, false, true, true);
        run(&mut h, SHOW_FRAMES, false, false, true);
        assert!(!run(&mut h, WAIT_FRAMES + 5, false, true, true));
    }

    #[test]
    fn never_shows_with_last_disk_and_hides_on_dismiss() {
        let mut h = DiskHint::default();
        run(&mut h, 5, true, false, false);
        assert!(!run(&mut h, WAIT_FRAMES + 5, false, true, false));
        let mut h = DiskHint::default();
        run(&mut h, 5, true, false, true);
        assert!(h.update(false, false, true));
        h.dismiss();
        assert!(!h.update(false, false, true));
    }
}
