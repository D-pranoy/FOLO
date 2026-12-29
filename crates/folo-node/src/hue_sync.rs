//! The node's Hue zone sync (RB-13 step 8, `docs/integrations/hue.md`, zone sync).
//!
//! The provider's `zone_sync` action does one sync and stores nothing. Here the node runs it by
//! itself for every zone whose `hue_sync.mode` isn't `off`: when the zone changes, when the
//! bridge's event stream says its area changed, when the bridge is watched again, and every
//! few minutes. It keeps what the answer says: the zone, the area's id and, for the next merge,
//! the `base` (`hue-sync.json` in the data folder).
//!
//! A conflict writes nothing: a person settles it with `zone_sync` and the zone's `zone_id`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use folo_protocol::clamp::clamp;
use folo_protocol::generated::{ProviderInstanceKind, Zone};
use folo_provider::{AdminError, AdminMethod, Provider};
use folo_store::{Doc, StoreError};
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};

use crate::node::Node;

/// What the node keeps of the last sync of each zone, in the data folder.
pub(crate) const LINKS_FILE: &str = "hue-sync.json";
/// How often the documents are looked at. Changes within one are synced together.
const TICK: Duration = Duration::from_secs(1);
/// When a sync that failed is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// Every linked zone is synced this often, for what the event stream missed.
const PASS_EVERY: Duration = Duration::from_secs(300);
/// The longest wait before a bridge's event stream is opened again.
const WATCH_AGAIN_AT_MOST: Duration = Duration::from_secs(60);

/// What the node's syncs share.
#[derive(Default)]
pub struct HueSync {
    /// One sync at a time: each reads the zone and its base, and writes both.
    one_at_a_time: tokio::sync::Mutex<()>,
}

/// Why a sync didn't run.
#[derive(Debug)]
pub(crate) enum SyncError {
    NoZone,
    /// Another linked zone, by name, has the area.
    Taken(String),
    Admin(AdminError),
    /// An area may have been made and its id isn't kept, or couldn't be noted beforehand.
    Unkept(String),
}

fn zone_of<'a>(document: &'a Value, id: &str) -> Option<&'a Value> {
    document["zones"].as_array()?.iter().find(|z| z["id"] == id)
}

fn mode_of(zone: &Value) -> &str {
    zone["hue_sync"]["mode"].as_str().unwrap_or("off")
}

/// Whether the zone's sync writes to the bridge, so that an edit of the parts that sync changes
/// a device. `import` only reads. A mode this doesn't know counts as writing.
pub(crate) fn writes_to_bridge(zone: &Value) -> bool {
    !matches!(mode_of(zone), "off" | "import")
}

fn configuration_of(zone: &Value) -> &str {
    zone["hue_sync"]["configuration_id"]
        .as_str()
        .unwrap_or_default()
}

/// Another linked zone than `id` that has the area.
fn other_holder<'a>(document: &'a Value, id: &str, area: &str) -> Option<&'a Value> {
    document["zones"].as_array()?.iter().find(|zone| {
        !area.is_empty()
            && zone["id"] != id
            && mode_of(zone) != "off"
            && configuration_of(zone) == area
    })
}

fn taken_by(holder: &Value) -> String {
    holder["name"].as_str().unwrap_or_default().to_owned()
}

/// The zone whose area a write of `zone` would newly link it to as well. A zone that shares its
/// area already can still be edited, or nobody could put it right.
pub(crate) fn newly_taken(document: &Value, zone: &Value) -> Option<String> {
    let id = zone["id"].as_str().unwrap_or_default();
    let area = configuration_of(zone);
    let had_it = zone_of(document, id)
        .is_some_and(|stored| mode_of(stored) != "off" && configuration_of(stored) == area);
    if mode_of(zone) == "off" || had_it {
        return None;
    }
    other_holder(document, id, area).map(taken_by)
}

