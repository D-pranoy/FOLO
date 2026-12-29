//! Source invites (docs/specs/pairing-and-connect.md#source-invite): the
//! `folo://join` code, the proof of its secret, and the invites a controller
//! has issued. A secret is as good as a password: it is wiped from memory when
//! dropped, `Debug` doesn't show it, and errors never repeat the code.

use std::fmt::Write as _;
use std::net::Ipv6Addr;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_identity::node_id;
use hmac::{Hmac, Mac as _};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use sha2::Sha256;
use zeroize::Zeroizing;

/// The longest code (`Invite.code` in specs/schema/api.json).
pub const MAX_CODE: usize = 2048;
/// The longest controller name, in characters.
pub const MAX_NAME: usize = 64;
/// How many usable invites a controller keeps at once (ADR-0040 D3).
pub const MAX_INVITES: usize = 64;
const PREFIX: &str = "folo://join?";
const SECRET_BYTES: usize = 16;

/// An invite's 128-bit secret.
#[derive(Clone)]
pub struct Secret(Zeroizing<[u8; SECRET_BYTES]>);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl Secret {
    fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = Zeroizing::new([0; SECRET_BYTES]);
        getrandom::fill(bytes.as_mut_slice())?;
        Ok(Self(bytes))
    }

    fn mac(&self, handshake_hash: &[u8; 32]) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.0.as_slice())
            .expect("HMAC takes a key of any length");
        mac.update(handshake_hash);
        mac
    }

    /// `HMAC-SHA256(secret, handshake_hash)`, base64url: what the source sends.
    #[must_use]
    pub fn proof(&self, handshake_hash: &[u8; 32]) -> String {
        URL_SAFE_NO_PAD.encode(self.mac(handshake_hash).finalize().into_bytes())
    }

    /// Whether `proof` is this secret's, compared in constant time.
    fn proves(&self, proof: &[u8], handshake_hash: &[u8; 32]) -> bool {
        self.mac(handshake_hash).verify_slice(proof).is_ok()
    }
}

/// Why a code isn't an invite. The code itself is never repeated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteError {
    /// Not a `folo://join` link, or longer than [`MAX_CODE`].
    NotAnInvite,
    /// An invite of another version.
    Version,
    /// A field that is missing, given twice or malformed.
    Field(&'static str),
    /// The controller id isn't the public key's.
    KeyMismatch,
}

impl std::fmt::Display for InviteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAnInvite => f.write_str("the code isn't a folo://join link"),
            Self::Version => f.write_str("the invite is for another version of FOLO"),
            Self::Field(name) => write!(f, "the invite's field {name} is missing or malformed"),
            Self::KeyMismatch => f.write_str("the invite's controller id doesn't fit its key"),
        }
    }
}

impl std::error::Error for InviteError {}

/// What an invite's code holds.
#[derive(Debug, Clone)]
pub struct Invite {
    /// The controller's static public key, which the source pins.
    pub public_key: [u8; 32],
    /// `host:port`, in the order to try them.
    pub addresses: Vec<String>,
    pub secret: Secret,
    /// Unix seconds, by the controller's clock.
    pub expires: u64,
    /// The controller's name.
    pub name: String,
}

impl Invite {
    /// The controller's node id, from its key.
    #[must_use]
    pub fn controller_id(&self) -> String {
        node_id(&self.public_key)
    }

    /// The code, holding as many of the addresses as fit in [`MAX_CODE`].
    #[must_use]
    pub fn code(&self) -> Zeroizing<String> {
        let name: String = self.name.chars().take(MAX_NAME).collect();
        let mut addresses = self.addresses.as_slice();
        loop {
            let mut code = Zeroizing::new(String::with_capacity(MAX_CODE));
            let _ = write!(
                code,
                "{PREFIX}v=1&c={}&pk={}&a={}&s={}&e={}&n={}",
                self.controller_id(),
                URL_SAFE_NO_PAD.encode(self.public_key),
                addresses.join(","),
                Zeroizing::new(URL_SAFE_NO_PAD.encode(self.secret.0.as_slice())).as_str(),
                self.expires,
                utf8_percent_encode(&name, NON_ALPHANUMERIC),
            );
            match addresses.split_last() {
                Some((_, fewer)) if code.len() > MAX_CODE => addresses = fewer,
                _ => return code,
            }
        }
    }

