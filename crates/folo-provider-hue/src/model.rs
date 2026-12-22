//! What the bridge has, read from its CLIP v2 resources, and how that becomes targets
//! (`docs/integrations/hue.md`, FOLO provider design).
//!
//! Each light that can stream has an entertainment service, and that service's id is the
//! light's target id: it stays the same in whichever area the light is streamed. A light with one
//! segment is a **point** target; a gradient light has several and is a **line** target with one
//! element per segment. An entertainment configuration (an *area*) has numbered channels, each
//! belonging to one light and segment; everything is mapped by `channel_id`, never by position
//! in a list.

use std::collections::BTreeSet;

use folo_protocol::generated::{
    Address, CapabilityDescriptor, CapabilityDescriptorAddressing, CapabilityDescriptorColorModel,
    CapabilityDescriptorDelivery, CapabilityLimits, TargetKind,
};
use folo_provider::DescribedTarget;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::encoder::MAX_CHANNELS;

/// What a target of this provider streams at: the rate FOLO sends (`docs/integrations/hue.md`).
/// The bridge itself drives its lights at about half of it.
pub const MAX_RATE_HZ: f64 = 50.0;

/// The name of the area FOLO manages on a bridge (`docs/integrations/hue.md`, managed
/// entertainment configurations).
pub const MANAGED_AREA_NAME: &str = "FOLO";

/// Whether this is the managed area's name, which no other area is given.
#[must_use]
pub fn is_managed_name(name: &str) -> bool {
    name.trim() == MANAGED_AREA_NAME
}

/// A position as Hue has it: x right, y front, z up, each in [-1, 1].
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Position {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub z: f64,
}

/// Where a light is in an area: one position, or two for a gradient light.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ServiceLocation {
    #[serde(default)]
    pub service: Reference,
    #[serde(default)]
    pub positions: Vec<Position>,
    #[serde(default)]
    pub equalization_factor: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Locations {
    #[serde(default)]
    pub service_locations: Vec<ServiceLocation>,
}

/// A reference to another resource.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
pub struct Reference {
    #[serde(default)]
    pub rid: String,
    #[serde(default)]
    pub rtype: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Metadata {
    #[serde(default)]
    pub name: String,
}

/// One channel's member: a light's entertainment service and which of its segments.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Member {
    #[serde(default)]
    pub service: Reference,
    #[serde(default)]
    pub index: u32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Channel {
    pub channel_id: u8,
    #[serde(default)]
    pub position: Option<Position>,
    #[serde(default)]
    pub members: Vec<Member>,
}

/// An entertainment configuration.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct EntertainmentConfiguration {
    pub id: String,
    #[serde(default)]
    pub metadata: Metadata,
    #[serde(default)]
    pub configuration_type: String,
    /// `active` while a stream runs.
    #[serde(default)]
    pub status: String,
    /// Who streams: the application id of the app that started it.
    #[serde(default)]
    pub active_streamer: Option<Reference>,
    #[serde(default)]
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub locations: Locations,
}

impl EntertainmentConfiguration {
    /// Whether a stream runs on it.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.status == "active"
    }

    /// Whether the stream that runs on it belongs to another application than `application_id`.
    /// A stream whose owner the bridge doesn't name counts as another's.
    #[must_use]
    pub fn streamed_by_other(&self, application_id: &str) -> bool {
        self.is_active()
            && self
                .active_streamer
                .as_ref()
                .is_none_or(|s| !s.rid.eq_ignore_ascii_case(application_id))
    }

    /// The channel ids, ascending.
    #[must_use]
    pub fn channel_ids(&self) -> Vec<u8> {
        let mut ids: Vec<u8> = self.channels.iter().map(|c| c.channel_id).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Whether it is the area FOLO manages: the one it created (`remembered`), still under
    /// FOLO's name. A person who renames it has taken it over.
    #[must_use]
    pub fn is_managed_by(&self, remembered: Option<&str>) -> bool {
        remembered == Some(self.id.as_str()) && self.metadata.name == MANAGED_AREA_NAME
    }

    /// The entertainment services of its lights.
    #[must_use]
    pub fn services(&self) -> BTreeSet<&str> {
        self.channels
            .iter()
            .filter_map(|c| c.members.first())
            .map(|m| m.service.rid.as_str())
            .chain(
                self.locations
                    .service_locations
                    .iter()
                    .map(|l| l.service.rid.as_str()),
            )
            .collect()
    }
}

/// An entertainment service: the part of a device that takes streamed colours.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct EntertainmentService {
    pub id: String,
    #[serde(default)]
    pub owner: Reference,
    /// `false` for a service that only relays (the bridge's own).
    #[serde(default)]
    pub renderer: Option<bool>,
    #[serde(default)]
    pub segments: Option<Segments>,
}

