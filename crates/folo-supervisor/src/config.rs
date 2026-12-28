//! The effect engine's configuration: the `config.apply` the node builds
//! from its documents (docs/architecture/control-plane.md#supervision).

use std::collections::{HashMap, HashSet};

use folo_protocol::clamp::clamp;
use folo_protocol::strip::scale_span;
use serde_json::{Map, Value, json};

/// The local source's id in `sources.json`, as the migration names it.
pub const LOCAL_SOURCE: &str = "local";
/// The rate surfaces are published at (docs/architecture/overview.md).
const RATE_HZ: u32 = 60;
/// Canvases are published at most this size (docs/specs/source-link.md).
const CANVAS_MAX: (u64, u64) = (128, 72);
/// The most surfaces a `config.apply` holds (its schema's `maxItems`).
const MAX_SURFACES: usize = 64;

/// What live clients want from a source besides its surfaces
/// (docs/specs/client-api.md#topics-and-delivery).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The `beat` signal.
    pub beat: bool,
    /// The `spectrum` signal.
    pub spectrum: bool,
    /// The `levels` notifications of every surface.
    pub levels: bool,
}

/// [`source_config`] for the node's own engine.
#[must_use]
pub fn local_config(zones: &Value, show: &Value, sources: &Value, wanted: Wanted) -> Value {
    source_config(zones, show, sources, LOCAL_SOURCE, wanted)
}

/// `config.apply`'s params for the source `id`, without `revision`, which
/// the link adds when it sends them. The surfaces are those the source lists,
/// then those that name it (ADR-0057). Only zones whose `active` is not false
/// have surfaces assigned (ADR-0036 D6). Each signal keeps its index whatever
/// else is wanted (`beat` 0, `spectrum` 1), so a frame that arrives after
/// the wanted signals change is never taken for another signal's.
#[must_use]
pub fn source_config(
    zones: &Value,
    show: &Value,
    sources: &Value,
    id: &str,
    wanted: Wanted,
) -> Value {
    let inputs = find_source(sources, id).map_or_else(default_inputs, |s| s["inputs"].clone());

    let mut assigned = Vec::new();
    let mut publish = Vec::new();
    let mut scene_ids: Vec<String> = Vec::new();
    let mut stretched = Vec::new();
    for (zone, surface) in wanted_surfaces(zones, sources, id)
        .into_iter()
        .take(MAX_SURFACES)
    {
        let index = assigned.len();
        let mut scene = show["active"][zone["id"].as_str().unwrap_or_default()]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        // A surface whose `cells` were written for another length gets a copy of its own
        if let Some(copy) = stretched_scene(show, &scene, surface, index) {
            copy["id"]
                .as_str()
                .unwrap_or_default()
                .clone_into(&mut scene);
            stretched.push(copy);
        } else if !scene.is_empty() && !scene_ids.contains(&scene) {
            scene_ids.push(scene.clone());
        }
        assigned.push(json!({
            "index": index,
            "surface": surface,
            "scene": scene,
            "role": surface["role"],
            "beat_offset_ms": zone["beat_offset_ms"],
            "album_colors": zone["album_colors"],
        }));
        let (width, height) = published_size(surface);
        publish.push(json!({
            "index": index,
            "width": width,
            "height": height,
            "rate_hz": RATE_HZ,
            "pixel_format": "rgb8",
            "lz4": false,
        }));
    }
    let signals: Vec<Value> = [("beat", wanted.beat), ("spectrum", wanted.spectrum)]
        .into_iter()
        .enumerate()
        .filter(|(_, (_, on))| *on)
        .map(|(index, (name, _))| json!({"name": name, "index": index}))
        .collect();
    let levels: Vec<usize> = if wanted.levels {
        (0..assigned.len()).collect()
    } else {
        Vec::new()
    };
    let scenes: Vec<Value> = scene_ids
        .iter()
        .filter_map(|id| {
            show["scenes"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|s| s["id"] == id.as_str())
                .cloned()
        })
        .chain(stretched)
        .collect();
    json!({
        "inputs": inputs,
        "surfaces": assigned,
        "scenes": scenes,
        "publish": {"surfaces": publish, "signals": signals, "levels": levels},
    })
}

