//! Giving the lights back as they were (`docs/integrations/hue.md`, implementation notes).
//!
//! A bridge puts an area's lights back by itself, but only some time after the area's stop. A
//! start within that time cancels it, and then takes the lights' streamed colours for the state to
//! go back to. FOLO starts again at once when the set of lights changes, so it remembers what each
//! light showed before it was first streamed to. After such a restart it puts that back itself:
//! for a light that left, once the new stream runs, and for the others when the stream ends. A
//! stream that ran without a restart is left to the bridge.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::model::EntertainmentConfiguration;
use crate::provider::{Connection, HueProvider};
use crate::stream::read_areas;

/// A start this soon after a stop may cancel the bridge's own restore. After it, what the lights
/// show is taken as theirs again.
const SETTLED: Duration = Duration::from_secs(5);

/// What a light showed, as the request that puts it back.
#[derive(Clone, Debug)]
struct Saved {
    light: String,
    body: Value,
}

/// The lights streamed to, as they were before, by entertainment service.
#[derive(Default)]
pub(crate) struct Restores {
    saved: BTreeMap<String, Saved>,
    /// A stream started before the bridge had surely put the lights of the last one back.
    interrupted: bool,
    /// When the stream ended; `None` while it runs.
    ended: Option<Instant>,
}

impl Restores {
    /// The bridge stopped the stream only now: its restore, and the time in which a start may
    /// cancel it, count from here and not from when the stream was closed or lost.
    fn stopped(&mut self) {
        self.ended = Some(Instant::now());
    }

    /// Forgets the lights when the last stream ended long enough ago.
    fn expire(&mut self) {
        if self.ended.is_some_and(|at| at.elapsed() >= SETTLED) {
            *self = Self::default();
        }
    }
}

/// The request that brings a light back to the state its resource tells. An effect isn't
/// brought back, and a light that was off is only switched off.
fn put_back(light: &Value) -> Option<Value> {
    let on = light.pointer("/on/on")?.as_bool()?;
    let mut body = Map::new();
    body.insert("on".into(), json!({"on": on}));
    if !on {
        return Some(body.into());
    }
    if let Some(level) = light
        .pointer("/dimming/brightness")
        .filter(|v| !v.is_null())
    {
        body.insert("dimming".into(), json!({"brightness": level}));
    }
    let points: Vec<Value> = light
        .pointer("/gradient/points")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p.pointer("/color/xy"))
        .map(|xy| json!({"color": {"xy": xy}}))
        .collect();
    // A light has one of the three; a gradient has at least two points
    if points.len() >= 2 {
        body.insert("gradient".into(), json!({"points": points}));
    } else if let Some(mirek) = light
        .pointer("/color_temperature/mirek")
        .filter(|v| !v.is_null())
    {
        body.insert("color_temperature".into(), json!({"mirek": mirek}));
    } else if let Some(xy) = light.pointer("/color/xy").filter(|v| !v.is_null()) {
        body.insert("color".into(), json!({"xy": xy}));
    }
    Some(body.into())
}

impl HueProvider {
    fn restores(&self) -> MutexGuard<'_, Restores> {
        self.restores.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Before `area` starts: remembers what its lights show, except those already remembered.
    /// A failure costs the restore, not the stream.
    pub(crate) async fn remember_lights(
        &self,
        connection: &Connection,
        area: &EntertainmentConfiguration,
    ) {
        let missing: Vec<(String, String)> = {
            let mut restores = self.restores();
            restores.expire();
            restores.interrupted = !restores.saved.is_empty();
            // Until the stream runs, so that a start that fails is forgotten in time
            restores.ended = Some(Instant::now());
            area.services()
                .into_iter()
                .filter(|service| !restores.saved.contains_key(*service))
                .filter_map(|service| Some((service.to_owned(), self.target(service)?.light?)))
                .collect()
        };
        if missing.is_empty() {
            return;
        }
        let lights = match connection.client.resources("light").await {
            Ok(lights) => lights,
            Err(e) => {
                log::warn!("reading the lights before streaming failed: {e}");
                return;
            }
        };
        let mut restores = self.restores();
        for (service, light) in missing {
            let state = lights
                .iter()
                .find(|l| l["id"] == light.as_str())
                // A stream left over from another run: these aren't the light's own colours
                .filter(|l| l["mode"] != "streaming")
                .and_then(put_back);
            if let Some(body) = state {
                restores.saved.insert(service, Saved { light, body });
            }
        }
    }

