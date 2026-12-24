//! The update policy (ADR-0052 D8 to D10): the channel, who approves, and the
//! time of day in which updates may start installing.

use folo_update::Channel;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::Value;

/// What happens when an update is found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// It is only shown.
    Notify,
    /// It waits for an admin.
    #[default]
    Approve,
    /// Patch releases are approved by themselves.
    Automatic,
}

/// The API's `UpdatePolicy`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Policy {
    pub channel: Channel,
    pub mode: Mode,
    pub window: Window,
}

/// The API's `MaintenanceWindow`. It may cross midnight.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Window {
    pub enabled: bool,
    pub start: Clock,
    pub end: Clock,
    /// An IANA name; empty for the controller's own time zone.
    pub time_zone: String,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            enabled: false,
            start: Clock(3 * 60),
            end: Clock(5 * 60),
            time_zone: String::new(),
        }
    }
}

/// A time of day, `HH:MM`, as minutes since midnight.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct Clock(u16);

impl TryFrom<String> for Clock {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        const BAD: &str = "a time must be HH:MM, from 00:00 to 23:59";
        let two = |part: &str| {
            let digits = part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse::<u16>().ok()).flatten()
        };
        let (hour, minute) = text.split_once(':').ok_or(BAD)?;
        match (two(hour), two(minute)) {
            (Some(hour @ 0..24), Some(minute @ 0..60)) => Ok(Self(hour * 60 + minute)),
            _ => Err(BAD),
        }
    }
}

impl From<Clock> for String {
    fn from(clock: Clock) -> Self {
        format!("{:02}:{:02}", clock.0 / 60, clock.0 % 60)
    }
}

impl Window {
    /// Whether an update may start installing at `now`; `local` is the
    /// controller's own time zone. By wall-clock time: where the clock skips
    /// the whole window, that day has none.
    #[must_use]
    pub fn open(&self, now: Timestamp, local: &TimeZone) -> bool {
        if !self.enabled {
            return true;
        }
        let zone = if self.time_zone.is_empty() {
            if local.is_unknown() {
                return false;
            }
            local.clone()
        } else if let Ok(zone) = TimeZone::get(&self.time_zone) {
            zone
        } else {
            return false;
        };
        let time = now.to_zoned_datetime(zone).time();
        let minute = u16::try_from(i32::from(time.hour()) * 60 + i32::from(time.minute()));
        let Ok(minute) = minute.map(Clock) else {
            return false;
        };
        if self.start <= self.end {
            (self.start..self.end).contains(&minute)
        } else {
            minute >= self.start || minute < self.end
        }
    }
}

