//! The output core's behaviour: activation, the compositor's fallbacks, frames of the wrong size,
//! forgetting a source, the zone's pause, the test patterns, and the chains kept across
//! configurations.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]

mod common;

use common::{STEP_US, core_of, strip_frame, strip_zone, zone};
use folo_controller::{Media, OutputCore, Pattern, PatternError};
use folo_protocol::frames::{Pixels, SurfaceFrame};
use serde_json::json;

const INSTANCE: &str = "rec";

fn bytes(out: &folo_controller::StepOutput, target: &str) -> Vec<u8> {
    let frame = &out.frames[INSTANCE];
    frame
        .targets
        .iter()
        .find(|t| t.target == target)
        .unwrap()
        .colors
        .to_bytes()
}

#[test]
fn an_inactive_zone_drives_nothing_and_reports_inactive() {
    let zone = strip_zone("z", 4, INSTANCE, &json!({"active": false}));
    let mut core = core_of(&[zone]);
    let refused = core.frame("main", "local", &strip_frame(0, &[9; 12]), 1_000);
    assert!(refused.is_err(), "no active zone has the surface");
    let out = core.step(1_000);
    assert!(out.frames.is_empty());
    assert!(out.targets.is_empty());
    let live = out.zones["z"];
    assert!(!live.active);
    assert_eq!((live.ambient, live.quiet_s), (0.0, 0.0));
}

#[test]
fn a_zone_with_no_fresh_frame_shows_its_background_times_master() {
    let extra = json!({"reactive": "on"});
    let mut z = strip_zone("z", 2, INSTANCE, &extra);
    z.surfaces[0].background = "#804020".parse().unwrap();
    z.surfaces[0].master = 0.5;
    let mut core = core_of(&[z]);
    let out = core.step(1_000);
    assert_eq!(bytes(&out, "z-strip"), [64, 32, 16, 64, 32, 16]);
    // a frame shows, and is gone again once it is 500 ms old
    core.activity("local", None, true, 2_000);
    core.frame("main", "local", &strip_frame(1, &[200; 6]), 2_000)
        .unwrap();
    assert_eq!(bytes(&core.step(2_000), "z-strip"), [200; 6]);
    assert_eq!(bytes(&core.step(502_000), "z-strip"), [200; 6]);
    assert_eq!(
        bytes(&core.step(502_001), "z-strip"),
        [64, 32, 16, 64, 32, 16]
    );
}

#[test]
fn a_forgotten_source_leaves_the_lights_at_once() {
    let mut core = core_of(&[strip_zone("z", 2, INSTANCE, &json!({}))]);
    core.activity("local", None, true, 1_000);
    core.frame("main", "local", &strip_frame(5_000, &[90; 6]), 1_000)
        .unwrap();
    assert_eq!(bytes(&core.step(1_000), "z-strip"), [90; 6]);
    core.forget_source("local");
    assert_eq!(bytes(&core.step(2_000), "z-strip"), [0; 6]);
    // a restarted engine counting from 1 is taken at once
    core.frame("main", "local", &strip_frame(1, &[30; 6]), 3_000)
        .unwrap();
    assert_eq!(bytes(&core.step(3_000), "z-strip"), [30; 6]);
}

#[test]
fn a_frame_of_another_size_is_refused_and_the_target_keeps_its_colours() {
    let mut core = core_of(&[strip_zone("z", 2, INSTANCE, &json!({}))]);
    core.frame("main", "local", &strip_frame(0, &[50; 6]), 1_000)
        .unwrap();
    assert_eq!(bytes(&core.step(1_000), "z-strip"), [50; 6]);
    let wrong = SurfaceFrame::new(0, 1, 0, 3, 1, Pixels::Rgb8(vec![1; 9]));
    assert!(core.frame("main", "local", &wrong, 2_000).is_err());
    assert_eq!(bytes(&core.step(2_000), "z-strip"), [50; 6]);
}

#[test]
fn a_zone_without_sources_shows_its_ambient_light_from_the_start() {
    let extra = json!({
        "reactive": "auto",
        "ambient": {"color": "#FF0000", "level": 1.0, "idle_after": 1.0, "style": "solid"},
    });
    let mut z = strip_zone("z", 1, INSTANCE, &extra);
    z.surfaces[0].sources.clear();
    let mut core = core_of(&[z]);
    let mut now = 0;
    core.step(now);
    // 1 s of silence, then the 1.5 s fade
    while now < 2_500_000 + STEP_US {
        now += STEP_US;
        core.step(now);
    }
    let out = core.step(now);
    assert_eq!(bytes(&out, "z-strip"), [255, 0, 0]);
    assert_eq!(out.zones["z"].ambient, 1.0);
    assert!(out.zones["z"].quiet_s > 2.5);
}

