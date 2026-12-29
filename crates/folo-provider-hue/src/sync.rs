//! Zone sync between a FOLO zone and a Hue entertainment area
//! (`docs/integrations/hue.md`, zone sync; ADR-0013 D7).
//!
//! Both sides are read as an [`AreaModel`]: a name, a type and each Hue light's one or two
//! positions, all as Hue has them. Two-way sync merges three of those: what both had at the last
//! sync (the *base*, which the caller keeps), the zone's and the area's. A part only one side
//! changed follows that side; a part both changed differently is a [`Conflict`] a person settles.
//! Only the instance's Hue lights sync: the zone's other targets are never touched.
//!
//! This is the `zone_sync` administration action. It writes to the bridge, and answers with the
//! zone for the caller to store.

use std::collections::{BTreeMap, BTreeSet};

use folo_protocol::generated::{Geometry, Target, Vec3, Zone, ZoneType};
use folo_provider::{AdminError, AdminMethod};
use futures_util::{Stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::encoder::MAX_CHANNELS;
use crate::model::{
    EntertainmentConfiguration, HueTarget, Inventory, MANAGED_AREA_NAME, Position, is_managed_name,
};
use crate::provider::{Connection, HueProvider};
use crate::rest::RestError;

/// The longest name the bridge takes.
pub const NAME_LIMIT: usize = 32;
/// Positions closer than this are the same: what a round trip through metres can move them.
const TOLERANCE: f64 = 1e-3;

/// What a zone does with its Hue area.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    Off,
    Import,
    Export,
    TwoWay,
}

/// Which side wins a conflict.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Folo,
    Hue,
}

/// An area as both sides can say it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct AreaModel {
    pub name: String,
    /// A Hue `configuration_type`; `monitor` is read as `screen`.
    pub configuration_type: String,
    /// Each light (by entertainment service) with its one or two positions.
    pub lights: BTreeMap<String, Vec<Position>>,
}

/// A part both sides changed: `name`, `type` or `light:<id>`. A side without the light is null.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Conflict {
    pub key: String,
    pub folo: Value,
    pub hue: Value,
}

/// The type of zone a Hue area becomes.
#[must_use]
pub fn zone_type(configuration_type: &str) -> ZoneType {
    match configuration_type {
        "screen" | "monitor" => ZoneType::Screen,
        "music" => ZoneType::Music,
        "3dspace" => ZoneType::Room,
        _ => ZoneType::Custom,
    }
}

/// The type of Hue area a zone becomes.
#[must_use]
pub fn configuration_type(zone: ZoneType) -> &'static str {
    match zone {
        ZoneType::Screen => "screen",
        ZoneType::Music => "music",
        ZoneType::Room => "3dspace",
        ZoneType::Desk | ZoneType::Custom => "other",
    }
}

/// Metres in a zone's box to Hue's [-1, 1], clamped. The origin is the floor's centre.
#[must_use]
pub fn to_hue(metres: &Vec3, bounds: (f64, f64, f64)) -> Position {
    let (x, y, z) = bounds;
    Position {
        x: (2.0 * metres.x / x).clamp(-1.0, 1.0),
        y: (2.0 * metres.y / y).clamp(-1.0, 1.0),
        z: (2.0 * metres.z / z - 1.0).clamp(-1.0, 1.0),
    }
}

/// Hue's [-1, 1] to metres in a zone's box.
#[must_use]
pub fn from_hue(position: Position, bounds: (f64, f64, f64)) -> Vec3 {
    let (x, y, z) = bounds;
    Vec3 {
        x: position.x * x / 2.0,
        y: position.y * y / 2.0,
        z: (position.z + 1.0) * z / 2.0,
    }
}

/// `count` positions evenly from the first of `ends` to the last.
fn spread(ends: &[Position], count: usize) -> Vec<Position> {
    let (Some(a), Some(b)) = (ends.first(), ends.last()) else {
        return vec![Position::default(); count];
    };
    if count == 1 {
        return vec![mix(*a, *b, 0.5)];
    }
    #[allow(clippy::cast_precision_loss)]
    (0..count)
        .map(|i| mix(*a, *b, i as f64 / (count - 1) as f64))
        .collect()
}

