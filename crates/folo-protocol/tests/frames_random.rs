//! The source link's frame decoders on random and damaged bytes: they never
//! panic, and what they accept encodes back to the same frame.

use folo_protocol::frames::{
    FLAG_KEY_FRAME, FORMAT_VERSION, Pixels, SIGNAL_HEADER_LEN, SIGNAL_MAGIC, SURFACE_HEADER_LEN,
    SURFACE_MAGIC, SignalFrame, SurfaceFrame, decode_signal, decode_surface, encode_signal,
    encode_surface,
};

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

/// What a decoder accepts differs from what is written back only in the
/// reserved bytes (zero) and the key frame bit (set).
fn check_surface(data: &[u8]) -> bool {
    let Ok(frame) = decode_surface(data) else {
        return false;
    };
    assert_eq!(frame.pixels.len(), frame.cells() * 3);
    assert_eq!(frame.to_f32().len(), frame.pixels.len());
    let mut expected = data.to_vec();
    expected[6] |= FLAG_KEY_FRAME;
    for at in [7, 14, 15] {
        expected[at] = 0;
    }
    assert_eq!(encode_surface(&frame).unwrap(), expected);
    true
}

fn check_signal(data: &[u8]) -> bool {
    let Ok(frame) = decode_signal(data) else {
        return false;
    };
    let mut expected = data.to_vec();
    for at in [5, 10, 11] {
        expected[at] = 0;
    }
    assert_eq!(encode_signal(&frame).unwrap(), expected);
    true
}

fn surface(rng: &mut Rng) -> SurfaceFrame {
    let width = u16::try_from(rng.below(40)).unwrap();
    let height = u16::try_from(rng.below(5)).unwrap();
    let values = usize::from(width) * usize::from(height) * 3;
    let pixels = match rng.below(3) {
        0 => Pixels::Rgb8(rng.bytes(values)),
        1 => Pixels::Rgb16(
            (0..values)
                .map(|_| u16::from_le_bytes([rng.byte(), rng.byte()]))
                .collect(),
        ),
        // Finite values only: NaN is unequal to itself
        _ => Pixels::RgbF32((0..values).map(|_| f32::from(rng.byte()) / 3.0).collect()),
    };
    let index = u16::from_le_bytes([rng.byte(), rng.byte()]);
    let sequence = u32::try_from(rng.next() >> 32).unwrap();
    SurfaceFrame::new(index, sequence, rng.next(), width, height, pixels)
}

fn signal(rng: &mut Rng) -> SignalFrame {
    let count = rng.below(200);
    SignalFrame {
        index: u16::from_le_bytes([rng.byte(), rng.byte()]),
        sequence: u32::try_from(rng.next() >> 32).unwrap(),
        timestamp_us: rng.next(),
        values: (0..count).map(|_| f32::from(rng.byte()) - 100.0).collect(),
    }
}

/// A valid frame with a few bytes changed, cut off or added.
fn damage(rng: &mut Rng, mut bytes: Vec<u8>, header: usize) -> Vec<u8> {
    for _ in 0..=rng.below(3) {
        match rng.below(4) {
            0 if !bytes.is_empty() => {
                // Mostly in the header, where the lengths are
                let at = rng.below(header.min(bytes.len()));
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
fn any_frame_survives_a_round_trip() {
    let mut rng = Rng(0x00f0_1501);
    for _ in 0..3_000 {
        let frame = surface(&mut rng);
        assert_eq!(
            decode_surface(&encode_surface(&frame).unwrap()).unwrap(),
            frame
        );
        let frame = signal(&mut rng);
        assert_eq!(
            decode_signal(&encode_signal(&frame).unwrap()).unwrap(),
            frame
        );
    }
}

#[test]
fn damaged_frames_are_refused_or_read_as_they_are() {
    let mut rng = Rng(0x00f0_1502);
    let (mut surfaces, mut signals) = (0, 0);
    for _ in 0..20_000 {
        let bytes = encode_surface(&surface(&mut rng)).unwrap();
        surfaces += u32::from(check_surface(&damage(&mut rng, bytes, SURFACE_HEADER_LEN)));
        let bytes = encode_signal(&signal(&mut rng)).unwrap();
        signals += u32::from(check_signal(&damage(&mut rng, bytes, SIGNAL_HEADER_LEN)));
    }
    // Some damage leaves a frame, so the checks above ran
    assert!(surfaces > 100 && signals > 100, "{surfaces} {signals}");
}

#[test]
fn random_bytes_never_panic_a_decoder() {
    let mut rng = Rng(0x00f0_1503);
    for round in 0..50_000 {
        let length = rng.below(120);
        let mut bytes = rng.bytes(length);
        // Half start as a frame does, to get past the first checks
        if round % 2 == 0 && length >= 6 {
            let magic = if round % 4 == 0 {
                SURFACE_MAGIC
            } else {
                SIGNAL_MAGIC
            };
            bytes[..4].copy_from_slice(&magic);
            bytes[4] = FORMAT_VERSION;
            bytes[5] = u8::try_from(rng.below(5)).unwrap();
        }
        check_surface(&bytes);
        check_signal(&bytes);
    }
}

#[test]
fn the_largest_sizes_in_a_header_are_refused_without_allocating_them() {
    for format in 1..=3 {
        let mut bytes = vec![0; SURFACE_HEADER_LEN];
        bytes[..4].copy_from_slice(&SURFACE_MAGIC);
        bytes[4] = FORMAT_VERSION;
        bytes[5] = format;
        bytes[10..14].copy_from_slice(&[0xff; 4]);
        assert!(decode_surface(&bytes).is_err());
    }
}
