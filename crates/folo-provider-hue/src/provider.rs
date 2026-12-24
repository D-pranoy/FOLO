//! The Hue kind and its instances (`docs/architecture/providers.md`, ADR-0013).
//!
//! An instance keeps a control connection (REST, authenticated with the application key) and,
//! while a target is driven, one DTLS stream to one entertainment configuration: the managed
//! `FOLO` one, or in linked mode one of the bridge's own (see `stream`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use folo_protocol::generated::{
    DiscoveredDevice, HueBridge, HueSettings, HueSettingsStreamingMode, ProviderInstance,
    ProviderInstanceKind, ProviderSecrets, ProviderSettings,
};
use folo_provider::{
    AdminError, AdminMethod, BoxFuture, DeliveryPolicy, DescribedTarget, ElementOutput,
    PairFailure, PairRequest, PairWaiting, Provider, ProviderError, ProviderKind,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::areas::{AreaStore, MemoryAreas};
use crate::bridge::{BridgeInfo, Probe, ProbeTrust, client_for, probe};
use crate::discovery::{DiscoveryConfig, discover};
use crate::dtls::DtlsSettings;
use crate::endpoint::Endpoint;
use crate::model::{EntertainmentConfiguration, HueTarget, Inventory};
use crate::pairing::{PairingError, PairingProgress, PairingSettings, pair};
use crate::rest::{BridgeClient, RestError, RestLimits};
use crate::restore::Restores;
use crate::stream::StreamState;
use crate::trust::{
    Anchors, BridgeTrust, Fingerprint, MemoryPins, NO_CHAIN, PinStore, fingerprint_hex,
    parse_fingerprint,
};

/// What a node can choose about Hue; the defaults are a real bridge's.
#[derive(Clone)]
pub struct HueOptions {
    pub anchors: Anchors,
    pub rest: RestLimits,
    /// The bridge's UDP port.
    pub dtls_port: u16,
    pub dtls_attempts: u32,
    pub dtls_retransmit_min: Duration,
    pub dtls_retransmit_max: Duration,
    /// How often and how far apart `start` and `stop` are tried.
    pub action_tries: u32,
    pub action_pause: Duration,
    /// How long after a stop FOLO puts lights back itself: past the bridge's own restore.
    pub restore_pause: Duration,
    pub discovery: DiscoveryConfig,
    /// How long pairing waits for the link button, and how often it asks.
    pub pairing_window: Duration,
    pub pairing_poll: Duration,
    /// Certificates people confirmed: what a pairing doesn't ask about again. An instance
    /// connects by the certificate its own keys came with, not by these.
    pub pins: Arc<dyn PinStore>,
    /// The entertainment areas FOLO created, by bridge.
    pub areas: Arc<dyn AreaStore>,
}

impl Default for HueOptions {
    fn default() -> Self {
        let dtls = DtlsSettings::new("", Vec::new());
        Self {
            anchors: Anchors::Signify,
            rest: RestLimits::default(),
            dtls_port: Endpoint::DTLS_PORT,
            dtls_attempts: dtls.attempts,
            dtls_retransmit_min: dtls.retransmit_min,
            dtls_retransmit_max: dtls.retransmit_max,
            action_tries: 3,
            action_pause: Duration::from_millis(500),
            restore_pause: Duration::from_secs(1),
            discovery: DiscoveryConfig::default(),
            pairing_window: PairingSettings::new("").window,
            pairing_poll: PairingSettings::new("").poll,
            pins: Arc::new(MemoryPins::default()),
            areas: Arc::new(MemoryAreas::default()),
        }
    }
}

/// The Hue kind: discovery, and making instances.
pub struct HueKind {
    options: HueOptions,
}

impl Default for HueKind {
    fn default() -> Self {
        Self::new(HueOptions::default())
    }
}

impl HueKind {
    #[must_use]
    pub fn new(options: HueOptions) -> Self {
        Self { options }
    }
}

impl ProviderKind for HueKind {
    fn kind(&self) -> ProviderInstanceKind {
        ProviderInstanceKind::Hue
    }

    fn discover(&self) -> BoxFuture<'_, Result<Vec<DiscoveredDevice>, ProviderError>> {
        Box::pin(async move {
            discover(&self.options.discovery)
                .await
                .iter()
                .map(crate::discovery::Candidate::device)
                .collect()
        })
    }

    fn create(
        &self,
        instance: &ProviderInstance,
        secrets: Option<&ProviderSecrets>,
    ) -> Result<Arc<dyn Provider>, ProviderError> {
        let ProviderSettings::HueSettings(settings) = &instance.settings else {
            return Err(ProviderError::Failed(
                "the instance has no Hue settings".into(),
            ));
        };
        let mut provider = HueProvider::new(&self.options, settings, secrets)?;
        provider.instance_id.clone_from(&instance.id);
        Ok(Arc::new(provider))
    }

    fn pair<'a>(
        &'a self,
        instance: &'a ProviderInstance,
        request: PairRequest,
        waiting: mpsc::Sender<PairWaiting>,
    ) -> Option<BoxFuture<'a, Result<ProviderSecrets, PairFailure>>> {
        let ProviderSettings::HueSettings(settings) = &instance.settings else {
            return None;
        };
        Some(Box::pin(pair_bridge(
            &self.options,
            settings,
            request,
            waiting,
        )))
    }

    fn probe<'a>(
        &'a self,
        candidate: &'a ProviderInstance,
    ) -> Option<BoxFuture<'a, Result<HueBridge, ProviderError>>> {
        let ProviderSettings::HueSettings(settings) = &candidate.settings else {
            return None;
        };
        Some(Box::pin(probe_address(&self.options, &settings.address)))
    }
}