/// The scene `id` for `surface`, with its `cells` regions stretched from the surface's
/// `cells_width` to its width (ADR-0039), under an id of its own. `None` when nothing changes.
fn stretched_scene(show: &Value, id: &str, surface: &Value, index: usize) -> Option<Value> {
    let from = surface["cells_width"].as_u64()?;
    let to = surface["resolution"]["width"].as_u64()?;
    if from == to {
        return None;
    }
    let mut scene = show["scenes"]
        .as_array()?
        .iter()
        .find(|s| s["id"] == id)?
        .clone();
    let mut changed = false;
    for layers in scene["layers_by_role"].as_object_mut()?.values_mut() {
        for layer in layers.as_array_mut().into_iter().flatten() {
            let region = &mut layer["region"];
            if region["kind"] != "cells" {
                continue;
            }
            let start = region["start"].as_u64().unwrap_or(0);
            let end = region["end"].as_u64().unwrap_or(0).max(start);
            let (start, count) = scale_span(start, end - start + 1, from, to);
            region["start"] = json!(start);
            region["end"] = json!(start + count - 1);
            changed = true;
        }
    }
    // A scene id is at most 64 characters, so the surface's number has to fit
    let suffix = format!("@{index}");
    let kept: String = id.chars().take(64 - suffix.len()).collect();
    scene["id"] = json!(format!("{kept}{suffix}"));
    changed.then_some(scene)
}

/// The smallest and largest box of screen frames (ADR-0037 D5).
const FRAME_BOX_MIN: (u64, u64) = (64, 36);
const FRAME_BOX_MAX: (u64, u64) = (480, 270);

/// `capture.start`'s params (without a restore token) when capture is
/// wanted, else `None` (ADR-0037 D3, D5): an `inputs.screens[]` entry of the
/// local source is enabled, and an enabled `screen` layer is in the active
/// scene of a surface assigned to it. Of several enabled entries the first
/// is captured. The frames fit a box of twice the width and twice the height
/// of the largest published surface with such a layer, within 64 × 36 and
/// 480 × 270, at the rate surfaces are published at.
#[must_use]
pub fn capture_request(zones: &Value, show: &Value, sources: &Value) -> Option<Value> {
    capture_of(&local_config(zones, show, sources, Wanted::default()))
}

/// [`capture_request`] from a `config.apply`: what a node in the source role
/// captures for its controller.
#[must_use]
pub fn capture_of(config: &Value) -> Option<Value> {
    let input = config["inputs"]["screens"]
        .as_array()?
        .iter()
        .find(|s| s["enabled"] == true)?;
    let surfaces = config["surfaces"].as_array()?;
    let published = config["publish"]["surfaces"].as_array()?;
    let sizes = surfaces
        .iter()
        .filter(|assigned| has_screen_layer(config, assigned))
        .filter_map(|assigned| published.iter().find(|p| p["index"] == assigned["index"]))
        .filter_map(|p| Some((p["width"].as_u64()?, p["height"].as_u64()?)));
    let (widest, tallest) = sizes.reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))?;
    let black_bars = clamp("BlackBars", &input["black_bars"], &mut String::new)
        .unwrap_or_else(|_| json!({"preset": "auto", "mode": "default", "threshold": 0.05}));
    let profile = if input["profile"] == "game" {
        "game"
    } else {
        "video"
    };
    Some(json!({
        "screen": input["id"],
        "width": (widest * 2).clamp(FRAME_BOX_MIN.0, FRAME_BOX_MAX.0),
        "height": (tallest * 2).clamp(FRAME_BOX_MIN.1, FRAME_BOX_MAX.1),
        "rate_hz": RATE_HZ,
        "black_bars": black_bars,
        "profile": profile,
    }))
}

/// Whether an assigned surface's scene has an enabled `screen` layer for its
/// role.
fn has_screen_layer(config: &Value, assigned: &Value) -> bool {
    let scenes = config["scenes"].as_array().into_iter().flatten();
    let mut scenes = scenes.filter(|scene| scene["id"] == assigned["scene"]);
    let role = assigned["role"].as_str().unwrap_or_default();
    scenes.next().is_some_and(|scene| {
        let layers = scene["layers_by_role"][role].as_array();
        layers
            .into_iter()
            .flatten()
            .any(|l| l["effect"]["id"] == "screen" && l["enabled"] != false)
    })
}

fn default_inputs() -> Value {
    clamp("SourceInputs", &Value::Object(Map::new()), &mut String::new)
        .expect("an empty object clamps to the defaults")
}

