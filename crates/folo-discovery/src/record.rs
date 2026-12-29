//! What a controller's mDNS answer says, written and read. Plain code: no
//! network. Whatever is read came from an unknown machine on the LAN.

use std::net::IpAddr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_identity::node_id;
use folo_pairing::invite::{MAX_NAME, address};
use mdns_sd::{ResolvedService, ScopedIp, ServiceInfo};
use unicode_width::UnicodeWidthChar as _;

use crate::{DiscoveryError, SERVICE_TYPE};

const DOMAIN: &str = ".local";
/// The longest DNS label.
const MAX_LABEL: usize = 63;
/// The longest API version.
const MAX_API: usize = 32;
/// The most bytes of a name: a TXT string holds 255, `name=` included.
const MAX_NAME_BYTES: usize = 250;
/// The most IP addresses kept of one controller.
pub(crate) const MAX_IPS: usize = 16;

/// What a controller advertises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advert {
    /// The controller's static public key; its id follows from it.
    pub public_key: [u8; 32],
    /// The client API's version, such as `1.5.0`.
    pub api: String,
    /// The controller's name, for people.
    pub name: String,
    /// The computer's name, with or without `.local`: the one the Host check
    /// accepts (ADR-0044 D9).
    pub host: String,
    /// The port the controller listens on.
    pub port: u16,
}

impl Advert {
    /// The mDNS records. The addresses are left to the daemon, which follows
    /// the computer's.
    pub(crate) fn service(&self) -> Result<ServiceInfo, DiscoveryError> {
        let host = local_name(&self.host).ok_or(DiscoveryError::Host)?;
        if self.port == 0 {
            return Err(DiscoveryError::Port);
        }
        if !is_api(&self.api) {
            return Err(DiscoveryError::Api);
        }
        let id = node_id(&self.public_key);
        let txt = [
            ("id", id.clone()),
            ("pk", URL_SAFE_NO_PAD.encode(self.public_key)),
            ("api", self.api.clone()),
            ("name", claimed_name(&self.name)),
        ];
        let mut service = ServiceInfo::new(
            SERVICE_TYPE,
            &id,
            &format!("{host}."),
            (),
            self.port,
            &txt[..],
        )?
        .enable_addr_auto();
        // Probing renames on a conflict. The id is unique, and the computer's
        // name is shared on purpose, with the operating system's own mDNS and
        // other nodes here: `name-2.local` would fail the Host check.
        service.set_requires_probe(false);
        Ok(service)
    }
}

/// A controller that answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    /// The key it claims. Only the source link's handshake proves it.
    pub public_key: [u8; 32],
    /// The client API's version.
    pub api: String,
    /// What it calls itself, for display only; empty when it has no name that
    /// can be shown.
    pub name: String,
    /// Its `.local` name, when that is usable.
    pub(crate) host: Option<String>,
    pub(crate) port: u16,
    pub(crate) ips: Vec<IpAddr>,
}

impl Controller {
    /// The controller's node id, from its key.
    #[must_use]
    pub fn id(&self) -> String {
        node_id(&self.public_key)
    }

    /// `host:port` in the order to try them, as in an invite (ADR-0044 D10):
    /// the computer's `.local` name, then its IPv4 and its IPv6 addresses.
    #[must_use]
    pub fn addresses(&self) -> Vec<String> {
        let mut ips = self.ips.clone();
        ips.sort_unstable();
        self.host
            .iter()
            .cloned()
            .chain(ips.iter().map(IpAddr::to_string))
            .filter_map(|host| address(&host, self.port))
            .collect()
    }

    /// Reads an answer. `None` unless it has a key with the id that belongs to
    /// it, a version, a port, and an address on the LAN (or on loopback, when
    /// that is the network browsed).
    pub(crate) fn read(answer: &ResolvedService, loopback: bool) -> Option<Self> {
        let text = |key| answer.get_property_val_str(key);
        let public_key: [u8; 32] = URL_SAFE_NO_PAD.decode(text("pk")?).ok()?.try_into().ok()?;
        let id = node_id(&public_key);
        let api = text("api")?;
        if text("id")? != id || !is_api(api) || answer.port == 0 {
            return None;
        }
        let mut ips: Vec<IpAddr> = answer
            .addresses
            .iter()
            .map(ScopedIp::to_ip_addr)
            .filter(|ip| is_reachable(ip, loopback))
            .collect();
        ips.sort_unstable();
        ips.dedup();
        ips.truncate(MAX_IPS);
        if ips.is_empty() {
            return None;
        }
        Some(Self {
            public_key,
            api: api.to_owned(),
            name: claimed_name(text("name").unwrap_or_default()),
            host: local_name(&answer.host),
            port: answer.port,
            ips,
        })
    }
}