fn mix(a: Position, b: Position, t: f64) -> Position {
    Position {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
        z: a.z + (b.z - a.z) * t,
    }
}

fn same_places(a: &[Position], b: &[Position]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            (a.x - b.x).abs() <= TOLERANCE
                && (a.y - b.y).abs() <= TOLERANCE
                && (a.z - b.z).abs() <= TOLERANCE
        })
}

/// The first and last of a list, or the one there is.
fn ends<T: Copy>(list: &[T]) -> Vec<T> {
    match list {
        [] => Vec::new(),
        [one] => vec![*one],
        [head, .., tail] => vec![*head, *tail],
    }
}

fn bounds_of(zone: &Zone) -> (f64, f64, f64) {
    (zone.bounds.x, zone.bounds.y, zone.bounds.z)
}

fn shortened(name: &str) -> String {
    name.chars().take(NAME_LIMIT).collect()
}

impl AreaModel {
    /// The Hue side.
    #[must_use]
    pub fn from_area(area: &EntertainmentConfiguration) -> Self {
        let mut lights: BTreeMap<String, Vec<Position>> = area
            .locations
            .service_locations
            .iter()
            .map(|l| (l.service.rid.clone(), ends(&l.positions)))
            .collect();
        // An area whose locations say nothing of a light still places its channels
        for service in area.services() {
            let places = lights.entry(service.to_owned()).or_default();
            if places.is_empty() {
                let mut channels: Vec<(u32, Position)> = area
                    .channels
                    .iter()
                    .filter_map(|c| {
                        let member = c.members.first()?;
                        (member.service.rid == service)
                            .then(|| (member.index, c.position.unwrap_or_default()))
                    })
                    .collect();
                channels.sort_by_key(|c| c.0);
                *places = ends(&channels.iter().map(|c| c.1).collect::<Vec<_>>());
            }
        }
        let kind = match area.configuration_type.as_str() {
            "monitor" => "screen",
            "screen" | "music" | "3dspace" => &area.configuration_type,
            _ => "other",
        };
        Self {
            name: area.metadata.name.clone(),
            configuration_type: kind.to_owned(),
            lights,
        }
    }

    /// The FOLO side: the zone's targets of `instance` that are `lights` of the bridge.
    #[must_use]
    pub fn from_zone(zone: &Zone, instance: &str, lights: &[HueTarget]) -> Self {
        let bounds = bounds_of(zone);
        let places = zone
            .targets
            .iter()
            .filter(|t| *t.provider.instance == *instance)
            .filter(|t| lights.iter().any(|l| l.id == *t.id))
            .map(|target| ((*target.id).clone(), ends(&places_of(target, bounds))))
            .collect();
        Self {
            name: shortened(&zone.name),
            configuration_type: configuration_type(zone.type_).to_owned(),
            lights: places,
        }
    }
}

/// A target's positions as Hue has them: its own when it has some, else the hue box's centre.
fn places_of(target: &Target, bounds: (f64, f64, f64)) -> Vec<Position> {
    let metres: &[Vec3] = match &target.geometry {
        Geometry::PointGeometry(point) => std::slice::from_ref(&point.position),
        Geometry::LineGeometry(line) if !line.positions.is_empty() => &line.positions,
        Geometry::LineGeometry(line) => &line.path,
        _ => &[],
    };
    if metres.is_empty() {
        return vec![Position::default()];
    }
    metres.iter().map(|p| to_hue(p, bounds)).collect()
}

