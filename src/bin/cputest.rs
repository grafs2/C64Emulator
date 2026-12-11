//! Test harness for the CPU core using Klaus Dormann's 6502 functional test.
//!
//! Usage:  cargo run --release --bin cputest [path/to/6502_functional_test.bin]
//!
//! The test program is loaded at $0000 and started at $0400.
//! It ends in an endless loop ("JMP *" or "BNE *"):
//!   - at $3469  -> all tests passed
//!   - elsewhere -> error; look up the address in the listing to see which test failed.

use c64emu::cpu::{Bus, Cpu};
use std::time::Instant;

const SUCCESS_PC: u16 = 0x3469;

struct FlatRam(Vec<u8>);

impl Bus for FlatRam {
    fn read(&mut self, addr: u16) -> u8 {
        self.0[addr as usize]
    }
    fn write(&mut self, addr: u16, val: u8) {
        self.0[addr as usize] = val;
    }
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "testdata/6502_functional_test.bin".to_string());
    let data = std::fs::read(&path).unwrap_or_else(|e| {
        eprintln!("Cannot read {path}: {e}");
        std::process::exit(2);
    });

    let mut ram = FlatRam(vec![0; 65536]);
    ram.0[..data.len().min(65536)].copy_from_slice(&data[..data.len().min(65536)]);

    let mut cpu = Cpu::new();
    cpu.pc = 0x0400;

    let start = Instant::now();
    let mut instructions: u64 = 0;
    loop {
        let pc = cpu.pc;
        cpu.step(&mut ram);
        instructions += 1;
        if cpu.pc == pc || cpu.jammed {
            break; // endless loop reached
        }
        if instructions > 200_000_000 {
            println!("Aborted: too many instructions, PC=${:04X}", cpu.pc);
            std::process::exit(1);
        }
    }

    let secs = start.elapsed().as_secs_f64();
    let mhz = cpu.cycles as f64 / secs / 1_000_000.0;
    println!(
        "Ended at PC=${:04X} after {} instructions / {} cycles ({:.2} s, ~{:.0} MHz emulated)",
        cpu.pc, instructions, cpu.cycles, secs, mhz
    );
    println!(
        "A=${:02X} X=${:02X} Y=${:02X} SP=${:02X} P=${:02X}",
        cpu.a, cpu.x, cpu.y, cpu.sp, cpu.p
    );

    if cpu.pc == SUCCESS_PC {
        println!("PASSED: all 6502 functional tests succeeded.");
    } else {
        println!("FAILED: trap at ${:04X} – look it up in the listing.", cpu.pc);
        std::process::exit(1);
    }
}
