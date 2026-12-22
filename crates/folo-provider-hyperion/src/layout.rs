//! Hyperion's LED rectangles as element positions, and the proportional scaling that follows a
//! change of the LED count (`docs/integrations/hyperion.md`, FOLO provider design).

use std::collections::BTreeMap;

use folo_protocol::generated::{Address, ManualRange, Plane, Span, Vec3};
pub use folo_protocol::strip::scale_span;
use folo_provider::DescribedTarget;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::provider::instance_number;
use crate::serverinfo::LedRect;

/// A TV's default size in metres (`docs/specs/config-model.md`, zone reference).
const DEFAULT_TV_WIDTH: f64 = 1.2;
const DEFAULT_TV_HEIGHT: f64 = 0.68;

/// The plane of a TV of the default size at the default reference position, facing the room, as
/// the spatial model gives it: origin at the top left as a viewer sees it, `u` along the width
/// and `v` down the height. `describe` offers layouts on this plane, because a provider doesn't
/// know the zone; the zone editor places them on the zone's own TV with [`place_on_plane`].
#[must_use]
pub fn default_tv_plane() -> Plane {
    Plane {
        origin: Vec3 {
            x: -DEFAULT_TV_WIDTH / 2.0,
            y: 0.0,
            z: DEFAULT_TV_HEIGHT / 2.0,
        },
        u: Vec3 {
            x: DEFAULT_TV_WIDTH,
            y: 0.0,
            z: 0.0,
        },
        v: Vec3 {
            x: 0.0,
            y: 0.0,
            z: -DEFAULT_TV_HEIGHT,
        },
    }
}

/// The position of each LED on a TV's plane: its rectangle's horizontal centre along `u` and its
/// vertical centre along `v`, from the plane's origin corner. On an unturned TV that is x from
/// the horizontal centre and z from the vertical one, and a turned TV turns them with it.
#[must_use]
pub fn place_on_plane(leds: &[LedRect], plane: &Plane) -> Vec<Vec3> {
    leds.iter()
        .map(|led| {
            let along = f64::midpoint(led.hmin, led.hmax);
            let down = f64::midpoint(led.vmin, led.vmax);
            Vec3 {
                x: plane.origin.x + plane.u.x * along + plane.v.x * down,
                y: plane.origin.y + plane.u.y * along + plane.v.y * down,
                z: plane.origin.z + plane.u.z * along + plane.v.z * down,
            }
        })
        .collect()
}

fn scale_in_place(span: &mut Span, old_count: u64, new_count: u64) {
    let (start, count) = scale_span(
        u64::from(span.start),
        span.count.get(),
        old_count,
        new_count,
    );
    span.start = u16::try_from(start).unwrap_or(u16::MAX);
    span.count = std::num::NonZeroU64::new(count).unwrap_or(std::num::NonZeroU64::MIN);
}

/// A target's address stretched to a new LED count.
pub fn scale_address(address: &mut Address, old_count: u64, new_count: u64) {
    let (start, count) = scale_span(
        u64::from(address.start),
        address.count.get(),
        old_count,
        new_count,
    );
    address.start = u16::try_from(start).unwrap_or(u16::MAX);
    address.count = std::num::NonZeroU64::new(count).unwrap_or(std::num::NonZeroU64::MIN);
}

/// The manual ranges of a mapping onto a target, stretched to the target's new LED count: the
/// `elements` side always, and the `cells` side too when the surface is the target's own strip,
/// whose resolution follows the element count.
pub fn scale_ranges(ranges: &mut [ManualRange], old_count: u64, new_count: u64, strip_cells: bool) {
    for range in ranges {
        scale_in_place(&mut range.elements, old_count, new_count);
        if strip_cells {
            scale_in_place(&mut range.cells, old_count, new_count);
        }
    }
}

/// A target whose LED count changed between two describes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LayoutChange {
    pub target: String,
    pub old_count: u64,
    pub new_count: u64,
}

/// The targets present in both describes whose element count differs. (The node compares with
/// the stored zones instead: [`follow_led_counts`].)
#[must_use]
pub fn layout_changes(before: &[DescribedTarget], after: &[DescribedTarget]) -> Vec<LayoutChange> {
    after
        .iter()
        .filter_map(|now| {
            let was = before.iter().find(|t| t.id == now.id)?;
            (was.elements != now.elements).then(|| LayoutChange {
                target: now.id.clone(),
                old_count: u64::from(was.elements),
                new_count: u64::from(now.elements),
            })
        })
        .collect()
}

/// The most elements a line geometry counts (`docs/specs/config-model.md`).
const MAX_LINE_COUNT: u64 = 2000;

/// What the node remembers between describes, so that only a change of Hyperion's LED count is
/// followed. Keyed by `<provider instance>/<Hyperion instance>`.
pub type Seen = BTreeMap<String, SeenStrip>;

/// One Hyperion instance as last described.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct SeenStrip {
    /// Its LED count.
    pub count: u64,
    /// Targets (`<zone>/<target>`) that cover another number of LEDs on purpose, with that number.
    #[serde(default)]
    pub partial: BTreeMap<String, u64>,
}

