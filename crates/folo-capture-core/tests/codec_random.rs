//! The screen frame codec and the replay file reader on random and damaged
//! bytes: they never panic, and what they accept is written back the same.

use folo_capture_core::codec::{HEADER_LEN, decode, encode};
use folo_capture_core::replay;
use folo_capture_core::types::{Bars, FrameFlags, Picture, ScreenFrame};

/// xorshift64*: the same inputs on every run, so a failure can be repeated.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next() % limit.max(1) as u64).unwrap()
    }

    fn byte(&mut self) -> u8 {
        self.next().to_le_bytes()[0]
    }

    fn bytes(&mut self, length: usize) -> Vec<u8> {
        (0..length).map(|_| self.byte()).collect()
    }
}

fn frame(rng: &mut Rng) -> ScreenFrame {
    let width = 1 + u16::try_from(rng.below(24)).unwrap();
    let height = 1 + u16::try_from(rng.below(12)).unwrap();
    let top = u16::try_from(rng.below(usize::from(height))).unwrap();
    let left = u16::try_from(rng.below(usize::from(width))).unwrap();
    ScreenFrame {
        sequence: u32::try_from(rng.next() >> 32).unwrap(),
        timestamp_us: rng.next(),
        picture: Picture {
            screen_index: u16::from_le_bytes([rng.byte(), rng.byte()]),
            width,
            height,
            flags: FrameFlags::from_bits(rng.byte() & 0b111).unwrap(),
            bars: Bars {
                top,
                bottom: 0,
                left,
                right: 0,
            },
            pixels: rng.bytes(usize::from(width) * usize::from(height) * 3),
        },
    }
}

fn damage(rng: &mut Rng, mut bytes: Vec<u8>) -> Vec<u8> {
    for _ in 0..=rng.below(3) {
        match rng.below(4) {
            0 if !bytes.is_empty() => {
                let at = rng.below(HEADER_LEN.min(bytes.len()));
                bytes[at] = rng.byte();
            }
            1 if !bytes.is_empty() => {
                let at = rng.below(bytes.len());
                bytes[at] ^= 1 << rng.below(8);
            }
            2 => bytes.truncate(rng.below(bytes.len() + 1)),
            _ => {
                let extra = rng.below(16);
                bytes.extend(rng.bytes(extra));
            }
        }
    }
    bytes
}

#[test]
fn damaged_frames_are_refused_or_written_back_the_same() {
    let mut rng = Rng(0x00f0_1504);
    let mut accepted = 0;
    for _ in 0..30_000 {
        let original = frame(&mut rng);
        let bytes = encode(&original).unwrap();
        assert_eq!(decode(&bytes).unwrap(), original);
        let damaged = damage(&mut rng, bytes);
        if let Ok(read) = decode(&damaged) {
            accepted += 1;
            let mut expected = damaged;
            for at in [7, 14, 15] {
                expected[at] = 0;
            }
            assert_eq!(encode(&read).unwrap(), expected);
        }
    }
    assert!(accepted > 100, "{accepted}");
}

#[test]
fn damaged_replay_files_are_refused_or_hold_valid_frames() {
    let mut rng = Rng(0x00f0_1505);
    for _ in 0..5_000 {
        let frames: Vec<ScreenFrame> = (0..=rng.below(3)).map(|_| frame(&mut rng)).collect();
        let bytes = replay::write(&frames).unwrap();
        assert_eq!(replay::parse(&bytes).unwrap(), frames);
        let damaged = damage(&mut rng, bytes);
        if let Ok(read) = replay::parse(&damaged) {
            assert_eq!(replay::parse(&replay::write(&read).unwrap()).unwrap(), read);
        }
    }
}