    /// `area` streams: puts back the lights that the stream before it held and it doesn't.
    pub(crate) async fn restore_left(
        &self,
        connection: &Connection,
        area: &EntertainmentConfiguration,
    ) {
        let left: BTreeSet<String> = {
            let mut restores = self.restores();
            restores.ended = None;
            let held = area.services();
            let saved = restores.saved.keys();
            saved
                .filter(|s| !held.contains(s.as_str()))
                .cloned()
                .collect()
        };
        for service in self.put_back_lights(connection, &left).await {
            self.restores().saved.remove(&service);
        }
    }

    /// The stream is over, or lost: from now on the lights are remembered only for a while.
    pub(crate) fn stream_ended(&self) {
        self.restores().ended.get_or_insert_with(Instant::now);
    }

    /// The bridge confirmed the stop of a stream of ours.
    pub(crate) fn stream_stopped(&self) {
        self.restores().stopped();
    }

    /// The stream was stopped: puts the lights back when a restart kept the bridge from doing it.
    /// Cut short, it is done again by the next release.
    pub(crate) async fn restore_ended(&self, connection: &Connection) {
        let owed = |restores: &mut Restores| {
            restores.expire();
            restores.interrupted
        };
        if !owed(&mut self.restores()) {
            return;
        }
        // The bridge puts back the colours it took for the lights' own first
        tokio::time::sleep(self.options.restore_pause).await;
        // Another app may have started since: its lights are left to it
        match read_areas(&connection.client).await {
            Ok(areas) if !areas.iter().any(EntertainmentConfiguration::is_active) => {}
            Ok(_) => {
                *self.restores() = Restores::default();
                return;
            }
            Err(e) => {
                log::warn!("reading the areas before putting the lights back failed: {e}");
                return;
            }
        }
        let all = self.restores().saved.keys().cloned().collect();
        self.put_back_lights(connection, &all).await;
        self.restores().interrupted = false;
    }

    /// Puts these lights back, one at a time as the bridge wants light commands, and answers
    /// those that took it.
    async fn put_back_lights(
        &self,
        connection: &Connection,
        services: &BTreeSet<String>,
    ) -> Vec<String> {
        let mut done = Vec::new();
        for service in services {
            let Some(saved) = self.restores().saved.get(service).cloned() else {
                continue;
            };
            let path = format!("light/{}", saved.light);
            match connection.client.put(&path, &saved.body).await {
                Ok(_) => done.push(service.clone()),
                Err(e) => log::warn!("putting a light back failed: {e}"),
            }
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_stop_keeps_the_lights_remembered() {
        let long_ago = Instant::now().checked_sub(SETTLED * 2);
        let lost = || Restores {
            interrupted: true,
            ended: long_ago,
            ..Restores::default()
        };
        assert!(long_ago.is_some());
        let mut forgotten = lost();
        forgotten.expire();
        assert!(!forgotten.interrupted);

        let mut stopped = lost();
        stopped.stopped();
        stopped.expire();
        assert!(stopped.interrupted);
    }

    #[test]
    fn a_light_goes_back_to_its_white_colour_gradient_or_off() {
        let xy = json!({"x": 0.3, "y": 0.4});
        let white = json!({"on": {"on": true}, "dimming": {"brightness": 60.08},
            "color_temperature": {"mirek": 363}, "color": {"xy": xy}});
        assert_eq!(
            put_back(&white),
            Some(json!({"on": {"on": true}, "dimming": {"brightness": 60.08},
                "color_temperature": {"mirek": 363}}))
        );
        let mut colour = white.clone();
        colour["color_temperature"]["mirek"] = Value::Null;
        assert_eq!(put_back(&colour).unwrap()["color"], json!({"xy": xy}));
        assert!(
            put_back(&colour)
                .unwrap()
                .get("color_temperature")
                .is_none()
        );

        let mut gradient = colour.clone();
        gradient["gradient"] = json!({"points_capable": 5,
            "points": [{"color": {"xy": xy}}, {"color": {"xy": xy}}]});
        let body = put_back(&gradient).unwrap();
        assert_eq!(body["gradient"]["points"].as_array().unwrap().len(), 2);
        assert!(body.get("color").is_none());

        let mut off = white;
        off["on"]["on"] = json!(false);
        assert_eq!(put_back(&off), Some(json!({"on": {"on": false}})));
        assert_eq!(put_back(&json!({"id": "x"})), None);
    }
}
