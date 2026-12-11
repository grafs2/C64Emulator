//! SID 6581 – sound chip.
//!
//! Three voices with triangle, sawtooth, pulse (variable width) and noise,
//! hard sync and ring modulation, ADSR envelopes with the original rates
//! and a multimode filter (low, band, high pass) as a state variable filter.
//! Oscillators and envelopes are cycle-accurate; for each audio sample the
//! cycles in between are averaged (a simple anti-aliasing measure).

use crate::vic::CYCLES_PER_FRAME;

/// Cycles per envelope step for the 16 rate settings
const RATE_PERIODS: [u32; 16] = [
    9, 32, 63, 95, 149, 220, 267, 313, 392, 977, 1954, 3126, 3907, 11720, 19532, 31251,
];

// Bits in the control register
const CTRL_GATE: u8 = 0x01;
const CTRL_SYNC: u8 = 0x02;
const CTRL_RING: u8 = 0x04;
const CTRL_TEST: u8 = 0x08;
const CTRL_TRI: u8 = 0x10;
const CTRL_SAW: u8 = 0x20;
const CTRL_PULSE: u8 = 0x40;
const CTRL_NOISE: u8 = 0x80;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum EnvState {
    Attack,
    DecaySustain,
    #[default]
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    freq: u16,
    pw: u16,
    ctrl: u8,
    attack_decay: u8,
    sustain_release: u8,
    /// 24-bit phase accumulator
    acc: u32,
    /// 23-bit shift register for the noise
    lfsr: u32,
    /// The MSB changed from 0 to 1 in this cycle (for hard sync)
    msb_rising: bool,
    env: u8,
    env_state: EnvState,
    rate_counter: u32,
    exp_counter: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            freq: 0,
            pw: 0,
            ctrl: 0,
            attack_decay: 0,
            sustain_release: 0,
            acc: 0,
            lfsr: 0x7FFFF8,
            msb_rising: false,
            env: 0,
            env_state: EnvState::Release,
            rate_counter: 0,
            exp_counter: 0,
        }
    }
}

impl Voice {
    fn clock_oscillator(&mut self) {
        if self.ctrl & CTRL_TEST != 0 {
            self.acc = 0;
            self.msb_rising = false;
            return;
        }
        let old = self.acc;
        self.acc = (self.acc + self.freq as u32) & 0xFF_FFFF;
        self.msb_rising = old & 0x80_0000 == 0 && self.acc & 0x80_0000 != 0;
        // The noise advances on every rising edge of bit 19
        if old & 0x08_0000 == 0 && self.acc & 0x08_0000 != 0 {
            let bit = ((self.lfsr >> 22) ^ (self.lfsr >> 17)) & 1;
            self.lfsr = ((self.lfsr << 1) | bit) & 0x7F_FFFF;
        }
    }

    /// 12-bit waveform; `ring_msb` is the MSB of the modulating voice.
    fn waveform(&self, ring_msb: bool) -> u16 {
        let wave = self.ctrl & 0xF0;
        if wave == 0 {
            return 0;
        }
        let mut out = 0xFFF;
        if self.ctrl & CTRL_TRI != 0 {
            let mut msb = self.acc & 0x80_0000 != 0;
            if self.ctrl & CTRL_RING != 0 {
                msb ^= ring_msb;
            }
            let v = if msb { !self.acc } else { self.acc };
            out &= ((v >> 11) & 0xFFF) as u16;
        }
        if self.ctrl & CTRL_SAW != 0 {
            out &= (self.acc >> 12) as u16;
        }
        if self.ctrl & CTRL_PULSE != 0 {
            let high = self.ctrl & CTRL_TEST != 0 || (self.acc >> 12) as u16 >= self.pw;
            out &= if high { 0xFFF } else { 0 };
        }
        if self.ctrl & CTRL_NOISE != 0 {
            let l = self.lfsr;
            let n = ((l >> 20) & 1) << 11
                | ((l >> 18) & 1) << 10
                | ((l >> 14) & 1) << 9
                | ((l >> 11) & 1) << 8
                | ((l >> 9) & 1) << 7
                | ((l >> 5) & 1) << 6
                | ((l >> 2) & 1) << 5
                | (l & 1) << 4;
            out &= n as u16;
        }
        out
    }