/// One part of the merge. `Err` when both sides changed it differently.
fn pick<T: Clone>(
    synced: bool,
    before: Option<&T>,
    folo: Option<&T>,
    hue: Option<&T>,
    same: impl Fn(&T, &T) -> bool,
) -> Result<Option<T>, ()> {
    let equal = |a: Option<&T>, b: Option<&T>| match (a, b) {
        (Some(a), Some(b)) => same(a, b),
        (a, b) => a.is_none() && b.is_none(),
    };
    if equal(folo, hue) {
        return Ok(folo.cloned());
    }
    if synced && equal(folo, before) {
        Ok(hue.cloned())
    } else if synced && equal(hue, before) {
        Ok(folo.cloned())
    } else if !synced && (folo.is_none() || hue.is_none()) {
        // Never synced: a light only one side has is one that side added
        Ok(folo.or(hue).cloned())
    } else {
        Err(())
    }
}

/// The two-way merge. A part in conflict takes the side `resolutions` names; without one it is
/// reported, and keeps the zone's value in the answer (which then isn't to be applied).
#[must_use]
pub fn merge(
    base: Option<&AreaModel>,
    folo: &AreaModel,
    hue: &AreaModel,
    resolutions: &BTreeMap<String, Side>,
) -> (AreaModel, Vec<Conflict>) {
    let mut conflicts = Vec::new();
    let mut settle = |key: String, result: Result<Option<Value>, ()>, f: Value, h: Value| {
        result.unwrap_or_else(|()| match resolutions.get(&key) {
            Some(Side::Hue) => (!h.is_null()).then_some(h),
            side => {
                if side.is_none() {
                    conflicts.push(Conflict {
                        key,
                        folo: f.clone(),
                        hue: h,
                    });
                }
                (!f.is_null()).then_some(f)
            }
        })
    };
    let text = |key: &str, b: Option<&String>, f: &String, h: &String| {
        let result = pick(base.is_some(), b, Some(f), Some(h), String::eq);
        (
            key.to_owned(),
            result.map(|v| v.map(Value::from)),
            json!(f),
            json!(h),
        )
    };
    let (key, result, f, h) = text("name", base.map(|b| &b.name), &folo.name, &hue.name);
    let name = settle(key, result, f, h);
    let (key, result, f, h) = text(
        "type",
        base.map(|b| &b.configuration_type),
        &folo.configuration_type,
        &hue.configuration_type,
    );
    let kind = settle(key, result, f, h);

    let ids: BTreeSet<&String> = folo.lights.keys().chain(hue.lights.keys()).collect();
    let mut lights = BTreeMap::new();
    for id in ids {
        let (f, h) = (folo.lights.get(id), hue.lights.get(id));
        let result = pick(
            base.is_some(),
            base.and_then(|b| b.lights.get(id)),
            f,
            h,
            |a: &Vec<Position>, b| same_places(a, b),
        );
        let merged = settle(
            format!("light:{id}"),
            result.map(|v| v.map(|v| json!(v))),
            json!(f),
            json!(h),
        );
        if let Some(places) = merged.and_then(|v| serde_json::from_value(v).ok()) {
            lights.insert(id.clone(), places);
        }
    }
    let merged = AreaModel {
        name: name
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default(),
        configuration_type: kind
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default(),
        lights,
    };
    (merged, conflicts)
}

/// A new target of `instance` for a light at `places`.
fn new_target(
    light: &HueTarget,
    instance: &str,
    places: &[Vec3],
) -> Result<Target, serde_json::Error> {
    let geometry = if light.channels.len() > 1 {
        json!({"kind": "line", "count": places.len(), "positions": places})
    } else {
        json!({"kind": "point", "position": places.first()})
    };
    serde_json::from_value(json!({
        "id": light.id,
        "name": light.name,
        "kind": if light.channels.len() > 1 { "line" } else { "point" },
        "provider": {
            "instance": instance,
            "address": {"channels": light.channels, "count": light.channels.len()},
        },
        "geometry": geometry,
    }))
}

