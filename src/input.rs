//! Keyboard matrix and joysticks.
//!
//! The C64 keyboard is an 8x8 matrix: CIA1 port A ($DC00) selects the columns
//! (active low), port B ($DC01) reads the rows. The joysticks share the same
//! lines: joystick 2 on port A, joystick 1 on port B.
//! Paddles return a value 0–255, which the SID measures via $D419/$D41A;
//! CIA1 selects which pair of paddles it sees with port A bits 6/7.
//! The paddle buttons are on the left/right joystick lines.

/// A C64 key with its position (column = port A bit, row = port B bit).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct C64Key {
    pub col: u8,
    pub row: u8,
}

const fn key(col: u8, row: u8) -> C64Key {
    C64Key { col, row }
}

#[rustfmt::skip]
pub mod keys {
    use super::{key, C64Key};
    pub const DEL: C64Key = key(0, 0);    pub const RETURN: C64Key = key(0, 1);
    pub const CRSR_RIGHT: C64Key = key(0, 2); pub const F7: C64Key = key(0, 3);
    pub const F1: C64Key = key(0, 4);     pub const F3: C64Key = key(0, 5);
    pub const F5: C64Key = key(0, 6);     pub const CRSR_DOWN: C64Key = key(0, 7);

    pub const K3: C64Key = key(1, 0); pub const W: C64Key = key(1, 1); pub const A: C64Key = key(1, 2);
    pub const K4: C64Key = key(1, 3); pub const Z: C64Key = key(1, 4); pub const S: C64Key = key(1, 5);
    pub const E: C64Key = key(1, 6);  pub const LSHIFT: C64Key = key(1, 7);

    pub const K5: C64Key = key(2, 0); pub const R: C64Key = key(2, 1); pub const D: C64Key = key(2, 2);
    pub const K6: C64Key = key(2, 3); pub const C: C64Key = key(2, 4); pub const F: C64Key = key(2, 5);
    pub const T: C64Key = key(2, 6);  pub const X: C64Key = key(2, 7);

    pub const K7: C64Key = key(3, 0); pub const Y: C64Key = key(3, 1); pub const G: C64Key = key(3, 2);
    pub const K8: C64Key = key(3, 3); pub const B: C64Key = key(3, 4); pub const H: C64Key = key(3, 5);
    pub const U: C64Key = key(3, 6);  pub const V: C64Key = key(3, 7);

    pub const K9: C64Key = key(4, 0); pub const I: C64Key = key(4, 1); pub const J: C64Key = key(4, 2);
    pub const K0: C64Key = key(4, 3); pub const M: C64Key = key(4, 4); pub const K: C64Key = key(4, 5);
    pub const O: C64Key = key(4, 6);  pub const N: C64Key = key(4, 7);

    pub const PLUS: C64Key = key(5, 0);   pub const P: C64Key = key(5, 1);
    pub const L: C64Key = key(5, 2);      pub const MINUS: C64Key = key(5, 3);
    pub const PERIOD: C64Key = key(5, 4); pub const COLON: C64Key = key(5, 5);
    pub const AT: C64Key = key(5, 6);     pub const COMMA: C64Key = key(5, 7);

    pub const POUND: C64Key = key(6, 0);  pub const ASTERISK: C64Key = key(6, 1);
    pub const SEMICOLON: C64Key = key(6, 2); pub const HOME: C64Key = key(6, 3);
    pub const RSHIFT: C64Key = key(6, 4); pub const EQUALS: C64Key = key(6, 5);
    pub const ARROW_UP: C64Key = key(6, 6); pub const SLASH: C64Key = key(6, 7);

    pub const K1: C64Key = key(7, 0);     pub const ARROW_LEFT: C64Key = key(7, 1);
    pub const CTRL: C64Key = key(7, 2);   pub const K2: C64Key = key(7, 3);
    pub const SPACE: C64Key = key(7, 4);  pub const COMMODORE: C64Key = key(7, 5);
    pub const Q: C64Key = key(7, 6);      pub const RUN_STOP: C64Key = key(7, 7);
}

