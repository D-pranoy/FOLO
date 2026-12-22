//! The source link's Noise layer (docs/specs/source-link.md#handshake): the
//! source is the initiator and knows the controller's static key; the
//! controller learns the source's. Both Noise messages have empty payloads:
//! the handshake payloads are the first message each way in the finished
//! channel, so the invite's proof covers the final handshake hash (ADR-0040 D1).

use snow::{Builder, HandshakeState, TransportState};

/// The protocol, as Noise names it.
pub const PROTOCOL: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
/// The longest Noise message, which is one WebSocket binary message.
pub const MAX_MESSAGE: usize = 65_535;
/// The authentication tag on every encrypted message.
const TAG: usize = 16;
/// The longest plaintext a message takes.
pub const MAX_PLAINTEXT: usize = MAX_MESSAGE - TAG;

/// Why the Noise layer refused a message. It doesn't say more: the reasons a
/// decryption can fail aren't distinguishable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseError {
    /// A handshake message that isn't for this key, or was changed on the way.
    Handshake,
    /// A message that doesn't decrypt: changed, replayed or out of order.
    Decrypt,
    /// A plaintext longer than [`MAX_PLAINTEXT`], or a channel out of nonces.
    Encrypt,
}

impl std::fmt::Display for NoiseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Handshake => "the Noise handshake failed",
            Self::Decrypt => "a message didn't decrypt",
            Self::Encrypt => "a message can't be encrypted",
        })
    }
}

impl std::error::Error for NoiseError {}

fn builder<'a>() -> Result<Builder<'a>, NoiseError> {
    let params = PROTOCOL.parse().map_err(|_| NoiseError::Handshake)?;
    Ok(Builder::new(params))
}

/// Writes a handshake message with an empty payload.
fn write_empty(state: &mut HandshakeState) -> Result<Vec<u8>, NoiseError> {
    let mut message = vec![0; 256];
    let length = state
        .write_message(&[], &mut message)
        .map_err(|_| NoiseError::Handshake)?;
    message.truncate(length);
    Ok(message)
}

/// Reads a handshake message, whose payload must be empty.
fn read_empty(state: &mut HandshakeState, message: &[u8]) -> Result<(), NoiseError> {
    let mut payload = vec![0; message.len()];
    match state.read_message(message, &mut payload) {
        Ok(0) => Ok(()),
        _ => Err(NoiseError::Handshake),
    }
}

/// The source's side, waiting for the controller's answer.
pub struct Initiator(HandshakeState);

impl Initiator {
    /// Starts a handshake with the controller whose static key is
    /// `controller`; returns the first message too.
    ///
    /// # Errors
    ///
    /// [`NoiseError::Handshake`] when the message can't be made.
    pub fn start(
        private_key: &[u8; 32],
        controller: &[u8; 32],
    ) -> Result<(Self, Vec<u8>), NoiseError> {
        let mut state = builder()?
            .local_private_key(private_key)
            .and_then(|b| b.remote_public_key(controller))
            .and_then(Builder::build_initiator)
            .map_err(|_| NoiseError::Handshake)?;
        let first = write_empty(&mut state)?;
        Ok((Self(state), first))
    }

    /// Reads the controller's answer. Only the holder of the controller's
    /// private key can have made it.
    ///
    /// # Errors
    ///
    /// [`NoiseError::Handshake`] when it isn't the controller's.
    pub fn finish(mut self, answer: &[u8]) -> Result<Channel, NoiseError> {
        read_empty(&mut self.0, answer)?;
        Channel::new(self.0)
    }
}

/// The controller's side: reads a source's first message; returns the channel
/// and the answer to send.
///
/// The first message alone can be a replay. The source has shown that it holds
/// its key once a message from it decrypts in the channel, not before.
///
/// # Errors
///
/// [`NoiseError::Handshake`] when the message isn't one for this controller.
pub fn respond(private_key: &[u8; 32], first: &[u8]) -> Result<(Channel, Vec<u8>), NoiseError> {
    let mut state = builder()?
        .local_private_key(private_key)
        .and_then(Builder::build_responder)
        .map_err(|_| NoiseError::Handshake)?;
    read_empty(&mut state, first)?;
    let answer = write_empty(&mut state)?;
    Ok((Channel::new(state)?, answer))
}

/// A finished handshake's encrypted channel.
pub struct Channel {
    transport: TransportState,
    hash: [u8; 32],
    remote: [u8; 32],
}

impl Channel {
    fn new(state: HandshakeState) -> Result<Self, NoiseError> {
        let hash = state
            .get_handshake_hash()
            .try_into()
            .map_err(|_| NoiseError::Handshake)?;
        let remote = state
            .get_remote_static()
            .and_then(|key| key.try_into().ok())
            .ok_or(NoiseError::Handshake)?;
        let transport = state
            .into_transport_mode()
            .map_err(|_| NoiseError::Handshake)?;
        Ok(Self {
            transport,
            hash,
            remote,
        })
    }

    /// The final handshake hash, the same on both sides and different in every
    /// handshake: what the invite's proof is made over.
    #[must_use]
    pub fn handshake_hash(&self) -> &[u8; 32] {
        &self.hash
    }

    /// The other side's static public key.
    #[must_use]
    pub fn remote_key(&self) -> &[u8; 32] {
        &self.remote
    }