/// How a light is split into segments: one per channel it takes.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Segments {
    #[serde(default)]
    pub segments: Vec<Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Light {
    pub id: String,
    #[serde(default)]
    pub owner: Reference,
    #[serde(default)]
    pub metadata: Metadata,
    /// Present on gradient lights.
    #[serde(default)]
    pub gradient: Option<Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Device {
    pub id: String,
    #[serde(default)]
    pub metadata: Metadata,
}

/// Everything `describe` reads from a bridge.
#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub configurations: Vec<EntertainmentConfiguration>,
    pub services: Vec<EntertainmentService>,
    pub lights: Vec<Light>,
    pub devices: Vec<Device>,
}

fn parse_all<T: for<'de> Deserialize<'de>>(values: Vec<Value>) -> Vec<T> {
    // A resource this code can't read is left out; the others are still of use
    values
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect()
}

impl Inventory {
    /// From the `data` lists of the four resources.
    #[must_use]
    pub fn from_resources(
        configurations: Vec<Value>,
        services: Vec<Value>,
        lights: Vec<Value>,
        devices: Vec<Value>,
    ) -> Self {
        Self {
            configurations: parse_all(configurations),
            services: parse_all(services),
            lights: parse_all(lights),
            devices: parse_all(devices),
        }
    }

    /// The name of the light behind an entertainment service: the light's own name, else its
    /// device's, else the service id.
    pub(crate) fn name_of(&self, service: &str) -> String {
        let owner = self
            .services
            .iter()
            .find(|s| s.id == service)
            .map(|s| s.owner.rid.as_str());
        let from_light = owner.and_then(|owner| {
            self.lights
                .iter()
                .find(|l| l.owner.rid == owner)
                .map(|l| l.metadata.name.as_str())
        });
        let from_device = owner.and_then(|owner| {
            self.devices
                .iter()
                .find(|d| d.id == owner)
                .map(|d| d.metadata.name.as_str())
        });
        [from_light, from_device]
            .into_iter()
            .flatten()
            .find(|n| !n.is_empty())
            .map_or_else(|| service.to_owned(), str::to_owned)
    }

    /// How many segments (channels) a light takes: what its service says, else the most it has in
    /// any area, else one.
    fn segments_of(&self, service: &EntertainmentService) -> usize {
        let told = service.segments.as_ref().map_or(0, |s| s.segments.len());
        let seen = self
            .configurations
            .iter()
            .map(|a| {
                a.channels
                    .iter()
                    .filter(|c| {
                        c.members
                            .first()
                            .is_some_and(|m| m.service.rid == service.id)
                    })
                    .count()
            })
            .max()
            .unwrap_or(0);
        if told > 0 { told } else { seen }.clamp(1, MAX_CHANNELS)
    }

    /// The targets: one per light that can stream, by service id. Their channel addresses number
    /// the bridge's segments in that order, so two lights never share one.
    #[must_use]
    pub fn targets(&self) -> Vec<HueTarget> {
        let mut services: Vec<&EntertainmentService> = self
            .services
            .iter()
            .filter(|s| s.renderer != Some(false))
            .collect();
        services.sort_by(|a, b| a.id.cmp(&b.id));
        let mut next = 0usize;
        services
            .into_iter()
            .map(|service| {
                let count = self.segments_of(service);
                let channels = (next..next + count)
                    .map(|c| u8::try_from(c).unwrap_or(u8::MAX))
                    .collect();
                next += count;
                HueTarget {
                    id: service.id.clone(),
                    light: self
                        .lights
                        .iter()
                        .find(|l| !l.owner.rid.is_empty() && l.owner.rid == service.owner.rid)
                        .map(|l| l.id.clone()),
                    name: self.name_of(&service.id),
                    channels,
                }
            })
            .collect()
    }
}

/// A light (or a gradient light).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HueTarget {
    /// The light's entertainment service.
    pub id: String,
    /// Its `light` resource, when the bridge has one for it.
    pub light: Option<String>,
    pub name: String,
    /// Its channel address, one per element (see [`Inventory::targets`]).
    pub channels: Vec<u8>,
}

impl HueTarget {
    /// A point for one channel, a line for several.
    #[must_use]
    pub fn kind(&self) -> TargetKind {
        if self.channels.len() > 1 {
            TargetKind::Line
        } else {
            TargetKind::Point
        }
    }