    /// Reads a code, as scanned or pasted. Unknown fields are ignored.
    ///
    /// # Errors
    ///
    /// [`InviteError`], for anything but a complete, consistent invite.
    pub fn parse(code: &str) -> Result<Self, InviteError> {
        let code = code.trim();
        if code.len() > MAX_CODE {
            return Err(InviteError::NotAnInvite);
        }
        let query = code.strip_prefix(PREFIX).ok_or(InviteError::NotAnInvite)?;
        if field(query, "v")?.as_str() != "1" {
            return Err(InviteError::Version);
        }
        let public_key: [u8; 32] = decoded(query, "pk")?;
        if *field(query, "c")? != node_id(&public_key) {
            return Err(InviteError::KeyMismatch);
        }
        let addresses: Vec<String> = field(query, "a")?.split(',').map(str::to_owned).collect();
        if !addresses.iter().all(|a| is_address(a)) {
            return Err(InviteError::Field("a"));
        }
        let expires = field(query, "e")?
            .parse()
            .map_err(|_| InviteError::Field("e"))?;
        let name = field(query, "n")?;
        if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(InviteError::Field("n"));
        }
        Ok(Self {
            public_key,
            addresses,
            secret: Secret(Zeroizing::new(decoded(query, "s")?)),
            expires,
            name: name.as_str().to_owned(),
        })
    }
}

/// A field's value, decoded; it must be there exactly once.
fn field(query: &str, name: &'static str) -> Result<Zeroizing<String>, InviteError> {
    let mut values = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(key, _)| *key == name)
        .map(|(_, value)| value);
    let (Some(value), None) = (values.next(), values.next()) else {
        return Err(InviteError::Field(name));
    };
    percent_decode_str(value)
        .decode_utf8()
        .map(|text| Zeroizing::new(text.into_owned()))
        .map_err(|_| InviteError::Field(name))
}

/// A base64url field of exactly `N` bytes.
fn decoded<const N: usize>(query: &str, name: &'static str) -> Result<[u8; N], InviteError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(field(query, name)?.as_bytes())
        .map(Zeroizing::new)
        .map_err(|_| InviteError::Field(name))?;
    bytes
        .as_slice()
        .try_into()
        .map_err(|_| InviteError::Field(name))
}

/// `host:port` for a host name or address, which gets brackets when it is
/// IPv6; `None` for anything that can't be one.
#[must_use]
pub fn address(host: &str, port: u16) -> Option<String> {
    let address = if host.parse::<Ipv6Addr>().is_ok() {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    is_address(&address).then_some(address)
}

/// Whether `text` is `host:port` and nothing more, so it can go in a URL.
#[must_use]
pub fn is_address(text: &str) -> bool {
    let Some((host, port)) = text.rsplit_once(':') else {
        return false;
    };
    let port_ok =
        port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p > 0);
    let host_ok = if let Some(v6) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        v6.parse::<Ipv6Addr>().is_ok()
    } else {
        (1..=253).contains(&host.len())
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    };
    port_ok && host_ok
}

/// An invite the controller issued.
struct Issued {
    id: String,
    secret: Secret,
    uses: u32,
    /// Both clocks count: setting the computer's clock back doesn't revive an
    /// invite, nor does a suspend that the monotonic clock doesn't count.
    deadline: Instant,
    expires: u64,
}

impl Issued {
    fn live(&self, now: Instant, unix: u64) -> bool {
        now < self.deadline && unix < self.expires
    }
}

/// A new invite, for its code.
#[derive(Debug)]
pub struct NewInvite {
    pub id: String,
    pub secret: Secret,
    pub expires: u64,
}

/// An invite that can still be used, without its secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outstanding {
    pub id: String,
    /// How many more sources may use it.
    pub uses: u32,
    /// Unix seconds.
    pub expires: u64,
}

/// Why no invite was issued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueError {
    /// [`MAX_INVITES`] can be used still.
    Full,
    /// The operating system's random source failed.
    Random,
}

/// One use of an invite, taken by [`Invites::redeem`].
#[derive(Debug, PartialEq, Eq)]
pub struct Redeemed {
    id: String,
}

