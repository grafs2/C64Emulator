# C64 Emulator

A Commodore 64 emulator written in Rust, started as a weekend project. It plays
cartridges (`.crt`), disks (`.d64`, `.g64`) and SID music (`.sid`), and can show
what the machine is doing while it runs.

![The BASIC screen with the system panel](docs/system-panel.png)

**No ROMs or games are included.** They are copyrighted, so you have to add them
yourself. [Installation](#installation) explains where to get them and where to
put them.

## Quick start (Windows)

1. [Install Rust](#1-install-rust-and-download-the-emulator) and download this repository.
2. [Copy three C64 ROMs](#2-get-the-c64-roms) into `roms\`, plus the 1541 ROM if you want to use disks.
3. [Copy games](#3-get-games-and-music) into `CartridgeGames\` or `Disks\`.
4. Double-click `start.bat` and choose a game from the list.

## Installation

The emulator is developed and tested on Windows. The libraries it uses for the
window (`minifb`) and sound (`cpal`) also support Linux and macOS, but the
emulator has not been tested there.

### 1. Install Rust and download the emulator

1. Install Rust from <https://rustup.rs>. On Windows, let the installer also
   install the Visual Studio C++ build tools when it offers to.
2. Download this repository with **Code → Download ZIP** and unpack it, or clone
   it with Git.

### 2. Get the C64 ROMs

The emulator needs the original system software of the C64. The easiest source
is the VICE emulator, whose Windows download contains all of the files:

1. Download VICE for Windows from <https://vice-emu.sourceforge.io/windows.html>
   and unpack the archive. You do not have to install or start VICE.
2. Copy these files from the VICE folder into the `roms\` folder of this project:

| File | Folder in VICE | Size | Needed for |
|---|---|---|---|
| `basic-901226-01.bin` | `C64` | 8 KB | always |
| `kernal-901227-03.bin` | `C64` | 8 KB | always |
| `chargen-901225-01.bin` | `C64` | 4 KB | always |
| `dos1541-325302-01+901229-05.bin` | `DRIVES` | 16 KB | disks only |

If your files have different names:

- The first three must start with `basic`, `kernal` and `chargen` and have
  exactly the size shown.
- The drive ROM can be any 16 KB file with `1541` in its name, or the two 8 KB
  halves with names starting with `325302` and `901229`. It may also be in
  `roms\DRIVES\`.

VICE packages from Linux distributions often leave the ROMs out. In that case,
take them from the Windows download or the VICE source archive.

The ROMs are still copyrighted. Whether you may use them without owning a C64
depends on the laws of your country.

### 3. Get games and music

| Source | What you find there |
|---|---|
| [itch.io, free games tagged Commodore 64](https://itch.io/games/free/tag-commodore-64) | New games by hobby developers |
| [Psytronik on itch.io](https://psytronik.itch.io/) | New C64 games, some of them free |
| [RGCD](https://www.rgcd.co.uk/) and [Protovision](https://www.protovision.games/) | Publishers of new C64 games |
| [CSDb](https://csdb.dk/) | Database of the C64 scene: demos, tools, games and music |
| [High Voltage SID Collection](https://hvsc.c64.org/) | Large archive of C64 music as `.sid` files |
| Your own cartridges and disks | Copies made with suitable hardware |

Most classic commercial games are still copyrighted, even if they are easy to
find. Please only use games that are free or that you own.

**Supported files**

| File type | Put it in | Notes |
|---|---|---|
| `.crt` (cartridge) | `CartridgeGames\` | Standard 8K/16K, Ultimax, Ocean, Magic Desk and EasyFlash |
| `.d64`, `.g64` (disk) | `Disks\` | One subfolder per game if it has several disks |
| `.sid` (music) | `CartridgeGames\` | Started from the command line |

`.prg`, `.t64`, `.tap` and `.d81` files are not supported. You can put a `.prg`
file on a disk image with the `c1541` tool that comes with VICE:

```
c1541 -format "game,01" d64 game.d64 -attach game.d64 -write game.prg game
```

### 4. Check the folders

This is what the project folder looks like when everything is in place:

```
C64Emulator\
├── start.bat
├── roms\
│   ├── basic-901226-01.bin
│   ├── kernal-901227-03.bin
│   ├── chargen-901225-01.bin
│   └── dos1541-325302-01+901229-05.bin
├── CartridgeGames\
│   ├── SomeGame.crt
│   └── SomeMusic.sid
└── Disks\
    ├── AnotherGame.d64
    └── Big Adventure\
        ├── Big_Adventure_Boot.d64
        ├── Big_Adventure_Disk_1.d64
        └── Big_Adventure_Disk_2.d64
```

Git ignores everything you add to these three folders.

## Starting the emulator

Double-click **`start.bat`**. The first start takes longer because the emulator
is built first. Then type the number of a cartridge or disk and press Enter, or
choose `0` for plain BASIC. The list comes back when you close the emulator.

You can also start it from a terminal in the project folder:

```powershell
# Plain C64 with BASIC
cargo run --release

# Cartridge
cargo run --release -- CartridgeGames\SomeGame.crt

# Single disk, or a folder with all disks of a game
cargo run --release -- Disks\AnotherGame.d64
cargo run --release -- "Disks\Big Adventure"

# Music
cargo run --release -- CartridgeGames\SomeMusic.sid
```

The emulator looks for the `roms` folder in the current directory. To use a
different one, add its path as another argument.

## Controls

### Emulator keys

| Key | Function |
|---|---|
| **Esc** | Quit |
| **F12** | Reset the C64 |
| **F5** | System panel on/off |
| **F6** | Insert the next disk |
| **F8** | Mouse: off → paddle → joystick |
| **F9** | Switch the joystick between port 1 and port 2 |
| **F10** | Cursor keys and space as joystick on/off |
| **F11** | Sound on/off |
| **Page Down** | Picture filter: Sharp → Smooth → CRT → Soft |

The window title shows the current settings. You can resize or maximize the
window; the aspect ratio stays the same.

### Joystick

The joystick is played on the PC keyboard. USB joysticks and gamepads are not
supported.

| Joystick | Numeric keypad (always active) | Cursor keys (toggle with F10) |
|---|---|---|
| Up, down, left, right | **8**, **2**, **4**, **6** | Cursor keys |
| Diagonals | **7**, **9**, **1**, **3** | Two cursor keys at once |
| Fire | **0**, **5** or right **Ctrl** | **Space** |

- The cursor keys are switched on automatically when you start a game, and off
  in plain BASIC. If a game needs the real space bar or cursor keys, press **F10**.
- C64 games use either port 1 or port 2. **If a game does not react, press F9.**
  The default is port 2. Your choice is saved for each game in `joyports.txt`
  next to the game.

### Mouse

**F8** switches the mouse between three modes. It acts on the port selected with
**F9**.

| Mode | Movement | Buttons |
|---|---|---|
| Off | – | – |
| Paddle | The horizontal position over the picture is the paddle knob | Left and right are the two paddle buttons |
| Joystick | Moving the mouse pushes the joystick in that direction | Left is fire |

Paddle mode is for games that support paddles, such as *Arkanoid*: press **F9**
for port 1, then **F8** until the title shows "paddle", and choose paddles in
the game's menu.

### Keyboard

Letters, digits, space, Enter and Backspace work as you would expect. Keys are
mapped by their position on a US keyboard, so other layouts differ: on a German
keyboard, for example, Y and Z are swapped.

| PC key | C64 key |
|---|---|
| Cursor keys | CRSR (only when they are not used as joystick, see F10) |
| **F1**, **F2**, **F3**, **F4**, **F7** | The same function key |
| **Shift + F5** | F5 |
| **Shift + F7** | F8 |
| **End** | RUN/STOP |
| **Page Up** | RESTORE |
| **Home** | CLR/HOME |
| **Insert** | INST |
| **Delete** | ↑ (arrow up) |
| **Tab** | CTRL |
| Left **Ctrl** | C= (Commodore key) |
| **`[`** and **`]`** | `@` and `*` |
| **`;`** and **`'`** | `:` and `;` |
| **`\`** and **`` ` ``** | `£` and `←` |
| Numeric keypad **+ - * /** | `+ - * /` |

## Disks

The emulator inserts the first disk and starts it by typing `LOAD"*",8,1` and
`RUN` for you. In a folder with several disks, one with "boot" in its name goes
first and the others follow in alphabetical order.

- **Changing disks:** when the game asks for another disk, press **F6** and then
  fire or space, as the game requires. The window title shows the name and
  number of the current disk.
- **Reminder:** a red bar reading `OTHER DISK NEEDED? F6 = DISK 2 OF 3` appears
  for about ten seconds when loading ends, or when the drive does not start
  after you press fire, space or Enter. It is only a guess and can be ignored.
- **Loading time:** the drive is as slow as the original, so the emulator runs
  faster and without sound while it is loading ("● Turbo" in the title).
- **Saved games are lost** when you quit: changes to a disk are only kept in
  memory and not written to the file.

## SID player

| Key | Function |
|---|---|
| **←** / **→** | Previous / next song |
| **I** | Info box on/off (title, author, year, song, playing time) |
| **F12** | Restart the song |
| **F5** | System panel with the waveform and envelope of the three voices |

Most songs loop forever. Music written for NTSC machines plays about 4 % lower,
because the emulator always runs at PAL speed.

## Picture filters

| Filter | Effect |
|---|---|
| Sharp | Every pixel becomes a 2×2 block |
| Smooth | Scale2x: smooths jagged edges and keeps areas sharp |
| CRT | Television look with scanlines and glowing bright colors |
| Soft | Bilinear interpolation with soft transitions |

## System panel

**F5** opens a panel with live readings to the right of the picture. It does not
affect the emulation.

| Section | Shows |
|---|---|
| System | Speed in % of real time, window updates per second, turbo while loading |
| CPU | Share of cycles in which the VIC halts the CPU; IRQs and NMIs per frame |
| Memory | Value of `$01` and the visible ROMs; cartridge mode; heat map of the 256 memory pages (blue = read, red = write, green = execute) |
| VIC | Graphics mode, VIC bank, active sprites, raster line and raster IRQ line |
| SID | Main volume; waveform (TRI, SAW, PUL, NOI) and envelope of each voice |
| Drive 8 | Track under the head, motor, LED, disk name |
| Input | Joysticks on ports 1 and 2 |

## Troubleshooting

| Problem | Solution |
|---|---|
| `ROM 'basic*' (8192 bytes) not found` | The file is missing from `roms\`, or its name or size is wrong. See [Get the C64 ROMs](#2-get-the-c64-roms). |
| `Disks need the 1541 ROM` | Copy `dos1541-325302-01+901229-05.bin` into `roms\`. |
| `Could not build the emulator` | Install Rust and the C++ build tools, then open a new terminal or log in again. |
| The game does not react | Press **F9** to change the joystick port, or **F10** if it needs the keyboard. |
| The game stops loading | It may be waiting for another disk: press **F6**, then fire. |
| `Cartridge type … is not supported (yet)` | The cartridge uses hardware that is not emulated. Look for a disk version. |

## What is emulated

- **6510 CPU**: all official and the common illegal opcodes, decimal mode. Passes
  Klaus Dormann's 6502 functional test.
- **VIC-II (PAL)**: all text and bitmap modes, smooth scrolling, sprites with
  collisions, raster interrupts and badlines. Drawn line by line.
- **SID 6581**: three voices with all waveforms, sync, ring modulation, envelopes
  and filter, plus samples played through the volume register.
- **CIA 6526**: timers, interrupts, time of day, keyboard, joysticks, paddles.
- **1541 drive**: its own CPU running the original DOS ROM, so fast loaders work.

Timing is accurate to the instruction, not to the cycle. Games or demos that
depend on exact cycle timing may not work correctly.

## Development

```powershell
# Tests (those that need ROMs are skipped if the files are missing)
cargo test

# CPU test, expected result: PASSED
cargo run --release --bin cputest

# Boot without a window and print the screen as text
cargo run --release --bin boottest

# The same with typed text ("|" = RETURN) and a screenshot with the system panel
cargo run --release --bin boottest -- roms 150 screenshot.ppm --panel --type "PRINT 6*7|"
```

| File in `src/` | Content |
|---|---|
| `main.rs` | Window, sound output, keys and mouse |
| `c64.rs` | Memory map and wiring of the chips |
| `cpu.rs`, `vic.rs`, `sid.rs`, `cia.rs`, `via.rs` | The individual chips |
| `drive.rs`, `disk.rs` | 1541 drive and disk images |
| `cartridge.rs` | Cartridges and bank switching |
| `input.rs`, `game_settings.rs` | Keyboard matrix, joysticks, paddles; saved joystick ports |
| `autostart.rs`, `disk_hint.rs` | Automatic disk start, reminder to change disks |
| `sid_player.rs` | Player for `.sid` files |
| `monitor.rs`, `filter.rs` | System panel and picture filters |
| `bin/cputest.rs`, `bin/boottest.rs` | Test programs without a window |

## Credits

- The CPU test in `testdata/` is by Klaus Dormann and licensed under the GPL-3.0,
  see [testdata/README.md](testdata/README.md).
- Commodore 64 is a trademark of its respective owner. This project is not
  affiliated with or endorsed by any rights holder.

## License

[MIT](LICENSE), except for the CPU test in `testdata/` (GPL-3.0).