/// Brings the zone to `merged`, changing only what differs from `folo`, the zone as it reads now.
/// A light's segments are spread between its two positions.
///
/// # Errors
/// When a new target can't be made.
pub fn apply_to_zone(
    zone: &mut Zone,
    folo: &AreaModel,
    merged: &AreaModel,
    instance: &str,
    lights: &[HueTarget],
) -> Result<(), serde_json::Error> {
    if merged.name != folo.name {
        zone.name = serde_json::from_value(json!(merged.name))?;
    }
    if merged.configuration_type != folo.configuration_type {
        zone.type_ = zone_type(&merged.configuration_type);
    }
    let gone: BTreeSet<&String> = folo
        .lights
        .keys()
        .filter(|id| !merged.lights.contains_key(*id))
        .collect();
    zone.targets
        .retain(|t| !gone.iter().any(|id| **id == *t.id));
    zone.mappings
        .retain(|m| !gone.iter().any(|id| **id == *m.target));
    let bounds = bounds_of(zone);
    for (id, places) in &merged.lights {
        let Some(light) = lights.iter().find(|l| l.id == *id) else {
            continue;
        };
        let metres: Vec<Vec3> = spread(places, light.channels.len())
            .into_iter()
            .map(|p| from_hue(p, bounds))
            .collect();
        match folo.lights.get(id) {
            Some(before) if same_places(before, places) => {}
            Some(_) => {
                let made = new_target(light, instance, &metres)?;
                if let Some(target) = zone.targets.iter_mut().find(|t| *t.id == **id) {
                    // Calibration, capabilities and the name are the person's
                    target.kind = made.kind;
                    target.geometry = made.geometry;
                    target.provider = made.provider;
                }
            }
            None => zone.targets.push(new_target(light, instance, &metres)?),
        }
    }
    // Channel addresses follow the bridge's lights, moved or not
    for target in &mut zone.targets {
        if *target.provider.instance == *instance
            && let Some(light) = lights.iter().find(|l| l.id == *target.id)
            && let Some(count) = std::num::NonZeroU64::new(light.channels.len() as u64)
        {
            target.provider.address.channels = light.channels.clone();
            target.provider.address.count = count;
        }
    }
    Ok(())
}

/// The id of the area an event of the bridge's event stream is about, when the event changes
/// what zone sync reads. Stream starts and stops (`status`, `active_streamer`) don't.
#[must_use]
pub fn changed_areas(event: &Value) -> Vec<String> {
    let kind = event
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let Some(data) = event.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    data.iter()
        .filter(|item| item["type"] == "entertainment_configuration")
        .filter(|item| {
            kind != "update"
                || [
                    "metadata",
                    "name",
                    "configuration_type",
                    "locations",
                    "channels",
                ]
                .iter()
                .any(|field| item.get(field).is_some())
        })
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect()
}

#[derive(Debug, Deserialize)]
struct Request {
    mode: SyncMode,
    #[serde(default)]
    zone: Option<Value>,
    #[serde(default)]
    configuration_id: Option<String>,
    #[serde(default)]
    base: Option<AreaModel>,
    #[serde(default)]
    resolutions: BTreeMap<String, Side>,
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    if_seen: Option<String>,
}

fn invalid(message: impl Into<String>) -> AdminError {
    AdminError::BadRequest(format!("invalid request: {}", message.into()))
}

fn rest(e: RestError) -> AdminError {
    AdminError::Provider(e.into())
}

/// What the area would be changed to.
fn area_request(
    merged: &AreaModel,
    area: Option<&EntertainmentConfiguration>,
) -> serde_json::Value {
    // A monitor area stays one
    let kind = match area {
        Some(a) if a.configuration_type == "monitor" && merged.configuration_type == "screen" => {
            "monitor"
        }
        _ => &merged.configuration_type,
    };
    let places: Vec<Value> = merged
        .lights
        .iter()
        .map(|(service, positions)| {
            let mut place = json!({
                "service": {"rid": service, "rtype": "entertainment"},
                "positions": positions,
            });
            let factor = area.and_then(|a| {
                a.locations
                    .service_locations
                    .iter()
                    .find(|l| l.service.rid == *service)
                    .and_then(|l| l.equalization_factor)
            });
            if let Some(factor) = factor {
                place["equalization_factor"] = json!(factor);
            }
            place
        })
        .collect();
    json!({
        "metadata": {"name": merged.name},
        "configuration_type": kind,
        "locations": {"service_locations": places},
    })
}

