//! The sender: a resolved request on a worker thread, answered through
//! [`Call::poll`].
//!
//! One request, one connection, nothing kept: no cookie jar, no history,
//! no connection pool across calls. HTTP/1.1 through `ureq`, TLS through
//! rustls as the rest of the workspace. A cancelled call answers
//! [`Outcome::Cancelled`] at once; its thread ends when the body's next
//! piece comes or the time limit passes, whichever is first.

use crate::resolve::Resolved;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ureq::http;
use ureq::ResponseExt;

/// How a request is sent; a request's own tags go over the two times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The wait for the response and its body.
    pub timeout: Duration,
    /// The wait for the connection.
    pub connection_timeout: Duration,
    /// Whether a 3xx answer is followed (a request's `@no-redirect` turns
    /// it off for that request).
    pub follow_redirects: bool,
    /// The most of a body that is read; the rest is left and said.
    pub max_body: u64,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            timeout: Duration::from_secs(60),
            connection_timeout: Duration::from_secs(60),
            follow_redirects: true,
            max_body: 16 * 1024 * 1024,
        }
    }
}

/// The most redirects followed.
pub const MAX_REDIRECTS: u32 = 10;

/// A response's body as it can be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Empty,
    /// Text by the response's charset.
    Text {
        text: String,
        /// Whether it is JSON by the content type or by its text.
        json: bool,
    },
    /// Anything else: its size alone.
    Binary {
        len: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// `HTTP/1.1`.
    pub version: String,
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Body,
    /// From the start of the send to the body's last byte.
    pub elapsed: Duration,
    /// The body's bytes as read (after any gzip is undone).
    pub size: u64,
    /// Whether the body went past [`Settings::max_body`] and was cut.
    pub truncated: bool,
    /// The addresses passed through before this answer.
    pub redirects: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Response(Box<Response>),
    /// Why not, in words already masked.
    Failed(String),
    Cancelled,
}

/// A request on its way.
pub struct Call {
    answer: Receiver<Outcome>,
    cancelled: Arc<AtomicBool>,
    done: bool,
}

