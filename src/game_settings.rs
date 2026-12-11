//! Remembers the joystick port for each game.
//!
//! Saved in `joyports.txt` in the folder of the game, one line per game in
//! the format `filename.crt = port`. Lines starting with `#` are comments.
//! The file can also be edited by hand.

use std::path::{Path, PathBuf};

const FILE_NAME: &str = "joyports.txt";

/// File with the saved ports for this game
pub fn file_for(cart: &Path) -> PathBuf {
    cart.parent().unwrap_or(Path::new(".")).join(FILE_NAME)
}

fn game_name(cart: &Path) -> String {
    cart.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Read the saved port (1 or 2) for the game.
pub fn load_port(cart: &Path) -> Option<u8> {
    let contents = std::fs::read_to_string(file_for(cart)).ok()?;
    lookup(&contents, &game_name(cart))
}

/// Save the port for the game; other entries and comments are preserved.
pub fn save_port(cart: &Path, port: u8) -> std::io::Result<()> {
    let path = file_for(cart);
    let contents = std::fs::read_to_string(&path).unwrap_or_default();
    std::fs::write(path, update(&contents, &game_name(cart), port))
}

fn parse_line(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let (name, value) = line.split_once('=')?;
    Some((name.trim(), value.trim()))
}

pub fn lookup(contents: &str, game: &str) -> Option<u8> {
    contents
        .lines()
        .filter_map(parse_line)
        .find(|(name, _)| name.eq_ignore_ascii_case(game))
        .and_then(|(_, value)| value.parse().ok())
        .filter(|port| matches!(port, 1 | 2))
}

pub fn update(contents: &str, game: &str, port: u8) -> String {
    let mut found = false;
    let mut out: Vec<String> = contents
        .lines()
        .map(|line| match parse_line(line) {
            Some((name, _)) if name.eq_ignore_ascii_case(game) => {
                found = true;
                format!("{game} = {port}")
            }
            _ => line.to_string(),
        })
        .collect();
    if !found {
        out.push(format!("{game} = {port}"));
    }
    out.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_ignores_case_comments_and_invalid_ports() {
        let file = "# Comment\nBruce_Lee.crt = 1\nhero.crt=2\nbroken.crt = 7\n";
        assert_eq!(lookup(file, "bruce_lee.CRT"), Some(1));
        assert_eq!(lookup(file, "hero.crt"), Some(2));
        assert_eq!(lookup(file, "broken.crt"), None);
        assert_eq!(lookup(file, "missing.crt"), None);
    }

    #[test]
    fn update_replaces_or_appends_and_keeps_other_lines() {
        let file = "# Ports\nA.crt = 1\nB.crt = 2\n";
        assert_eq!(update(file, "a.crt", 2), "# Ports\na.crt = 2\nB.crt = 2\n");
        assert_eq!(update(file, "C.crt", 1), "# Ports\nA.crt = 1\nB.crt = 2\nC.crt = 1\n");
        assert_eq!(update("", "D.crt", 2), "D.crt = 2\n");
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("c64emu-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cart = dir.join("Game.crt");
        assert_eq!(load_port(&cart), None);
        save_port(&cart, 1).unwrap();
        assert_eq!(load_port(&cart), Some(1));
        save_port(&cart, 2).unwrap();
        assert_eq!(load_port(&cart), Some(2));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