/// `value` with every `-0.0` as `0.0`: a client that is JavaScript sends it back like that.
fn plain(value: Value) -> Value {
    match value {
        Value::Number(n) if n.as_f64() == Some(0.0) => json!(0),
        Value::Array(all) => all.into_iter().map(plain).collect(),
        Value::Object(fields) => fields.into_iter().map(|(k, v)| (k, plain(v))).collect(),
        other => other,
    }
}

fn same_area(a: &AreaModel, b: &AreaModel) -> bool {
    a.name == b.name
        && a.configuration_type == b.configuration_type
        && a.lights.len() == b.lights.len()
        && a.lights
            .iter()
            .all(|(id, p)| b.lights.get(id).is_some_and(|q| same_places(p, q)))
}

impl HueProvider {
    /// The ids of the areas the bridge says changed, as they change. The stream ends or yields
    /// an error when the bridge does; the caller opens it again.
    ///
    /// # Errors
    /// [`folo_provider::ProviderError`] when not connected or the stream can't be opened.
    pub async fn area_changes(
        &self,
    ) -> Result<
        impl Stream<Item = Result<Vec<String>, RestError>> + use<>,
        folo_provider::ProviderError,
    > {
        let events = self.connected()?.client.events().await?;
        Ok(events.filter_map(|batch| {
            std::future::ready(match batch {
                Ok(events) => {
                    let ids: Vec<String> = events.iter().flat_map(changed_areas).collect();
                    (!ids.is_empty()).then_some(Ok(ids))
                }
                Err(e) => Some(Err(e)),
            })
        }))
    }

    /// The `zone_sync` action. A `dry_run`, or a read, answers what would happen and writes
    /// nothing.
    pub(crate) async fn zone_sync(
        &self,
        connection: &Connection,
        method: AdminMethod,
        body: &Value,
    ) -> Result<Value, AdminError> {
        let request: Request =
            serde_json::from_value(body.clone()).map_err(|e| invalid(e.to_string()))?;
        if request.mode == SyncMode::Off {
            return Err(invalid("sync is off for this zone"));
        }
        let dry_run = request.dry_run || method == AdminMethod::Read;
        let mut zone: Zone = match &request.zone {
            Some(zone) => serde_json::from_value(zone.clone()),
            None if request.mode == SyncMode::Import => serde_json::from_value(json!({})),
            None => return Err(invalid("zone is required")),
        }
        .map_err(|e| invalid(format!("zone: {e}")))?;

        let inventory: Inventory = self.inventory(&connection.client).await?;
        let lights = inventory.targets();
        let area = match &request.configuration_id {
            Some(id) => {
                let found = inventory.configurations.iter().find(|a| a.id == *id);
                // An export makes the area again when it is gone; the others need it
                if found.is_none() && request.mode != SyncMode::Export {
                    return Err(invalid(format!("no entertainment area {id}")));
                }
                found
            }
            None if request.mode == SyncMode::Export => None,
            None => return Err(invalid("configuration_id is required")),
        };
        if area.is_some_and(|a| self.is_managed(a)) {
            return Err(invalid(format!(
                "{MANAGED_AREA_NAME} is the area FOLO manages: choose another"
            )));
        }

        let new_zone = request.zone.is_none();
        let mut folo = AreaModel::from_zone(&zone, &self.instance_id, &lights);
        let hue = area.map(AreaModel::from_area);
        let (merged, conflicts) = match (request.mode, &hue) {
            (SyncMode::Import, Some(hue)) => {
                if new_zone {
                    folo = AreaModel {
                        configuration_type: configuration_type(zone.type_).to_owned(),
                        ..AreaModel::default()
                    };
                }
                (hue.clone(), Vec::new())
            }
            (SyncMode::TwoWay, Some(hue)) => {
                merge(request.base.as_ref(), &folo, hue, &request.resolutions)
            }
            _ => (folo.clone(), Vec::new()),
        };

        // All that decides what is written, from the one read of the bridge above
        let channels: BTreeMap<&str, usize> = lights
            .iter()
            .filter(|l| merged.lights.contains_key(&l.id))
            .map(|l| (l.id.as_str(), l.channels.len()))
            .collect();
        let seen = json!([
            self.bridge_id.to_ascii_lowercase(),
            request.mode,
            area.map(|a| &a.id),
            folo,
            hue,
            bounds_of(&zone),
            request.base,
            request.resolutions,
            merged,
            conflicts,
            channels,
        ]);
        let seen = hex::encode(openssl::sha::sha256(plain(seen).to_string().as_bytes()));
        if request.if_seen.is_some_and(|expected| expected != seen) {
            return Err(AdminError::Changed(
                "the zone, its Hue area or the choices aren't as they were in the preview".into(),
            ));
        }

        let writes_bridge = conflicts.is_empty()
            && request.mode != SyncMode::Import
            && !hue.as_ref().is_some_and(|hue| same_area(hue, &merged));
        if writes_bridge {
            self.check_export(&merged, area, &lights).await?;
        }
        if conflicts.is_empty() {
            apply_to_zone(&mut zone, &folo, &merged, &self.instance_id, &lights)
                .map_err(|e| invalid(e.to_string()))?;
        }

        let mut configuration_id = area.map(|a| a.id.clone());
        if writes_bridge && !dry_run {
            configuration_id = self.write_area(connection, &merged, area).await?;
        }
        Ok(json!({
            "applied": conflicts.is_empty() && !dry_run,
            "changes_bridge": writes_bridge,
            "configuration_id": configuration_id,
            // Without conflicts, `zone` is what to store and `base` what to keep for next time
            "zone": zone,
            "base": conflicts.is_empty().then_some(&merged),
            "conflicts": conflicts,
            "lights": merged.lights.keys().collect::<Vec<_>>(),
            "seen": seen,
        }))
    }

