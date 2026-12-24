//! Join requests (ADR-0045): the values both sides make their 6-digit code
//! from, and how many attempts a controller allows. Each side fixes its nonce
//! before it learns the other's, so nobody in between can choose the code.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use blake2::{Blake2s256, Digest as _};

/// How long a request may wait for both people, from the controller's nonce on.
pub const REQUEST_TTL: Duration = Duration::from_secs(600);
/// How long the source has to reveal its nonce.
pub const REVEAL_TIMEOUT: Duration = Duration::from_secs(5);
/// The controller's nonces in any [`NONCES_IN`], over all sources (ADR-0045 D4).
pub const MAX_NONCES: usize = 10;
pub const NONCES_IN: Duration = Duration::from_secs(3600);
/// Requests at once: all together, and from one address.
pub const MAX_REQUESTS: usize = 8;
pub const MAX_PER_ADDRESS: usize = 2;

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Blake2s256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

/// 32 bytes in base64url, exactly: the hashes have no length fields, so values
/// of any other length are refused (ADR-0045 D8).
#[must_use]
pub fn decode(text: &str) -> Option<[u8; 32]> {
    URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}

/// One side's 32 random bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct Nonce([u8; 32]);

impl std::fmt::Debug for Nonce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Nonce(..)")
    }
}

impl Nonce {
    /// # Errors
    ///
    /// When the operating system's random source fails.
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes)?;
        Ok(Self(bytes))
    }

    /// The nonce the other side sent; `None` unless it is 32 bytes.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        decode(text).map(Self)
    }

    /// Base64url, as it is sent.
    #[must_use]
    pub fn text(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    /// What the source sends first, which binds it to this nonce in this
    /// handshake without giving it away (D1).
    #[must_use]
    pub fn commitment(&self, handshake_hash: &[u8; 32]) -> String {
        URL_SAFE_NO_PAD.encode(self.committed(handshake_hash))
    }

    fn committed(&self, handshake_hash: &[u8; 32]) -> [u8; 32] {
        hash(&[b"folo-commit", handshake_hash, &self.0])
    }

    /// Whether this is the nonce that `commitment` was made for.
    #[must_use]
    pub fn opens(&self, commitment: &[u8; 32], handshake_hash: &[u8; 32]) -> bool {
        self.committed(handshake_hash) == *commitment
    }
}

/// The 6 digits both screens show (D2).
#[must_use]
pub fn code(handshake_hash: &[u8; 32], source: &Nonce, controller: &Nonce) -> String {
    let hash = hash(&[b"folo-verify", handshake_hash, &source.0, &controller.0]);
    // The first 8 bytes as a big-endian number
    let first = hash[..8]
        .iter()
        .fold(0, |number, byte| number << 8 | u64::from(*byte));
    format!("{:06}", first % 1_000_000)
}

/// Why a request isn't taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Full {
    /// This source has a request already, which stays (D7).
    Source,
    Address,
    Requests,
    /// [`MAX_NONCES`] were sent.
    Nonces,
}

#[derive(Default)]
struct Desk {
    /// When the latest nonces were sent, oldest first.
    nonces: VecDeque<Instant>,
    open: Vec<(u64, [u8; 32], IpAddr)>,
    next: u64,
}

/// The attempts a controller allows, in memory: a restart starts them over,
/// which nobody can do from the network.
#[derive(Clone, Default)]
pub struct Attempts(Arc<Mutex<Desk>>);

/// A request's place, free again when dropped.
pub struct Place {
    attempts: Attempts,
    number: u64,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.attempts
            .lock()
            .open
            .retain(|(n, _, _)| *n != self.number);
    }
}

impl Attempts {
    fn lock(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes a place for the source with `key`, whose nonce is sent next: it
    /// counts from here, whether or not a reveal follows (D4).
    ///
    /// # Errors
    ///
    /// [`Full`]; the attempt doesn't count then.
    pub fn take(&self, key: &[u8; 32], address: IpAddr, now: Instant) -> Result<Place, Full> {
        let address = address.to_canonical();
        let mut desk = self.lock();
        desk.forget(now);
        if desk.open.iter().any(|(_, own, _)| own == key) {
            return Err(Full::Source);
        }
        let near = desk.open.iter().filter(|(_, _, own)| *own == address);
        if near.count() >= MAX_PER_ADDRESS {
            return Err(Full::Address);
        }
        if desk.open.len() >= MAX_REQUESTS {
            return Err(Full::Requests);
        }
        if desk.nonces.len() >= MAX_NONCES {
            return Err(Full::Nonces);
        }
        desk.nonces.push_back(now);
        desk.next += 1;
        let number = desk.next;
        desk.open.push((number, *key, address));
        drop(desk);
        Ok(Place {
            attempts: self.clone(),
            number,
        })
    }

    /// How long until another nonce may be sent; `None` while one may.
    #[must_use]
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let mut desk = self.lock();
        desk.forget(now);
        let full = desk.nonces.len() >= MAX_NONCES;
        let oldest = desk.nonces.front().filter(|_| full)?;
        Some(NONCES_IN.saturating_sub(now.duration_since(*oldest)))
    }
}