/// What an instance says whose keys are from before they were tied to a certificate.
const PAIR_AGAIN: &str = "Pair this bridge again: FOLO now ties a bridge's keys to its \
                          certificate, and these keys are from before. On the Devices page, \
                          press Pair, then the button on the bridge";

/// The longest name the client API takes.
const MAX_NAME: usize = 64;

/// What a client is told of every probe that found no usable bridge.
const NO_BRIDGE: &str = "no Hue bridge that FOLO can use answered at this address. It takes the \
                         square bridge (v2) or the Bridge Pro, with current software";

/// Which bridge says it is at `address`, when FOLO can use it. A claim for a person to confirm:
/// it reads and writes no pin, and [`pair_bridge`] judges the bridge again. Every failure has the
/// one message, so this isn't a way to look around a network; the log has the reason.
async fn probe_address(options: &HueOptions, address: &str) -> Result<HueBridge, ProviderError> {
    quietly(options, claim_at(options, address)).await
}

/// What `asked` finds at an address, in the time of one request; every failure as [`NO_BRIDGE`].
async fn quietly<T>(
    options: &HueOptions,
    asked: impl Future<Output = Result<T, ProviderError>>,
) -> Result<T, ProviderError> {
    let why = match tokio::time::timeout(options.rest.timeout, asked).await {
        Ok(Ok(found)) => return Ok(found),
        Ok(Err(why)) => why.to_string(),
        Err(_) => "no answer in time".to_owned(),
    };
    // Some of it may be the device's own words
    let why: String = why.chars().take(300).collect();
    log::debug!("no Hue bridge to use at the address asked about: {why:?}");
    Err(ProviderError::Failed(NO_BRIDGE.into()))
}

/// [`probe_address`] with the reason of a failure.
async fn claim_at(options: &HueOptions, address: &str) -> Result<HueBridge, ProviderError> {
    let endpoint = Endpoint::parse(address)?;
    let found = probe(&endpoint, &options.anchors, options.rest).await?;
    let bridge_id = found.info.bridge_id.to_ascii_lowercase();
    if bridge_id.len() != 16 || !bridge_id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ProviderError::Failed("its bridge id isn't one".into()));
    }
    found.info.check_supported()?;
    let signed = match found.trust {
        ProbeTrust::Trusted => true,
        ProbeTrust::NeedsConfirmation(_) => false,
        ProbeTrust::Rejected(why) => return Err(ProviderError::Refused(why.to_string())),
    };
    // Whatever answered chose the name, and a person reads it
    let name: String = found
        .info
        .name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    let name = name.trim();
    serde_json::from_value(json!({
        "bridge_id": bridge_id,
        "name": if name.is_empty() { "Hue bridge" } else { name },
        "model": found.info.model_id.to_ascii_uppercase(),
        "address": address.trim(),
        "signed": signed,
    }))
    .map_err(|e| ProviderError::Failed(format!("the bridge's answer: {e}")))
}