/// How many surfaces of the source `id` don't fit in its configuration and
/// get no frames from it (ADR-0057 D4).
#[must_use]
pub fn surfaces_left_out(zones: &Value, sources: &Value, id: &str) -> usize {
    wanted_surfaces(zones, sources, id)
        .len()
        .saturating_sub(MAX_SURFACES)
}

fn find_source<'a>(sources: &'a Value, id: &str) -> Option<&'a Value> {
    let mut all = sources["sources"].as_array().into_iter().flatten();
    all.find(|s| s["id"] == id)
}

/// The surfaces the source `source` should render, each with its zone: the
/// ones it lists in their order, then the others that name it in their
/// `sources`, in the documents' order (ADR-0057). Only active zones have
/// surfaces to assign (ADR-0036 D6): `zones` holds the **effective** `active`
/// flags, which the node works out (`folo-node`'s `zones` module).
fn wanted_surfaces<'a>(
    zones: &'a Value,
    sources: &'a Value,
    source: &str,
) -> Vec<(&'a Value, &'a Value)> {
    let items = |list: &'a Value| list.as_array().into_iter().flatten();
    let all: Vec<_> = items(&zones["zones"])
        .filter(|zone| zone["active"] != false)
        .flat_map(|zone| items(&zone["surfaces"]).map(move |surface| (zone, surface)))
        .collect();
    let id_of = |surface: &'a Value| surface["id"].as_str().unwrap_or_default();
    // Of two surfaces with one id, the first
    let mut by_id = HashMap::new();
    for entry in &all {
        by_id.entry(id_of(entry.1)).or_insert(entry);
    }
    let listed = find_source(sources, source)
        .into_iter()
        .flat_map(|s| items(&s["surfaces"]))
        .filter_map(|id| by_id.get(id.as_str()?).copied());
    let naming = all
        .iter()
        .filter(|(_, s)| items(&s["sources"]).any(|id| id == source));
    let mut seen = HashSet::new();
    listed
        .chain(naming)
        .copied()
        .filter(|&(_, surface)| seen.insert(id_of(surface)))
        .collect()
}

