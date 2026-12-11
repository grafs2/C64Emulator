//! Starts an inserted disk automatically: waits for "READY.",
//! types LOAD"*",8,1 and, after loading, RUN (if the program does not
//! start by itself).
//!
//! The commands go into the KERNAL keyboard buffer ($0277, length in $C6).
//! The buffer only holds 10 characters, hence the BASIC abbreviation
//! L + Shift-O for LOAD.

use crate::c64::C64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    WaitReady,
    Loading,
    Done,
}

pub struct Autostart {
    stage: Stage,
    frames: u32,
}

/// L, Shift-O, "*",8,1 RETURN
const LOAD_CMD: &[u8] = &[0x4C, 0xCF, 0x22, 0x2A, 0x22, 0x2C, 0x38, 0x2C, 0x31, 0x0D];
const RUN_CMD: &[u8] = b"RUN\r";
/// Give up after this many frames without success (60 s)
const TIMEOUT_FRAMES: u32 = 50 * 60;

impl Default for Autostart {
    fn default() -> Self {
        Autostart { stage: Stage::WaitReady, frames: 0 }
    }
}

impl Autostart {
    pub fn done(&self) -> bool {
        self.stage == Stage::Done
    }

    /// Call once per frame.
    pub fn frame(&mut self, c64: &mut C64) {
        if self.done() {
            return;
        }
        self.frames += 1;
        if self.frames > TIMEOUT_FRAMES {
            self.stage = Stage::Done;
            return;
        }
        let text = c64.screen_text();
        let last_line = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        match self.stage {
            Stage::WaitReady if last_line == "READY." => {
                type_keys(c64, LOAD_CMD);
                self.stage = Stage::Loading;
            }
            // Finished loading and back in BASIC: start the program
            Stage::Loading if text.contains("LOADING") && last_line == "READY." => {
                type_keys(c64, RUN_CMD);
                self.stage = Stage::Done;
            }
            _ => {}
        }
    }
}

fn type_keys(c64: &mut C64, keys: &[u8]) {
    let ram = &mut c64.bus.ram;
    ram[0x0277..0x0277 + keys.len()].copy_from_slice(keys);
    ram[0xC6] = keys.len() as u8;
}