/// Asks who is at the instance's address: its own bridge, one FOLO can use, and with a
/// certificate that is named for it.
async fn recognise(
    options: &HueOptions,
    settings: &HueSettings,
) -> Result<(Endpoint, Probe), ProviderError> {
    let endpoint = Endpoint::parse(&settings.address)?;
    let found = probe(&endpoint, &options.anchors, options.rest).await?;
    let bridge_id = settings.bridge_id.as_str();
    if !found.info.bridge_id.eq_ignore_ascii_case(bridge_id) {
        return Err(ProviderError::Failed(format!(
            "the device at {} is bridge {}, not {bridge_id}",
            endpoint.host, found.info.bridge_id
        )));
    }
    found.info.check_supported()?;
    if let ProbeTrust::Rejected(why) = &found.trust {
        return Err(ProviderError::Refused(why.to_string()));
    }
    Ok((endpoint, found))
}

/// Finds out who is at the instance's address, decides whether to believe it and pairs with its
/// link button. It stores nothing: the certificate it accepted goes back with the keys.
async fn pair_bridge(
    options: &HueOptions,
    settings: &HueSettings,
    request: PairRequest,
    waiting: mpsc::Sender<PairWaiting>,
) -> Result<ProviderSecrets, PairFailure> {
    let failed = |e: &dyn std::fmt::Display| PairFailure::Failed(e.to_string());
    let bridge_id = (*settings.bridge_id).clone();
    if bridge_id.is_empty() {
        return Err(PairFailure::Failed(
            "the instance has no bridge id: choose a bridge from discovery".into(),
        ));
    }
    let recognised = recognise(options, settings);
    let (endpoint, found) = if request.elsewhere {
        quietly(options, recognised).await
    } else {
        recognised.await
    }
    .map_err(|e| failed(&e))?;
    let pinned = options.pins.pinned(&bridge_id);
    // The unsigned certificate this pairing may talk to
    let mut accepted = None;
    match found.trust {
        ProbeTrust::Trusted => {}
        ProbeTrust::Rejected(e) => return Err(failed(&e)),
        ProbeTrust::NeedsConfirmation(_) => {
            let presented = found.certificate.fingerprint;
            if pinned.is_some_and(|pinned| pinned != presented) {
                log::warn!("bridge {bridge_id}: its certificate isn't the one confirmed before");
            }
            let confirmed = request
                .certificate_sha256
                .as_deref()
                .and_then(parse_fingerprint);
            if confirmed == Some(presented) || pinned == Some(presented) {
                accepted = Some(presented);
            } else {
                let certificate_sha256 = fingerprint_hex(&presented);
                return Err(PairFailure::Unconfirmed {
                    message: format!(
                        "the bridge's certificate isn't signed by Signify. If this is your \
                         bridge, pair again with certificate_sha256 {certificate_sha256}"
                    ),
                    certificate_sha256,
                    // The pin is another one, or Signify had signed what the keys came from
                    changed: pinned.is_some() || request.paired_before,
                });
            }
        }
    }
    let trust = BridgeTrust {
        bridge_id,
        anchors: options.anchors.clone(),
        pinned: accepted,
    };
    let client = client_for(&endpoint, trust, None, options.rest).map_err(|e| failed(&e))?;
    let how = PairingSettings {
        window: options.pairing_window,
        poll: options.pairing_poll,
        ..PairingSettings::new(request.device_name)
    };
    let mut progress = |progress: PairingProgress| {
        if let PairingProgress::Waiting { remaining } = progress {
            // A full channel already says to press the button
            let _ = waiting.try_send(PairWaiting {
                message: (*progress.api().message).clone(),
                seconds_left: remaining.as_secs(),
            });
        }
    };
    let credentials = pair(&client, &how, &mut progress)
        .await
        .map_err(|e| match e {
            PairingError::TimedOut => PairFailure::TimedOut,
            other => failed(&other),
        })?;
    let mut secrets = credentials.secrets().map_err(|e| failed(&e))?;
    secrets.bridge_id = Some(
        settings
            .bridge_id
            .to_ascii_lowercase()
            .parse()
            .map_err(|e| failed(&e))?,
    );
    secrets.certificate_sha256 = accepted
        .map(|certificate| fingerprint_hex(&certificate).parse())
        .transpose()
        .map_err(|e| failed(&e))?;
    Ok(secrets)
}

/// A connected bridge.
#[derive(Clone)]
pub(crate) struct Connection {
    pub client: BridgeClient,
    /// What the bridge calls this application; `None` when it didn't say.
    pub application_id: Option<String>,
    /// The DTLS identity: the application id, else the application key.
    pub identity: String,
}