    /// Encrypts the next message.
    ///
    /// # Errors
    ///
    /// [`NoiseError::Encrypt`] when it is longer than [`MAX_PLAINTEXT`].
    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        if plaintext.len() > MAX_PLAINTEXT {
            return Err(NoiseError::Encrypt);
        }
        let mut message = vec![0; plaintext.len() + TAG];
        let length = self
            .transport
            .write_message(plaintext, &mut message)
            .map_err(|_| NoiseError::Encrypt)?;
        message.truncate(length);
        Ok(message)
    }

    /// Decrypts the next message.
    ///
    /// # Errors
    ///
    /// [`NoiseError::Decrypt`]; the link must end then.
    pub fn open(&mut self, message: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let mut plaintext = vec![0; message.len()];
        let length = self
            .transport
            .read_message(message, &mut plaintext)
            .map_err(|_| NoiseError::Decrypt)?;
        plaintext.truncate(length);
        Ok(plaintext)
    }
}

#[cfg(test)]
mod tests {
    use folo_identity::Identity;

    use super::*;

    fn channels(source: &Identity, controller: &Identity) -> (Channel, Channel) {
        let (initiator, first) =
            Initiator::start(source.secret_key(), controller.public_key_bytes()).unwrap();
        let (theirs, answer) = respond(controller.secret_key(), &first).unwrap();
        (initiator.finish(&answer).unwrap(), theirs)
    }

    #[test]
    fn both_sides_share_the_hash_and_know_each_other() {
        let (source, controller) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let (mut ours, mut theirs) = channels(&source, &controller);
        assert_eq!(ours.handshake_hash(), theirs.handshake_hash());
        assert_eq!(theirs.remote_key(), source.public_key_bytes());
        assert_eq!(ours.remote_key(), controller.public_key_bytes());

        let sealed = ours.seal(b"hello").unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"hello"));
        assert_eq!(theirs.open(&sealed).unwrap(), b"hello");
        let back = theirs.seal(b"welcome").unwrap();
        assert_eq!(ours.open(&back).unwrap(), b"welcome");

        // Every handshake has its own hash
        let (again, _) = channels(&source, &controller);
        assert_ne!(again.handshake_hash(), ours.handshake_hash());
    }

    #[test]
    fn another_controllers_key_fails_on_both_sides() {
        let source = Identity::generate().unwrap();
        let (pinned, other) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        // The impostor can't read a message made for the pinned key
        let (initiator, first) =
            Initiator::start(source.secret_key(), pinned.public_key_bytes()).unwrap();
        assert_eq!(
            respond(other.secret_key(), &first).err(),
            Some(NoiseError::Handshake)
        );
        // Nor can it answer with a handshake of its own
        let (_, own_first) =
            Initiator::start(source.secret_key(), other.public_key_bytes()).unwrap();
        let (_, forged) = respond(other.secret_key(), &own_first).unwrap();
        assert_eq!(initiator.finish(&forged).err(), Some(NoiseError::Handshake));
    }

    #[test]
    fn changed_replayed_and_reordered_messages_are_refused() {
        let (source, controller) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let (mut ours, mut theirs) = channels(&source, &controller);
        let one = ours.seal(b"one").unwrap();
        let two = ours.seal(b"two").unwrap();
        assert_eq!(theirs.open(&two), Err(NoiseError::Decrypt), "out of order");
        assert_eq!(theirs.open(&one).unwrap(), b"one");
        assert_eq!(theirs.open(&one), Err(NoiseError::Decrypt), "replayed");
        let mut changed = two.clone();
        changed[0] ^= 1;
        assert_eq!(theirs.open(&changed), Err(NoiseError::Decrypt), "changed");
        assert_eq!(theirs.open(&[]), Err(NoiseError::Decrypt));
        assert_eq!(theirs.open(&two).unwrap(), b"two");
    }

    #[test]
    fn a_replayed_first_message_gives_a_channel_its_sender_cant_use() {
        let (source, controller) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let (initiator, first) =
            Initiator::start(source.secret_key(), controller.public_key_bytes()).unwrap();
        let (_, answer) = respond(controller.secret_key(), &first).unwrap();
        let mut ours = initiator.finish(&answer).unwrap();
        let hello = ours.seal(b"hello").unwrap();
        // The same bytes again: another ephemeral key, so another channel
        let (mut replayed, _) = respond(controller.secret_key(), &first).unwrap();
        assert_ne!(replayed.handshake_hash(), ours.handshake_hash());
        assert_eq!(replayed.open(&hello), Err(NoiseError::Decrypt));
    }

    #[test]
    fn messages_have_the_sizes_noise_allows() {
        let (source, controller) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let (mut ours, mut theirs) = channels(&source, &controller);
        let longest = vec![7; MAX_PLAINTEXT];
        let sealed = ours.seal(&longest).unwrap();
        assert_eq!(sealed.len(), MAX_MESSAGE);
        assert_eq!(theirs.open(&sealed).unwrap(), longest);
        assert_eq!(
            ours.seal(&vec![7; MAX_PLAINTEXT + 1]),
            Err(NoiseError::Encrypt)
        );
        for garbage in [&[][..], &[0; 95], &[0; 96], &[9; 300]] {
            assert!(respond(controller.secret_key(), garbage).is_err());
        }
    }
}