/// The size a surface's frames have: a large canvas is published smaller than it is.
#[must_use]
pub fn published_size(surface: &Value) -> (u64, u64) {
    let width = surface["resolution"]["width"].as_u64().unwrap_or(1).max(1);
    let height = surface["resolution"]["height"].as_u64().unwrap_or(1).max(1);
    if surface["kind"] == "canvas" {
        (width.min(CANVAS_MAX.0), height.min(CANVAS_MAX.1))
    } else {
        (width, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clamped(definition: &str, value: &Value) -> Value {
        let mut count = 0;
        let mut ids = || {
            count += 1;
            format!("id{count}")
        };
        clamp(definition, value, &mut ids).unwrap()
    }

    fn documents() -> (Value, Value, Value) {
        let zones = clamped(
            "ZonesDocument",
            &json!({"zones": [
                {"id": "desk", "beat_offset_ms": 40, "album_colors": true, "surfaces": [
                    {"id": "wall", "kind": "canvas", "resolution": {"width": 256, "height": 144}, "role": "canvas.room"},
                ]},
                {"id": "default", "surfaces": [
                    {"id": "main", "kind": "strip", "resolution": {"width": 281, "height": 1}, "role": "strip.main"},
                ]},
            ]}),
        );
        let show = clamped(
            "ShowDocument",
            &json!({
                "active": {"default": "current", "desk": "current"},
                "scenes": [
                    {"id": "other", "name": "Other"},
                    {"id": "current", "name": "Current", "layers_by_role": {"strip.main": [{"id": "l1"}]}},
                ],
            }),
        );
        let sources = clamped(
            "SourcesDocument",
            &json!({"sources": [
                {"id": "local", "surfaces": ["main", "gone", "wall"], "inputs": {"audio": {"gain": 6}}},
            ]}),
        );
        (zones, show, sources)
    }

    #[test]
    fn a_resized_strip_gets_its_own_copy_of_the_scene_with_stretched_cells() {
        let (mut zones, mut show, sources) = documents();
        zones["zones"][1]["surfaces"][0]["cells_width"] = json!(150);
        zones["zones"][1]["surfaces"][0]["resolution"]["width"] = json!(300);
        show["scenes"][1]["layers_by_role"]["strip.main"][0]["region"] =
            json!({"kind": "cells", "start": 50, "end": 99});
        let config = local_config(&zones, &show, &sources, Wanted::default());
        let scenes = config["scenes"].as_array().unwrap();
        assert_eq!(config["surfaces"][0]["scene"], "current@0");
        // The other surface still reads the scene as stored
        assert_eq!(config["surfaces"][1]["scene"], "current");
        let region = |id: &str| {
            let scene = scenes.iter().find(|s| s["id"] == id).unwrap();
            scene["layers_by_role"]["strip.main"][0]["region"].clone()
        };
        assert_eq!(
            region("current@0"),
            json!({"kind": "cells", "start": 100, "end": 199})
        );
        assert_eq!(
            region("current"),
            json!({"kind": "cells", "start": 50, "end": 99})
        );
    }

    #[test]
    fn every_source_gets_its_own_surfaces_and_inputs() {
        let (zones, show, _) = documents();
        let sources = json!({"sources": [
            {"id": "local", "surfaces": ["main"], "inputs": {"audio": {"gain": 6}}},
            {"id": "attic", "surfaces": ["wall"], "inputs": {"audio": {"gain": 3}}},
        ]});
        let config = source_config(&zones, &show, &sources, "attic", Wanted::default());
        assert_eq!(config["surfaces"].as_array().unwrap().len(), 1);
        assert_eq!(config["surfaces"][0]["surface"]["id"], "wall");
        assert_eq!(config["inputs"]["audio"]["gain"], 3);
        let unknown = source_config(&zones, &show, &sources, "x", Wanted::default());
        assert_eq!(unknown["surfaces"], json!([]));
    }

    #[test]
    fn inactive_zones_have_no_surfaces_assigned() {
        let (mut zones, show, sources) = documents();
        zones["zones"][0]["active"] = json!(false);
        let config = local_config(&zones, &show, &sources, Wanted::default());
        let surfaces = config["surfaces"].as_array().unwrap();
        assert_eq!(surfaces.len(), 1);
        // Surfaces are numbered in the order of the call
        assert_eq!(surfaces[0]["index"], 0);
        assert_eq!(surfaces[0]["surface"]["id"], "main");
        assert_eq!(config["publish"]["surfaces"].as_array().unwrap().len(), 1);
        let wanted = Wanted {
            levels: true,
            ..Wanted::default()
        };
        let config = local_config(&zones, &show, &sources, wanted);
        assert_eq!(config["publish"]["levels"], json!([0]));
    }

    #[test]
    fn assigned_surfaces_in_the_sources_order() {
        let (zones, show, sources) = documents();
        let config = local_config(&zones, &show, &sources, Wanted::default());
        let surfaces = config["surfaces"].as_array().unwrap();
        assert_eq!(surfaces.len(), 2);
        assert_eq!(surfaces[0]["index"], 0);
        assert_eq!(surfaces[0]["surface"]["id"], "main");
        assert_eq!(surfaces[0]["role"], "strip.main");
        assert_eq!(surfaces[0]["scene"], "current");
        assert_eq!(surfaces[0]["beat_offset_ms"], 0);
        assert_eq!(surfaces[1]["surface"]["id"], "wall");
        assert_eq!(surfaces[1]["beat_offset_ms"], 40);
        assert_eq!(surfaces[1]["album_colors"], true);
        assert!(same(&config["inputs"]["audio"]["gain"], &json!(6)));
        let scenes = config["scenes"].as_array().unwrap();
        assert_eq!(scenes.len(), 1);
        assert_eq!(scenes[0]["id"], "current");
    }

    /// The ids of the surfaces a source is assigned.
    fn ids(zones: &Value, sources: &Value, source: &str) -> Vec<String> {
        let config = source_config(zones, &json!({}), sources, source, Wanted::default());
        let surfaces = config["surfaces"].as_array().unwrap();
        for (index, assigned) in surfaces.iter().enumerate() {
            assert_eq!(assigned["index"], index);
        }
        let ids = surfaces.iter().map(|s| s["surface"]["id"].as_str());
        ids.map(|id| id.unwrap().to_owned()).collect()
    }

    #[test]
    fn surfaces_that_name_the_source_follow_the_listed_ones() {
        let (mut zones, _, sources) = documents();
        zones["zones"].as_array_mut().unwrap().push(json!({
            "id": "tv", "active": true, "surfaces": [
                {"id": "room", "sources": ["local"]},
                {"id": "screen", "sources": ["attic", "local"]},
                {"id": "nobody", "sources": []},
            ],
        }));
        zones["zones"][1]["surfaces"][0]["sources"] = json!(["local"]);
        // `main` is listed and names the source: it is assigned once
        assert_eq!(
            ids(&zones, &sources, "local"),
            ["main", "wall", "room", "screen"]
        );
        // Neither source has to be in `sources.json`
        let empty = json!({"sources": []});
        assert_eq!(ids(&zones, &empty, "local"), ["main", "room", "screen"]);
        assert_eq!(ids(&zones, &empty, "attic"), ["screen"]);
        zones["zones"][2]["active"] = json!(false);
        assert_eq!(ids(&zones, &sources, "local"), ["main", "wall"]);
    }

    #[test]
    fn at_most_64_surfaces_are_assigned() {
        let surface = |n: usize| json!({"id": format!("s{n}"), "sources": ["local"]});
        let surfaces: Vec<Value> = (0..70).map(surface).collect();
        let zones = json!({"zones": [{"id": "z", "surfaces": surfaces}]});
        let sources = json!({"sources": [{"id": "local", "surfaces": ["s69"]}]});
        let assigned = ids(&zones, &sources, "local");
        assert_eq!(assigned.len(), 64);
        assert_eq!((&*assigned[0], &*assigned[63]), ("s69", "s62"));
        assert_eq!(surfaces_left_out(&zones, &sources, "local"), 6);
        assert_eq!(surfaces_left_out(&zones, &sources, "attic"), 0);
    }

    #[test]
    fn surfaces_are_published_at_60_hz_as_rgb8() {
        let (zones, show, sources) = documents();
        let publish = &local_config(&zones, &show, &sources, Wanted::default())["publish"];
        assert_eq!(
            publish["surfaces"],
            json!([
                {"index": 0, "width": 281, "height": 1, "rate_hz": 60, "pixel_format": "rgb8", "lz4": false},
                {"index": 1, "width": 128, "height": 72, "rate_hz": 60, "pixel_format": "rgb8", "lz4": false},
            ])
        );
        assert_eq!(publish["signals"], json!([]));
        assert_eq!(publish["levels"], json!([]));
    }

    #[test]
    fn signals_and_levels_live_clients_want() {
        let (zones, show, sources) = documents();
        let wanted = Wanted {
            beat: false,
            spectrum: true,
            levels: true,
        };
        let publish = &local_config(&zones, &show, &sources, wanted)["publish"];
        assert_eq!(
            publish["signals"],
            json!([{"name": "spectrum", "index": 1}])
        );
        assert_eq!(publish["levels"], json!([0, 1]));
        let all = Wanted {
            beat: true,
            ..wanted
        };
        let publish = &local_config(&zones, &show, &sources, all)["publish"];
        assert_eq!(
            publish["signals"],
            json!([{"name": "beat", "index": 0}, {"name": "spectrum", "index": 1}])
        );
    }

    #[test]
    fn without_a_local_source_the_defaults_and_nothing_to_render() {
        let (zones, show, _) = documents();
        let empty = clamped("SourcesDocument", &json!({}));
        let config = local_config(&zones, &show, &empty, Wanted::default());
        assert_eq!(config["surfaces"], json!([]));
        assert_eq!(config["inputs"]["audio"]["device"], "default");
    }

    #[test]
    fn the_params_are_valid_config_apply_params() {
        let (zones, show, sources) = documents();
        let wanted = Wanted {
            beat: true,
            spectrum: true,
            levels: true,
        };
        let mut params = local_config(&zones, &show, &sources, wanted);
        params["revision"] = json!(1);
        let again = clamped("ConfigApplyParams", &params);
        assert!(same(&again["surfaces"], &params["surfaces"]), "{again}");
        assert!(same(&again["publish"], &params["publish"]), "{again}");
    }

    /// Equal as JSON: numbers by value, since the clamper writes `number`
    /// fields as floats (`60.0` for `60`).
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => x
                .as_f64()
                .zip(y.as_f64())
                .is_some_and(|(x, y)| x.total_cmp(&y).is_eq()),
            (Value::Array(x), Value::Array(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
            }
            (Value::Object(x), Value::Object(y)) => {
                x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
            }
            _ => a == b,
        }
    }

    /// A wall canvas (256 x 144, published as 128 x 72) and a strip, a scene
    /// with `layers` for the wall, and a local source with `screens`.
    fn capture_documents(layers: &Value, screens: &Value) -> (Value, Value, Value) {
        let (zones, _, _) = documents();
        let show = clamped(
            "ShowDocument",
            &json!({
                "active": {"default": "current", "desk": "current"},
                "scenes": [{"id": "current", "name": "Current", "layers_by_role": {"canvas.room": layers}}],
            }),
        );
        let sources = clamped(
            "SourcesDocument",
            &json!({"sources": [
                {"id": "local", "surfaces": ["main", "wall"], "inputs": {"screens": screens}},
            ]}),
        );
        (zones, show, sources)
    }

    fn screen_layer(enabled: bool) -> Value {
        json!([{"id": "s", "effect": {"id": "screen"}, "enabled": enabled}])
    }

    #[test]
    fn capture_is_wanted_with_an_enabled_screen_and_an_enabled_screen_layer() {
        let screens = json!([
            {"id": "off-one", "enabled": false},
            {"id": "DP-1", "enabled": true, "profile": "game", "black_bars": {"preset": "21:9"}},
            {"id": "second", "enabled": true},
        ]);
        let (zones, show, sources) = capture_documents(&screen_layer(true), &screens);
        let request = capture_request(&zones, &show, &sources).expect("wanted");
        assert_eq!(request["screen"], "DP-1");
        assert!(same(&request["width"], &json!(256)), "{request}");
        assert!(same(&request["height"], &json!(144)), "{request}");
        assert!(same(&request["rate_hz"], &json!(60)));
        assert_eq!(request["profile"], "game");
        assert_eq!(request["black_bars"]["preset"], "21:9");
        assert_eq!(request["black_bars"]["mode"], "default");
        // It is a valid capture.start without the token
        let mut params = request.clone();
        params["restore_token"] = json!("t");
        let again = clamped("CaptureStartParams", &params);
        assert_eq!(again["screen"], "DP-1");
    }

    #[test]
    fn capture_is_not_wanted_without_both() {
        let on = json!([{"id": "DP-1", "enabled": true}]);
        let off = json!([{"id": "DP-1", "enabled": false}]);
        let (zones, show, sources) = capture_documents(&screen_layer(false), &on);
        assert_eq!(capture_request(&zones, &show, &sources), None);
        let (zones, show, sources) = capture_documents(&screen_layer(true), &off);
        assert_eq!(capture_request(&zones, &show, &sources), None);
        let (zones, show, sources) = capture_documents(&json!([]), &on);
        assert_eq!(capture_request(&zones, &show, &sources), None);
        // A screen layer in a scene that isn't the active one
        let (zones, mut show, sources) = capture_documents(&screen_layer(true), &on);
        show["active"]["desk"] = json!("elsewhere");
        assert_eq!(capture_request(&zones, &show, &sources), None);
        // No local source at all
        let empty = clamped("SourcesDocument", &json!({}));
        assert_eq!(capture_request(&zones, &show, &empty), None);
    }

    #[test]
    fn the_box_follows_the_largest_surface_within_its_limits() {
        // Only the strip (281 x 1 published) carries the layer: the box is the least
        let (zones, _, _) = documents();
        let show = clamped(
            "ShowDocument",
            &json!({
                "active": {"default": "current"},
                "scenes": [{"id": "current", "name": "Current", "layers_by_role": {"strip.main": [{"id": "s", "effect": {"id": "screen"}}]}}],
            }),
        );
        let sources = clamped(
            "SourcesDocument",
            &json!({"sources": [
                {"id": "local", "surfaces": ["main"], "inputs": {"screens": [{"id": "a", "enabled": true}]}},
            ]}),
        );
        let request = capture_request(&zones, &show, &sources).expect("wanted");
        assert!(same(&request["width"], &json!(480)), "{request}");
        assert!(same(&request["height"], &json!(36)), "{request}");
    }

    #[test]
    fn numbers_compare_by_value() {
        assert!(same(&json!({"a": [60]}), &json!({"a": [60.0]})));
        assert!(!same(&json!({"a": [60]}), &json!({"a": [61]})));
        assert!(!same(&json!({"a": 1}), &json!({"a": 1, "b": 2})));
    }
}