impl Call {
    /// The outcome once there is one; `None` while it is on its way and
    /// after it was handed out.
    pub fn poll(&mut self) -> Option<Outcome> {
        if self.done {
            return None;
        }
        let outcome = if self.cancelled.load(Ordering::SeqCst) {
            Outcome::Cancelled
        } else {
            match self.answer.try_recv() {
                Ok(outcome) => outcome,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    Outcome::Failed("The request's thread ended".into())
                }
            }
        };
        self.done = true;
        Some(outcome)
    }

    /// Stops waiting: the next [`Call::poll`] answers
    /// [`Outcome::Cancelled`], and the response, if one comes, is dropped.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Waits for the outcome, asking `stop` meanwhile.
    pub fn wait(mut self, stop: &dyn Fn() -> bool) -> Outcome {
        loop {
            if let Some(outcome) = self.poll() {
                return outcome;
            }
            if stop() {
                self.cancel();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Sends `request` on a thread of its own.
pub fn send(request: Resolved, settings: Settings) -> Call {
    let (tx, answer) = channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let spawned = std::thread::Builder::new()
        .name("weep-http".into())
        .spawn(move || {
            let outcome = match run(&request, &settings, &flag) {
                Ok(response) => Outcome::Response(Box::new(response)),
                Err(why) => Outcome::Failed(request.mask(&why)),
            };
            let _ = tx.send(outcome);
        });
    Call {
        answer,
        cancelled,
        done: spawned.is_err(),
    }
}

/// What WEEP names itself where the request names no `User-Agent`.
fn user_agent() -> String {
    format!("weep/{}", env!("CARGO_PKG_VERSION"))
}

fn words(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "No answer within the time limit".into(),
        ureq::Error::HostNotFound => "The host was not found".into(),
        ureq::Error::ConnectionFailed => "The connection failed".into(),
        ureq::Error::TooManyRedirects => {
            format!("More than {MAX_REDIRECTS} redirects")
        }
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => {
            "The address or a header is not one a request can carry".into()
        }
        other => other.to_string(),
    }
}

fn run(
    request: &Resolved,
    settings: &Settings,
    cancelled: &AtomicBool,
) -> Result<Response, String> {
    let follow = settings.follow_redirects && !request.no_redirect;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(if follow { MAX_REDIRECTS } else { 0 })
        .max_redirects_will_error(follow)
        .save_redirect_history(true)
        .allow_non_standard_methods(true)
        .timeout_connect(Some(
            request
                .connection_timeout
                .unwrap_or(settings.connection_timeout),
        ))
        .timeout_global(Some(
            request.timeout.unwrap_or(settings.timeout)
                + request
                    .connection_timeout
                    .unwrap_or(settings.connection_timeout),
        ))
        .timeout_recv_response(Some(request.timeout.unwrap_or(settings.timeout)))
        .timeout_per_read(Some(request.timeout.unwrap_or(settings.timeout)))
        .user_agent(user_agent())
        .max_idle_connections(0)
        .build()
        .into();

    let mut builder = http::Request::builder()
        .method(request.method.as_str())
        .uri(request.url.as_str());
    for (name, value) in &request.headers {
        // The address names the host; `Content-Length` is the body's.
        if name.eq_ignore_ascii_case("content-length") {
            continue;
        }
        builder = builder.header(name.as_str(), value.as_str());
    }
    let started = Instant::now();
    let answered = if request.body.is_empty() {
        builder
            .body(())
            .map_err(|e| words(&ureq::Error::Http(e)))
            .and_then(|r| agent.run(r).map_err(|e| words(&e)))
    } else {
        builder
            .body(request.body.as_slice())
            .map_err(|e| words(&ureq::Error::Http(e)))
            .and_then(|r| agent.run(r).map_err(|e| words(&e)))
    };
    let mut response = answered?;
    if cancelled.load(Ordering::SeqCst) {
        return Err("Cancelled".into());
    }

    let version = format!("{:?}", response.version());
    let status = response.status();
    let headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(n, v)| {
            (
                n.as_str().to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
    let redirects: Vec<String> = response
        .get_redirect_history()
        .map(|uris| {
            let mut all: Vec<String> = uris.iter().map(|u| u.to_string()).collect();
            // The last is this answer's own address.
            all.pop();
            all
        })
        .unwrap_or_default();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    // The body, a piece at a time, so a cancel or the limit stops it.
    let mut bytes = Vec::new();
    let mut truncated = false;
    {
        let mut reader = response.body_mut().as_reader();
        let mut piece = [0u8; 64 * 1024];
        loop {
            if cancelled.load(Ordering::SeqCst) {
                return Err("Cancelled".into());
            }
            match reader.read(&mut piece) {
                Ok(0) => break,
                Ok(n) => {
                    let room = (settings.max_body as usize).saturating_sub(bytes.len());
                    if n > room {
                        bytes.extend_from_slice(&piece[..room]);
                        truncated = true;
                        break;
                    }
                    bytes.extend_from_slice(&piece[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    return Err(match e.kind() {
                        std::io::ErrorKind::TimedOut => "No answer within the time limit".into(),
                        _ => format!("The body could not be read: {e}"),
                    })
                }
            }
        }
    }
    let elapsed = started.elapsed();
    let size = bytes.len() as u64;
    Ok(Response {
        version,
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_string(),
        headers,
        body: body_of(bytes, &content_type),
        elapsed,
        size,
        truncated,
        redirects,
    })
}

/// A content type's essence and charset, lower case.
fn content_type(value: &str) -> (String, Option<String>) {
    let mut parts = value.split(';');
    let essence = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let charset = parts.find_map(|p| {
        let (key, v) = p.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| v.trim().trim_matches('"').to_ascii_lowercase())
    });
    (essence, charset)
}

fn is_json(essence: &str) -> bool {
    essence == "application/json" || essence.ends_with("+json")
}

fn is_text(essence: &str) -> bool {
    essence.starts_with("text/")
        || is_json(essence)
        || essence.ends_with("+xml")
        || matches!(
            essence,
            "application/xml"
                | "application/javascript"
                | "application/ecmascript"
                | "application/x-www-form-urlencoded"
                | "application/graphql"
                | "application/x-ndjson"
                | "application/yaml"
                | "application/x-yaml"
                | "application/toml"
                | "application/sql"
        )
}

/// A body's bytes as what is shown: text by the content type's charset
/// (UTF-8 where it names none or one WEEP has no table for, with what is
/// not UTF-8 replaced; Latin-1 and ASCII read as they are), a body of no
/// type as text when it is UTF-8 without a NUL, anything else by its size.
pub fn body_of(bytes: Vec<u8>, content_type_value: &str) -> Body {
    if bytes.is_empty() {
        return Body::Empty;
    }
    let (essence, charset) = content_type(content_type_value);
    let textual = if essence.is_empty() {
        !bytes.contains(&0) && std::str::from_utf8(&bytes).is_ok()
    } else {
        is_text(&essence)
    };
    if !textual {
        return Body::Binary {
            len: bytes.len() as u64,
        };
    }
    let text = match charset.as_deref() {
        Some("iso-8859-1" | "latin1" | "us-ascii" | "ascii") => {
            bytes.iter().map(|b| *b as char).collect()
        }
        _ => {
            let bytes = bytes
                .strip_prefix(&[0xEF, 0xBB, 0xBF][..])
                .unwrap_or(&bytes);
            String::from_utf8_lossy(bytes).into_owned()
        }
    };
    let json =
        is_json(&essence) || (essence.is_empty() && crate::show::pretty_json(&text).is_some());
    Body::Text { text, json }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_is_text_by_its_type_and_charset() {
        assert_eq!(body_of(Vec::new(), "text/plain"), Body::Empty);
        assert_eq!(
            body_of(b"caf\xe9".to_vec(), "text/plain; charset=ISO-8859-1"),
            Body::Text {
                text: "café".into(),
                json: false
            }
        );
        assert_eq!(
            body_of("café".as_bytes().to_vec(), "text/html; charset=\"utf-8\""),
            Body::Text {
                text: "café".into(),
                json: false
            }
        );
        assert_eq!(
            body_of(b"{\"a\":1}".to_vec(), "application/problem+json"),
            Body::Text {
                text: "{\"a\":1}".into(),
                json: true
            }
        );
        // No type: JSON by its text, text by its bytes.
        assert!(matches!(
            body_of(b"[1]".to_vec(), ""),
            Body::Text { json: true, .. }
        ));
        assert!(matches!(
            body_of(b"hi".to_vec(), ""),
            Body::Text { json: false, .. }
        ));
        assert_eq!(body_of(vec![0, 1, 2], ""), Body::Binary { len: 3 });
        assert_eq!(
            body_of(b"\x89PNG".to_vec(), "image/png"),
            Body::Binary { len: 4 }
        );
        assert_eq!(
            body_of(b"PK\x03\x04".to_vec(), "application/octet-stream"),
            Body::Binary { len: 4 }
        );
    }
}
