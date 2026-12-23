//! The compositor's source switching under random frames, activity reports,
//! lost links and new source lists.

// The colours compared are whole numbers the compositor passes through unchanged
#![allow(clippy::float_cmp)]

use folo_compositor::{
    ACTIVITY_HOLD_US, CROSSFADE_US, Compositor, FrameOutcome, STALE_US, SurfaceSettings,
};
use folo_protocol::frames::{Pixels, SurfaceFrame};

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
}

const MS: u64 = 1_000;
const SOURCES: [&str; 4] = ["a", "b", "c", "d"];
/// Every source sends one flat colour, so a mix shows who is in it.
const VALUES: [u8; 4] = [40, 90, 160, 230];
/// `background × master` of [`settings`].
const BACKGROUND: f32 = 5.0;

fn settings(order: &[usize], blend: bool) -> SurfaceSettings {
    SurfaceSettings {
        id: "main".into(),
        sources: order.iter().map(|&i| SOURCES[i].to_owned()).collect(),
        blend_sources: blend,
        background: [10, 10, 10],
        master: 0.5,
        width: 2,
        height: 1,
    }
}

fn frame(source: usize, sequence: u32) -> SurfaceFrame {
    let pixels = Pixels::Rgb8(vec![VALUES[source]; 6]);
    SurfaceFrame::new(0, sequence, 0, 2, 1, pixels)
}

/// Some of the sources, in any order.
fn order(rng: &mut Rng) -> Vec<usize> {
    let mut all = vec![0, 1, 2, 3];
    for i in (1..all.len()).rev() {
        all.swap(i, rng.below(i + 1));
    }
    all.truncate(1 + rng.below(4));
    all
}

/// What the test knows of the sources, apart from the compositor's own state.
#[derive(Default)]
struct Model {
    order: Vec<usize>,
    blend: bool,
    received: [Option<u64>; 4],
    active: [Option<u64>; 4],
    sequence: [u32; 4],
}

impl Model {
    fn fresh(&self, source: usize, now: u64) -> bool {
        self.received[source].is_some_and(|at| now - at <= STALE_US)
    }

    fn live(&self, source: usize, now: u64) -> bool {
        self.fresh(source, now)
            && self.active[source].is_some_and(|at| now - at <= ACTIVITY_HOLD_US)
    }

    fn winner(&self, now: u64) -> Option<usize> {
        let mut listed = self.order.iter().copied();
        listed
            .clone()
            .find(|&s| self.live(s, now))
            .or_else(|| listed.find(|&s| self.fresh(s, now)))
    }

    fn send(&mut self, c: &mut Compositor, source: usize, now: u64) {
        let outcome = c.frame(
            "main",
            SOURCES[source],
            &frame(source, self.sequence[source]),
            now,
        );
        if self.order.contains(&source) {
            assert_eq!(outcome, Ok(FrameOutcome::Accepted));
            self.received[source] = Some(now);
            self.sequence[source] += 1;
        } else {
            assert!(outcome.is_err());
        }
    }

    fn report(&mut self, c: &mut Compositor, source: usize, active: bool, now: u64) {
        c.activity(SOURCES[source], None, active, now);
        if active {
            self.active[source] = Some(now);
        }
    }

    /// Composes and checks what must hold at any moment.
    fn check(&self, c: &mut Compositor, now: u64) -> f32 {
        let composed = c.compose("main", now).unwrap();
        assert_eq!(composed.pixels.len(), 6);
        let value = composed.pixels[0];
        assert!(composed.pixels.iter().all(|&p| p == value), "{composed:?}");
        let winner = self.winner(now);
        assert_eq!(
            composed.winner.as_deref(),
            winner.map(|s| SOURCES[s]),
            "at {now} µs"
        );
        let fresh: Vec<f32> = self
            .order
            .iter()
            .filter(|&&s| self.fresh(s, now))
            .map(|&s| f32::from(VALUES[s]))
            .collect();
        if fresh.is_empty() {
            assert_eq!(value, BACKGROUND);
            assert!(!composed.mixing);
        } else {
            let low = fresh.iter().copied().fold(f32::MAX, f32::min);
            let high = fresh.iter().copied().fold(0.0, f32::max);
            // A blend scales each frame by its weight, so it can be below them all
            let low = if self.blend { 0.0 } else { low };
            assert!(
                (low - 1e-3..=high + 1e-3).contains(&value),
                "{value} is outside {low}..{high} at {now} µs"
            );
        }
        value
    }

