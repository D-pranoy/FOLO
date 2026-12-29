//! Local ingest on a source (RB-16 step 8, ADR-0050 D18 to D21): while a
//! program on this machine has a fresh frame for a surface, the node sends
//! that to its controller in place of its engine's.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use folo_protocol::frames::{SurfaceFrame, decode_surface, encode_surface};
use folo_store::Doc;
use serde_json::{Value, json};

use crate::api::{self, INGEST_TOKENS};
use crate::ingest::{Held, STALE, Sent};
use crate::node::Node;
use crate::source_session::{TYPE_SURFACE, rpc};

/// How often the source is reported active, as the engine does.
const REPORT_EVERY: Duration = Duration::from_millis(100);
/// Where a surface message has its index and sequence number, after its type byte.
const INDEX_AT: usize = 1 + 8;
const SEQUENCE_AT: usize = 1 + 16;
/// The engine, among the producers of a surface's frames; programs have their
/// connection's number, which is never 0.
const ENGINE: u64 = 0;

/// A surface the controller assigned to this source.
#[derive(Debug, Clone, PartialEq)]
struct Assigned {
    id: String,
    size: (u64, u64),
    master: f64,
}

/// A program's frame for a surface that it feeds now.
pub(crate) struct Chosen {
    index: usize,
    surface: Assigned,
    producer: u64,
    held: Held,
}

/// How the frames sent for a surface are numbered: on, whoever makes them.
struct Numbering {
    producer: u64,
    /// Added to the producer's own numbers.
    offset: u32,
    last: u32,
}

/// What a link keeps of the local programs.
#[derive(Default)]
pub(crate) struct LocalFrames {
    /// By surface id: a new configuration may move a surface to another index.
    numbering: HashMap<String, Numbering>,
    /// The producer and update of the program's frame last sent, by surface id.
    passed: HashMap<String, (u64, u64)>,
    /// The surfaces by index, as of this round.
    assigned: Vec<Assigned>,
    /// When the source was last reported active for a program.
    reported: Option<Instant>,
}

fn assigned(config: Option<&Value>) -> Vec<Assigned> {
    let Some(config) = config else {
        return Vec::new();
    };
    let published = &config["publish"]["surfaces"];
    let surfaces = config["surfaces"].as_array().into_iter().flatten();
    surfaces
        .zip(published.as_array().into_iter().flatten())
        .map(|(surface, size)| {
            let surface = &surface["surface"];
            Assigned {
                id: surface["id"].as_str().unwrap_or_default().to_owned(),
                size: (
                    size["width"].as_u64().unwrap_or(0),
                    size["height"].as_u64().unwrap_or(0),
                ),
                master: surface["master"].as_f64().unwrap_or(1.0),
            }
        })
        .collect()
}

/// The program that feeds a surface: of those with a fresh frame of its size,
/// the first.
fn feeds(sent: &[Sent], surface: &Assigned, now: Instant) -> Option<(u64, Held)> {
    sent.iter().find_map(|program| {
        let (_, held) = program
            .frames
            .iter()
            .find(|(p, _)| p.surface == surface.id)?;
        let fresh = now.saturating_duration_since(held.at) <= STALE;
        let header = folo_protocol::frames::surface_header(&held.bytes).ok()?;
        let size = (u64::from(header.width), u64::from(header.height));
        (fresh && size == surface.size).then(|| (program.number, held.clone()))
    })
}

impl LocalFrames {
    /// The surfaces that programs feed now.
    pub(crate) fn choose(&mut self, node: &Node) -> Vec<Chosen> {
        self.assigned = node.supervisor.with_config(assigned);
        let mut sent = node.ingest.sent();
        if sent.is_empty() {
            return Vec::new();
        }
        // The token made first wins: the list is in that order
        let tokens = node.store.get(Doc::Clients);
        let tokens = api::list(&tokens, INGEST_TOKENS);
        sent.sort_by_key(|program| {
            let place = tokens
                .iter()
                .position(|t| t["id"] == program.token.as_str());
            place.unwrap_or(usize::MAX)
        });
        let now = Instant::now();
        let surfaces = self.assigned.iter().enumerate();
        surfaces
            .filter_map(|(index, surface)| {
                let (producer, held) = feeds(&sent, surface, now)?;
                Some(Chosen {
                    index,
                    surface: surface.clone(),
                    producer,
                    held,
                })
            })
            .collect()
    }