/// One bridge.
pub struct HueProvider {
    pub(crate) options: HueOptions,
    pub(crate) endpoint: Endpoint,
    pub(crate) bridge_id: String,
    /// The instance's id, which zone targets name; empty for a provider made without one.
    pub(crate) instance_id: String,
    pub(crate) streaming_mode: HueSettingsStreamingMode,
    app_key: Option<String>,
    client_key: Option<String>,
    /// The unsigned certificate the keys were given under: the only one they are sent to.
    certificate: Option<Fingerprint>,
    pub(crate) connection: Mutex<Option<Connection>>,
    pub(crate) targets: Mutex<HashMap<String, HueTarget>>,
    pub(crate) stream: tokio::sync::Mutex<StreamState>,
    /// A configuration whose stream may be running on the bridge without `stream` knowing: a
    /// `start` in progress, or a stream that failed. The next release or connection stops it.
    pub(crate) pending_stop: Mutex<Option<String>>,
    /// What the streamed lights showed before.
    pub(crate) restores: Mutex<Restores>,
}

impl HueProvider {
    /// # Errors
    /// When the instance names no bridge or its address can't be used.
    pub fn new(
        options: &HueOptions,
        settings: &HueSettings,
        secrets: Option<&ProviderSecrets>,
    ) -> Result<Self, ProviderError> {
        if settings.bridge_id.is_empty() {
            return Err(ProviderError::Failed(
                "the instance has no bridge id: choose a bridge from discovery".into(),
            ));
        }
        // Keys that another bridge gave are none
        let secrets = secrets.filter(|held| {
            held.bridge_id
                .as_ref()
                .is_none_or(|of| of.eq_ignore_ascii_case(&settings.bridge_id))
        });
        let mut endpoint = Endpoint::parse(&settings.address)?;
        endpoint.dtls_port = options.dtls_port;
        Ok(Self {
            options: options.clone(),
            endpoint,
            bridge_id: (*settings.bridge_id).clone(),
            instance_id: String::new(),
            streaming_mode: settings.streaming_mode,
            app_key: secrets
                .and_then(|s| s.app_key.as_ref())
                .map(|k| (**k).clone()),
            client_key: secrets
                .and_then(|s| s.client_key.as_ref())
                .map(|k| (**k).clone()),
            certificate: secrets
                .and_then(|s| s.certificate_sha256.as_ref())
                .and_then(|c| parse_fingerprint(c)),
            connection: Mutex::new(None),
            targets: Mutex::new(HashMap::new()),
            stream: tokio::sync::Mutex::new(StreamState::default()),
            pending_stop: Mutex::new(None),
            restores: Mutex::new(Restores::default()),
        })
    }

    /// Whether `area` is the one FOLO created on this bridge and manages.
    pub(crate) fn is_managed(&self, area: &EntertainmentConfiguration) -> bool {
        area.is_managed_by(self.options.areas.managed(&self.bridge_id).as_deref())
    }

    fn trust(&self) -> BridgeTrust {
        BridgeTrust {
            bridge_id: self.bridge_id.clone(),
            anchors: self.options.anchors.clone(),
            pinned: self.certificate,
        }
    }