fn read_links(dir: &Path) -> Map<String, Value> {
    std::fs::read(dir.join(LINKS_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_links(dir: &Path, links: &Map<String, Value>) {
    if let Err(error) = save_links(dir, links) {
        log::warn!("Hue sync: what was synced can't be kept: {error}");
    }
}

fn save_links(dir: &Path, links: &Map<String, Value>) -> std::io::Result<()> {
    let bytes = Value::Object(links.clone()).to_string().into_bytes();
    folo_store::files::write_atomic(&dir.join(LINKS_FILE), &bytes, false)
}

/// Notes, before the bridge is asked to make an area for the zone, what the zone read as. The
/// note goes once the area's id is saved; until then only a changed zone is synced by itself.
fn note_creating(node: &Node, zone_id: &str, zone: &Value) -> Result<(), SyncError> {
    let mut links = read_links(node.store.dir());
    links.insert(zone_id.to_owned(), json!({"creating": read_parts(zone)}));
    save_links(node.store.dir(), &links).map_err(|error| {
        SyncError::Unkept(format!("no area is made: it couldn't be noted: {error}"))
    })
}

/// Whether making an area for the zone, as it reads now, ended without its id being saved.
fn held(dir: &Path, zone_id: &str, zone: &Value) -> bool {
    read_links(dir)
        .get(zone_id)
        .is_some_and(|link| link["creating"] == read_parts(zone))
}

/// Whether two zone values read as the same zone, whatever defaults and numbers they spell.
fn same_zone(a: &Value, b: &Value) -> bool {
    let read = |zone: &Value| {
        serde_json::from_value::<Zone>(zone.clone())
            .ok()
            .and_then(|z| serde_json::to_value(z).ok())
    };
    read(a) == read(b)
}

/// What a sync of a stored zone is asked for; by default what the node does by itself.
#[derive(Default)]
pub(crate) struct Asked {
    pub resolutions: Value,
    pub dry_run: bool,
    /// The `seen` of the preview a person was shown.
    pub if_seen: Option<String>,
    /// The `hue_sync` to link the zone with, which is off so far: together with its first sync.
    pub link: Option<Value>,
}

fn bad(why: &str) -> SyncError {
    SyncError::Admin(AdminError::BadRequest(why.to_owned()))
}

/// Stores `hue_sync` in the zone, when that still reads as `before`; the zone as it is then.
fn set_link(
    node: &Node,
    zone_id: &str,
    before: &Value,
    hue_sync: &Value,
) -> Result<Value, SyncError> {
    let mut linked = Value::Null;
    let written = node.store.update(Doc::Zones, |document| {
        let mut document = document.clone();
        let failed = |why: String| StoreError::Structural {
            file: Doc::Zones.file().into(),
            why,
        };
        let mut new = before.clone();
        new["hue_sync"] = hue_sync.clone();
        let new =
            clamp("Zone", &new, &mut folo_store::new_id).map_err(|e| failed(e.to_string()))?;
        // The caller looked, and a write of a zone may have come since
        if newly_taken(&document, &new).is_some() {
            return Err(failed("another zone has the area now".into()));
        }
        let zone = document["zones"]
            .as_array_mut()
            .and_then(|zones| zones.iter_mut().find(|z| *z == before));
        let Some(zone) = zone else {
            return Err(failed("the zone changed meanwhile".into()));
        };
        *zone = new.clone();
        linked = new;
        Ok::<_, StoreError>(document)
    });
    match written {
        Ok(_) => {
            crate::api::written(node, Doc::Zones);
            Ok(linked)
        }
        Err(StoreError::Structural { why, .. }) => Err(SyncError::Admin(AdminError::Changed(why))),
        Err(error) => Err(SyncError::Unkept(format!("zone {zone_id}: {error}"))),
    }
}

/// Syncs the stored zone `zone_id` with its area through `provider`, the instance `instance`,
/// and keeps the result. A `dry_run` only answers. The answer is the `zone_sync` action's.
///
/// With a `link` the zone is linked by it, all while no other sync runs: only after a look found
/// what the person was shown and nothing to settle.
///
/// # Errors
/// [`SyncError`]: no such zone, or the action's error.
pub(crate) async fn sync_zone(
    node: &Node,
    provider: &dyn Provider,
    instance: &str,
    zone_id: &str,
    asked: Asked,
) -> Result<Value, SyncError> {
    let Asked {
        resolutions,
        dry_run,
        if_seen,
        link,
    } = asked;
    let _turn = node.hue_sync.one_at_a_time.lock().await;
    let before = zone_of(&node.store.get(Doc::Zones), zone_id)
        .cloned()
        .ok_or(SyncError::NoZone)?;
    let mut stored = before.clone();
    if let Some(link) = &link {
        if mode_of(&before) != "off" {
            return Err(bad("the zone is linked already: switch its sync off first"));
        }
        stored["hue_sync"] = link.clone();
    }
    let configuration = configuration_of(&stored).to_owned();
    if let Some(holder) = other_holder(&node.store.get(Doc::Zones), zone_id, &configuration) {
        return Err(SyncError::Taken(taken_by(holder)));
    }
    let mut body = json!({"mode": mode_of(&stored), "zone": stored, "dry_run": dry_run});
    if !configuration.is_empty() {
        body["configuration_id"] = json!(configuration);
    }
    if !resolutions.is_null() {
        body["resolutions"] = resolutions;
    }
    if let Some(seen) = if_seen {
        body["if_seen"] = json!(seen);
    }
    if link.is_none()
        && let Some(link) = read_links(node.store.dir()).get(zone_id)
        && link["instance"] == instance
        && link["configuration_id"] == *configuration
    {
        body["base"] = link["base"].clone();
    }
    if let Some(link) = link.as_ref().filter(|_| !dry_run) {
        let mut preview = body.clone();
        preview["dry_run"] = json!(true);
        let would = provider
            .admin("zone_sync", AdminMethod::Change, preview)
            .await
            .map_err(SyncError::Admin)?;
        if would["conflicts"].as_array().is_some_and(|c| !c.is_empty()) {
            return Ok(would);
        }
        // What an earlier link left isn't this one's
        let mut links = read_links(node.store.dir());
        if links.remove(zone_id).is_some() {
            write_links(node.store.dir(), &links);
        }
        stored = set_link(node, zone_id, &before, link)?;
        body["zone"] = stored.clone();
    }
    let linked_from = (link.is_some() && !dry_run).then_some(&before);
    // Only an export makes an area. A preview says whether this one will, so that a failure
    // before the bridge is written is tried again as any other
    let mut creating = false;
    if !dry_run && mode_of(&stored) == "export" {
        let mut preview = body.clone();
        preview["dry_run"] = json!(true);
        let would = provider
            .admin("zone_sync", AdminMethod::Change, preview)
            .await
            .map_err(|error| unlinked(node, zone_id, linked_from, &stored, error))?;
        creating = would["changes_bridge"] == true && would["configuration_id"].is_null();
        if creating {
            note_creating(node, zone_id, &stored)?;
        }
    }
    let answer = provider
        .admin("zone_sync", AdminMethod::Change, body)
        .await
        .map_err(|error| unlinked(node, zone_id, linked_from, &stored, error))?;
    if creating && answer["configuration_id"].as_str().is_none() {
        return Err(SyncError::Unkept(
            "the bridge didn't name the area it was asked to make".to_owned(),
        ));
    }
    let unsettled = answer["conflicts"]
        .as_array()
        .is_some_and(|c| !c.is_empty());
    if dry_run || unsettled {
        return Ok(answer);
    }
    keep(node, instance, zone_id, &stored, &answer, creating)?;
    Ok(answer)
}

/// The error of a sync. When it says that things changed since the preview, a zone linked for
/// this sync is as it was again: the node's own syncs would write what nobody was shown.
fn unlinked(
    node: &Node,
    zone_id: &str,
    before: Option<&Value>,
    stored: &Value,
    error: AdminError,
) -> SyncError {
    if matches!(error, AdminError::Changed(_))
        && let Some(before) = before
        && let Err(why) = set_link(node, zone_id, stored, &before["hue_sync"])
    {
        log::warn!("Hue sync of zone {zone_id}: it stays linked: {why:?}");
    }
    SyncError::Admin(error)
}

/// The `zone_sync` action with a whole request of the client's own, which nothing is kept of. It
/// takes its turn too, and writes to no area that a linked zone has.
pub(crate) async fn sync_as_asked(
    node: &Node,
    provider: &dyn Provider,
    body: Value,
) -> Result<Value, SyncError> {
    // A preview, and an import, leave the bridge as it is
    let writes = body["dry_run"] != true && body["mode"] != "import";
    let _turn = if writes {
        Some(node.hue_sync.one_at_a_time.lock().await)
    } else {
        None
    };
    let id = body["zone"]["id"].as_str().unwrap_or_default();
    let area = body["configuration_id"].as_str().unwrap_or_default();
    if writes && let Some(holder) = other_holder(&node.store.get(Doc::Zones), id, area) {
        return Err(SyncError::Taken(taken_by(holder)));
    }
    provider
        .admin("zone_sync", AdminMethod::Change, body)
        .await
        .map_err(SyncError::Admin)
}

/// Stores what a sync answered for the zone that read as `sent`.
fn keep(
    node: &Node,
    instance: &str,
    zone_id: &str,
    sent: &Value,
    answer: &Value,
    creating: bool,
) -> Result<(), SyncError> {
    let configuration = answer["configuration_id"]
        .as_str()
        .unwrap_or_else(|| configuration_of(sent))
        .to_owned();
    let mut synced = answer["zone"].clone();
    synced["hue_sync"]["configuration_id"] = json!(configuration);
    // False when the zone was edited while the sync ran: its base would undo the other side
    let mut unedited = true;
    if !same_zone(sent, &synced) {
        let written = node.store.update(Doc::Zones, |document| {
            let mut document = document.clone();
            let zone = document["zones"]
                .as_array_mut()
                .and_then(|zones| zones.iter_mut().find(|z| z["id"] == zone_id));
            match zone {
                Some(zone) if *zone == *sent => {
                    *zone = clamp("Zone", &synced, &mut folo_store::new_id).map_err(|e| {
                        StoreError::Structural {
                            file: Doc::Zones.file().into(),
                            why: e.to_string(),
                        }
                    })?;
                }
                Some(zone) => {
                    unedited = false;
                    // An area made for the zone is remembered, or the next sync makes another
                    if configuration_of(zone) == configuration_of(sent) {
                        zone["hue_sync"]["configuration_id"] = json!(configuration);
                    }
                }
                None => unedited = false,
            }
            Ok::<_, StoreError>(document)
        });
        match written {
            Ok(_) => crate::api::written(node, Doc::Zones),
            Err(error) => {
                return Err(SyncError::Unkept(format!(
                    "the zone can't be stored: {error}"
                )));
            }
        }
    }
    if creating {
        // Saved now, not later: the note may only go once the id is on disk
        node.store
            .flush()
            .map_err(|error| SyncError::Unkept(format!("the area's id isn't saved: {error}")))?;
        let mut links = read_links(node.store.dir());
        links.remove(zone_id);
        write_links(node.store.dir(), &links);
    }
    if unedited && !answer["base"].is_null() {
        let mut links = read_links(node.store.dir());
        let link = json!({
            "instance": instance,
            "configuration_id": configuration,
            "base": answer["base"],
        });
        if links.get(zone_id) != Some(&link) {
            links.insert(zone_id.to_owned(), link);
            write_links(node.store.dir(), &links);
        }
    }
    Ok(())
}

/// Before a write that links a zone the store has as not linked: waits for the sync under way,
/// and forgets what the zone's last sync left, which the task may not have seen it switched off
/// for. The person was shown a merge without it. The write is done while the guard is held, so
/// that no sync comes between. `id` is the body's own for a new zone.
pub(crate) async fn relinking<'a>(
    node: &'a Node,
    id: Option<&str>,
    body: &crate::api::Body,
) -> Option<tokio::sync::MutexGuard<'a, ()>> {
    let linked = |zone: &Value| mode_of(zone) != "off";
    let body: Value = serde_json::from_slice(body.as_ref().ok()?).ok()?;
    let id = id.or_else(|| body["id"].as_str())?;
    if !linked(&body) || zone_of(&node.store.get(Doc::Zones), id).is_some_and(linked) {
        return None;
    }
    let turn = node.hue_sync.one_at_a_time.lock().await;
    let mut links = read_links(node.store.dir());
    if links.remove(id).is_some() {
        write_links(node.store.dir(), &links);
    }
    Some(turn)
}

/// The enabled Hue instances, in document order.
fn hue_instances(providers: &Value) -> Vec<String> {
    let kind = json!(ProviderInstanceKind::Hue);
    providers["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["kind"] == kind && p["enabled"] != false)
        .filter_map(|p| p["id"].as_str().map(str::to_owned))
        .collect()
}

/// The instance whose bridge the zone links to: the one its Hue lights are on; else the one
/// that has its area.
async fn instance_of(node: &Node, zone: &Value, instances: &[String]) -> Result<String, String> {
    let lights: BTreeSet<&str> = zone["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["provider"]["instance"].as_str())
        .collect();
    let mut candidates: Vec<&String> = instances
        .iter()
        .filter(|id| lights.contains(id.as_str()))
        .collect();
    if let [one] = candidates[..] {
        return Ok(one.clone());
    }
    let configuration = configuration_of(zone);
    if configuration.is_empty() {
        return Err("the zone names no area, and its Hue lights aren't on one bridge".into());
    }
    if candidates.is_empty() {
        candidates = instances.iter().collect();
    }
    for id in candidates {
        let Ok(provider) = node.output.provider(node, id) else {
            continue;
        };
        let areas = provider
            .admin("entertainment", AdminMethod::Read, Value::Null)
            .await;
        let has = areas.is_ok_and(|a| {
            a["areas"]
                .as_array()
                .is_some_and(|a| a.iter().any(|area| area["id"] == configuration))
        });
        if has {
            return Ok(id.clone());
        }
    }
    Err("no connected bridge has its area".into())
}

/// What the task knows of one linked zone.
#[derive(Default)]
struct Seen {
    /// The parts of the zone that sync reads, as last synced.
    read: Value,
    due: bool,
    /// Another linked zone has its area: none of them is synced.
    shared: bool,
    retry_at: Option<Instant>,
    /// What was last logged, so that the same trouble is logged once.
    told: Option<String>,
}

impl Seen {
    fn tell(&mut self, zone: &str, what: Option<String>) {
        if let Some(what) = &what
            && self.told.as_ref() != Some(what)
        {
            log::warn!("Hue sync of zone {zone}: {what}");
        }
        self.told = what;
    }
}

/// What of a zone a change of syncs it again.
fn read_parts(zone: &Value) -> Value {
    json!([
        zone["name"],
        zone["type"],
        zone["bounds"],
        zone["targets"],
        zone["hue_sync"]
    ])
}

/// A bridge being watched: the provider it is watched through, and the task.
struct Watcher {
    provider: Arc<dyn Provider>,
    task: JoinHandle<()>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Sends on what `provider` says changed, opening its stream again when it ends.
async fn watch_bridge(
    instance: String,
    provider: Arc<dyn Provider>,
    changes: mpsc::Sender<(String, Vec<String>)>,
) {
    let mut delay = TICK;
    loop {
        let (sink, mut told) = mpsc::channel(16);
        let Some(mut watching) = provider.watch_changes(sink) else {
            return;
        };
        let ended = loop {
            tokio::select! {
                biased;
                Some(ids) = told.recv() => {
                    delay = TICK;
                    if changes.send((instance.clone(), ids)).await.is_err() {
                        return;
                    }
                }
                ended = &mut watching => break ended,
            }
        };
        if let Err(error) = ended {
            log::debug!("provider {instance}: its changes aren't watched: {error}");
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(WATCH_AGAIN_AT_MOST);
    }
}

#[derive(Default)]
struct Automatic {
    zones: BTreeMap<String, Seen>,
    watchers: HashMap<String, Watcher>,
    /// The instance each zone was last synced through.
    through: HashMap<String, String>,
}

impl Automatic {
    /// An area changed, or a bridge is watched afresh (no ids): the zones it concerns are due.
    fn changed(&mut self, document: &Value, instance: &str, areas: &[String]) {
        for (id, seen) in &mut self.zones {
            let Some(zone) = zone_of(document, id) else {
                continue;
            };
            let area = configuration_of(zone);
            let through = self.through.get(id);
            let concerned = if areas.is_empty() {
                through.is_none_or(|i| i == instance)
            } else {
                areas.iter().any(|a| a == area)
            };
            seen.due |= concerned;
        }
    }

    /// Follows the documents: which zones are linked and due, and which bridges are watched.
    fn follow(&mut self, node: &Node, changes: &mpsc::Sender<(String, Vec<String>)>) {
        let document = node.store.get(Doc::Zones);
        let zones = document["zones"].as_array();
        let mut areas: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for zone in zones.into_iter().flatten() {
            if mode_of(zone) != "off" && !configuration_of(zone).is_empty() {
                let sharing = areas.entry(configuration_of(zone)).or_default();
                sharing.push(zone["name"].as_str().unwrap_or_default());
            }
        }
        let mut linked = BTreeSet::new();
        for zone in zones.into_iter().flatten() {
            let Some(id) = zone["id"].as_str() else {
                continue;
            };
            if mode_of(zone) == "off" {
                continue;
            }
            linked.insert(id.to_owned());
            let seen = self.zones.entry(id.to_owned()).or_default();
            // Zones on one area would each undo the other, and which one is meant is a person's
            // to say. Writes don't make this; a document may have it from before
            let sharing = areas.get(configuration_of(zone));
            seen.shared = sharing.is_some_and(|names| names.len() > 1);
            if seen.shared {
                let names = sharing.map(|names| names.join(", ")).unwrap_or_default();
                seen.tell(
                    id,
                    Some(format!(
                        "these zones are linked to one Hue area, and none is synced until all but one are off: {names}"
                    )),
                );
                seen.read = Value::Null;
                seen.due = false;
                continue;
            }
            let read = read_parts(zone);
            if seen.read != read {
                seen.read = read;
                seen.due = true;
            }
            if seen.retry_at.is_some_and(|at| at <= Instant::now()) {
                seen.retry_at = None;
                seen.due = true;
            }
        }
        self.zones.retain(|id, _| linked.contains(id));
        self.through.retain(|id, _| linked.contains(id));
        // A zone that is no longer linked forgets its base: linking again starts afresh
        let mut links = read_links(node.store.dir());
        let kept = links.len();
        links.retain(|id, _| linked.contains(id));
        if links.len() != kept {
            write_links(node.store.dir(), &links);
        }
        self.watch(node, changes);
    }

    fn watch(&mut self, node: &Node, changes: &mpsc::Sender<(String, Vec<String>)>) {
        let instances = if self.zones.is_empty() {
            Vec::new()
        } else {
            hue_instances(&node.store.get(Doc::Providers))
        };
        self.watchers.retain(|id, _| instances.contains(id));
        for id in instances {
            let Ok(provider) = node.output.provider(node, &id) else {
                self.watchers.remove(&id);
                continue;
            };
            let same = self
                .watchers
                .get(&id)
                .is_some_and(|w| Arc::ptr_eq(&w.provider, &provider));
            if !same {
                let task = tokio::spawn(watch_bridge(
                    id.clone(),
                    Arc::clone(&provider),
                    changes.clone(),
                ));
                self.watchers.insert(id, Watcher { provider, task });
            }
        }
    }

    /// Syncs the zones that are due, one at a time, and stops between two when told to.
    async fn sync_due(&mut self, node: &Node, stop: &watch::Receiver<bool>) {
        let instances = hue_instances(&node.store.get(Doc::Providers));
        if instances.is_empty() {
            return;
        }
        for (id, seen) in &mut self.zones {
            if *stop.borrow() {
                return;
            }
            if !std::mem::take(&mut seen.due) || seen.shared {
                continue;
            }
            seen.retry_at = None;
            let Some(zone) = zone_of(&node.store.get(Doc::Zones), id).cloned() else {
                continue;
            };
            if held(node.store.dir(), id, &zone) {
                let why = "making its area failed: change the zone to try again";
                seen.tell(id, Some(why.to_owned()));
                continue;
            }
            let synced = match instance_of(node, &zone, &instances).await {
                Ok(instance) => match node.output.provider(node, &instance) {
                    Ok(provider) => {
                        self.through.insert(id.clone(), instance.clone());
                        sync_zone(node, &*provider, &instance, id, Asked::default())
                            .await
                            .map_err(|error| match error {
                                SyncError::NoZone => "the zone is gone".to_owned(),
                                SyncError::Taken(name) => {
                                    format!("the zone {name} has its area")
                                }
                                SyncError::Admin(AdminError::Provider(why)) => why.to_string(),
                                SyncError::Unkept(why)
                                | SyncError::Admin(
                                    AdminError::BadRequest(why) | AdminError::Changed(why),
                                ) => why,
                                SyncError::Admin(error) => error.code().to_owned(),
                            })
                    }
                    Err(absent) => Err(format!("the bridge can't be used: {absent:?}")),
                },
                Err(why) => Err(why),
            };
            match synced {
                Ok(answer) => {
                    let conflicts: Vec<&str> = answer["conflicts"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|c| c["key"].as_str())
                        .collect();
                    let what = (!conflicts.is_empty()).then(|| {
                        format!(
                            "both sides changed {}: nothing is written until zone_sync settles it",
                            conflicts.join(", ")
                        )
                    });
                    seen.tell(id, what);
                }
                Err(why) => {
                    // A retry that finds the area may have been made is stopped above
                    seen.retry_at = Some(Instant::now() + RETRY_AFTER);
                    seen.tell(id, Some(why));
                }
            }
        }
    }
}

/// Completes when the node stops; the value's guard isn't held across the sync.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stopping| *stopping).await;
}

/// The task that keeps the linked zones in step until `stop` changes to true. Only a
/// controller drives bridges.
pub(crate) async fn run(node: Arc<Node>, mut stop: watch::Receiver<bool>) {
    if node.role != "controller" {
        return;
    }
    let (changes, mut heard) = mpsc::channel::<(String, Vec<String>)>(64);
    let mut state = Automatic::default();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut pass_at = Instant::now() + PASS_EVERY;
    let stopping = stop.clone();
    // A sync under way is finished: cut off, it could lose the id of an area it just created
    loop {
        tokio::select! {
            () = stopped(&mut stop) => break,
            Some((instance, areas)) = heard.recv() => {
                state.changed(&node.store.get(Doc::Zones), &instance, &areas);
            }
            _ = tick.tick() => {
                if Instant::now() >= pass_at {
                    pass_at = Instant::now() + PASS_EVERY;
                    for seen in state.zones.values_mut() {
                        seen.due = true;
                    }
                }
                {
                    // It writes what is kept of the zones, as `relinking` does
                    let _turn = node.hue_sync.one_at_a_time.lock().await;
                    state.follow(&node, &changes);
                }
                state.sync_due(&node, &stopping).await;
            }
        }
    }
}