    /// What goes to the controller: the engine's messages without the frames
    /// that programs replace, and the programs' new ones. `linked`: the engine
    /// is there to report its own activity once the programs stop.
    pub(crate) fn merge(
        &mut self,
        engine: Vec<Vec<u8>>,
        chosen: &[Chosen],
        linked: bool,
    ) -> Vec<Vec<u8>> {
        let mut out = Vec::with_capacity(engine.len() + chosen.len() + 1);
        let now = Instant::now();
        // The activity goes ahead of the frames it goes with
        if !chosen.is_empty() {
            if self
                .reported
                .is_none_or(|at| now.saturating_duration_since(at) >= REPORT_EVERY)
            {
                self.reported = Some(now);
                out.push(activity(true));
            }
        } else if self.reported.take().is_some() && !linked {
            out.push(activity(false));
        }
        for mut message in engine {
            if message.first() == Some(&TYPE_SURFACE) {
                let index = usize::from(u16::from_le_bytes(bytes_at(&message, INDEX_AT)));
                if chosen.iter().any(|c| c.index == index) {
                    continue;
                }
                if let Some(id) = self.assigned.get(index).map(|surface| surface.id.clone()) {
                    let own = u32::from_le_bytes(bytes_at(&message, SEQUENCE_AT));
                    let sequence = self.number(&id, ENGINE, own);
                    if let Some(place) = message.get_mut(SEQUENCE_AT..SEQUENCE_AT + 4) {
                        place.copy_from_slice(&sequence.to_le_bytes());
                    }
                }
            }
            out.push(message);
        }
        for chosen in chosen {
            let id = &chosen.surface.id;
            let this = (chosen.producer, chosen.held.update);
            if self.passed.get(id) == Some(&this) {
                continue;
            }
            self.passed.insert(id.clone(), this);
            // It was checked when it arrived
            let Ok(mut frame) = decode_surface(&chosen.held.bytes) else {
                continue;
            };
            frame.apply_master(chosen.surface.master);
            frame.sequence = self.number(id, chosen.producer, frame.sequence);
            out.extend(message_of(frame, chosen.index));
        }
        out
    }

    /// A frame's number on the link: the producer's own for the first one that
    /// feeds the surface, and going on from the last number for the next.
    fn number(&mut self, surface: &str, producer: u64, own: u32) -> u32 {
        let numbering = self
            .numbering
            .entry(surface.to_owned())
            .or_insert(Numbering {
                producer,
                offset: 0,
                last: own,
            });
        // The engine started over at 0. With an offset the controller wouldn't see
        // that, and would drop its frames as late until the last one is stale
        let sent = own.wrapping_add(numbering.offset);
        let behind = sent.wrapping_sub(numbering.last) >= 1 << 31;
        let restarted = producer == ENGINE && numbering.offset != 0 && behind;
        if numbering.producer != producer || restarted {
            numbering.producer = producer;
            numbering.offset = numbering.last.wrapping_add(1).wrapping_sub(own);
        }
        numbering.last = own.wrapping_add(numbering.offset);
        numbering.last
    }
}

fn bytes_at<const N: usize>(message: &[u8], at: usize) -> [u8; N] {
    message
        .get(at..at + N)
        .and_then(|bytes| bytes.try_into().ok())
        .unwrap_or([0; N])
}

/// An `activity` for the whole source: one for a surface alone would go on
/// hiding the source's own from the controller once the program stops.
fn activity(active: bool) -> Vec<u8> {
    let params = json!({"active": active, "quiet_s": 0});
    rpc(&json!({"jsonrpc": "2.0", "method": "activity", "params": params}))
}