/// The zone pauses when every linked source with a media session says paused, and switches
/// after 0.3 s of silence instead of `idle_after`.
#[test]
fn a_paused_player_switches_to_the_ambient_light_after_three_tenths_of_a_second() {
    let extra = json!({
        "reactive": "auto",
        "ambient": {"color": "#00FF00", "level": 1.0, "idle_after": 60.0, "on_pause": true},
    });
    let run = |media: Option<Media>| {
        let mut core = core_of(&[strip_zone("z", 1, INSTANCE, &extra)]);
        if let Some(media) = media {
            core.media("local", media);
        }
        let mut now = 0;
        core.step(now);
        for _ in 0..30 {
            now += STEP_US;
            core.activity("local", None, false, now);
            core.step(now);
        }
        core.step(now).zones["z"].ambient
    };
    assert!(run(Some(Media::Paused)) > 0.0, "paused");
    assert_eq!(run(Some(Media::Playing)), 0.0, "playing");
    assert_eq!(run(Some(Media::NoSession)), 0.0, "no session: never paused");
    assert_eq!(run(None), 0.0, "nothing said");
}

fn line_zone(active: bool) -> folo_protocol::generated::Zone {
    zone(json!({
        "id": "room", "active": active, "reactive": "on",
        "bounds": {"x": 4.0, "y": 2.0, "z": 2.0},
        "targets": [
            {
                "id": "bar", "kind": "line",
                "provider": {"instance": INSTANCE, "address": {"start": 0, "count": 4}},
                "geometry": {"kind": "line", "count": 4, "path": [
                    {"x": -2.0, "y": -1.0, "z": 0.0}, {"x": 2.0, "y": 1.0, "z": 2.0},
                ]},
            },
            {
                "id": "loose", "kind": "line",
                "provider": {"instance": INSTANCE, "address": {"start": 4, "count": 2}},
                "geometry": {"kind": "line", "count": 2},
            },
        ],
    }))
}

#[test]
fn position_shows_where_each_element_is_in_the_zone() {
    let mut core = core_of(&[line_zone(true)]);
    let chosen = core
        .start_pattern("room", &[], Pattern::Position, 5.0, 0)
        .unwrap();
    assert_eq!(chosen, ["bar", "loose"]);
    let out = core.step(0);
    // corner to corner of the box: 0, 1/3, 2/3 and 1 on every axis
    assert_eq!(
        bytes(&out, "bar"),
        [0, 0, 0, 85, 85, 85, 170, 170, 170, 255, 255, 255]
    );
    // an unplaced path is dark
    assert_eq!(bytes(&out, "loose"), [0; 6]);
    assert_eq!(out.targets["bar"], bytes(&out, "bar"));
}

#[test]
fn sweep_lights_one_element_at_a_time_and_identify_pulses() {
    let mut core = core_of(&[line_zone(true)]);
    core.start_pattern("room", &["bar".to_owned()], Pattern::Sweep, 5.0, 0)
        .unwrap();
    let lit = |out: &folo_controller::StepOutput| {
        bytes(out, "bar")
            .chunks(3)
            .map(|c| c == [63, 63, 63])
            .collect::<Vec<_>>()
    };
    assert_eq!(lit(&core.step(0)), [true, false, false, false]);
    assert_eq!(lit(&core.step(500_000)), [false, true, false, false]);
    assert_eq!(lit(&core.step(1_999_999)), [false, false, false, true]);
    assert_eq!(lit(&core.step(2_000_000)), [true, false, false, false]);

    core.start_pattern("room", &["bar".to_owned()], Pattern::Identify, 5.0, 0)
        .unwrap();
    assert_eq!(bytes(&core.step(0), "bar"), [0; 12]);
    assert_eq!(bytes(&core.step(500_000), "bar"), [63; 12]);
    assert_eq!(bytes(&core.step(1_000_000), "bar"), [0; 12]);
}