impl Policy {
    /// Reads the API's body: what it leaves out gets its default.
    ///
    /// # Errors
    ///
    /// Why it isn't a policy, for a person.
    pub fn read(body: Value) -> Result<Self, String> {
        let only = |value: &Value, known: &[&str]| {
            let members = value.as_object().ok_or("it must be an object")?;
            match members.keys().find(|key| !known.contains(&key.as_str())) {
                Some(key) => Err(format!("{key:?} isn't part of the update policy")),
                None => Ok(()),
            }
        };
        only(&body, &["channel", "mode", "window"])?;
        if let Some(window) = body.get("window") {
            only(window, &["enabled", "start", "end", "time_zone"])?;
        }
        let policy: Self = serde_json::from_value(body).map_err(|why| why.to_string())?;
        let window = &policy.window;
        if window.enabled && window.start == window.end {
            return Err("the window must not start when it ends".into());
        }
        let zone = &window.time_zone;
        if zone.chars().count() > 64 || !(zone.is_empty() || TimeZone::get(zone).is_ok()) {
            return Err("this node doesn't know the window's time zone".into());
        }
        if window.enabled && zone.is_empty() && TimeZone::system().is_unknown() {
            return Err("this node can't tell its own time zone: name one for the window".into());
        }
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn window(start: &str, end: &str, time_zone: &str) -> Window {
        let clock = |text: &str| Clock::try_from(text.to_owned()).unwrap();
        Window {
            enabled: true,
            start: clock(start),
            end: clock(end),
            time_zone: time_zone.into(),
        }
    }

    fn open(window: &Window, now: &str) -> bool {
        window.open(now.parse().unwrap(), &TimeZone::UTC)
    }

    #[test]
    fn without_a_window_any_time_will_do() {
        assert!(open(&Window::default(), "2026-12-24T12:00:00Z"));
    }

    #[test]
    fn a_window_has_its_start_and_not_its_end() {
        let window = window("03:00", "05:00", "");
        for (now, is) in [
            ("2026-12-24T02:59:59Z", false),
            ("2026-12-24T03:00:00Z", true),
            ("2026-12-24T04:59:59Z", true),
            ("2026-12-24T05:00:00Z", false),
        ] {
            assert_eq!(open(&window, now), is, "{now}");
        }
    }

    #[test]
    fn a_window_may_cross_midnight() {
        let window = window("23:30", "01:00", "");
        for (now, is) in [
            ("2026-12-24T23:29:00Z", false),
            ("2026-12-24T23:30:00Z", true),
            ("2026-12-25T00:00:00Z", true),
            ("2026-12-25T00:59:00Z", true),
            ("2026-12-25T01:00:00Z", false),
            ("2026-12-25T12:00:00Z", false),
        ] {
            assert_eq!(open(&window, now), is, "{now}");
        }
        // Until midnight itself
        let evening = super::tests::window("22:00", "00:00", "");
        assert!(open(&evening, "2026-12-24T23:59:00Z"));
        assert!(!open(&evening, "2026-12-25T00:00:00Z"));
    }

    #[test]
    fn a_window_is_in_its_own_time_zone() {
        // 03:00 to 05:00 in Kolkata (+05:30) is 21:30 to 23:30 UTC the day before
        let kolkata = window("03:00", "05:00", "Asia/Kolkata");
        assert!(!open(&kolkata, "2026-12-24T21:29:00Z"));
        assert!(open(&kolkata, "2026-12-24T21:30:00Z"));
        assert!(!open(&kolkata, "2026-12-24T23:30:00Z"));
        // The controller's own, when it names none
        let own = window("03:00", "05:00", "");
        let zone = TimeZone::get("Asia/Kolkata").unwrap();
        assert!(own.open("2026-12-24T21:30:00Z".parse().unwrap(), &zone));
        // A computer that can't tell its own opens none
        assert!(!own.open(
            "2026-12-24T03:30:00Z".parse().unwrap(),
            &TimeZone::unknown()
        ));
        // A zone that has gone from the time-zone data installs nothing
        assert!(!open(
            &window("00:00", "23:59", "Nowhere/Gone"),
            "2026-12-24T12:00:00Z"
        ));
    }

    #[test]
    fn a_window_follows_the_clock_through_summer_time() {
        // New York: UTC-5 in winter, UTC-4 in summer
        let new_york = window("03:00", "05:00", "America/New_York");
        assert!(open(&new_york, "2026-01-15T08:00:00Z"));
        assert!(!open(&new_york, "2026-07-15T09:00:00Z"));
        assert!(open(&new_york, "2026-07-15T07:00:00Z"));
        // On 8 March 2026 the clock goes from 02:00 to 03:00: no 02:30 that day
        let skipped = window("02:00", "03:00", "America/New_York");
        assert!(!open(&skipped, "2026-03-08T06:59:00Z"));
        assert!(!open(&skipped, "2026-03-08T07:00:00Z"));
        // On 1 November 2026 01:30 comes twice, and both are inside
        let twice = window("01:00", "02:00", "America/New_York");
        assert!(open(&twice, "2026-11-01T05:30:00Z"));
        assert!(open(&twice, "2026-11-01T06:30:00Z"));
        assert!(!open(&twice, "2026-11-01T07:00:00Z"));
    }

    #[test]
    fn a_policy_is_read_strictly_and_has_defaults() {
        assert_eq!(Policy::read(json!({})).unwrap(), Policy::default());
        let full = json!({"channel": "beta", "mode": "automatic", "window":
            {"enabled": true, "start": "23:00", "end": "01:30", "time_zone": "Europe/Paris"}});
        let policy = Policy::read(full.clone()).unwrap();
        assert_eq!(serde_json::to_value(&policy).unwrap(), full);
        for bad in [
            json!([]),
            json!({"channel": "nightly"}),
            json!({"mode": null}),
            json!({"revision": 1}),
            json!({"window": null}),
            json!({"window": {"days": 1}}),
            json!({"window": {"start": "3:00"}}),
            json!({"window": {"start": "24:00"}}),
            json!({"window": {"start": "+3:00"}}),
            json!({"window": {"enabled": true, "start": "03:00", "end": "03:00"}}),
            json!({"window": {"time_zone": "Mars/Olympus"}}),
        ] {
            assert!(Policy::read(bad.clone()).is_err(), "{bad}");
        }
    }
}