fn message_of(mut frame: SurfaceFrame, index: usize) -> Option<Vec<u8>> {
    frame.index = u16::try_from(index).ok()?;
    let encoded = encode_surface(&frame).ok()?;
    let mut message = Vec::with_capacity(encoded.len() + 1);
    message.push(TYPE_SURFACE);
    message.extend_from_slice(&encoded);
    Some(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::tests::{frame, place};

    fn surface(id: &str) -> Assigned {
        Assigned {
            id: id.into(),
            size: (2, 1),
            master: 0.5,
        }
    }

    fn engine_frame(index: u16, sequence: u32) -> Vec<u8> {
        let mut message = vec![TYPE_SURFACE];
        message.extend(frame(index, sequence, (2, 1), 9));
        message
    }

    fn held(update: u64, sequence: u32) -> Held {
        Held {
            update,
            at: Instant::now(),
            // The program's own index, which isn't the link's
            bytes: frame(7, sequence, (2, 1), 200).into(),
        }
    }

    /// The index, sequence number and first value of the surface messages.
    fn frames(messages: &[Vec<u8>]) -> Vec<(u16, u32, u8)> {
        let frames = messages.iter().filter(|m| m[0] == TYPE_SURFACE);
        frames
            .map(|message| {
                let frame = decode_surface(&message[1..]).unwrap();
                let folo_protocol::frames::Pixels::Rgb8(values) = frame.pixels else {
                    panic!("not rgb8");
                };
                (frame.index, frame.sequence, values[0])
            })
            .collect()
    }

    fn activities(messages: &[Vec<u8>]) -> Vec<bool> {
        let others = messages.iter().filter(|m| m[0] != TYPE_SURFACE);
        others
            .map(|message| {
                let body: Value = serde_json::from_slice(&message[1..]).unwrap();
                assert_eq!(body["method"], "activity");
                body["params"]["active"].as_bool().unwrap()
            })
            .collect()
    }

    #[test]
    fn a_program_stands_in_for_the_engine_and_the_count_goes_on() {
        let mut local = LocalFrames {
            assigned: vec![surface("a"), surface("b")],
            ..LocalFrames::default()
        };
        let engine = |sequence| vec![engine_frame(0, sequence), engine_frame(1, sequence)];
        // Without programs, what the engine sent goes on as it is
        assert_eq!(local.merge(engine(500), &[], true), engine(500));

        let chosen = |update, sequence| {
            [Chosen {
                index: 1,
                surface: surface("b"),
                producer: 3,
                held: held(update, sequence),
            }]
        };
        let out = local.merge(engine(501), &chosen(1, 0), true);
        // Its frame has the surface's master, index and the next number
        assert_eq!(frames(&out), [(0, 501, 9), (1, 501, 100)]);
        assert_eq!(activities(&out), [true]);
        // The same frame isn't sent twice, nor the activity again at once
        let out = local.merge(engine(502), &chosen(1, 0), true);
        assert_eq!(frames(&out), [(0, 502, 9)]);
        assert_eq!(activities(&out), Vec::<bool>::new());
        let out = local.merge(Vec::new(), &chosen(2, 40), true);
        assert_eq!(frames(&out), [(1, 541, 100)]);
        // Back to the engine, whose own number is behind by now
        let out = local.merge(engine(503), &[], true);
        assert_eq!(frames(&out), [(0, 503, 9), (1, 542, 9)]);
        assert_eq!(activities(&out), Vec::<bool>::new());
        let out = local.merge(engine(504), &[], true);
        assert_eq!(frames(&out), [(0, 504, 9), (1, 543, 9)]);
    }

    #[test]
    fn an_engine_that_starts_over_after_a_program_isnt_taken_for_late() {
        let mut local = LocalFrames::default();
        assert_eq!(local.number("a", ENGINE, 5_000), 5_000);
        assert_eq!(local.number("a", 1, 0), 5_001);
        assert_eq!(local.number("a", ENGINE, 5_060), 5_002);
        assert_eq!(local.number("a", ENGINE, 5_061), 5_003);
        // It restarts at 0: its count goes on
        assert_eq!(local.number("a", ENGINE, 0), 5_004);
        assert_eq!(local.number("a", ENGINE, 1), 5_005);
        // Without a program before it, its own numbers go through as they are,
        // which the controller knows as a restart
        assert_eq!(local.number("b", ENGINE, 5_000), 5_000);
        assert_eq!(local.number("b", ENGINE, 0), 0);
    }

    #[test]
    fn without_an_engine_the_end_of_the_activity_is_told_once() {
        let mut local = LocalFrames {
            assigned: vec![surface("a")],
            ..LocalFrames::default()
        };
        let chosen = [Chosen {
            index: 0,
            surface: surface("a"),
            producer: 1,
            held: held(1, 0),
        }];
        let out = local.merge(Vec::new(), &chosen, false);
        assert_eq!(activities(&out), [true]);
        assert_eq!(activities(&local.merge(Vec::new(), &[], false)), [false]);
        assert_eq!(local.merge(Vec::new(), &[], false), Vec::<Vec<u8>>::new());
    }

    #[test]
    fn the_first_program_with_a_fresh_frame_of_the_right_size_feeds_a_surface() {
        let program = |number, held| Sent {
            token: format!("ingest-{number}"),
            number,
            frames: vec![(place("", "a"), held)],
        };
        let now = Instant::now();
        let mut stale = held(1, 0);
        let Some(then) = now.checked_sub(STALE + Duration::from_millis(1)) else {
            return;
        };
        stale.at = then;
        let mut wide = held(1, 0);
        wide.bytes = frame(0, 0, (3, 1), 1).into();
        let sent = [
            program(1, stale),
            program(2, wide),
            program(3, held(1, 0)),
            program(4, held(1, 0)),
        ];
        assert_eq!(feeds(&sent, &surface("a"), now).unwrap().0, 3);
        assert!(feeds(&sent, &surface("b"), now).is_none());
        assert!(feeds(&sent[..2], &surface("a"), now).is_none());
    }
}