    pub(crate) fn connected(&self) -> Result<Connection, ProviderError> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| ProviderError::Unreachable("not connected to the bridge".into()))
    }

    pub(crate) fn dtls_settings(&self, identity: &str) -> Result<DtlsSettings, ProviderError> {
        let key = self.client_key.as_deref().ok_or_else(|| {
            ProviderError::Refused("the bridge has no client key: pair again".into())
        })?;
        let key = hex::decode(key)
            .map_err(|_| ProviderError::Refused("the client key isn't hex: pair again".into()))?;
        let mut settings = DtlsSettings::new(identity, key);
        settings.attempts = self.options.dtls_attempts;
        settings.retransmit_min = self.options.dtls_retransmit_min;
        settings.retransmit_max = self.options.dtls_retransmit_max;
        Ok(settings)
    }

    /// Says what to do about a bridge that a person confirmed on a build which didn't keep the
    /// certificate with the keys: they are used no more, and the plain error reads like an attack.
    fn explained(&self, error: RestError) -> ProviderError {
        let unsigned = matches!(&error, RestError::Untrusted(why) if why.starts_with(NO_CHAIN));
        if unsigned
            && self.certificate.is_none()
            && self.options.pins.pinned(&self.bridge_id).is_some()
        {
            return ProviderError::Refused(PAIR_AGAIN.into());
        }
        error.into()
    }

    async fn open(&self) -> Result<Connection, ProviderError> {
        let app_key = self.app_key.clone().ok_or_else(|| {
            ProviderError::Refused("not paired with the bridge: press its link button".into())
        })?;
        let client = client_for(
            &self.endpoint,
            self.trust(),
            Some(app_key.clone()),
            self.options.rest,
        )?;
        let config = client
            .public_config()
            .await
            .map_err(|e| self.explained(e))?;
        let info = BridgeInfo::from_config(&config)?;
        if !info.bridge_id.eq_ignore_ascii_case(&self.bridge_id) {
            return Err(ProviderError::Refused(format!(
                "the device at {} is bridge {}, not {}",
                self.endpoint.host, info.bridge_id, self.bridge_id
            )));
        }
        info.check_supported()?;
        let application_id = match client.application_id().await {
            Ok(id) => Some(id),
            // The identity falls back to the key when the bridge names none
            Err(RestError::Malformed(_)) => None,
            Err(RestError::Unauthorized) => {
                return Err(ProviderError::Refused(
                    "the bridge doesn't accept the application key: pair again".into(),
                ));
            }
            Err(e) => return Err(e.into()),
        };
        let identity = application_id.clone().unwrap_or(app_key);
        Ok(Connection {
            client,
            application_id,
            identity,
        })
    }

    /// Reads the bridge's lights and areas.
    pub(crate) async fn inventory(
        &self,
        client: &BridgeClient,
    ) -> Result<Inventory, ProviderError> {
        let (configurations, services, lights, devices) = tokio::try_join!(
            client.resources("entertainment_configuration"),
            client.resources("entertainment"),
            client.resources("light"),
            client.resources("device"),
        )?;
        Ok(Inventory::from_resources(
            configurations,
            services,
            lights,
            devices,
        ))
    }

    /// Reads the targets again and keeps them: `start` and `send` look them up.
    pub(crate) async fn refresh_targets(
        &self,
        client: &BridgeClient,
    ) -> Result<Vec<HueTarget>, ProviderError> {
        let targets = self.inventory(client).await?.targets();
        let mut known = self.targets.lock().unwrap_or_else(PoisonError::into_inner);
        *known = targets.iter().map(|t| (t.id.clone(), t.clone())).collect();
        Ok(targets)
    }
}

impl Provider for HueProvider {
    fn connect(&self) -> BoxFuture<'_, Result<(), ProviderError>> {
        Box::pin(async move {
            // A stream left over from before the connection was lost belongs to no one now
            self.discard_stream().await;
            let connection = self.open().await?;
            *self
                .connection
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(connection.clone());
            self.stop_pending(&connection).await;
            Ok(())
        })
    }

    fn describe(&self) -> BoxFuture<'_, Result<Vec<DescribedTarget>, ProviderError>> {
        Box::pin(async move {
            let connection = self.connected()?;
            let mut targets = self.refresh_targets(&connection.client).await?;
            targets.sort_by(|a, b| a.id.cmp(&b.id));
            Ok(targets.iter().map(HueTarget::described).collect())
        })
    }

    fn disconnect(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Ok(connection) = self.connected() {
                self.end_stream(&connection).await;
            } else {
                self.discard_stream().await;
            }
            *self
                .connection
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
        })
    }

    fn admin(
        &self,
        action: &str,
        method: AdminMethod,
        body: Value,
    ) -> BoxFuture<'_, Result<Value, AdminError>> {
        let action = action.to_owned();
        Box::pin(async move { self.administer(&action, method, body).await })
    }

    fn watch_changes(
        &self,
        changed: mpsc::Sender<Vec<String>>,
    ) -> Option<BoxFuture<'_, Result<(), ProviderError>>> {
        Some(Box::pin(async move {
            let mut events = std::pin::pin!(self.area_changes().await?);
            let mut ids = Vec::new();
            while changed.send(ids).await.is_ok() {
                match events.next().await {
                    Some(next) => ids = next?,
                    None => break,
                }
            }
            Ok(())
        }))
    }

    fn delivery_policy(&self) -> DeliveryPolicy {
        DeliveryPolicy {
            // The bridge closes the stream after ten seconds without data
            keepalive: Duration::from_secs(5),
            // Starting is the slow call: the area's start, then the handshake
            call_timeout: Duration::from_secs(40),
            // A release is close_notify, then the area's stop
            release_timeout: Duration::from_secs(4),
            ..DeliveryPolicy::default()
        }
    }

    fn element_output(&self) -> Option<&dyn ElementOutput> {
        Some(self)
    }
}
