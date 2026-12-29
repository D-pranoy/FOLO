//! Messages longer than a Noise message (ADR-0043 D1): the sender cuts them
//! into fragments, the receiver puts them together again.

use crate::noise::MAX_PLAINTEXT;

/// The type byte of a fragment.
pub const TYPE_FRAGMENT: u8 = 0x05;
/// The longest message.
pub const MAX_MESSAGE: usize = 16 * 1024 * 1024;
/// The type byte, and the byte that marks the last fragment.
const HEADER: usize = 2;

/// The plaintexts that carry `message`: itself when it fits, else fragments.
/// `None` when it is longer than [`MAX_MESSAGE`].
#[must_use]
pub fn split(message: &[u8]) -> Option<Vec<Vec<u8>>> {
    if message.len() > MAX_MESSAGE {
        return None;
    }
    if message.len() <= MAX_PLAINTEXT {
        return Some(vec![message.to_vec()]);
    }
    let parts = message.chunks(MAX_PLAINTEXT - HEADER);
    let last = parts.len() - 1;
    let fragment = |(at, part): (usize, &[u8])| {
        let mut out = Vec::with_capacity(part.len() + HEADER);
        out.extend([TYPE_FRAGMENT, u8::from(at == last)]);
        out.extend_from_slice(part);
        out
    };
    Some(parts.enumerate().map(fragment).collect())
}

/// Fragments that break the rules: the link must end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadFragment;

/// Puts messages together.
#[derive(Default)]
pub struct Assembler {
    /// The message so far; `None` between messages.
    held: Option<Vec<u8>>,
}

impl Assembler {
    /// Takes the next plaintext; returns the message it completes. An empty
    /// one, the heartbeat, comes back as it is, between fragments too.
    ///
    /// # Errors
    ///
    /// [`BadFragment`]
    pub fn push(&mut self, plaintext: Vec<u8>) -> Result<Option<Vec<u8>>, BadFragment> {
        let [kind, rest @ ..] = plaintext.as_slice() else {
            return Ok(Some(plaintext));
        };
        if *kind != TYPE_FRAGMENT {
            return if self.held.is_none() {
                Ok(Some(plaintext))
            } else {
                Err(BadFragment)
            };
        }
        let [last @ (0 | 1), part @ ..] = rest else {
            return Err(BadFragment);
        };
        let mut held = self.held.take().unwrap_or_default();
        let nested = held.is_empty() && part.first() == Some(&TYPE_FRAGMENT);
        if part.is_empty() || nested || held.len() + part.len() > MAX_MESSAGE {
            return Err(BadFragment);
        }
        held.extend_from_slice(part);
        if *last == 1 {
            return Ok(Some(held));
        }
        self.held = Some(held);
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(length: usize) -> Vec<u8> {
        (0..length)
            .map(|i| u8::try_from(i % 251).unwrap().max(1))
            .collect()
    }

    #[test]
    fn messages_of_any_length_arrive_whole() {
        for length in [1, MAX_PLAINTEXT, MAX_PLAINTEXT + 1, 200_000, MAX_MESSAGE] {
            let message = message(length);
            let parts = split(&message).unwrap();
            assert!(parts.iter().all(|p| p.len() <= MAX_PLAINTEXT));
            assert_eq!(parts.len() == 1, length <= MAX_PLAINTEXT);
            let mut assembler = Assembler::default();
            let mut whole = None;
            for part in parts {
                assert!(whole.is_none());
                assert_eq!(
                    assembler.push(Vec::new()),
                    Ok(Some(Vec::new())),
                    "heartbeat"
                );
                whole = assembler.push(part).unwrap();
            }
            assert!(whole.unwrap() == message, "{length}");
        }
        assert!(split(&message(MAX_MESSAGE + 1)).is_none());
    }

    #[test]
    fn broken_fragments_are_refused() {
        let bad = |plaintexts: &[&[u8]]| {
            let mut assembler = Assembler::default();
            let mut last = Ok(None);
            for plaintext in plaintexts {
                last = assembler.push(plaintext.to_vec());
            }
            last == Err(BadFragment)
        };
        assert!(bad(&[&[5]]), "cut short");
        assert!(bad(&[&[5, 0]]), "empty");
        assert!(bad(&[&[5, 2, 1]]), "an unknown mark");
        assert!(bad(&[&[5, 1, 5, 1, 1]]), "nested");
        assert!(bad(&[&[5, 0, 1], &[1, 2]]), "another message between");
        let part = [vec![5, 0], vec![1; MAX_PLAINTEXT - 2]].concat();
        let many = vec![part.as_slice(); MAX_MESSAGE / (MAX_PLAINTEXT - 2) + 1];
        assert!(bad(&many), "too long");
    }
}