    /// What `describe` reports.
    #[must_use]
    pub fn described(&self) -> DescribedTarget {
        let elements = self.channels.len().clamp(1, MAX_CHANNELS);
        let capabilities = CapabilityDescriptor {
            addressing: if self.channels.len() > 1 {
                CapabilityDescriptorAddressing::Zoned
            } else {
                CapabilityDescriptorAddressing::Single
            },
            color_model: CapabilityDescriptorColorModel::Rgb,
            delivery: CapabilityDescriptorDelivery::Streaming,
            limits: CapabilityLimits {
                max_rate_hz: MAX_RATE_HZ,
                ..CapabilityLimits::default()
            },
        };
        DescribedTarget {
            id: self.id.clone(),
            name: self.name.clone(),
            kind: self.kind(),
            address: Address {
                channels: self.channels.clone(),
                count: std::num::NonZeroU64::new(elements as u64)
                    .unwrap_or(std::num::NonZeroU64::MIN),
                start: 0,
            },
            elements: u32::try_from(elements).unwrap_or(1),
            capabilities,
            layouts: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn inventory() -> Inventory {
        let configuration = json!({
            "id": "area-1", "metadata": {"name": "TV"}, "configuration_type": "screen",
            "status": "inactive",
            // Channels deliberately out of order: the mapping is by channel id and member index
            "channels": [
                {"channel_id": 3, "members": [{"service": {"rid": "svc-strip", "rtype": "entertainment"}, "index": 2}]},
                {"channel_id": 0, "members": [{"service": {"rid": "svc-lamp", "rtype": "entertainment"}, "index": 0}]},
                {"channel_id": 2, "members": [{"service": {"rid": "svc-strip", "rtype": "entertainment"}, "index": 0}]},
                {"channel_id": 1, "members": [{"service": {"rid": "svc-strip", "rtype": "entertainment"}, "index": 1}]},
                {"channel_id": 4, "members": []},
            ],
        });
        Inventory::from_resources(
            vec![configuration],
            vec![
                json!({"id": "svc-lamp", "owner": {"rid": "dev-lamp", "rtype": "device"}}),
                json!({"id": "svc-strip", "owner": {"rid": "dev-strip", "rtype": "device"}}),
            ],
            vec![
                json!({"id": "light-lamp", "owner": {"rid": "dev-lamp"}, "metadata": {"name": "Desk lamp"}}),
            ],
            vec![
                json!({"id": "dev-lamp", "metadata": {"name": "Hue go"}}),
                json!({"id": "dev-strip", "metadata": {"name": "Gradient strip"}}),
            ],
        )
    }

    #[test]
    fn single_segment_lights_are_points_and_gradients_are_lines_with_addresses_apart() {
        let targets = inventory().targets();
        assert_eq!(targets.len(), 2);
        let lamp = &targets[0];
        assert_eq!(
            (lamp.id.as_str(), lamp.name.as_str()),
            ("svc-lamp", "Desk lamp")
        );
        assert_eq!(lamp.channels, vec![0]);
        assert_eq!(lamp.kind(), TargetKind::Point);
        let strip = &targets[1];
        assert_eq!(strip.name, "Gradient strip");
        assert_eq!(strip.channels, vec![1, 2, 3]);
        assert_eq!(strip.kind(), TargetKind::Line);
    }

    #[test]
    fn described_targets_carry_channels_and_streaming_capabilities() {
        let described = inventory().targets()[0].described();
        assert_eq!(
            described.address.channels.len(),
            described.elements as usize
        );
        assert_eq!(
            described.capabilities.delivery,
            CapabilityDescriptorDelivery::Streaming
        );
        assert_eq!(
            described.capabilities.color_model,
            CapabilityDescriptorColorModel::Rgb
        );
        assert!((described.capabilities.limits.max_rate_hz - MAX_RATE_HZ).abs() < f64::EPSILON);
    }

    #[test]
    fn ownership_compares_the_streamer_with_our_application_id() {
        let mut configuration = inventory().configurations[0].clone();
        assert!(!configuration.streamed_by_other("mine"));
        configuration.status = "active".into();
        assert!(
            configuration.streamed_by_other("mine"),
            "an unnamed owner is another's"
        );
        configuration.active_streamer = Some(Reference {
            rid: "MINE".into(),
            rtype: "auth_v1".into(),
        });
        assert!(!configuration.streamed_by_other("mine"));
        configuration.active_streamer = Some(Reference {
            rid: "theirs".into(),
            rtype: "auth_v1".into(),
        });
        assert!(configuration.streamed_by_other("mine"));
    }

    #[test]
    fn channel_ids_are_sorted_and_unique() {
        assert_eq!(
            inventory().configurations[0].channel_ids(),
            vec![0, 1, 2, 3, 4]
        );
    }
}
