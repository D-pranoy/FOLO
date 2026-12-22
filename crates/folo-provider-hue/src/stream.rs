//! The element output: starting an area's stream, sending frames into it, and ending it
//! (`docs/integrations/hue.md`, FOLO provider design; `docs/architecture/providers.md`).
//!
//! A bridge has one stream, so starts and releases are counted: the stream begins with the first
//! target started and ends with the last one released. In **managed** mode it goes to FOLO's own
//! area, which holds exactly the started lights and is rebuilt, at the next send, when that set
//! changes. In **linked** mode it goes to one of the bridge's areas that holds all of them.
//! Every packet carries every channel of the area, so the provider keeps the last colour of each
//! light; channels of lights that aren't started stay black.

use std::collections::{BTreeMap, BTreeSet};

use folo_protocol::generated::HueSettingsStreamingMode;
use folo_provider::{
    BoxFuture, ElementColors, ElementFrame, ElementOutput, ProviderError, TargetOutput,
};
use serde_json::{Value, json};

use crate::dtls::{DtlsError, DtlsSession};
use crate::encoder::{EncodeError, Encoder, MAX_CHANNELS};
use crate::model::{EntertainmentConfiguration, HueTarget, MANAGED_AREA_NAME};
use crate::provider::{Connection, HueProvider};
use crate::rest::{BridgeClient, RestError};

/// What a start is refused with when another application streams.
pub const IN_USE_BY_ANOTHER_APP: &str = "in use by another app";

/// A level on the 0–255 scale as the byte the bridge takes: truncated toward zero, saturating.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn byte(level: f32) -> u8 {
    level as u8
}

/// What the provider streams: the started lights, their last colours and the open stream.
#[derive(Default)]
pub(crate) struct StreamState {
    wanted: BTreeSet<String>,
    colors: BTreeMap<String, Vec<[u8; 3]>>,
    pub(crate) active: Option<ActiveStream>,
}

/// Which light a channel of the area shows, and which of its segments.
struct Slot {
    channel: u8,
    light: String,
    segment: usize,
    of: usize,
}

/// The stream of one entertainment area.
pub(crate) struct ActiveStream {
    /// The area's id.
    pub configuration: String,
    pub name: String,
    /// The lights the area holds.
    lights: BTreeSet<String>,
    slots: Vec<Slot>,
    encoder: Encoder,
    session: Option<DtlsSession>,
}

impl ActiveStream {
    pub(crate) fn new(
        configuration: &EntertainmentConfiguration,
        encoder: Encoder,
        session: DtlsSession,
    ) -> Self {
        // Each light's channels in member order: that is its element order
        let mut by_light: BTreeMap<&str, Vec<(u32, u8)>> = BTreeMap::new();
        for channel in &configuration.channels {
            if let Some(member) = channel.members.first() {
                by_light
                    .entry(&member.service.rid)
                    .or_default()
                    .push((member.index, channel.channel_id));
            }
        }
        let mut slots: Vec<Slot> = Vec::new();
        for (light, mut members) in by_light {
            members.sort_unstable();
            let of = members.len();
            slots.extend(
                members
                    .into_iter()
                    .enumerate()
                    .map(|(segment, (_, channel))| Slot {
                        channel,
                        light: light.to_owned(),
                        segment,
                        of,
                    }),
            );
        }
        // A channel with no member still goes in every packet
        for id in configuration.channel_ids() {
            if !slots.iter().any(|s| s.channel == id) {
                slots.push(Slot {
                    channel: id,
                    light: String::new(),
                    segment: 0,
                    of: 1,
                });
            }
        }
        slots.sort_by_key(|s| s.channel);
        Self {
            configuration: configuration.id.clone(),
            name: configuration.metadata.name.clone(),
            lights: configuration
                .services()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            slots,
            encoder,
            session: Some(session),
        }
    }