/// The invites a controller has issued, in memory only: a restart ends them
/// (ADR-0040 D3).
#[derive(Default)]
pub struct Invites(Mutex<Vec<Issued>>);

impl Invites {
    fn lock(&self) -> MutexGuard<'_, Vec<Issued>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Issues an invite for `uses` sources, valid for `ttl` from `now`, which
    /// is `unix` by the computer's clock.
    ///
    /// # Errors
    ///
    /// [`IssueError`].
    pub fn issue(
        &self,
        uses: u32,
        ttl: Duration,
        now: Instant,
        unix: u64,
    ) -> Result<NewInvite, IssueError> {
        let secret = Secret::generate().map_err(|_| IssueError::Random)?;
        let mut id = [0; 8];
        getrandom::fill(&mut id).map_err(|_| IssueError::Random)?;
        let id = URL_SAFE_NO_PAD.encode(id);
        let expires = unix + ttl.as_secs();
        let mut issued = self.lock();
        issued.retain(|i| i.live(now, unix));
        if issued.iter().filter(|i| i.uses > 0).count() >= MAX_INVITES {
            return Err(IssueError::Full);
        }
        issued.push(Issued {
            id: id.clone(),
            secret: secret.clone(),
            uses,
            deadline: now + ttl,
            expires,
        });
        Ok(NewInvite {
            id,
            secret,
            expires,
        })
    }

    /// Takes one use of the invite whose secret made `proof` for the handshake
    /// with `handshake_hash`; `None` when no usable invite did. Checking and
    /// taking are one step, so two sources can't both take the last use.
    #[must_use]
    pub fn redeem(
        &self,
        proof: &str,
        handshake_hash: &[u8; 32],
        now: Instant,
        unix: u64,
    ) -> Option<Redeemed> {
        let proof = URL_SAFE_NO_PAD.decode(proof).ok()?;
        let mut issued = self.lock();
        issued.retain(|i| i.live(now, unix));
        let invite = issued
            .iter_mut()
            .filter(|i| i.uses > 0)
            .find(|i| i.secret.proves(&proof, handshake_hash))?;
        invite.uses -= 1;
        Some(Redeemed {
            id: invite.id.clone(),
        })
    }

    /// The invites that can still be used, oldest first.
    #[must_use]
    pub fn outstanding(&self, now: Instant, unix: u64) -> Vec<Outstanding> {
        let mut issued = self.lock();
        issued.retain(|i| i.live(now, unix));
        let usable = issued.iter().filter(|i| i.uses > 0);
        usable
            .map(|i| Outstanding {
                id: i.id.clone(),
                uses: i.uses,
                expires: i.expires,
            })
            .collect()
    }

    /// Ends an invite for good; false when none that can be used has this id.
    /// A use taken already can't be given back to it.
    pub fn cancel(&self, id: &str, now: Instant, unix: u64) -> bool {
        let mut issued = self.lock();
        issued.retain(|i| i.live(now, unix));
        let Some(at) = issued.iter().position(|i| i.id == id) else {
            return false;
        };
        issued.remove(at).uses > 0
    }