/// The zones document following the LED counts that `describe` found for the Hyperion instance
/// `provider` (`None` when it already does), and what to remember (ADR-0039).
///
/// A line target of that instance that covered the whole strip gets the new count as its address
/// and geometry. Its strip surface gets the new width, when only such targets read it. No range or
/// region is rewritten: `cells_width` on the surface and `elements_count` on the mapping keep the
/// length they were written for, so they are scaled where they are read, and a passing change of
/// the count loses nothing.
///
/// A target whose count differs from the strip's last seen one is deliberately partial and is left
/// alone; the first describe of an instance follows every target. An instance that any target's
/// address starts past LED 0 is split by hand, and is left as it is.
#[must_use]
pub fn follow_led_counts(
    zones: &Value,
    provider: &str,
    described: &[DescribedTarget],
    seen: &Seen,
) -> (Option<Value>, Seen) {
    let number = |target: &Value| instance_number(target["id"].as_str().unwrap_or_default());
    let ours = |target: &&Value| target["provider"]["instance"] == provider;
    let key = |number: u32| format!("{provider}/{number}");
    let mut next = seen.clone();
    let all = zones["zones"].as_array().map_or(&[][..], Vec::as_slice);
    let split: Vec<u32> = all
        .iter()
        .flat_map(|zone| zone["targets"].as_array().into_iter().flatten())
        .filter(ours)
        .filter(|target| target["provider"]["address"]["start"] != 0)
        .map(number)
        .collect();
    for found in described {
        let Ok(number) = found.id.parse::<u32>() else {
            continue;
        };
        let strip = next.entry(key(number)).or_default();
        strip.count = u64::from(found.elements);
        if !split.contains(&number) {
            strip.partial.clear();
        }
    }
    let mut changed = false;
    let mut document = zones.clone();
    for zone in document["zones"].as_array_mut().into_iter().flatten() {
        let zone_id = zone["id"].as_str().unwrap_or_default().to_owned();
        // target id: (old count, new count)
        let mut resized: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for target in zone["targets"].as_array_mut().into_iter().flatten() {
            if !ours(&&*target) || target["kind"] != "line" || split.contains(&number(target)) {
                continue;
            }
            let wanted = number(target).to_string();
            let Some(found) = described.iter().find(|t| t.id == wanted) else {
                continue;
            };
            let id = target["id"].as_str().unwrap_or_default().to_owned();
            let slot = format!("{zone_id}/{id}");
            let covered = target["provider"]["address"]["count"].as_u64().unwrap_or(1);
            // One that covers the present strip is whole, even if the count wasn't saved yet
            if let Some(last) = seen.get(&key(number(target)))
                && (last.partial.get(&slot) == Some(&covered)
                    || (covered != last.count && covered != u64::from(found.elements)))
            {
                if let Some(strip) = next.get_mut(&key(number(target))) {
                    strip.partial.insert(slot, covered);
                }
                continue;
            }
            let elements = u64::from(found.elements);
            let count = elements.min(MAX_LINE_COUNT);
            let old = target["geometry"]["count"].as_u64().unwrap_or(0);
            if old == 0 || old == count {
                continue;
            }
            log::info!("target {id}: Hyperion's LED count changed from {old} to {count}");
            target["geometry"]["count"] = json!(count);
            target["provider"]["address"]["count"] = json!(elements);
            resized.insert(id, (old, count));
            changed = true;
        }
        resize_strips(zone, &resized);
    }
    (changed.then_some(document), next)
}

/// Follows the resized targets (id: old and new count) with their manual mappings and with the
/// strip surfaces that only they read.
fn resize_strips(zone: &mut Value, resized: &BTreeMap<String, (u64, u64)>) {
    let change = |mapping: &Value| {
        let target = mapping["target"].as_str()?;
        resized.get(target).copied()
    };
    let mappings = zone["mappings"].as_array().cloned().unwrap_or_default();
    for surface in zone["surfaces"].as_array_mut().into_iter().flatten() {
        if surface["kind"] != "strip" {
            continue;
        }
        let readers: Vec<&Value> = mappings
            .iter()
            .filter(|mapping| mapping["surface"] == surface["id"])
            .collect();
        let Some((old, new)) = readers.first().and_then(|mapping| change(mapping)) else {
            continue;
        };
        let follows = readers
            .iter()
            .all(|m| m["method"] == "manual" && change(m) == Some((old, new)));
        // A surface of another width was given it by hand
        if follows && surface["resolution"]["width"] == old {
            surface["resolution"]["width"] = json!(new);
            remember_length(surface, "cells_width", old, new);
        }
    }
    for mapping in zone["mappings"].as_array_mut().into_iter().flatten() {
        if mapping["method"] == "manual"
            && let Some((old, new)) = change(mapping)
        {
            remember_length(mapping, "elements_count", old, new);
        }
    }
}

/// Keeps under `key` the length that `value`'s positions were written for, and forgets it once the
/// strip has that length again.
fn remember_length(value: &mut Value, key: &str, old: u64, new: u64) {
    let written = value[key].as_u64().unwrap_or(old);
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if written == new {
        object.remove(key);
    } else {
        object.insert(key.to_owned(), json!(written));
    }
}
