//! The output core's source switching across zones under random frames,
//! reports, lost links, media states, test patterns and new configurations.

mod common;

use common::{strip_frame, strip_zone};
use folo_compositor::STALE_US;
use folo_controller::{Media, OutputCore, Pattern};
use folo_protocol::generated::Zone;
use serde_json::json;

/// xorshift64*: the same inputs on every run, so a failure can be repeated.
struct Rng(u64);

impl Rng {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let next = self.0.wrapping_mul(0x2545_f491_4f6c_dd1d);
        usize::try_from(next % limit.max(1) as u64).unwrap()
    }
}

const SOURCES: [&str; 3] = ["local", "desk", "den"];
const ZONES: [&str; 2] = ["one", "two"];

/// Two zones that may or may not be active, each with some of the sources on
/// its surface `main`, a strip of 3 to 5 lights, the same or not.
fn zones(rng: &mut Rng) -> Vec<Zone> {
    ZONES
        .iter()
        .map(|id| {
            let leds = 3 + u32::try_from(rng.below(3)).unwrap();
            let first = rng.below(SOURCES.len());
            let sources: Vec<&str> = (0..=rng.below(SOURCES.len()))
                .map(|i| SOURCES[(first + i) % SOURCES.len()])
                .collect();
            strip_zone(
                id,
                leds,
                id,
                &json!({
                    "active": rng.below(4) != 0,
                    "surfaces": [{
                        "id": "main", "kind": "strip",
                        "resolution": {"width": leds, "height": 1},
                        "role": "strip.main", "sources": sources,
                        "blend_sources": rng.below(2) == 0,
                    }],
                }),
            )
        })
        .collect()
}

#[test]
fn any_sequence_of_events_keeps_every_target_its_size_and_ends_uniform() {
    let mut rng = Rng(0x00f0_1507);
    let mut taken = 0;
    for _ in 0..150 {
        let mut core = OutputCore::new();
        let mut revision = 0;
        let mut configured = zones(&mut rng);
        core.configure(revision, &configured);
        let mut now = 0;
        for sequence in 0..400 {
            now += match rng.below(20) {
                0 => STALE_US + 1,
                _ => 1_000 * (1 + rng.below(40) as u64),
            };
            let source = SOURCES[rng.below(SOURCES.len())];
            match rng.below(16) {
                0..=6 => {
                    let cells = 3 + rng.below(3);
                    let frame = strip_frame(sequence, &vec![200; cells * 3]);
                    taken += u32::from(core.frame("main", source, &frame, now).is_ok());
                }
                7 => core.activity(source, None, rng.below(3) != 0, now),
                8 => core.activity(source, Some("main"), rng.below(3) != 0, now),
                9 => core.forget_source(source),
                10 => core.media(
                    source,
                    Media::from_state(["playing", "paused", ""][rng.below(3)]),
                ),
                11 if rng.below(5) == 0 => {
                    revision += 1;
                    configured = zones(&mut rng);
                    core.configure(revision, &configured);
                }
                12 if rng.below(3) == 0 => {
                    let zone = ZONES[rng.below(ZONES.len())];
                    core.start_pattern(zone, &[], Pattern::Identify, 1.0, now)
                        .unwrap();
                }
                _ => {}
            }
            let step = core.step(now);
            for zone in &configured {
                let target = &zone.targets[0];
                if let Some(colours) = step.targets.get(target.id.as_str()) {
                    let leds = target.provider.address.count;
                    assert_eq!(
                        colours.len() as u64,
                        u64::from(leds) * 3,
                        "{} at {now} µs",
                        target.id.as_str()
                    );
                }
                assert!(step.zones.contains_key(zone.id.as_str()));
            }
        }
        // Every source gone and every pattern over: nothing of them is left
        for source in SOURCES {
            core.forget_source(source);
        }
        for step in 1..=400 {
            core.step(now + step * 1_000_000 / 60);
        }
        let last = core.step(now + 10_000_000);
        assert_eq!(core.patterns().len(), 0);
        // The zones' surfaces show black behind no frame; only ambient light may remain
        for zone in &configured {
            if let Some(colours) = last.targets.get(zone.targets[0].id.as_str()) {
                let first = &colours[..3];
                assert!(colours.chunks(3).all(|light| light == first), "{colours:?}");
            }
        }
    }
    assert!(taken > 1_000, "{taken}");
}

#[test]
fn a_forgotten_source_is_off_the_lights_at_once() {
    let mut core = OutputCore::new();
    core.configure(0, &[strip_zone("one", 3, "one", &json!({"active": true}))]);
    core.frame("main", "local", &strip_frame(0, &[200; 9]), 0)
        .unwrap();
    assert_eq!(core.step(0).targets["one-strip"], [200; 9]);
    // No time has passed, so only forgetting the source can take its frame off
    core.forget_source("local");
    assert_eq!(core.step(0).targets["one-strip"], [0; 9]);
}
