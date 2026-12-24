//! Fetching over HTTPS (ADR-0053 D2), behind a trait so tests can answer.

use std::time::Duration;

use bytes::Bytes;
use futures_util::StreamExt as _;
use futures_util::future::BoxFuture;
use futures_util::stream::BoxStream;
use rustls::pki_types::CertificateDer;

use crate::FetchError;

const CONNECT_LIMIT: Duration = Duration::from_secs(30);
/// GitHub sends a download on to its storage once.
const MAX_REDIRECTS: usize = 5;
/// The longest a small file may take in all.
const SMALL_LIMIT: Duration = Duration::from_secs(60);

/// An address that is fetched over HTTPS and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpsUrl(reqwest::Url);

impl HttpsUrl {
    /// Reads an absolute `https://` address.
    ///
    /// # Errors
    ///
    /// [`FetchError::NotHttps`] for any other scheme, and for an address with
    /// a user name or password in it.
    pub fn parse(text: &str) -> Result<Self, FetchError> {
        let bad = || FetchError::NotHttps(text.chars().take(200).collect());
        let url = reqwest::Url::parse(text).map_err(|_| bad())?;
        let plain = url.username().is_empty() && url.password().is_none();
        if url.scheme() != "https" || !url.has_host() || !plain {
            return Err(bad());
        }
        Ok(Self(url))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// A server's answer: bytes from `start` on.
pub struct Answer {
    /// Where in the file the bytes begin: what was asked for, or 0 from a
    /// server that sends the whole file again.
    pub start: u64,
    /// The whole file's length, if the server says.
    pub total: Option<u64>,
    pub body: BoxStream<'static, Result<Bytes, FetchError>>,
}

/// Where files come from. [`Https`] is the real one.
pub trait Fetch: Send + Sync {
    /// Asks for `url` from byte `from` on.
    fn get<'a>(&'a self, url: &'a HttpsUrl, from: u64)
    -> BoxFuture<'a, Result<Answer, FetchError>>;
}

/// HTTPS with the system's certificate authorities, redirects included.
#[derive(Clone)]
pub struct Https(reqwest::Client);

impl Https {
    /// `user_agent` names the program: GitHub refuses requests without one.
    ///
    /// # Errors
    ///
    /// When TLS can't be set up.
    pub fn new(user_agent: &str) -> Result<Self, FetchError> {
        Self::with_roots(user_agent, &[])
    }

    /// [`new`](Self::new), trusting `extra_roots` (DER) as well: a test's own
    /// authority. It adds trust in a server, never in an update.
    ///
    /// # Errors
    ///
    /// When TLS can't be set up or a root can't be used.
    pub fn with_roots(user_agent: &str, extra_roots: &[Vec<u8>]) -> Result<Self, FetchError> {
        let failed = |why: String| FetchError::Network(format!("setting up HTTPS failed: {why}"));
        let mut roots = rustls::RootCertStore::empty();
        for native in rustls_native_certs::load_native_certs().certs {
            // A system certificate that rustls can't use is of no use to us either
            let _ = roots.add(native);
        }
        for der in extra_roots {
            roots
                .add(CertificateDer::from(der.clone()))
                .map_err(|why| failed(why.to_string()))?;
        }
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|why| failed(why.to_string()))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        reqwest::Client::builder()
            .use_preconfigured_tls(tls)
            .https_only(true) // also after a redirect
            .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
            .connect_timeout(CONNECT_LIMIT)
            .user_agent(user_agent)
            .build()
            .map(Self)
            .map_err(|why| failed(reason(&why)))
    }
}

impl Fetch for Https {
    fn get<'a>(
        &'a self,
        url: &'a HttpsUrl,
        from: u64,
    ) -> BoxFuture<'a, Result<Answer, FetchError>> {
        Box::pin(async move {
            let mut request = self
                .0
                .get(url.0.clone())
                // The bytes as they are in the release
                .header(reqwest::header::ACCEPT_ENCODING, "identity");
            if from > 0 {
                request = request.header(reqwest::header::RANGE, format!("bytes={from}-"));
            }
            let answer = request
                .send()
                .await
                .map_err(|why| FetchError::Network(reason(&why)))?;
            let (start, total) = match answer.status().as_u16() {
                200 => (0, answer.content_length()),
                206 => answer
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|value| content_range(value.to_str().ok()?))
                    .ok_or_else(|| FetchError::BadAnswer("a part without its range".to_owned()))?,
                code => return Err(FetchError::Status(code)),
            };
            let body = answer
                .bytes_stream()
                .map(|chunk| chunk.map_err(|why| FetchError::Network(reason(&why))))
                .boxed();
            Ok(Answer { start, total, body })
        })
    }
}

/// `bytes 100-199/200`, or `bytes 100-199/*`: the start and the total.
fn content_range(text: &str) -> Option<(u64, Option<u64>)> {
    let (range, total) = text.strip_prefix("bytes ")?.split_once('/')?;
    let start = range.split_once('-')?.0.parse().ok()?;
    match total {
        "*" => Some((start, None)),
        total => Some((start, Some(total.parse().ok()?))),
    }
}

/// The error and what caused it, without the address: reqwest's own text
/// stops at "error sending request", and GitHub's storage addresses carry
/// signed parameters that don't belong in a log.
fn reason(error: &reqwest::Error) -> String {
    let mut causes = Vec::new();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        causes.push(cause.to_string());
        source = cause.source();
    }
    if causes.is_empty() {
        let kind = if error.is_timeout() {
            "it took too long"
        } else if error.is_redirect() {
            "a redirect was refused"
        } else {
            "no more is known"
        };
        return kind.to_owned();
    }
    causes.join(": ")
}

/// A whole small file, such as the list of releases, the manifest or its
/// signature.
///
/// # Errors
///
/// When fetching fails, takes more than a minute, or the file is longer than
/// `limit`.
pub async fn fetch_small(
    fetch: &dyn Fetch,
    url: &HttpsUrl,
    limit: usize,
) -> Result<Vec<u8>, FetchError> {
    let whole = async {
        let mut answer = fetch.get(url, 0).await?;
        if answer.start != 0 {
            return Err(FetchError::BadAnswer("not from the beginning".to_owned()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = answer.body.next().await {
            let chunk = chunk?;
            if chunk.len() > limit - bytes.len() {
                return Err(FetchError::BadAnswer(format!(
                    "it is longer than {limit} bytes"
                )));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    };
    tokio::time::timeout(SMALL_LIMIT, whole)
        .await
        .map_err(|_| FetchError::Network("it took too long".to_owned()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_https_addresses_are_read() {
        assert!(HttpsUrl::parse("https://github.com/x/y.zip?a=b").is_ok());
        for bad in [
            "",
            "github.com/x",
            "http://github.com/x",
            "file:///etc/passwd",
            "https://",
            "https://user@github.com/x",
            "https://user:pass@github.com/x",
            "ftp://github.com/x",
        ] {
            assert!(HttpsUrl::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn content_ranges_are_read() {
        assert_eq!(content_range("bytes 5-9/10"), Some((5, Some(10))));
        assert_eq!(content_range("bytes 5-9/*"), Some((5, None)));
        for bad in ["", "bytes */10", "5-9/10", "bytes 5-9", "bytes x-9/10"] {
            assert_eq!(content_range(bad), None, "{bad}");
        }
    }
}
