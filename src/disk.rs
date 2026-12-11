//! Disk images for the 1541.
//!
//! The drive does not read sectors but a bit stream from the rotating disk.
//! Every image is therefore converted to raw track data, just as it passes
//! under the read head (GCR-encoded, with SYNC marks, header blocks and data
//! blocks). The real 1541 ROM then works on that.
//!
//! Supported: D64 (35 or 40 tracks, error info is ignored) and G64
//! (raw tracks, including copy protection).

use std::path::{Path, PathBuf};

/// Half-tracks 0..=85; track t is at half-track 2*t
pub const MAX_HALFTRACKS: usize = 86;

pub struct Disk {
    /// Raw GCR data per half-track (empty = no data on this half-track)
    pub tracks: Vec<Vec<u8>>,
    /// Name (file name without path) for display
    pub name: String,
    /// Has been written to (changes are only kept in memory)
    pub dirty: bool,
}

/// Is this a disk image (by extension)?
pub fn is_disk_image(path: &Path) -> bool {
    path.extension()
        .map(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "d64" | "g64"))
        .unwrap_or(false)
}

/// The disks of a game: a single file or all images in a folder,
/// boot disk first, otherwise in alphabetical order.
pub fn disk_set(path: &Path) -> Vec<PathBuf> {
    if !path.is_dir() {
        return vec![path.to_path_buf()];
    }
    let mut disks: Vec<PathBuf> = std::fs::read_dir(path)
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| is_disk_image(p)).collect())
        .unwrap_or_default();
    disks.sort_by_key(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        (!name.contains("boot"), name)
    });
    disks
}

/// GCR code: 4 data bits -> 5 bits on the disk
const GCR: [u8; 16] = [
    0x0A, 0x0B, 0x12, 0x13, 0x0E, 0x0F, 0x16, 0x17, 0x09, 0x19, 0x1A, 0x1B, 0x0D, 0x1D, 0x1E, 0x15,
];

/// Sectors per track
pub fn sectors_per_track(track: usize) -> usize {
    match track {
        1..=17 => 21,
        18..=24 => 19,
        25..=30 => 18,
        _ => 17,
    }
}

/// Density zone (bit rate) of a track: 3 = outer tracks, highest bit rate
pub fn speed_zone(track: usize) -> u8 {
    match track {
        1..=17 => 3,
        18..=24 => 2,
        25..=30 => 1,
        _ => 0,
    }
}

/// Bytes per revolution for each density zone (300 rpm)
pub fn track_size(zone: u8) -> usize {
    [6250, 6666, 7142, 7692][zone as usize & 3]
}

/// 4 bytes -> 5 GCR bytes
fn encode_gcr(src: &[u8], out: &mut Vec<u8>) {
    for chunk in src.chunks(4) {
        let mut bits: u64 = 0;
        for &b in chunk {
            bits = (bits << 10) | ((GCR[(b >> 4) as usize] as u64) << 5) | GCR[(b & 0x0F) as usize] as u64;
        }
        for i in (0..5).rev() {
            out.push((bits >> (i * 8)) as u8);
        }
    }
}

impl Disk {
    pub fn load(path: &Path) -> Result<Disk, String> {
        let data = std::fs::read(path)
            .map_err(|e| format!("Cannot read disk {}: {e}", path.display()))?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut disk = match ext.as_str() {
            "g64" => Disk::from_g64(&data)?,
            _ => Disk::from_d64(&data)?,
        };
        disk.name = name;
        Ok(disk)
    }

    pub fn from_d64(data: &[u8]) -> Result<Disk, String> {
        let num_tracks = match data.len() {
            174848 | 175531 => 35,
            196608 | 197376 => 40,
            n => return Err(format!("Unknown D64 size: {n} bytes")),
        };
        let mut offsets = vec![0usize; num_tracks + 2];
        for t in 1..=num_tracks {
            offsets[t + 1] = offsets[t] + sectors_per_track(t) * 256;
        }
        // Disk ID from the BAM (track 18, sector 0)
        let bam = offsets[18];
        let (id1, id2) = (data[bam + 0xA2], data[bam + 0xA3]);

        let mut tracks = vec![Vec::new(); MAX_HALFTRACKS];
        for t in 1..=num_tracks {
            let n = sectors_per_track(t);
            let size = track_size(speed_zone(t));
            let mut track = Vec::with_capacity(size);
            // Choose the gap after each sector so that the track is filled exactly
            let used = n * (5 + 10 + 9 + 5 + 325);
            let gap = (size - used) / n;
            for s in 0..n {
                let sector = &data[offsets[t] + s * 256..offsets[t] + (s + 1) * 256];
                track.extend([0xFF; 5]);
                let header = [0x08, s as u8 ^ t as u8 ^ id2 ^ id1, s as u8, t as u8, id2, id1, 0x0F, 0x0F];
                encode_gcr(&header, &mut track);
                track.extend([0x55; 9]);
                track.extend([0xFF; 5]);
                let mut block = Vec::with_capacity(260);
                block.push(0x07);
                block.extend_from_slice(sector);
                block.push(sector.iter().fold(0, |a, b| a ^ b));
                block.extend([0, 0]);
                encode_gcr(&block, &mut track);
                track.extend(std::iter::repeat(0x55).take(gap));
            }
            track.resize(size, 0x55);
            tracks[2 * t] = track;
        }
        Ok(Disk { tracks, name: String::new(), dirty: false })
    }