impl Desk {
    fn forget(&mut self, now: Instant) {
        let old = |sent: &Instant| now.duration_since(*sent) >= NONCES_IN;
        while self.nonces.front().is_some_and(old) {
            self.nonces.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(from: u8) -> [u8; 32] {
        std::array::from_fn(|i| from + u8::try_from(i).unwrap())
    }

    /// Computed with Python's hashlib.blake2s.
    #[test]
    fn commitments_and_codes_are_the_specified_hashes() {
        let (hash, source, controller) = (bytes(0), Nonce(bytes(32)), Nonce(bytes(64)));
        assert_eq!(
            source.commitment(&hash),
            "-zoEj9ep7P6CEO3tIODuVec_NpKmIaP6X0ISkwiF60I"
        );
        assert_eq!(code(&hash, &source, &controller), "632430");
        let mut zeros = [0; 32];
        zeros[24..].copy_from_slice(&2198u64.to_be_bytes());
        assert_eq!(code(&hash, &Nonce(zeros), &controller), "000485");
    }

    #[test]
    fn only_the_nonce_opens_its_commitment_and_in_its_handshake_only() {
        let (hash, nonce) = (bytes(0), Nonce::generate().unwrap());
        let commitment = decode(&nonce.commitment(&hash)).unwrap();
        assert!(nonce.opens(&commitment, &hash));
        assert!(!nonce.opens(&commitment, &bytes(1)));
        assert!(!Nonce::generate().unwrap().opens(&commitment, &hash));
        assert_eq!(Nonce::parse(&nonce.text()), Some(nonce.clone()));
        assert_eq!(format!("{nonce:?}"), "Nonce(..)");
        // Someone in between has two handshakes, and so two codes
        let other = Nonce::generate().unwrap();
        assert_ne!(
            (code(&hash, &nonce, &other), code(&hash, &other, &nonce)),
            (
                code(&bytes(1), &nonce, &other),
                code(&bytes(1), &other, &nonce)
            )
        );
    }

    #[test]
    fn values_have_exactly_32_bytes() {
        for length in [0, 31, 33, 64] {
            let text = URL_SAFE_NO_PAD.encode(vec![7; length]);
            assert!(
                Nonce::parse(&text).is_none() && decode(&text).is_none(),
                "{length}"
            );
        }
        assert!(Nonce::parse("not base64url!").is_none());
        let padded = format!("{}=", URL_SAFE_NO_PAD.encode([7; 32]));
        assert!(Nonce::parse(&padded).is_none());
    }

    #[test]
    fn aborted_attempts_count_over_all_sources_and_addresses() {
        let (attempts, start) = (Attempts::default(), Instant::now());
        let address = |i: u8| IpAddr::from([10, 0, 0, i]);
        for i in 0..10 {
            // Dropped at once, as by someone who saw that the code doesn't fit
            let now = start + Duration::from_secs(i.into());
            drop(attempts.take(&bytes(i), address(i), now).unwrap());
        }
        let later = start + Duration::from_secs(60);
        assert_eq!(
            attempts.take(&bytes(99), address(99), later).err(),
            Some(Full::Nonces)
        );
        assert_eq!(attempts.wait(later), Some(Duration::from_mins(59)));
        // Any 60 minutes: one place comes back for each that is over
        let hour = start + NONCES_IN;
        assert_eq!(attempts.wait(hour), None);
        drop(attempts.take(&bytes(99), address(99), hour).unwrap());
        assert_eq!(
            attempts.take(&bytes(99), address(99), hour).err(),
            Some(Full::Nonces)
        );
    }

    #[test]
    fn requests_have_places_by_source_address_and_in_all() {
        let (attempts, now) = (Attempts::default(), Instant::now());
        let address = |i: u8| IpAddr::from([10, 0, 0, i]);
        let first = attempts.take(&bytes(0), address(0), now).unwrap();
        // A second request never takes the first one's place
        assert_eq!(
            attempts.take(&bytes(0), address(1), now).err(),
            Some(Full::Source)
        );
        let _second = attempts.take(&bytes(1), address(0), now).unwrap();
        let mapped = "::ffff:10.0.0.0".parse().unwrap();
        assert_eq!(
            attempts.take(&bytes(2), mapped, now).err(),
            Some(Full::Address)
        );
        let more: Vec<_> = (2..8)
            .map(|i| attempts.take(&bytes(i), address(i), now).unwrap())
            .collect();
        assert_eq!(
            attempts.take(&bytes(9), address(9), now).err(),
            Some(Full::Requests)
        );
        // What was refused didn't count: two nonces are left
        drop((first, more));
        drop(attempts.take(&bytes(0), address(0), now).unwrap());
        drop(attempts.take(&bytes(0), address(0), now).unwrap());
        assert_eq!(
            attempts.take(&bytes(0), address(0), now).err(),
            Some(Full::Nonces)
        );
    }
}