    /// Changes the area to `merged`, or makes one; its id, when the bridge says it.
    async fn write_area(
        &self,
        connection: &Connection,
        merged: &AreaModel,
        area: Option<&EntertainmentConfiguration>,
    ) -> Result<Option<String>, AdminError> {
        let body = area_request(merged, area);
        let id = if let Some(area) = area {
            let path = format!("entertainment_configuration/{}", area.id);
            connection.client.put(&path, &body).await.map_err(rest)?;
            Some(area.id.clone())
        } else {
            let created = connection
                .client
                .post("entertainment_configuration", &body)
                .await
                .map_err(rest)?;
            created
                .first()
                .and_then(|c| c["rid"].as_str())
                .map(str::to_owned)
        };
        // The area is written: failing here would lose the id of one just created
        if let Err(error) = self.refresh_targets(&connection.client).await {
            log::warn!("the bridge's lights can't be read again: {error}");
        }
        Ok(id)
    }

    /// Whether the bridge can be given this area now.
    async fn check_export(
        &self,
        merged: &AreaModel,
        area: Option<&EntertainmentConfiguration>,
        lights: &[HueTarget],
    ) -> Result<(), AdminError> {
        // Managed streaming would take an area of this name for its own and replace its lights
        if is_managed_name(&merged.name) {
            return Err(invalid(format!(
                "{MANAGED_AREA_NAME} is the name of the area FOLO manages: rename the zone"
            )));
        }
        if merged.lights.is_empty() {
            return Err(invalid("the zone has no Hue light of this bridge"));
        }
        let channels: usize = merged
            .lights
            .keys()
            .filter_map(|id| lights.iter().find(|l| l.id == *id))
            .map(|l| l.channels.len())
            .sum();
        if channels > MAX_CHANNELS {
            return Err(invalid(format!(
                "the lights need {channels} channels and a Hue area takes {MAX_CHANNELS}"
            )));
        }
        if let Some(area) = area
            && self
                .stream
                .lock()
                .await
                .active
                .as_ref()
                .is_some_and(|s| s.configuration == area.id)
        {
            return Err(invalid(
                "FOLO is streaming to this area: stop the zones that use it first",
            ));
        }
        Ok(())
    }
}