    /// Gives a use back, when the source couldn't be paired after all.
    pub fn give_back(&self, redeemed: &Redeemed) {
        if let Some(invite) = self.lock().iter_mut().find(|i| i.id == redeemed.id) {
            invite.uses += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use folo_identity::Identity;

    use super::*;

    const TTL: Duration = Duration::from_secs(600);
    const UNIX: u64 = 1_800_000_000;

    fn invite() -> Invite {
        Invite {
            public_key: *Identity::generate().unwrap().public_key_bytes(),
            addresses: vec!["192.168.1.5:8777".into(), "[fd00::5]:8777".into()],
            secret: Secret(Zeroizing::new([0xAB; 16])),
            expires: UNIX,
            name: "Wohnzimmer & Küche".into(),
        }
    }

    #[test]
    fn codes_have_the_specified_form_and_read_back() {
        let invite = invite();
        let code = invite.code();
        let expected = format!(
            "folo://join?v=1&c={}&pk={}&a=192.168.1.5:8777,[fd00::5]:8777&s=q6urq6urq6urq6urq6urqw&e=1800000000&n=Wohnzimmer%20%26%20K%C3%BCche",
            invite.controller_id(),
            URL_SAFE_NO_PAD.encode(invite.public_key),
        );
        assert_eq!(code.as_str(), expected);
        let read = Invite::parse(&format!(" {}\n", code.as_str())).unwrap();
        assert_eq!(read.public_key, invite.public_key);
        assert_eq!(read.addresses, invite.addresses);
        assert_eq!(*read.secret.0, *invite.secret.0);
        assert_eq!((read.expires, read.name), (invite.expires, invite.name));
    }

    #[test]
    fn bad_codes_are_refused_without_repeating_them() {
        let good = invite().code().as_str().to_owned();
        let other_id = node_id(&[1; 32]);
        let id = invite_id(&good);
        let bad = [
            (String::new(), InviteError::NotAnInvite),
            ("https://example.org".into(), InviteError::NotAnInvite),
            (
                format!("{good}{}", "x".repeat(MAX_CODE)),
                InviteError::NotAnInvite,
            ),
            (good.replace("v=1", "v=2"), InviteError::Version),
            (good.replace(&id, &other_id), InviteError::KeyMismatch),
            (good.replace("&s=", "&x="), InviteError::Field("s")),
            (good.replace("&s=q6ur", "&s="), InviteError::Field("s")),
            (
                format!("{good}&s=q6urq6urq6urq6urq6urqw"),
                InviteError::Field("s"),
            ),
            (good.replace(":8777,", "/evil,"), InviteError::Field("a")),
            (good.replace("e=18", "e=x18"), InviteError::Field("e")),
            (good.replace("n=", "n=%0A"), InviteError::Field("n")),
            (good.replace("n=", "n=%FF"), InviteError::Field("n")),
        ];
        for (code, error) in bad {
            assert_eq!(Invite::parse(&code).err(), Some(error), "{code}");
            assert!(!error.to_string().contains("q6ur"));
        }
        // The key's bytes may be any, but not the secret's sixteen in a row
        let shown = format!("{:?}", Invite::parse(&good).unwrap());
        assert!(shown.contains("secret: Secret(..)"));
        assert!(!shown.contains("171, 171, 171"));
        assert!(Invite::parse(&format!("{good}&later=1")).is_ok());
    }

    fn invite_id(code: &str) -> String {
        Invite::parse(code).unwrap().controller_id()
    }

    #[test]
    fn a_long_list_of_addresses_is_cut_to_fit() {
        let mut long = invite();
        long.addresses = (0..32)
            .map(|i| format!("{}{i}:8777", "a".repeat(200)))
            .collect();
        let code = long.code();
        assert!(code.len() <= MAX_CODE);
        let kept = Invite::parse(&code).unwrap().addresses;
        assert!(!kept.is_empty() && kept[..] == long.addresses[..kept.len()]);
    }

    #[test]
    fn addresses_are_a_host_and_a_port_only() {
        assert_eq!(address("tv.local", 8777).unwrap(), "tv.local:8777");
        assert_eq!(address("fd00::1", 1).unwrap(), "[fd00::1]:1");
        for bad in ["", "a b", "a/b", "user@host", "a,b", "a&b", "[::1"] {
            assert_eq!(address(bad, 8777), None, "{bad}");
        }
        for bad in [
            "host",
            "host:",
            "host:0",
            "host:+1",
            "host:65536",
            "::1:8777",
        ] {
            assert!(!is_address(bad), "{bad}");
        }
    }

    #[test]
    fn the_proof_is_hmac_sha256_over_the_hash() {
        // python: hmac.new(bytes([0xAB]) * 16, bytes(range(32)), 'sha256')
        let hash: [u8; 32] = std::array::from_fn(|i| u8::try_from(i).unwrap());
        assert_eq!(invite().secret.proof(&hash), KNOWN_PROOF);
    }

    const KNOWN_PROOF: &str = "YTeRlZDIUOMZqMjT-Xw5bHsxE1SEGdulpud27l-aU5A";

    #[test]
    fn an_invite_works_once_and_only_for_its_handshake() {
        let (invites, now) = (Invites::default(), Instant::now());
        let new = invites.issue(1, TTL, now, UNIX).unwrap();
        assert_eq!(new.expires, UNIX + 600);
        let (hash, other) = ([1; 32], [2; 32]);
        let proof = new.secret.proof(&hash);
        assert_eq!(
            invites.redeem(&proof, &other, now, UNIX),
            None,
            "another handshake"
        );
        for (what, wrong) in [
            ("empty", ""),
            ("short", "AAAA"),
            ("not base64", "not base64!"),
            ("cut", &proof[..42]),
        ] {
            let redeemed = invites.redeem(wrong, &hash, now, UNIX);
            assert_eq!(redeemed, None, "{what}");
        }
        assert!(invites.redeem(&proof, &hash, now, UNIX).is_some());
        assert_eq!(invites.redeem(&proof, &hash, now, UNIX), None, "used");
        let again = new.secret.proof(&other);
        assert_eq!(invites.redeem(&again, &other, now, UNIX), None, "used");
    }

    #[test]
    fn a_handover_invite_works_as_often_as_it_says() {
        let (invites, now, hash) = (Invites::default(), Instant::now(), [1; 32]);
        let proof = invites
            .issue(2, TTL, now, UNIX)
            .unwrap()
            .secret
            .proof(&hash);
        assert!(invites.redeem(&proof, &hash, now, UNIX).is_some());
        let second = invites.redeem(&proof, &hash, now, UNIX).unwrap();
        assert_eq!(invites.redeem(&proof, &hash, now, UNIX), None);
        invites.give_back(&second);
        assert!(invites.redeem(&proof, &hash, now, UNIX).is_some());
        assert_eq!(invites.redeem(&proof, &hash, now, UNIX), None);
    }

    #[test]
    fn a_cancelled_invite_is_gone_and_the_others_stay() {
        let (invites, now, hash) = (Invites::default(), Instant::now(), [1; 32]);
        let first = invites.issue(2, TTL, now, UNIX).unwrap();
        let second = invites.issue(1, TTL, now, UNIX).unwrap();
        let proof = first.secret.proof(&hash);
        let taken = invites.redeem(&proof, &hash, now, UNIX).unwrap();
        let left = invites.outstanding(now, UNIX);
        let left: Vec<_> = left.iter().map(|i| (i.id.as_str(), i.uses)).collect();
        assert_eq!(left, [(first.id.as_str(), 1), (second.id.as_str(), 1)]);

        assert!(invites.cancel(&first.id, now, UNIX));
        assert!(!invites.cancel(&first.id, now, UNIX));
        assert_eq!(invites.redeem(&proof, &hash, now, UNIX), None);
        invites.give_back(&taken);
        assert_eq!(invites.redeem(&proof, &hash, now, UNIX), None);
        assert_eq!(invites.outstanding(now, UNIX).len(), 1);
        assert!(invites.outstanding(now + TTL, UNIX).is_empty(), "expired");
    }

    #[test]
    fn invites_expire_by_either_clock() {
        let (invites, now, hash) = (Invites::default(), Instant::now(), [1; 32]);
        let proof = invites
            .issue(1, TTL, now, UNIX)
            .unwrap()
            .secret
            .proof(&hash);
        assert_eq!(invites.redeem(&proof, &hash, now + TTL, UNIX), None);
        let proof = invites
            .issue(1, TTL, now, UNIX)
            .unwrap()
            .secret
            .proof(&hash);
        assert_eq!(invites.redeem(&proof, &hash, now, UNIX + 600), None);
        let proof = invites
            .issue(1, TTL, now, UNIX)
            .unwrap()
            .secret
            .proof(&hash);
        let last = now + TTL.checked_sub(Duration::from_millis(1)).unwrap();
        assert!(invites.redeem(&proof, &hash, last, UNIX + 599).is_some());
    }

    #[test]
    fn a_controller_keeps_a_limited_number_of_invites() {
        let (invites, now) = (Invites::default(), Instant::now());
        for _ in 0..MAX_INVITES {
            invites.issue(1, TTL, now, UNIX).unwrap();
        }
        assert_eq!(
            invites.issue(1, TTL, now, UNIX).err(),
            Some(IssueError::Full)
        );
        assert!(
            invites.issue(1, TTL, now + TTL, UNIX + 600).is_ok(),
            "expired ones go"
        );
    }
}