    pub fn from_g64(data: &[u8]) -> Result<Disk, String> {
        if data.len() < 12 || &data[0..8] != b"GCR-1541" {
            return Err("Not a valid G64 file".into());
        }
        let count = data[9] as usize;
        let u32_at = |o: usize| -> usize {
            data.get(o..o + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        };
        let mut tracks = vec![Vec::new(); MAX_HALFTRACKS];
        for i in 0..count.min(MAX_HALFTRACKS - 2) {
            let off = u32_at(12 + 4 * i);
            if off == 0 || off + 2 > data.len() {
                continue;
            }
            let len = u16::from_le_bytes([data[off], data[off + 1]]) as usize;
            if let Some(bytes) = data.get(off + 2..off + 2 + len) {
                tracks[i + 2] = bytes.to_vec();
            }
        }
        Ok(Disk { tracks, name: String::new(), dirty: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GCR back to bytes (tests only)
    fn decode_gcr(src: &[u8]) -> Vec<u8> {
        let rev = |v: u64| GCR.iter().position(|&g| g as u64 == v).unwrap() as u8;
        let mut out = Vec::new();
        for chunk in src.chunks(5) {
            let bits = chunk.iter().fold(0u64, |a, &b| (a << 8) | b as u64);
            for i in (0..4).rev() {
                let ten = (bits >> (i * 10)) & 0x3FF;
                out.push(rev(ten >> 5) << 4 | rev(ten & 0x1F));
            }
        }
        out
    }

    #[test]
    fn d64_tracks_have_full_size_and_correct_headers() {
        let mut d64 = vec![0u8; 174848];
        // Track 18 sector 0 = BAM with ID "AB"
        let bam = 357 * 256;
        d64[bam + 0xA2] = b'A';
        d64[bam + 0xA3] = b'B';
        // Track 1 sector 1: recognizable pattern
        d64[256..512].iter_mut().enumerate().for_each(|(i, b)| *b = i as u8);
        let disk = Disk::from_d64(&d64).unwrap();
        assert_eq!(disk.tracks[2].len(), 7692);
        assert_eq!(disk.tracks[70].len(), 6250);
        assert!(disk.tracks[3].is_empty());

        // Find sector 1 of track 1: SYNC, then the header
        let t = &disk.tracks[2];
        let sector_len = 5 + 10 + 9 + 5 + 325 + (7692 - 21 * 354) / 21;
        let s1 = &t[sector_len..];
        assert_eq!(&s1[..5], &[0xFF; 5]);
        let header = decode_gcr(&s1[5..15]);
        assert_eq!(header, vec![0x08, 1 ^ 1 ^ b'B' ^ b'A', 1, 1, b'B', b'A', 0x0F, 0x0F]);
        let block = decode_gcr(&s1[29..29 + 325]);
        assert_eq!(block[0], 0x07);
        assert_eq!(&block[1..257], &(0..=255u8).collect::<Vec<_>>()[..]);
    }

    #[test]
    fn g64_is_read_per_halftrack() {
        let mut g = b"GCR-1541".to_vec();
        g.extend([0, 84, 0x00, 0x1E]);
        let table = g.len();
        g.resize(table + 84 * 8, 0);
        let off = g.len() as u32;
        g[table..table + 4].copy_from_slice(&off.to_le_bytes());
        g.extend([3, 0, 0xFF, 0x52, 0x99]);
        let disk = Disk::from_g64(&g).unwrap();
        assert_eq!(disk.tracks[2], vec![0xFF, 0x52, 0x99]);
        assert!(disk.tracks[4].is_empty());
    }
}