    fn write_ctrl(&mut self, val: u8) {
        let gate_on = val & CTRL_GATE != 0 && self.ctrl & CTRL_GATE == 0;
        let gate_off = val & CTRL_GATE == 0 && self.ctrl & CTRL_GATE != 0;
        if gate_on {
            self.env_state = EnvState::Attack;
        } else if gate_off {
            self.env_state = EnvState::Release;
        }
        if val & CTRL_TEST != 0 {
            self.lfsr = 0x7FFFF8;
        }
        self.ctrl = val;
    }

    fn clock_envelope(&mut self) {
        let rate = match self.env_state {
            EnvState::Attack => self.attack_decay >> 4,
            EnvState::DecaySustain => self.attack_decay & 0x0F,
            EnvState::Release => self.sustain_release & 0x0F,
        };
        self.rate_counter += 1;
        if self.rate_counter < RATE_PERIODS[rate as usize] {
            return;
        }
        self.rate_counter = 0;

        if self.env_state == EnvState::Attack {
            self.exp_counter = 0;
            self.env = self.env.saturating_add(1);
            if self.env == 0xFF {
                self.env_state = EnvState::DecaySustain;
            }
            return;
        }
        // Decay and release are roughly exponential: at low levels
        // some steps are skipped
        let exp_period = match self.env {
            0x5E..=0xFF => 1,
            0x37..=0x5D => 2,
            0x1B..=0x36 => 4,
            0x0F..=0x1A => 8,
            0x07..=0x0E => 16,
            0x01..=0x06 => 30,
            0 => 1,
        };
        self.exp_counter += 1;
        if self.exp_counter < exp_period {
            return;
        }
        self.exp_counter = 0;
        match self.env_state {
            EnvState::DecaySustain => {
                let sustain = (self.sustain_release >> 4) * 0x11;
                if self.env > sustain {
                    self.env -= 1;
                }
            }
            _ => self.env = self.env.saturating_sub(1),
        }
    }
}

/// DC offset of the 6581 mixer (in units of one voice, ±2048)
const MIXER_DC: f32 = 1500.0;

pub struct Sid {
    voices: [Voice; 3],
    /// 11-bit cutoff frequency
    cutoff: u16,
    res_filt: u8,
    mode_vol: u8,
    // Filter state
    low: f32,
    band: f32,
    sample_rate: u32,
    cycles_per_sample: f32,
    sample_pos: f32,
    sum_filtered: i64,
    sum_direct: i64,
    sum_count: u32,
    /// Sum of the main volume per cycle (for samples via $D418)
    sum_volume: u32,
    /// High-pass at the output: last input and output value
    dc_in: f32,
    dc_out: f32,
    samples: Vec<f32>,
}

impl Default for Sid {
    fn default() -> Self {
        Self::new(44100)
    }
}

impl Sid {
    pub fn new(sample_rate: u32) -> Self {
        let mut sid = Sid {
            voices: [Voice::default(); 3],
            cutoff: 0,
            res_filt: 0,
            mode_vol: 0,
            low: 0.0,
            band: 0.0,
            sample_rate: 0,
            cycles_per_sample: 0.0,
            sample_pos: 0.0,
            sum_filtered: 0,
            sum_direct: 0,
            sum_count: 0,
            sum_volume: 0,
            dc_in: 0.0,
            dc_out: 0.0,
            samples: Vec::new(),
        };
        sid.set_sample_rate(sample_rate);
        sid
    }

    /// Set the output sample rate. Samples are generated so that one frame
    /// yields exactly 1/50 s of audio – the emulator can then follow the clock
    /// of the sound card (the pitch is off by only 0.25 %).
    pub fn set_sample_rate(&mut self, rate: u32) {
        self.sample_rate = rate;
        self.cycles_per_sample = CYCLES_PER_FRAME as f32 * 50.0 / rate as f32;
    }

    pub fn reset(&mut self) {
        *self = Sid::new(self.sample_rate);
    }

