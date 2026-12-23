//! Signatures and checksums (ADR-0020 D2, ADR-0047 D3 and D6).

use std::io::Read;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use minisign_verify::{Error as MinisignError, PublicKey, Signature, StreamVerifier};
use sha2::{Digest as _, Sha256};

use crate::{Artifact, UpdateError};

/// The public keys built into FOLO, in Tauri's form. Empty until the update
/// signing key exists (ADR-0020 D7): until then every update is refused.
/// A key rotation lists the old and the new key.
const BUILT_IN: &[&str] = &[];

/// The longest signature that is read.
pub const MAX_SIGNATURE_BYTES: usize = 32 * 1024;

/// The public keys a node trusts.
#[derive(Debug, Clone)]
pub struct TrustedKeys(Vec<PublicKey>);

impl TrustedKeys {
    /// The keys built into FOLO.
    ///
    /// # Errors
    ///
    /// When there are none, or one can't be read.
    pub fn built_in() -> Result<Self, UpdateError> {
        Self::new(BUILT_IN)
    }

    /// Keys in Tauri's form: the base64 of a `minisign.pub` file.
    ///
    /// # Errors
    ///
    /// When there are none, or one can't be read.
    pub fn new(keys: &[&str]) -> Result<Self, UpdateError> {
        if keys.is_empty() {
            return Err(UpdateError::NoKeys);
        }
        keys.iter()
            .map(|key| {
                let text = unwrap_base64(key).ok_or(UpdateError::BadKey)?;
                PublicKey::decode(&text).map_err(|_| UpdateError::BadKey)
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// Verifies a whole message that is in memory.
    pub(crate) fn verify(&self, message: &[u8], signature: &str) -> Result<(), UpdateError> {
        let signature = decode_signature(signature)?;
        let key = self.key_of(&signature)?;
        key.verify(message, &signature, false)
            .map_err(|why| refused(&why))
    }

    /// The key a signature names. Also refuses what can't be verified as a
    /// stream (minisign's old signatures over the unhashed file).
    pub(crate) fn key_of(&self, signature: &Signature) -> Result<&PublicKey, UpdateError> {
        let mut last = UpdateError::UnknownKey;
        for key in &self.0 {
            match key.verify_stream(signature) {
                Ok(_) => return Ok(key),
                Err(MinisignError::UnexpectedKeyId) => {}
                Err(why) => last = refused(&why),
            }
        }
        Err(last)
    }
}

/// Tauri's `.sig`: the base64 of a minisign signature file.
pub(crate) fn decode_signature(text: &str) -> Result<Signature, UpdateError> {
    if text.len() > MAX_SIGNATURE_BYTES {
        return Err(UpdateError::BadSignatureFormat);
    }
    let text = unwrap_base64(text).ok_or(UpdateError::BadSignatureFormat)?;
    Signature::decode(&text).map_err(|_| UpdateError::BadSignatureFormat)
}

fn unwrap_base64(text: &str) -> Option<String> {
    String::from_utf8(STANDARD.decode(text.trim()).ok()?).ok()
}

fn refused(why: &MinisignError) -> UpdateError {
    match why {
        MinisignError::UnexpectedKeyId => UpdateError::UnknownKey,
        MinisignError::InvalidSignature => UpdateError::BadSignature,
        _ => UpdateError::BadSignatureFormat,
    }
}

/// Checks an artifact as it downloads: feed it every chunk, then
/// [`finish`](Self::finish). Only its `Ok` means the artifact may be used.
pub struct ArtifactVerifier<'a> {
    artifact: &'a Artifact,
    signature: StreamVerifier<'a>,
    sha256: Sha256,
    got: u64,
}

impl<'a> ArtifactVerifier<'a> {
    pub(crate) fn new(artifact: &'a Artifact) -> Result<Self, UpdateError> {
        Ok(Self {
            artifact,
            signature: artifact
                .key
                .verify_stream(&artifact.signature)
                .map_err(|why| refused(&why))?,
            sha256: Sha256::new(),
            got: 0,
        })
    }

    /// Takes the next bytes.
    ///
    /// # Errors
    ///
    /// As soon as there are more than the manifest says: stop downloading.
    pub fn update(&mut self, chunk: &[u8]) -> Result<(), UpdateError> {
        self.got = self.got.saturating_add(chunk.len() as u64);
        if self.got > self.artifact.size {
            return Err(self.wrong_size());
        }
        self.sha256.update(chunk);
        self.signature.update(chunk);
        Ok(())
    }

    /// Checks the size, the SHA-256 and the signature.
    ///
    /// # Errors
    ///
    /// When any of them is wrong: delete the file.
    pub fn finish(mut self) -> Result<(), UpdateError> {
        if self.got != self.artifact.size {
            return Err(self.wrong_size());
        }
        if self.sha256.finalize()[..] != self.artifact.sha256 {
            return Err(UpdateError::WrongChecksum);
        }
        self.signature.finalize().map_err(|why| refused(&why))
    }

    fn wrong_size(&self) -> UpdateError {
        UpdateError::WrongSize {
            expected: self.artifact.size,
            got: self.got,
        }
    }
}

impl Artifact {
    /// A verifier for this artifact's bytes.
    ///
    /// # Errors
    ///
    /// When its signature can't be verified as a stream.
    pub fn verifier(&self) -> Result<ArtifactVerifier<'_>, UpdateError> {
        ArtifactVerifier::new(self)
    }

    /// Checks a whole artifact, for example a downloaded file right before it
    /// is applied. The file must be where only the node can write, or it can
    /// change after this.
    ///
    /// # Errors
    ///
    /// When reading fails, or the size, SHA-256 or signature is wrong.
    pub fn verify(&self, mut from: impl Read) -> Result<(), UpdateError> {
        let mut verifier = self.verifier()?;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match from.read(&mut buffer) {
                Ok(0) => return verifier.finish(),
                Ok(n) => verifier.update(&buffer[..n])?,
                Err(why) if why.kind() == std::io::ErrorKind::Interrupted => {}
                Err(why) => return Err(why.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_keys_can_be_read_or_there_are_none() {
        match TrustedKeys::built_in() {
            Ok(keys) => assert_eq!(keys.0.len(), BUILT_IN.len()),
            Err(why) => assert!(BUILT_IN.is_empty() && matches!(why, UpdateError::NoKeys)),
        }
    }
}
