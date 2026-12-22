//! Which entertainment area FOLO created on each bridge (`docs/integrations/hue.md`, managed
//! mode). The managed area is known by its id, never by its name alone: a person may have an
//! area of the same name, and managed streaming replaces the lights of the area it takes for its
//! own. So an id that was lost costs an extra area, never a person's.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// Keeps the ids. A node's outlives the process; [`MemoryAreas`] doesn't.
pub trait AreaStore: Send + Sync {
    /// The area FOLO created on this bridge, when that is known. Bridge ids compare without case.
    fn managed(&self, bridge_id: &str) -> Option<String>;
    /// Remembers the area FOLO created on this bridge.
    fn remember(&self, bridge_id: &str, area_id: &str);
}

/// Ids kept in memory.
#[derive(Default)]
pub struct MemoryAreas {
    areas: Mutex<HashMap<String, String>>,
}

impl AreaStore for MemoryAreas {
    fn managed(&self, bridge_id: &str) -> Option<String> {
        let areas = self.areas.lock().unwrap_or_else(PoisonError::into_inner);
        areas.get(&bridge_id.to_ascii_lowercase()).cloned()
    }

    fn remember(&self, bridge_id: &str, area_id: &str) {
        let mut areas = self.areas.lock().unwrap_or_else(PoisonError::into_inner);
        areas.insert(bridge_id.to_ascii_lowercase(), area_id.to_owned());
    }
}