    /// State of a voice for display: (envelope, control register, frequency)
    pub fn voice_state(&self, voice: usize) -> (u8, u8, u16) {
        let v = &self.voices[voice];
        (v.env, v.ctrl, v.freq)
    }

    /// Main volume (0-15)
    pub fn volume(&self) -> u8 {
        self.mode_vol & 0x0F
    }

    pub fn read(&mut self, reg: u8) -> u8 {
        match reg & 0x1F {
            // Paddles: provided by the bus (see Input::read_pot)
            0x19 | 0x1A => 0xFF,
            0x1B => (self.voices[2].waveform(self.voices[1].acc & 0x80_0000 != 0) >> 4) as u8,
            0x1C => self.voices[2].env,
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u8, val: u8) {
        let reg = reg & 0x1F;
        if reg < 0x15 {
            let v = &mut self.voices[(reg / 7) as usize];
            match reg % 7 {
                0 => v.freq = (v.freq & 0xFF00) | val as u16,
                1 => v.freq = (v.freq & 0x00FF) | (val as u16) << 8,
                2 => v.pw = (v.pw & 0x0F00) | val as u16,
                3 => v.pw = (v.pw & 0x00FF) | ((val & 0x0F) as u16) << 8,
                4 => v.write_ctrl(val),
                5 => v.attack_decay = val,
                _ => v.sustain_release = val,
            }
            return;
        }
        match reg {
            0x15 => self.cutoff = (self.cutoff & 0x7F8) | (val & 0x07) as u16,
            0x16 => self.cutoff = (self.cutoff & 0x007) | (val as u16) << 3,
            0x17 => self.res_filt = val,
            0x18 => self.mode_vol = val,
            _ => {}
        }
    }

    pub fn tick(&mut self, cycles: u32) {
        for _ in 0..cycles {
            self.clock();
        }
    }

    fn clock(&mut self) {
        for v in &mut self.voices {
            v.clock_oscillator();
            v.clock_envelope();
        }
        // Hard sync: voice n is reset by the MSB of voice n-1 (cyclic)
        for n in 0..3 {
            let src = (n + 2) % 3;
            if self.voices[n].ctrl & CTRL_SYNC != 0 && self.voices[src].msb_rising {
                self.voices[n].acc = 0;
            }
        }

        let mut filtered = 0i32;
        let mut direct = 0i32;
        for n in 0..3 {
            let v = &self.voices[n];
            let ring_msb = self.voices[(n + 2) % 3].acc & 0x80_0000 != 0;
            // Waveform -2048..2047, scaled by the envelope
            let out = (v.waveform(ring_msb) as i32 - 0x800) * v.env as i32 >> 8;
            if self.res_filt & (1 << n) != 0 {
                filtered += out;
            } else if !(n == 2 && self.mode_vol & 0x80 != 0) {
                // Bit 7 of $D418 mutes voice 3 (if unfiltered)
                direct += out;
            }
        }
        self.sum_filtered += filtered as i64;
        self.sum_direct += direct as i64;
        self.sum_count += 1;
        self.sum_volume += (self.mode_vol & 0x0F) as u32;

        self.sample_pos += 1.0;
        if self.sample_pos >= self.cycles_per_sample {
            self.sample_pos -= self.cycles_per_sample;
            self.emit_sample();
        }
    }

    fn emit_sample(&mut self) {
        let n = self.sum_count.max(1) as f32;
        let input = self.sum_filtered as f32 / n;
        let direct = self.sum_direct as f32 / n;
        let volume = self.sum_volume as f32 / n / 15.0;
        self.sum_filtered = 0;
        self.sum_direct = 0;
        self.sum_count = 0;
        self.sum_volume = 0;

        // Chamberlin state variable filter; cutoff frequency roughly as on the 6581
        let fc = (30.0 + self.cutoff as f32 * 5.8).min(self.sample_rate as f32 * 0.45);
        let f = 2.0 * (std::f32::consts::PI * fc / self.sample_rate as f32).sin();
        let resonance = (self.res_filt >> 4) as f32 / 15.0;
        let damping = 1.4 - resonance * 1.1;
        let high = input - self.low - damping * self.band;
        self.band += f * high;
        self.low += f * self.band;

        let mut out = direct;
        if self.mode_vol & 0x10 != 0 {
            out += self.low;
        }
        if self.mode_vol & 0x20 != 0 {
            out += self.band;
        }
        if self.mode_vol & 0x40 != 0 {
            out += high;
        }
        // On the 6581 the mixer has a DC offset that follows the volume:
        // switching $D418 quickly thus becomes audible (samples, e.g. in
        // Great Giana Sisters). The high-pass (~30 Hz), as in the audio
        // output of the C64, removes the DC offset again.
        let mixed = (out + MIXER_DC) * volume;
        self.dc_out = mixed - self.dc_in + 0.996 * self.dc_out;
        self.dc_in = mixed;
        // Three voices of ±2048 -> about ±1
        self.samples.push((self.dc_out / 6144.0).clamp(-1.0, 1.0));
    }

    /// Fetch the samples generated since the last call (mono, -1..1).
    pub fn take_samples(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Estimate the fundamental frequency from zero crossings
    fn zero_crossings(samples: &[f32]) -> usize {
        samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn sawtooth_has_expected_pitch() {
        let mut sid = Sid::new(44100);
        // 440 Hz: freq = 440 * 2^24 / 985248 ≈ 7493
        sid.write(0x00, (7493 & 0xFF) as u8);
        sid.write(0x01, (7493 >> 8) as u8);
        sid.write(0x05, 0x00); // fastest attack
        sid.write(0x06, 0xF0); // full sustain
        sid.write(0x18, 0x0F);
        sid.write(0x04, CTRL_SAW | CTRL_GATE);
        sid.tick(CYCLES_PER_FRAME * 50); // one second
        let samples = sid.take_samples();
        assert!((44099..=44101).contains(&samples.len()), "{} samples", samples.len());
        let crossings = zero_crossings(&samples[4410..]) as f32 / 0.9;
        assert!((crossings - 440.0).abs() < 10.0, "measured: {crossings} Hz");
    }

    #[test]
    fn envelope_attacks_and_releases() {
        let mut sid = Sid::new(44100);
        sid.write(0x05, 0x00);
        sid.write(0x06, 0x80);
        sid.write(0x04, CTRL_TRI | CTRL_GATE);
        sid.tick(9 * 256);
        assert_eq!(sid.read(0x1C), 0, "voice 1 is not voice 3");
        sid.write(0x0E + 5, 0x00);
        sid.write(0x0E + 6, 0x80);
        sid.write(0x0E + 4, CTRL_TRI | CTRL_GATE);
        sid.tick(9 * 255);
        assert_eq!(sid.read(0x1C), 0xFF);
        sid.tick(100_000);
        assert_eq!(sid.read(0x1C), 0x88, "decay down to the sustain level");
        sid.write(0x0E + 4, CTRL_TRI);
        sid.tick(1_000_000);
        assert_eq!(sid.read(0x1C), 0);
    }

    #[test]
    fn volume_register_plays_samples() {
        // No voices, just switch $D418 between 0 and 15 at 1 kHz
        let mut sid = Sid::new(44100);
        for i in 0..2000 {
            sid.write(0x18, if i % 2 == 0 { 0x0F } else { 0x00 });
            sid.tick(CYCLES_PER_FRAME * 50 / 2000);
        }
        let samples = sid.take_samples();
        let tail = &samples[samples.len() / 2..];
        let rms = (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt();
        assert!(rms > 0.05, "RMS {rms}");
        // The mean stays at zero thanks to the high-pass
        let mean = tail.iter().sum::<f32>() / tail.len() as f32;
        assert!(mean.abs() < 0.02, "mean {mean}");
    }

    #[test]
    fn silent_without_volume() {
        let mut sid = Sid::new(44100);
        sid.write(0x01, 0x20);
        sid.write(0x06, 0xF0);
        sid.write(0x04, CTRL_PULSE | CTRL_GATE);
        sid.tick(20_000);
        assert!(sid.take_samples().iter().all(|&s| s == 0.0));
    }
}