#[test]
fn a_room_sweep_lights_elements_by_where_they_are() {
    let mut core = core_of(&[line_zone(true)]);
    let lit = |out: &folo_controller::StepOutput| {
        bytes(out, "bar")
            .chunks(3)
            .map(|c| c == [63, 63, 63])
            .collect::<Vec<_>>()
    };
    // the bar runs from the left, back, floor corner of the box to the opposite one
    for pattern in [
        Pattern::LeftRight,
        Pattern::FrontBack,
        Pattern::FloorCeiling,
    ] {
        core.start_pattern("room", &[], pattern, 5.0, 0).unwrap();
        let order: [usize; 4] = if pattern == Pattern::FrontBack {
            [3, 2, 1, 0]
        } else {
            [0, 1, 2, 3]
        };
        for (at, element) in [100_000, 697_000, 1_303_000, 1_900_000]
            .into_iter()
            .zip(order)
        {
            let mut expected = [false; 4];
            expected[element] = true;
            for pass in [0, 2_000_000] {
                let out = core.step(pass + at);
                assert_eq!(lit(&out), expected, "{pattern:?} at {at}");
                assert_eq!(bytes(&out, "loose"), [0; 6], "an unplaced path is dark");
            }
        }
        // between two elements nothing is lit
        assert_eq!(lit(&core.step(4_400_000)), [false; 4], "{pattern:?}");
    }
}

#[test]
fn a_pattern_runs_on_an_inactive_zone_and_ends_by_itself() {
    let mut core = core_of(&[line_zone(false)]);
    assert!(core.step(0).frames.is_empty());
    core.start_pattern("room", &["bar".to_owned()], Pattern::Identify, 1.0, 0)
        .unwrap();
    let out = core.step(500_000);
    assert_eq!(out.frames[INSTANCE].targets.len(), 1);
    assert!(!out.zones["room"].active);
    // ended: nothing drives the target, so its instance gets nothing (and is released)
    assert!(core.step(1_000_000).frames.is_empty());
}

#[test]
fn patterns_refuse_what_the_zone_doesnt_have() {
    let mut core = core_of(&[line_zone(true)]);
    assert_eq!(
        core.start_pattern("nope", &[], Pattern::Sweep, 5.0, 0),
        Err(PatternError::UnknownZone)
    );
    assert_eq!(
        core.start_pattern("room", &["bar".into(), "x".into()], Pattern::Sweep, 5.0, 0),
        Err(PatternError::UnknownTarget("x".into()))
    );
    // nothing started
    assert_eq!(bytes(&core.step(0), "bar"), [0; 12]);
}

/// The flash limiter's history outlives a configuration that leaves the target's settings as
/// they were: an edit elsewhere in the zones can't let a fourth flash through.
#[test]
fn a_new_revision_keeps_the_flash_limiters_history() {
    let extra = json!({"flash_limiter": {"enabled": true}});
    let zones = [strip_zone("z", 1, INSTANCE, &extra)];
    let mut core = core_of(&zones);
    let mut edges = 0;
    let mut last = None;
    // 10 Hz black and white for one second; a new revision halfway
    for i in 0..60u32 {
        let now = 1_000_000 + u64::from(i) * STEP_US;
        if i == 30 {
            core.configure(2, &zones);
        }
        let value = if (i / 3) % 2 == 0 { 255 } else { 0 };
        core.activity("local", None, true, now);
        core.frame("main", "local", &strip_frame(i, &[value; 3]), now)
            .unwrap();
        let shown = bytes(&core.step(now), "z-strip")[0];
        if last.is_some_and(|l| l != shown) {
            edges += 1;
        }
        last = Some(shown);
    }
    // three flashes are six edges; the release after the window may add one
    assert!(edges <= 7, "{edges} edges in a second");
}

#[test]
fn display_targets_and_targets_without_an_instance_are_not_sent() {
    let z = zone(json!({
        "id": "z",
        "targets": [
            {"id": "screen", "kind": "display", "provider": {"instance": INSTANCE}, "geometry": {"kind": "display"}},
            {"id": "spare", "kind": "point", "geometry": {"kind": "point"}},
        ],
    }));
    let mut core = core_of(&[z]);
    let out = core.step(0);
    assert!(out.frames.is_empty());
    assert!(!out.targets.contains_key("screen"));
    // a target bound to no instance still shows on its topic
    assert!(out.targets.contains_key("spare"));
}