    /// The packet of the lights' colours: every channel of the area. A light with other than as
    /// many channels as elements shows the element at the same place along it.
    fn packet(&mut self, colors: &BTreeMap<String, Vec<[u8; 3]>>) -> Result<Vec<u8>, EncodeError> {
        let records: Vec<(u8, [u8; 3])> = self
            .slots
            .iter()
            .map(|slot| {
                let rgb = colors
                    .get(&slot.light)
                    .and_then(|c| c.get(slot.segment * c.len() / slot.of))
                    .copied()
                    .unwrap_or([0; 3]);
                (slot.channel, rgb)
            })
            .collect();
        self.encoder.encode(&records)
    }

    fn send(&mut self, colors: &BTreeMap<String, Vec<[u8; 3]>>) -> Result<(), ProviderError> {
        let packet = self
            .packet(colors)
            .map_err(|e| ProviderError::Failed(e.to_string()))?;
        let session = self
            .session
            .as_mut()
            .ok_or_else(|| ProviderError::Unreachable("the stream is closed".into()))?;
        session.send(&packet).map_err(|e| match e {
            DtlsError::Handshake(m) | DtlsError::Closed(m) | DtlsError::Io(m) => {
                ProviderError::Unreachable(m)
            }
        })
    }

    /// Sends `close_notify`.
    pub(crate) fn close(&mut self) {
        if let Some(session) = self.session.take() {
            session.close();
        }
    }
}

