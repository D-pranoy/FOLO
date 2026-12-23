//! Pairing a source with a controller (RB-16, ADR-0040): the invite code and
//! the invites a controller has issued ([`invite`]), a client's connect code
//! ([`connect`]), and the source link's
//! `Noise_IK_25519_ChaChaPoly_BLAKE2s` handshake with the invite's proof
//! ([`noise`]), and messages longer than a Noise message ([`fragment`]).
//! Nothing here opens a socket or writes a log, and no error or `Debug` output
//! holds a secret.

pub mod connect;
pub mod fragment;
pub mod invite;
pub mod noise;
pub mod request;