/// A rough measure of one step on the parity path, for the 0.8 ms budget (ADR-0036): a 300-LED
/// strip, in this build profile. It asserts nothing about time, only prints it.
#[test]
fn a_step_of_a_three_hundred_led_strip_is_measured() {
    let mut core: OutputCore = core_of(&[strip_zone("z", 300, INSTANCE, &json!({}))]);
    let row: Vec<u8> = (0..900).map(|i| (i % 256) as u8).collect();
    let steps = 2_000u32;
    let start = std::time::Instant::now();
    for i in 0..steps {
        let now = 1_000_000 + u64::from(i) * STEP_US;
        core.activity("local", None, true, now);
        core.frame("main", "local", &strip_frame(i, &row), now)
            .unwrap();
        std::hint::black_box(core.step(now));
    }
    let per_step = start.elapsed() / steps;
    eprintln!("one step of a 300-LED strip: {per_step:?}");
}

/// Edges in what `target` shows while a 10 Hz black-and-white strobe runs for a second, with
/// `change` applied to the core halfway.
fn strobe_edges(
    core: &mut OutputCore,
    target: &str,
    mut change: impl FnMut(&mut OutputCore),
) -> usize {
    let mut edges = 0;
    let mut last = None;
    for i in 0..60u32 {
        let now = 1_000_000 + u64::from(i) * STEP_US;
        if i == 30 {
            change(core);
        }
        let value = if (i / 3) % 2 == 0 { 255 } else { 0 };
        core.activity("local", None, true, now);
        core.frame("main", "local", &strip_frame(i, &[value; 3]), now)
            .unwrap();
        let shown = bytes(&core.step(now), target)[0];
        edges += usize::from(last.is_some_and(|l| l != shown));
        last = Some(shown);
    }
    edges
}

/// New calibration for the target makes a new chain, which carries on with the old one's
/// flashes: a slider moved during a strobe can't open a fresh window.
#[test]
fn a_calibration_edit_keeps_the_flash_limiters_history() {
    let extra = json!({"flash_limiter": {"enabled": true}});
    let zones = [strip_zone("z", 1, INSTANCE, &extra)];
    let mut edited = zones.clone();
    edited[0].targets[0].calibration.gamma = 1.1;
    let mut core = core_of(&zones);
    let edges = strobe_edges(&mut core, "z-strip", |core| {
        core.configure(2, &edited);
    });
    assert!(edges <= 7, "{edges} edges in a second");
}

/// A zone that takes a target over takes its limiter's history too.
#[test]
fn a_take_over_keeps_the_flash_limiters_history() {
    let extra = json!({"flash_limiter": {"enabled": true}});
    let mut a = strip_zone("a", 1, INSTANCE, &extra);
    let mut b = strip_zone(
        "b",
        1,
        INSTANCE,
        &json!({"flash_limiter": {"enabled": true}, "active": false}),
    );
    // the same lamp in both zones
    a.targets[0].id = "lamp".parse().unwrap();
    a.mappings[0].target = "lamp".parse().unwrap();
    b.targets[0].id = "lamp".parse().unwrap();
    b.mappings[0].target = "lamp".parse().unwrap();
    let mut swapped = [a.clone(), b.clone()];
    swapped[0].active = false;
    swapped[1].active = true;
    let mut core = core_of(&[a, b]);
    let edges = strobe_edges(&mut core, "lamp", |core| {
        core.configure(2, &swapped);
    });
    assert!(edges <= 7, "{edges} edges in a second");
}

#[test]
fn a_pattern_ends_when_another_zone_comes_on_for_its_target() {
    let mut on = line_zone(false);
    on.id = "other".parse().unwrap();
    on.active = true;
    let mut core = core_of(&[line_zone(false)]);
    core.start_pattern("room", &["bar".to_owned()], Pattern::Sweep, 30.0, 0)
        .unwrap();
    assert_eq!(core.patterns(), [("room".to_owned(), "bar".to_owned())]);
    core.configure(2, &[line_zone(false), on]);
    assert_eq!(core.patterns(), Vec::<(String, String)>::new());
    // the zone that now drives it shows its own (projected, here black) colours
    assert_eq!(bytes(&core.step(1_000), "bar"), [0; 12]);
}