/// The bridge's entertainment areas.
pub(crate) async fn read_areas(
    client: &BridgeClient,
) -> Result<Vec<EntertainmentConfiguration>, RestError> {
    Ok(client
        .resources("entertainment_configuration")
        .await?
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

impl HueProvider {
    pub(crate) fn target(&self, id: &str) -> Option<HueTarget> {
        let targets = self
            .targets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        targets.get(id).cloned()
    }

    fn set_pending_stop(&self, configuration: Option<String>) {
        *self
            .pending_stop
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = configuration;
    }

    /// Asks the bridge to stop streaming to an area, trying a few times.
    pub(crate) async fn try_stop_area(
        &self,
        client: &BridgeClient,
        configuration: &str,
    ) -> Result<(), RestError> {
        let path = format!("entertainment_configuration/{configuration}");
        client
            .put_retrying(
                &path,
                &json!({"action": "stop"}),
                self.options.action_tries,
                self.options.action_pause,
            )
            .await
            .map(|_| ())
    }

    /// Stops an area that FOLO itself started, and only that: a stream another application has
    /// started in the meantime is theirs to stop (ADR-0013 D5). Returns whether nothing is left
    /// to stop, so the caller can forget the area.
    async fn stop_if_ours(&self, connection: &Connection, configuration: &str) -> bool {
        let areas = match connection
            .client
            .resources("entertainment_configuration")
            .await
        {
            Ok(areas) => areas,
            Err(e) => {
                log::warn!("reading the entertainment areas to stop one failed: {e}");
                return false;
            }
        };
        let area: Option<EntertainmentConfiguration> = areas
            .into_iter()
            .filter_map(|v| serde_json::from_value::<EntertainmentConfiguration>(v).ok())
            .find(|a| a.id == configuration);
        let Some(area) = area.filter(EntertainmentConfiguration::is_active) else {
            return true;
        };
        // Without an application id our own stream can't be told from another's: leave it to
        // the bridge's ten second timeout
        let ours = connection
            .application_id
            .as_deref()
            .is_some_and(|me| !area.streamed_by_other(me));
        if !ours {
            log::info!("the entertainment area is streamed by another app now: left alone");
            return true;
        }
        match self.try_stop_area(&connection.client, configuration).await {
            Ok(()) => {
                self.stream_stopped();
                true
            }
            Err(e) => {
                log::warn!("stopping the entertainment area failed: {e}");
                false
            }
        }
    }

    /// Stops an area, remembering it until that is done: a stop cut short by the sender's time
    /// limit is finished by the next release or connection.
    async fn release_area(&self, connection: &Connection, configuration: &str) {
        self.set_pending_stop(Some(configuration.to_owned()));
        if self.stop_if_ours(connection, configuration).await {
            self.set_pending_stop(None);
        }
    }

    /// Stops an area whose stream `start` or a failure left behind.
    pub(crate) async fn stop_pending(&self, connection: &Connection) {
        let pending = self
            .pending_stop
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(configuration) = pending {
            self.release_area(connection, &configuration).await;
        }
    }

    /// Closes the stream without the bridge: the connection to it is gone. The area is stopped
    /// when the connection is back, and the targets are started again.
    pub(crate) async fn discard_stream(&self) {
        let taken = {
            let mut state = self.stream.lock().await;
            state.wanted.clear();
            state.colors.clear();
            state.active.take()
        };
        if let Some(mut stream) = taken {
            stream.close();
            self.stream_ended();
            self.set_pending_stop(Some(stream.configuration.clone()));
        }
    }

    /// `close_notify`, then the area's stop.
    async fn finish_stream(&self, connection: Option<&Connection>, mut stream: ActiveStream) {
        stream.close();
        self.stream_ended();
        self.set_pending_stop(Some(stream.configuration.clone()));
        if let Some(connection) = connection {
            self.release_area(connection, &stream.configuration).await;
        }
    }

    /// Ends the stream and forgets the started targets.
    pub(crate) async fn end_stream(&self, connection: &Connection) {
        let taken = {
            let mut state = self.stream.lock().await;
            state.wanted.clear();
            state.colors.clear();
            state.active.take()
        };
        if let Some(stream) = taken {
            self.finish_stream(Some(connection), stream).await;
        }
        self.stop_pending(connection).await;
        self.restore_ended(connection).await;
    }

    /// The bridge's areas, refused when another application streams to one: a bridge has one
    /// stream, so anyone's stream in the way ends the start, never theirs.
    async fn free_areas(
        &self,
        connection: &Connection,
    ) -> Result<Vec<EntertainmentConfiguration>, ProviderError> {
        let areas = read_areas(&connection.client).await?;
        let me = connection.application_id.as_deref().unwrap_or_default();
        if let Some(other) = areas.iter().find(|a| a.streamed_by_other(me)) {
            return Err(ProviderError::Refused(format!(
                "{IN_USE_BY_ANOTHER_APP}: {}",
                other.metadata.name
            )));
        }
        Ok(areas)
    }

    /// Starts `area`'s stream and shakes hands.
    async fn begin(
        &self,
        connection: &Connection,
        area: &EntertainmentConfiguration,
    ) -> Result<ActiveStream, ProviderError> {
        let client = &connection.client;
        if area.channel_ids().len() > MAX_CHANNELS {
            return Err(ProviderError::Refused(format!(
                "the area has more than {MAX_CHANNELS} channels"
            )));
        }
        let encoder = Encoder::new(&area.id).map_err(|e| ProviderError::Failed(e.to_string()))?;
        let dtls = self.dtls_settings(&connection.identity)?;
        let address = self.endpoint.dtls_address().await?;

        self.remember_lights(connection, area).await;
        self.set_pending_stop(Some(area.id.clone()));
        if area.is_active() {
            // A stream of ours that outlived the last run: starting doesn't change an owner
            if let Err(e) = self.try_stop_area(client, &area.id).await {
                log::warn!("stopping the old stream failed: {e}");
            }
        }
        let path = format!("entertainment_configuration/{}", area.id);
        client
            .put_retrying(
                &path,
                &json!({"action": "start"}),
                self.options.action_tries,
                self.options.action_pause,
            )
            .await?;

        // The handshake follows the start at once: the bridge waits a short while for it
        let session = tokio::task::spawn_blocking(move || DtlsSession::connect(address, &dtls))
            .await
            .map_err(|e| ProviderError::Failed(format!("the handshake stopped: {e}")))?;
        match session {
            Ok(session) => {
                // Until the lights are put back too: cancelled there, the next release still
                // stops the area
                self.restore_left(connection, area).await;
                self.set_pending_stop(None);
                Ok(ActiveStream::new(area, encoder, session))
            }
            Err(e) => {
                self.release_area(connection, &area.id).await;
                Err(ProviderError::Failed(e.to_string()))
            }
        }
    }

    /// The bridge's area holding all of `lights`, the one with the fewest others first.
    fn linked_area<'a>(
        &self,
        areas: &'a [EntertainmentConfiguration],
        lights: &BTreeSet<String>,
    ) -> Option<&'a EntertainmentConfiguration> {
        areas
            .iter()
            .filter(|a| !self.is_managed(a))
            .filter(|a| {
                let has = a.services();
                lights.iter().all(|l| has.contains(l.as_str()))
            })
            .min_by_key(|a| (a.services().len(), a.id.clone()))
    }

    /// Makes the managed area hold exactly `lights` and starts its stream.
    async fn open_managed(
        &self,
        connection: &Connection,
        lights: &BTreeSet<String>,
    ) -> Result<ActiveStream, ProviderError> {
        let areas = self.free_areas(connection).await?;
        // Never by name alone: an area called FOLO that we don't know we made is a person's
        let mine = areas.iter().find(|a| self.is_managed(a));
        let id = match mine {
            Some(area)
                if area
                    .services()
                    .iter()
                    .copied()
                    .eq(lights.iter().map(String::as_str)) =>
            {
                area.id.clone()
            }
            Some(area) => {
                // An area isn't edited while it streams
                if area.is_active() {
                    self.try_stop_area(&connection.client, &area.id).await?;
                }
                let path = format!("entertainment_configuration/{}", area.id);
                let body = json!({"locations": self.locations_for(lights)});
                connection.client.put(&path, &body).await?;
                area.id.clone()
            }
            None => {
                let body = json!({
                    "metadata": {"name": MANAGED_AREA_NAME},
                    "configuration_type": "other",
                    "locations": self.locations_for(lights),
                });
                let created = connection
                    .client
                    .post("entertainment_configuration", &body)
                    .await?;
                let id = created
                    .first()
                    .and_then(|c| c.get("rid"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ProviderError::Failed("the bridge named no new area".into()))?
                    .to_owned();
                self.options.areas.remember(&self.bridge_id, &id);
                id
            }
        };
        // Read it again: the bridge derives the channels
        let area = read_areas(&connection.client)
            .await?
            .into_iter()
            .find(|a| a.id == id)
            .ok_or_else(|| ProviderError::Failed("the managed area is gone".into()))?;
        self.begin(connection, &area).await
    }

    /// Where the lights go in the managed area. FOLO does its own projection, so these only
    /// have to be valid: a gradient light takes two.
    fn locations_for(&self, lights: &BTreeSet<String>) -> Value {
        let places: Vec<Value> = lights
            .iter()
            .map(|light| {
                let ends: &[f64] = match self.target(light) {
                    Some(t) if t.channels.len() > 1 => &[-0.5, 0.5],
                    _ => &[0.0],
                };
                let positions: Vec<Value> = ends
                    .iter()
                    .map(|x| json!({"x": x, "y": 0.0, "z": 0.0}))
                    .collect();
                json!({
                    "service": {"rid": light, "rtype": "entertainment"},
                    "positions": positions,
                })
            })
            .collect();
        json!({"service_locations": places})
    }

    async fn start_target(&self, id: &str) -> Result<(), ProviderError> {
        let target = self
            .target(id)
            .ok_or_else(|| ProviderError::Refused(format!("the bridge has no light {id}")))?;
        let connection = self.connected()?;
        let mut state = self.stream.lock().await;
        if state.wanted.contains(id) {
            return Ok(());
        }
        let mut wanted = state.wanted.clone();
        wanted.insert(target.id.clone());
        if self.streaming_mode == HueSettingsStreamingMode::Managed {
            let needed: usize = wanted
                .iter()
                .filter_map(|light| self.target(light))
                .map(|t| t.channels.len())
                .sum();
            if needed > MAX_CHANNELS {
                return Err(ProviderError::Refused(format!(
                    "these lights need {needed} channels and a Hue area takes {MAX_CHANNELS}"
                )));
            }
            // The area is built at the next send, once, for everything started by then
            if state.active.is_none() {
                self.free_areas(&connection).await?;
            }
        } else if !state.active.as_ref().is_some_and(|a| a.lights.contains(id)) {
            let areas = self.free_areas(&connection).await?;
            let Some(area) = self.linked_area(&areas, &wanted) else {
                return Err(ProviderError::Refused(match &state.active {
                    Some(active) => format!(
                        "the bridge is streaming to {:?} and allows one stream",
                        active.name
                    ),
                    None => "no entertainment area of the bridge holds this light".into(),
                }));
            };
            if let Some(old) = state.active.take() {
                self.finish_stream(Some(&connection), old).await;
            }
            state.active = Some(self.begin(&connection, area).await?);
        }
        state.wanted = wanted;
        Ok(())
    }

    async fn release_target(&self, id: &str) -> Result<(), ProviderError> {
        let mut state = self.stream.lock().await;
        state.wanted.remove(id);
        // Dark at once while the stream runs for the others
        state.colors.remove(id);
        if !state.wanted.is_empty() {
            return Ok(());
        }
        let last = state.active.take();
        drop(state);
        let connection = self.connected().ok();
        if let Some(stream) = last {
            self.finish_stream(connection.as_ref(), stream).await;
        } else if let Some(connection) = &connection {
            // A start that was cancelled may have left the area started
            self.stop_pending(connection).await;
        }
        if let Some(connection) = &connection {
            self.restore_ended(connection).await;
        }
        Ok(())
    }

    async fn send_frame(&self, frame: &ElementFrame) -> Result<(), ProviderError> {
        let mut state = self.stream.lock().await;
        for TargetOutput { target, colors } in &frame.targets {
            if let ElementColors::Rgb(rgb) = colors
                && state.wanted.contains(target)
            {
                let rgb = rgb.iter().map(|c| c.map(byte)).collect();
                state.colors.insert(target.clone(), rgb);
            }
        }
        if state.wanted.is_empty() {
            return Ok(());
        }
        if self.streaming_mode == HueSettingsStreamingMode::Managed
            && state
                .active
                .as_ref()
                .is_none_or(|a| a.lights != state.wanted)
        {
            let connection = self.connected()?;
            if let Some(old) = state.active.take() {
                self.finish_stream(Some(&connection), old).await;
            }
            let wanted = state.wanted.clone();
            state.active = Some(self.open_managed(&connection, &wanted).await?);
        }
        let StreamState { colors, active, .. } = &mut *state;
        let Some(stream) = active.as_mut() else {
            return Ok(());
        };
        let sent = stream.send(colors);
        if let Err(e) = &sent {
            // The stream is gone: the connection starts over, and the area is stopped then
            if let Some(mut dead) = state.active.take() {
                dead.close();
                self.stream_ended();
                self.set_pending_stop(Some(dead.configuration.clone()));
            }
            log::warn!("the entertainment stream failed: {e}");
        }
        sent
    }
}

impl ElementOutput for HueProvider {
    fn start(&self, target: &str) -> BoxFuture<'_, Result<(), ProviderError>> {
        let target = target.to_owned();
        Box::pin(async move { self.start_target(&target).await })
    }

    fn send<'a>(&'a self, frame: &'a ElementFrame) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move { self.send_frame(frame).await })
    }

    fn wire_key(&self, output: &TargetOutput) -> Vec<u8> {
        output.colors.to_bytes()
    }

    fn release(&self, target: &str) -> BoxFuture<'_, Result<(), ProviderError>> {
        let target = target.to_owned();
        Box::pin(async move { self.release_target(&target).await })
    }
}