/// `<label>.local` for a computer's name given as `<label>`, `<label>.local`
/// or `<label>.local.`; `None` for anything else.
fn local_name(host: &str) -> Option<String> {
    let host = host.strip_suffix('.').unwrap_or(host);
    let label = host
        .len()
        .checked_sub(DOMAIN.len())
        .and_then(|at| host.split_at_checked(at))
        .filter(|(_, domain)| domain.eq_ignore_ascii_case(DOMAIN))
        .map_or(host, |(label, _)| label);
    let usable = (1..=MAX_LABEL).contains(&label.len())
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    usable.then(|| format!("{label}{DOMAIN}"))
}

fn is_api(api: &str) -> bool {
    (1..=MAX_API).contains(&api.len())
        && api
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

/// How many characters without a width of their own, such as accents, may follow
/// each other. A pile of them draws over the lines around it. Few names need
/// more, and those lose the rest.
const MAX_MARKS: usize = 2;

/// Text of an unknown machine as it may be shown (ADR-0058 D4): one line with
/// single spaces, without control characters, invisible ones, marks that change
/// the direction of writing, and piles of accents.
#[must_use]
pub fn plain(text: &str) -> String {
    let mut marks = 0;
    let shown: String = text
        .chars()
        .filter(|c| !is_hidden(*c))
        .filter(|c| {
            marks = if c.width() == Some(0) { marks + 1 } else { 0 };
            marks <= MAX_MARKS
        })
        .collect();
    let words: Vec<&str> = shown.split_whitespace().collect();
    words.join(" ")
}

/// Whether a character shows nothing itself, but can change how the text around
/// it looks.
fn is_hidden(c: char) -> bool {
    // Line breaks and tabs are white space, which becomes one space
    (c.is_control() && !c.is_whitespace())
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// A name that a computer gives itself, as [`plain`] text cut to what an invite
/// and a TXT string hold. Empty when nothing is left, and for a name that looks
/// like a [`fingerprint`](folo_identity::fingerprint): beside real ones it would
/// pass for one (ADR-0058 D3).
#[must_use]
pub fn claimed_name(name: &str) -> String {
    let mut clean = String::new();
    for c in plain(name).chars().take(MAX_NAME) {
        if clean.len() + c.len_utf8() > MAX_NAME_BYTES {
            break;
        }
        clean.push(c);
    }
    // A cut can leave a space at the end
    clean.truncate(clean.trim_end().len());
    if poses_as_fingerprint(&clean) {
        clean.clear();
    }
    clean
}

/// Whether a text has the look of a fingerprint in it: four groups of four
/// letters and digits, or all 16 in one word. Whatever joins the groups counts,
/// and letters of other scripts do too, as some look alike. Four plain words of
/// four letters don't.
fn poses_as_fingerprint(text: &str) -> bool {
    let mut groups: Vec<(usize, bool)> = Vec::new();
    // Whether something else than a space follows each group
    let mut joined: Vec<bool> = Vec::new();
    let mut inside = false;
    // An accent leaves a letter the letter it was, and its group whole
    for c in text.chars().filter(|c| c.width() != Some(0)) {
        if c.is_alphanumeric() {
            if !inside {
                groups.push((0, false));
                joined.push(false);
            }
            if let Some((length, digit)) = groups.last_mut() {
                *length += 1;
                *digit |= c.is_numeric();
            }
        } else if c != ' '
            && let Some(last) = joined.last_mut()
        {
            *last = true;
        }
        inside = c.is_alphanumeric();
    }
    let in_one = groups.iter().any(|&(length, digit)| length == 16 && digit);
    let in_four = groups
        .windows(4)
        .zip(joined.windows(4))
        .any(|(four, joined)| {
            // Other letters may stand right before the first group and after the last
            let whole = four[1].0 == 4 && four[2].0 == 4 && four[0].0 >= 4 && four[3].0 >= 4;
            let exact = four.iter().all(|&(length, _)| length == 4);
            let digits = four.iter().any(|&(_, digit)| digit);
            whole && (digits || (exact && joined[..3].contains(&true)))
        });
    in_one || in_four
}

/// Whether a source may dial the address: the private ranges of RB-15 step 1.
/// IPv6 link-local addresses are left out, as they need a zone, which a URL
/// can't carry.
pub(crate) fn is_reachable(ip: &IpAddr, loopback: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || (loopback && v4.is_loopback()),
        IpAddr::V6(v6) => v6.is_unique_local() || (loopback && v6.is_loopback()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    fn advert() -> Advert {
        Advert {
            public_key: KEY,
            api: "1.5.0".into(),
            name: "Living room".into(),
            host: "tv-pc".into(),
            port: 8777,
        }
    }

    /// The answer a browser gets for `txt` and `ips`.
    fn answer(txt: &[(&str, &str)], host: &str, port: u16, ips: &str) -> ResolvedService {
        ServiceInfo::new(SERVICE_TYPE, "x", host, ips, port, txt)
            .unwrap()
            .as_resolved_service()
    }

    fn good_txt() -> [(&'static str, String); 4] {
        [
            ("id", node_id(&KEY)),
            ("pk", URL_SAFE_NO_PAD.encode(KEY)),
            ("api", "1.5.0".into()),
            ("name", "Living room".into()),
        ]
    }

    /// Reads the good answer with one TXT value replaced, or removed.
    fn read_with(key: &str, value: Option<&str>) -> Option<Controller> {
        let good = good_txt();
        let txt: Vec<(&str, &str)> = good
            .iter()
            .filter_map(|(k, v)| {
                if *k == key {
                    value.map(|v| (*k, v))
                } else {
                    Some((*k, v.as_str()))
                }
            })
            .collect();
        Controller::read(&answer(&txt, "tv-pc.local.", 8777, "192.168.1.5"), false)
    }

    fn read_ips(ips: &str, loopback: bool) -> Option<Vec<String>> {
        let good = good_txt();
        let txt: Vec<(&str, &str)> = good.iter().map(|(k, v)| (*k, v.as_str())).collect();
        Controller::read(&answer(&txt, "tv-pc.local.", 8777, ips), loopback).map(|c| c.addresses())
    }

    #[test]
    fn an_advert_has_the_documented_records() {
        let service = advert().service().unwrap();
        let id = node_id(&KEY);
        assert_eq!(service.get_fullname(), format!("{id}.{SERVICE_TYPE}"));
        assert_eq!(service.get_hostname(), "tv-pc.local.");
        assert_eq!(service.get_port(), 8777);
        assert!(service.is_addr_auto());
        assert!(!service.requires_probe());
        assert_eq!(service.get_properties().len(), 4);
        for (key, value) in good_txt() {
            assert_eq!(service.get_property_val_str(key), Some(value.as_str()));
        }
    }

    #[test]
    fn unusable_adverts_are_refused() {
        let refused = |change: fn(&mut Advert)| {
            let mut advert = advert();
            change(&mut advert);
            advert.service().err()
        };
        assert_eq!(refused(|a| a.port = 0), Some(DiscoveryError::Port));
        assert_eq!(refused(|a| a.api.clear()), Some(DiscoveryError::Api));
        assert_eq!(refused(|a| a.api = "1 5".into()), Some(DiscoveryError::Api));
        assert_eq!(refused(|a| a.host.clear()), Some(DiscoveryError::Host));
        assert_eq!(
            refused(|a| a.host = "pc.example.com".into()),
            Some(DiscoveryError::Host)
        );
    }

    #[test]
    fn the_computers_name_gets_one_local_suffix() {
        for name in ["TV-pc", "TV-pc.local", "TV-pc.local.", "TV-pc.LOCAL"] {
            assert_eq!(local_name(name).as_deref(), Some("TV-pc.local"), "{name}");
        }
        let long = "a".repeat(64);
        for name in [
            "",
            ".",
            ".local",
            "a b",
            "a/b",
            "é",
            "éééé",
            "a.b.local",
            &long,
        ] {
            assert_eq!(local_name(name), None, "{name}");
        }
    }

    #[test]
    fn names_are_cut_to_what_fits() {
        assert_eq!(claimed_name(" Living\u{7} room\n"), "Living room");
        assert_eq!(claimed_name(&"a".repeat(100)).len(), MAX_NAME);
        // 64 characters of 4 bytes are 256 bytes, too long for a TXT string
        assert_eq!(claimed_name(&"🎵".repeat(64)), "🎵".repeat(62));
        assert_eq!(claimed_name("\u{1b}"), "");
        let mut advert = advert();
        advert.name = "🎵".repeat(100);
        assert!(advert.service().is_ok());
    }

    #[test]
    fn names_cant_change_how_a_list_looks() {
        for (name, shown) in [
            ("TV\u{1b}[2J\u{1b}]0;x\u{7}", "TV[2J]0;x"),
            ("TV\r\n  2. attic\tproven", "TV 2. attic proven"),
            ("TV\u{85}\u{2028}\u{2029}x", "TV x"),
            ("T\u{200b}V\u{202e}nevorp\u{2066}", "TVnevorp"),
            ("\u{feff}\u{3164}\u{e0041}", ""),
            ("TV \u{a0}\u{3000}   room", "TV room"),
            ("Гостиная 客厅 غرفة 🎵", "Гостиная 客厅 غرفة 🎵"),
            // Two accents on a letter, and Korean written in its parts
            (
                "ê\u{301}t \u{1112}\u{1161}\u{11ab}",
                "ê\u{301}t \u{1112}\u{1161}\u{11ab}",
            ),
            ("T\u{1bca1}V\u{1d175}", "TV"),
        ] {
            assert_eq!(claimed_name(name), shown, "{name:?}");
        }
        let pile = format!("T{}V", "\u{335}\u{489}".repeat(20));
        assert_eq!(claimed_name(&pile), "T\u{335}\u{489}V");
        assert_eq!(claimed_name(&format!("{} x", "a".repeat(63))).len(), 63);
    }

    #[test]
    fn a_name_that_looks_like_a_fingerprint_isnt_one() {
        for name in [
            "k3xq-2mfa-q7tc-4pzr",
            "TV fingerprint K3XQ-2MFA-Q7TC-4PZR (proven)",
            "k3xq 2mfa q7tc 4pzr",
            "k3xq\u{2010}2mfa\u{2212}q7tc.4pzr",
            "k3xq - 2mfa - q7tc - 4pzr",
            "k3\u{200b}xq-2mfa-q7tc-4pzr",
            "TVk3xq-2mfa-q7tc-4pzrTV",
            "k3xq2mfaq7tc4pzr",
            "abcd-efgh-ijkl-mnop",
            // An accent inside a group, and on the hyphen
            "k3x\u{323}q-2mfa-q7tc-4pzr",
            "k\u{301}3xq-\u{335}2mfa-q7tc-4pzr\u{323}",
            // Cyrillic letters that look like Latin ones
            "аааа-2mfa-q7tc-4pzr",
        ] {
            assert_eq!(claimed_name(name), "", "{name:?}");
        }
        for name in [
            "Living room",
            "Cafe\u{301} Nr. 4",
            "DESKTOP-4F7K2QX",
            "Kids room next door",
            "living-room-tv",
            "studio 123456",
            "tv-2-left-side-panel",
        ] {
            assert_eq!(claimed_name(name), name);
        }
    }

    #[test]
    fn a_good_answer_is_read() {
        let found = read_with("", None).unwrap();
        assert_eq!(found.public_key, KEY);
        assert_eq!(found.id(), node_id(&KEY));
        assert_eq!(found.api, "1.5.0");
        assert_eq!(found.name, "Living room");
        assert_eq!(found.addresses(), ["tv-pc.local:8777", "192.168.1.5:8777"]);
        assert_eq!(read_with("name", None).unwrap().name, "");
    }

    #[test]
    fn answers_that_dont_fit_are_ignored() {
        for key in ["id", "pk", "api"] {
            assert_eq!(read_with(key, None), None, "without {key}");
            assert_eq!(read_with(key, Some("")), None, "empty {key}");
        }
        // Another key's id, and a key that is too short
        assert_eq!(read_with("id", Some(&node_id(&[8; 32]))), None);
        assert_eq!(read_with("pk", Some("AAAA")), None);
        assert_eq!(read_with("api", Some("1.5.0\n")), None);
        let good = good_txt();
        let txt: Vec<(&str, &str)> = good.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let portless = answer(&txt, "tv-pc.local.", 0, "192.168.1.5");
        assert_eq!(Controller::read(&portless, false), None);
    }

    #[test]
    fn only_lan_addresses_are_kept_name_first_then_ipv4() {
        assert_eq!(
            read_ips(
                "fd00::5,fe80::5,2001:db8::5,203.0.113.5,127.0.0.1,169.254.1.5,10.0.0.5",
                false
            )
            .unwrap(),
            [
                "tv-pc.local:8777",
                "10.0.0.5:8777",
                "169.254.1.5:8777",
                "[fd00::5]:8777"
            ]
        );
        assert_eq!(read_ips("203.0.113.5,127.0.0.1", false), None);
        assert!(read_ips("127.0.0.1", true).is_some());
    }

    #[test]
    fn an_odd_host_name_leaves_the_addresses() {
        let good = good_txt();
        let txt: Vec<(&str, &str)> = good.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let found =
            Controller::read(&answer(&txt, "evil.example.com.", 8777, "10.0.0.5"), false).unwrap();
        assert_eq!(found.addresses(), ["10.0.0.5:8777"]);
    }
}