#[test]
fn patterns_leave_display_targets_alone() {
    let z = zone(json!({
        "id": "z",
        "targets": [
            {"id": "screen", "kind": "display", "provider": {"instance": INSTANCE}, "geometry": {"kind": "display"}},
            {"id": "lamp", "kind": "point", "provider": {"instance": INSTANCE}, "geometry": {"kind": "point"}},
        ],
    }));
    let mut core = core_of(&[z]);
    assert_eq!(
        core.start_pattern("z", &[], Pattern::Identify, 5.0, 0),
        Ok(vec!["lamp".to_owned()])
    );
    assert_eq!(
        core.start_pattern("z", &["screen".to_owned()], Pattern::Identify, 5.0, 0),
        Err(PatternError::UnknownTarget("screen".into()))
    );
    assert!(!core.step(0).targets.contains_key("screen"));
}

/// A zone that comes on again starts its delay lines empty, so frames from before it went off
/// don't come out after.
#[test]
fn a_zone_that_comes_on_again_forgets_its_delayed_frames() {
    let mut z = strip_zone("z", 1, INSTANCE, &json!({}));
    z.targets[0].calibration.latency_ms = 200.0;
    let mut off = z.clone();
    off.active = false;
    let mut core = core_of(std::slice::from_ref(&z));
    let mut now = 1_000_000;
    for i in 0..30 {
        now += STEP_US;
        core.frame("main", "local", &strip_frame(i, &[10; 3]), now)
            .unwrap();
        core.step(now);
    }
    core.configure(2, std::slice::from_ref(&off));
    core.step(now + STEP_US);
    core.configure(3, std::slice::from_ref(&z));
    now += 2 * STEP_US;
    core.frame("main", "local", &strip_frame(100, &[200; 3]), now)
        .unwrap();
    assert_eq!(bytes(&core.step(now), "z-strip"), [200; 3]);
}

/// Two zones whose targets are both called `strip`, on the instances `one` and `two`, as two WLED
/// devices name theirs. Their surfaces are `main` and `main-b`.
fn two_strips(second_active: bool) -> [folo_protocol::generated::Zone; 2] {
    let mut a = strip_zone("a", 1, "one", &json!({"flash_limiter": {"enabled": true}}));
    let mut b = strip_zone(
        "b",
        1,
        "two",
        &json!({"flash_limiter": {"enabled": true}, "active": second_active}),
    );
    for zone in [&mut a, &mut b] {
        zone.targets[0].id = "strip".parse().unwrap();
        zone.mappings[0].target = "strip".parse().unwrap();
    }
    b.surfaces[0].id = "main-b".parse().unwrap();
    b.mappings[0].surface = "main-b".parse().unwrap();
    [a, b]
}

fn strip_of(out: &folo_controller::StepOutput, instance: &str) -> Vec<u8> {
    let [target] = &out.frames[instance].targets[..] else {
        panic!("{instance} gets one target");
    };
    assert_eq!(target.target, "strip");
    target.colors.to_bytes()
}

#[test]
fn the_same_target_id_on_two_instances_is_two_targets() {
    let mut core = core_of(&two_strips(true));
    core.activity("local", None, true, 1_000);
    core.frame("main", "local", &strip_frame(0, &[10; 3]), 1_000)
        .unwrap();
    core.frame("main-b", "local", &strip_frame(0, &[20; 3]), 1_000)
        .unwrap();
    let out = core.step(1_000);
    assert_eq!(strip_of(&out, "one"), [10; 3]);
    assert_eq!(strip_of(&out, "two"), [20; 3]);
    // the live topic has the id only: it shows the first zone's
    assert_eq!(out.targets["strip"], [10; 3]);
}

#[test]
fn a_pattern_leaves_the_same_id_on_another_instance_alone() {
    let mut core = core_of(&two_strips(true));
    core.activity("local", None, true, 1_000);
    core.frame("main-b", "local", &strip_frame(0, &[20; 3]), 1_000)
        .unwrap();
    core.start_pattern("a", &[], Pattern::Sweep, 30.0, 1_000)
        .unwrap();
    // it goes on when the zones are written again, with the other device's zone active
    core.configure(2, &two_strips(true));
    assert_eq!(core.patterns(), [("a".to_owned(), "strip".to_owned())]);
    assert_eq!(strip_of(&core.step(1_000), "two"), [20; 3]);
    // and both can run one
    core.start_pattern("b", &[], Pattern::Sweep, 30.0, 1_000)
        .unwrap();
    assert_eq!(core.patterns().len(), 2);
    core.stop_pattern("a", "strip");
    assert_eq!(core.patterns(), [("b".to_owned(), "strip".to_owned())]);
}