// Joystick bits (1 = pressed; they appear active low on the port)
pub const JOY_UP: u8 = 0x01;
pub const JOY_DOWN: u8 = 0x02;
pub const JOY_LEFT: u8 = 0x04;
pub const JOY_RIGHT: u8 = 0x08;
pub const JOY_FIRE: u8 = 0x10;

/// Button of the first and second paddle of a port
pub const PADDLE_FIRE_X: u8 = JOY_LEFT;
pub const PADDLE_FIRE_Y: u8 = JOY_RIGHT;

/// Value of a paddle that is not connected
pub const PADDLE_NONE: u8 = 0xFF;

pub struct Input {
    /// One bit per pressed row for each column
    matrix: [u8; 8],
    pub joy1: u8,
    pub joy2: u8,
    /// Paddle values: [port 1, port 2] x [X, Y]
    pub paddles: [[u8; 2]; 2],
}

impl Default for Input {
    fn default() -> Self {
        Input {
            matrix: [0; 8],
            joy1: 0,
            joy2: 0,
            paddles: [[PADDLE_NONE; 2]; 2],
        }
    }
}

impl Input {
    pub fn clear(&mut self) {
        *self = Input::default();
    }

    /// Read POTX (`axis` 0) or POTY (`axis` 1). `pa` is the output level of
    /// CIA1 port A: bit 6 selects the paddles on port 1, bit 7 those on port 2.
    pub fn read_pot(&self, pa: u8, axis: usize) -> u8 {
        match pa >> 6 {
            1 => self.paddles[0][axis],
            2 => self.paddles[1][axis],
            // Both selected: the charging times overlap, roughly approximated
            3 => self.paddles[0][axis].min(self.paddles[1][axis]),
            _ => PADDLE_NONE,
        }
    }

    pub fn press(&mut self, k: C64Key) {
        self.matrix[k.col as usize] |= 1 << k.row;
    }

    /// Read port A ($DC00). `pa`/`pb` are the output levels of the CIA.
    pub fn read_port_a(&self, pa: u8, pb: u8) -> u8 {
        let pb = pb & !self.joy1;
        let mut v = pa & !self.joy2;
        // Scan the keyboard in reverse: rows that port B pulls to 0
        for col in 0..8 {
            if self.matrix[col] & !pb != 0 {
                v &= !(1 << col);
            }
        }
        v
    }

    /// Read port B ($DC01).
    pub fn read_port_b(&self, pa: u8, pb: u8) -> u8 {
        let pa = pa & !self.joy2;
        let mut v = pb & !self.joy1;
        for col in 0..8 {
            if pa & (1 << col) == 0 {
                v &= !self.matrix[col];
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_scan_finds_pressed_key() {
        let mut input = Input::default();
        input.press(keys::A); // column 1, row 2
        assert_eq!(input.read_port_b(!0x02, 0xFF), !0x04);
        assert_eq!(input.read_port_b(!0x01, 0xFF), 0xFF);
        assert_eq!(input.read_port_b(0x00, 0xFF), !0x04);
    }

    #[test]
    fn pot_reads_the_paddle_pair_selected_by_port_a() {
        let mut input = Input::default();
        input.paddles = [[10, 20], [30, 40]];
        assert_eq!(input.read_pot(0x40 | 0x3F, 0), 10);
        assert_eq!(input.read_pot(0x40, 1), 20);
        assert_eq!(input.read_pot(0x80, 0), 30);
        assert_eq!(input.read_pot(0x80 | 0x3F, 1), 40);
        assert_eq!(input.read_pot(0x00, 0), PADDLE_NONE);
    }

    #[test]
    fn joystick_2_pulls_port_a_low() {
        let mut input = Input::default();
        input.joy2 = JOY_FIRE | JOY_LEFT;
        assert_eq!(input.read_port_a(0xFF, 0xFF), 0xFF & !0x14);
    }
}