    /// With nothing changing but new frames, the fade ends on the winner alone
    /// (or, blending, on the brightest active source).
    fn settle(&mut self, c: &mut Compositor, mut now: u64) -> u64 {
        let live: Vec<bool> = (0..4).map(|s| self.live(s, now)).collect();
        for _ in 0..=CROSSFADE_US / (10 * MS) + 1 {
            now += 10 * MS;
            for (source, &active) in live.iter().enumerate() {
                if self.fresh(source, now - 10 * MS) {
                    self.send(c, source, now);
                    self.report(c, source, active, now);
                }
            }
            self.check(c, now);
        }
        let value = self.check(c, now);
        let Some(winner) = self.winner(now) else {
            return now;
        };
        let brightest = self
            .order
            .iter()
            .filter(|&&s| self.blend && self.live(s, now))
            .map(|&s| VALUES[s])
            .max();
        assert_eq!(
            value,
            f32::from(brightest.unwrap_or(VALUES[winner])),
            "at {now} µs"
        );
        now
    }
}

#[test]
fn any_sequence_of_events_keeps_the_output_in_range_and_settles() {
    let mut rng = Rng(0x00f0_1506);
    for _ in 0..600 {
        let mut c = Compositor::new();
        let mut model = Model {
            order: order(&mut rng),
            blend: rng.below(2) == 0,
            ..Model::default()
        };
        c.configure(vec![settings(&model.order, model.blend)]);
        let mut now = 0;
        for _ in 0..300 {
            // Mostly small steps, sometimes past the staleness or the hold
            now += match rng.below(20) {
                0 => STALE_US + 1,
                1 => ACTIVITY_HOLD_US + 1,
                2 => 0,
                _ => MS * (1 + rng.below(60) as u64),
            };
            let source = rng.below(4);
            match rng.below(12) {
                0..=5 => model.send(&mut c, source, now),
                6 | 7 => model.report(&mut c, source, true, now),
                8 => model.report(&mut c, source, false, now),
                9 => {
                    c.forget_source(SOURCES[source]);
                    model.received[source] = None;
                    model.active[source] = None;
                }
                10 if rng.below(5) == 0 => {
                    model.order = order(&mut rng);
                    for dropped in 0..4 {
                        if !model.order.contains(&dropped) {
                            model.received[dropped] = None;
                        }
                    }
                    c.configure(vec![settings(&model.order, model.blend)]);
                }
                _ => {}
            }
            model.check(&mut c, now);
        }
        model.settle(&mut c, now);
    }
}

/// A source that drops out in the middle
/// of a fade leaves the other with part of its weight, shown at full. The next
/// change of winner then fades over only that part of the time.
#[test]
#[ignore = "known defect: a fade after a dropout mid-fade is shorter than CROSSFADE_US"]
fn a_fade_takes_its_full_time_after_a_source_dropped_out_mid_fade() {
    let mut c = Compositor::new();
    c.configure(vec![settings(&[0, 1], false)]);
    c.frame("main", "a", &frame(0, 0), 0).unwrap();
    c.frame("main", "b", &frame(1, 0), 0).unwrap();
    c.compose("main", 0);
    c.activity("b", None, true, 0);
    c.compose("main", 0);
    // 10 % into the fade to b, a's link drops: b shows alone
    c.compose("main", 30 * MS);
    c.forget_source("a");
    assert_eq!(c.compose("main", 30 * MS).unwrap().pixels[0], 90.0);
    // a is back at once and, being the higher priority and active, wins
    c.frame("main", "a", &frame(0, 1), 30 * MS).unwrap();
    c.activity("a", None, true, 30 * MS);
    c.compose("main", 30 * MS);
    let value = c.compose("main", 60 * MS).unwrap().pixels[0];
    // A tenth of the way from 90 to 40
    assert!((value - 85.0).abs() < 1.0, "{value}");
}
