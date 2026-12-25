//! A request as it goes out: the variables put in, the address made
//! whole, the body read.
//!
//! A `{{name}}` is looked for in the chosen environment, then among the
//! file's in-place variables, a `{{$name}}` among the dynamic ones. A name
//! nothing gives refuses the request (it is not sent with the braces in
//! it), and so does a body file outside the workspace, the private
//! environment file as a body, and a protocol WEEP does not speak.
//!
//! Every value the private environment file gave is remembered
//! ([`Resolved::mask`]): whatever is shown or said of the request goes
//! through it first.

use crate::env::{self, Variables};
use crate::parse::{BodyPart, HttpFile, Request};
use base64::Engine as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What the user's own settings allow beyond the default. A workspace's
/// file never sets these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// A `< file` body from outside the workspace.
    pub outside_files: bool,
    /// `{{$env.NAME}}`: this machine's environment variables.
    pub system_environment: bool,
}

/// Where a request comes from.
#[derive(Clone, Copy, Debug)]
pub struct Source<'a> {
    pub file: &'a HttpFile,
    /// The request file's path: a body file is relative to its folder.
    pub path: &'a Path,
    /// The workspace's root.
    pub root: &'a Path,
    pub environment: Option<&'a Variables>,
    pub options: Options,
}

/// The largest body file read.
pub const MAX_BODY_FILE: u64 = 64 * 1024 * 1024;

/// The dynamic variables WEEP gives a value, as written after `{{`.
/// `$env.NAME` is one more, behind the user's key.
pub const DYNAMIC: &[&str] = &[
    "$uuid",
    "$timestamp",
    "$isoTimestamp",
    "$randomInt",
    "$random.uuid",
    "$random.integer",
    "$random.float",
    "$random.alphabetic",
    "$random.alphanumeric",
    "$random.hexadecimal",
    "$random.email",
    "$projectRoot",
];

/// Whether `name` (with its `$`) is a dynamic variable WEEP knows.
pub fn is_dynamic(name: &str) -> bool {
    let word = name.split('(').next().unwrap_or(name).trim();
    DYNAMIC.contains(&word)
        || word
            .strip_prefix("$env.")
            .is_some_and(|rest| !rest.is_empty())
}

/// Why a request is not sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Names no environment, in-place or dynamic variable gives.
    Unresolved(Vec<String>),
    /// `{{$env.NAME}}` without the user's setting.
    SystemEnvironment(String),
    NoTarget,
    /// A target that is a path alone, with no `Host` header.
    NoHost,
    /// A scheme other than `http` and `https`, or a method that is
    /// another protocol's word.
    Protocol(String),
    BodyFileOutside(PathBuf),
    BodyFilePrivate,
    BodyFile(PathBuf, String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Unresolved(names) => {
                let list: Vec<String> = names.iter().map(|n| format!("{{{{{n}}}}}")).collect();
                write!(
                    f,
                    "Not sent: no value for {}. Choose an environment that has it, or define it in the file (@name = value).",
                    list.join(", ")
                )
            }
            Refusal::SystemEnvironment(name) => write!(
                f,
                "Not sent: {{{{$env.{name}}}}} reads this machine's environment, which is off. Turn on weep.http.systemEnvironment in your own settings to allow it."
            ),
            Refusal::NoTarget => f.write_str("Not sent: the request has no address."),
            Refusal::NoHost => {
                f.write_str("Not sent: the address is a path alone and no Host header names the server.")
            }
            Refusal::Protocol(what) => {
                write!(f, "Not sent: WEEP sends http and https requests only, not {what}.")
            }
            Refusal::BodyFileOutside(path) => write!(
                f,
                "Not sent: the body file {} is outside the workspace. Turn on weep.http.filesOutsideWorkspace in your own settings to allow it.",
                path.display()
            ),
            Refusal::BodyFilePrivate => f.write_str(
                "Not sent: the private environment file is never a request's body.",
            ),
            Refusal::BodyFile(path, why) => {
                write!(f, "Not sent: the body file {} could not be read: {why}", path.display())
            }
        }
    }
}

/// A request ready to send.
#[derive(Clone, PartialEq, Eq)]
pub struct Resolved {
    pub method: String,
    pub url: String,
    /// The version as written, if any. WEEP speaks HTTP/1.1.
    pub version: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub no_redirect: bool,
    pub timeout: Option<Duration>,
    pub connection_timeout: Option<Duration>,
    /// What the run says beside the response, in WEEP's words.
    pub notes: Vec<String>,
    secrets: Vec<String>,
}

impl std::fmt::Debug for Resolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the headers or the body, which may hold what the private
        // file gave.
        write!(f, "Resolved({} {})", self.method, self.mask(&self.url))
    }
}

/// What stands for a masked value.
pub const MASK: &str = "***";

impl Resolved {
    /// `text` with every value the private environment file gave to this
    /// request replaced by [`MASK`], also in its percent-encoded and
    /// Base64 forms as the request carries them.
    pub fn mask(&self, text: &str) -> String {
        let mut out = text.to_string();
        // The longest first, so a value inside another leaves no rest.
        let mut secrets: Vec<&String> = self.secrets.iter().collect();
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        for secret in secrets {
            out = out.replace(secret.as_str(), MASK);
        }
        out
    }

    /// Whether the private file gave any of the request's values.
    pub fn has_secrets(&self) -> bool {
        !self.secrets.is_empty()
    }
}

struct Filler<'a> {
    source: &'a Source<'a>,
    unresolved: Vec<String>,
    refused: Option<Refusal>,
    secrets: Vec<String>,
    random: Random,
}

impl Filler<'_> {
    /// `text` with its `{{names}}` replaced.
    fn fill(&mut self, text: &str, depth: usize) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(open) = rest.find("{{") {
            let Some(close) = rest[open + 2..].find("}}") else {
                break;
            };
            out.push_str(&rest[..open]);
            let name = rest[open + 2..open + 2 + close].trim();
            match self.value(name, depth) {
                Some(value) => out.push_str(&value),
                None => {
                    if !self.unresolved.iter().any(|n| n == name) {
                        self.unresolved.push(name.to_string());
                    }
                }
            }
            rest = &rest[open + 2 + close + 2..];
        }
        out.push_str(rest);
        out
    }

    fn value(&mut self, name: &str, depth: usize) -> Option<String> {
        if let Some(dynamic) = name.strip_prefix('$') {
            return self.dynamic(dynamic);
        }
        if let Some(found) = self.source.environment.and_then(|e| e.get(name)) {
            let text = env::text_of(&found.json);
            if found.secret && !text.is_empty() {
                self.secret(&text);
            }
            return Some(text);
        }
        let written = self.source.file.variable(name)?.to_string();
        // An in-place variable's value may name others.
        if depth >= 8 {
            return Some(written);
        }
        Some(self.fill(&written, depth + 1))
    }

    fn secret(&mut self, text: &str) {
        for form in [
            text.to_string(),
            encode_url(text),
            encode_component(text),
            base64::engine::general_purpose::STANDARD.encode(text),
        ] {
            if !self.secrets.contains(&form) {
                self.secrets.push(form);
            }
        }
    }

    fn dynamic(&mut self, name: &str) -> Option<String> {
        let (word, args) = match name.split_once('(') {
            Some((word, rest)) => (
                word.trim(),
                rest.trim_end_matches(')')
                    .split(',')
                    .map(|a| a.trim().to_string())
                    .filter(|a| !a.is_empty())
                    .collect::<Vec<_>>(),
            ),
            None => (name, Vec::new()),
        };
        let number = |ix: usize, default: f64| -> f64 {
            args.get(ix).and_then(|a| a.parse().ok()).unwrap_or(default)
        };
        let length = args
            .first()
            .and_then(|a| a.parse::<usize>().ok())
            .filter(|n| *n > 0)
            .map(|n| n.min(4096));
        const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        const ALNUM: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_";
        const HEX: &[u8] = b"0123456789abcdef";
        match word {
            "uuid" | "random.uuid" => Some(self.random.uuid()),
            "timestamp" => Some(unix_now().to_string()),
            "isoTimestamp" => Some(iso(unix_now())),
            "randomInt" => Some(self.random.below(1000).to_string()),
            "random.integer" => {
                let (from, to) = (number(0, 0.0) as i64, number(1, 1000.0) as i64);
                let span = to.saturating_sub(from).max(1) as u64;
                Some((from + self.random.below(span) as i64).to_string())
            }
            "random.float" => {
                let (from, to) = (number(0, 0.0), number(1, 1000.0));
                let unit = self.random.below(1 << 53) as f64 / (1u64 << 53) as f64;
                Some((from + unit * (to - from)).to_string())
            }
            "random.alphabetic" => Some(self.random.from(LETTERS, length?)),
            "random.alphanumeric" => Some(self.random.from(ALNUM, length?)),
            "random.hexadecimal" => Some(self.random.from(HEX, length?)),
            "random.email" => Some(format!(
                "{}@{}.example",
                self.random.from(&LETTERS[..26], 8),
                self.random.from(&LETTERS[..26], 6)
            )),
            "projectRoot" => Some(self.source.root.display().to_string()),
            _ => {
                let variable = word.strip_prefix("env.")?;
                if !self.source.options.system_environment {
                    self.refused
                        .get_or_insert(Refusal::SystemEnvironment(variable.to_string()));
                    return Some(String::new());
                }
                let value = std::env::var(variable).ok()?;
                // This machine's environment holds tokens too.
                if !value.is_empty() {
                    self.secret(&value);
                }
                Some(value)
            }
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Seconds since the epoch as `2026-12-24T10:00:00Z`.
pub(crate) fn iso(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Random test data, not secrets: seeded from the process's hash seed and
/// the clock.
struct Random(u64);

impl Random {
    fn new() -> Random {
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        Random(hasher.finish() | 1)
    }

    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn from(&mut self, set: &[u8], len: usize) -> String {
        (0..len)
            .map(|_| set[self.below(set.len() as u64) as usize] as char)
            .collect()
    }

    fn uuid(&mut self) -> String {
        let (a, b) = (self.next(), self.next());
        format!(
            "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
            a >> 32,
            (a >> 16) & 0xffff,
            a & 0xfff,
            ((b >> 48) & 0x3fff) | 0x8000,
            b & 0xffff_ffff_ffff
        )
    }
}

/// An address with what a URL cannot carry percent-encoded: blanks,
/// controls, quotes, brackets and whatever is not ASCII. What is already
/// an escape or has a meaning in a URL stays.
pub fn encode_url(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let keep = c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c);
        if keep {
            out.push(c);
        } else {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// A value as one part of a query, everything but the unreserved chars
/// encoded: only to know a secret again in an address.
fn encode_component(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The body file a request names, checked: inside the workspace unless
/// the user's settings allow more, and never the private environment file.
fn body_file(written: &str, source: &Source<'_>) -> Result<PathBuf, Refusal> {
    let folder = source.path.parent().unwrap_or(Path::new("."));
    let path = folder.join(written);
    if env::is_private(&path) {
        return Err(Refusal::BodyFilePrivate);
    }
    let real = path
        .canonicalize()
        .map_err(|e| Refusal::BodyFile(path.clone(), e.to_string()))?;
    if env::is_private(&real) {
        return Err(Refusal::BodyFilePrivate);
    }
    if !source.options.outside_files {
        let root = source
            .root
            .canonicalize()
            .unwrap_or(source.root.to_path_buf());
        if !real.starts_with(&root) {
            return Err(Refusal::BodyFileOutside(path));
        }
    }
    let meta =
        std::fs::metadata(&real).map_err(|e| Refusal::BodyFile(path.clone(), e.to_string()))?;
    if !meta.is_file() {
        return Err(Refusal::BodyFile(path, "not a file".into()));
    }
    if meta.len() > MAX_BODY_FILE {
        return Err(Refusal::BodyFile(path, "larger than 64 MiB".into()));
    }
    Ok(real)
}

/// Puts a request together. Reads the body's files; sends nothing.
pub fn resolve(request: &Request, source: &Source<'_>) -> Result<Resolved, Refusal> {
    let mut filler = Filler {
        source,
        unresolved: Vec::new(),
        refused: None,
        secrets: Vec::new(),
        random: Random::new(),
    };
    let mut notes = Vec::new();

    let method = request.method_name().to_string();
    if matches!(method.as_str(), "GRAPHQL" | "WEBSOCKET" | "GRPC") {
        return Err(Refusal::Protocol(format!("a {method} request")));
    }

    let target = filler.fill(&request.target.text, 0);
    let target = target.trim();
    let mut headers: Vec<(String, String)> = Vec::new();
    for header in &request.headers {
        let mut value = filler.fill(&header.value.text, 0);
        if header.name.text.eq_ignore_ascii_case("authorization") {
            // `Basic user password` is the two as the header wants them.
            let words: Vec<&str> = value.split_whitespace().collect();
            if let ["Basic" | "basic", user, password] = words[..] {
                let pair = format!("{user}:{password}");
                let encoded = base64::engine::general_purpose::STANDARD.encode(&pair);
                if filler.secrets.iter().any(|s| s == user || s == password) {
                    filler.secrets.push(encoded.clone());
                }
                value = format!("Basic {encoded}");
            } else if let ["Digest" | "digest", _, _] = words[..] {
                notes.push(
                    "Digest authentication is not worked out: the header is sent as written".into(),
                );
            }
        }
        headers.push((header.name.text.clone(), value));
    }

    let mut body = Vec::new();
    for part in &request.body {
        match part {
            BodyPart::Text(text) => {
                if !body.is_empty() {
                    body.extend_from_slice(b"\n");
                }
                body.extend_from_slice(filler.fill(&text.text, 0).as_bytes());
            }
            BodyPart::File { path, substitute } => {
                let written = filler.fill(&path.text, 0);
                let real = body_file(&written, source)?;
                let bytes = std::fs::read(&real)
                    .map_err(|e| Refusal::BodyFile(real.clone(), e.to_string()))?;
                if !body.is_empty() {
                    body.extend_from_slice(b"\n");
                }
                if *substitute {
                    let text = String::from_utf8_lossy(&bytes);
                    body.extend_from_slice(filler.fill(&text, 0).as_bytes());
                } else {
                    body.extend_from_slice(&bytes);
                }
            }
        }
    }

    if let Some(refused) = filler.refused {
        return Err(refused);
    }
    if !filler.unresolved.is_empty() {
        return Err(Refusal::Unresolved(filler.unresolved));
    }
    if target.is_empty() {
        return Err(Refusal::NoTarget);
    }

    // The address made whole.
    let mut url = if target.starts_with('/') || target == "*" {
        let host = headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("host"))
            .map(|(_, v)| v.trim().to_string())
            .filter(|h| !h.is_empty())
            .ok_or(Refusal::NoHost)?;
        format!("http://{host}{}", if target == "*" { "/" } else { target })
    } else if let Some((scheme, _)) = target.split_once("://") {
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return Err(Refusal::Protocol(format!("{scheme}://")));
        }
        target.to_string()
    } else {
        format!("http://{target}")
    };
    // A fragment stays with the client.
    if let Some(hash) = url.find('#') {
        url.truncate(hash);
    }
    if !request.tags.no_auto_encoding {
        url = encode_url(&url);
    }

    if let Some(version) = &request.version {
        if version.text != "HTTP/1.1" {
            notes.push(format!("Sent as HTTP/1.1, not {}", version.text));
        }
    }
    for skipped in &request.skipped {
        let note = format!("Line {}: {}", skipped.row + 1, skipped.kind.reason());
        if !notes.contains(&note) {
            notes.push(note);
        }
    }

    Ok(Resolved {
        method,
        url,
        version: request.version.as_ref().map(|v| v.text.clone()),
        headers,
        body,
        no_redirect: request.tags.no_redirect,
        timeout: request.tags.timeout,
        connection_timeout: request.tags.connection_timeout,
        notes,
        secrets: filler.secrets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;
    use serde_json::json;

    fn source<'a>(
        file: &'a HttpFile,
        path: &'a Path,
        root: &'a Path,
        environment: Option<&'a Variables>,
    ) -> Source<'a> {
        Source {
            file,
            path,
            root,
            environment,
            options: Options::default(),
        }
    }

    #[test]
    fn variables_come_from_the_environment_then_the_file() {
        let file = parse(
            "@host = file.test\n@base = http://{{host}}/v1\n@only = here\nPOST {{base}}/a b?q={{only}}#frag\nX-Key: {{key}}\nAuthorization: Basic {{user}} {{key}}\n\n{\"n\": {{n}}, \"id\": \"{{$uuid}}\"}\n",
        );
        let mut env = Variables::default();
        env.insert("host", json!("env.test"), false);
        env.insert("user", json!("ann"), false);
        env.insert("key", json!("s3cret/+"), true);
        env.insert("n", json!(7), false);
        let root = Path::new("/w");
        let path = root.join("a.http");
        let r = resolve(&file.requests[0], &source(&file, &path, root, Some(&env))).unwrap();
        assert_eq!(r.method, "POST");
        // The environment's value goes over the file's; a blank is
        // encoded, the fragment dropped.
        assert_eq!(r.url, "http://env.test/v1/a%20b?q=here");
        assert_eq!(r.headers[0], ("X-Key".to_string(), "s3cret/+".to_string()));
        let basic = base64::engine::general_purpose::STANDARD.encode("ann:s3cret/+");
        assert_eq!(r.headers[1].1, format!("Basic {basic}"));
        let body = String::from_utf8(r.body.clone()).unwrap();
        assert!(body.starts_with("{\"n\": 7, \"id\": \""), "{body}");
        let uuid = &body[16..52];
        assert_eq!(uuid.len(), 36);
        assert_eq!(uuid.as_bytes()[14], b'4');
        // What the private file gave is masked in every form.
        assert!(r.has_secrets());
        assert_eq!(r.mask("key s3cret/+ here"), "key *** here");
        assert_eq!(r.mask(&r.headers[1].1), "Basic ***");
        assert_eq!(r.mask("?k=s3cret%2F%2B"), "?k=***");
        assert!(!format!("{r:?}").contains("s3cret"));
    }

    #[test]
    fn a_name_nothing_gives_refuses_the_request() {
        let file = parse("GET http://{{host}}/{{a}}/{{ a }}\nX: {{$nothing}}\n");
        let root = Path::new("/w");
        let path = root.join("a.http");
        let refused = resolve(&file.requests[0], &source(&file, &path, root, None)).unwrap_err();
        assert_eq!(
            refused,
            Refusal::Unresolved(vec!["host".into(), "a".into(), "$nothing".into()])
        );
        assert!(refused
            .to_string()
            .contains("{{host}}, {{a}}, {{$nothing}}"));
    }

    #[test]
    fn the_address_is_made_whole() {
        let root = Path::new("/w");
        let path = root.join("a.http");
        let url = |text: &str| {
            let file = parse(text);
            resolve(&file.requests[0], &source(&file, &path, root, None)).map(|r| r.url)
        };
        assert_eq!(url("example.test/a").unwrap(), "http://example.test/a");
        assert_eq!(
            url("GET /a?b=c\nHost: h.test:8080").unwrap(),
            "http://h.test:8080/a?b=c"
        );
        assert_eq!(url("GET /a").unwrap_err(), Refusal::NoHost);
        assert_eq!(
            url("GET https://h.test/ä").unwrap(),
            "https://h.test/%C3%A4"
        );
        assert_eq!(
            url("# @no-auto-encoding\nGET https://h.test/a b").unwrap(),
            "https://h.test/a b"
        );
        assert_eq!(
            url("GET https://h.test/a%20b").unwrap(),
            "https://h.test/a%20b"
        );
        assert!(matches!(url("GET ws://h.test/"), Err(Refusal::Protocol(_))));
        assert!(matches!(
            url("WEBSOCKET wss://h.test/"),
            Err(Refusal::Protocol(_))
        ));
        assert!(matches!(
            url("GET file:///etc/passwd"),
            Err(Refusal::Protocol(_))
        ));
    }

    #[test]
    fn a_body_file_stays_inside_the_workspace() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("w");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("in.json"), b"{\"a\": \"{{x}}\"}").unwrap();
        std::fs::write(outer.path().join("outside.txt"), b"mine").unwrap();
        std::fs::write(root.join(env::PRIVATE), b"{}").unwrap();
        let path = root.join("sub/a.http");
        let run = |text: &str, options: Options| {
            let file = parse(text);
            let mut s = source(&file, &path, &root, None);
            s.options = options;
            resolve(&file.requests[0], &s).map(|r| String::from_utf8(r.body).unwrap())
        };
        let off = Options::default();
        // As it is, and with the variables put in.
        assert_eq!(
            run("@x = 1\nPOST http://h\n\n< ../in.json\n", off).unwrap(),
            "{\"a\": \"{{x}}\"}"
        );
        assert_eq!(
            run("@x = 1\nPOST http://h\n\n<@ ../in.json\n", off).unwrap(),
            "{\"a\": \"1\"}"
        );
        assert_eq!(
            run("POST http://h\n\nbefore\n< ../in.json\nafter\n", off).unwrap(),
            "before\n{\"a\": \"{{x}}\"}\nafter"
        );
        assert!(matches!(
            run("POST http://h\n\n< ../../outside.txt\n", off),
            Err(Refusal::BodyFileOutside(_))
        ));
        let outside = Options {
            outside_files: true,
            ..off
        };
        assert_eq!(
            run("POST http://h\n\n< ../../outside.txt\n", outside).unwrap(),
            "mine"
        );
        assert!(matches!(
            run(
                "POST http://h\n\n< ../http-client.private.env.json\n",
                outside
            ),
            Err(Refusal::BodyFilePrivate)
        ));
        assert!(matches!(
            run("POST http://h\n\n< ./nothing.txt\n", off),
            Err(Refusal::BodyFile(..))
        ));
        #[cfg(unix)]
        {
            // A link out of the workspace is outside it.
            std::os::unix::fs::symlink(outer.path().join("outside.txt"), root.join("link.txt"))
                .unwrap();
            assert!(matches!(
                run("POST http://h\n\n< ../link.txt\n", off),
                Err(Refusal::BodyFileOutside(_))
            ));
        }
    }

    #[test]
    fn this_machines_environment_only_with_the_users_setting() {
        let file = parse("GET http://h/{{$env.PATH}}\n");
        let root = Path::new("/w");
        let path = root.join("a.http");
        let mut s = source(&file, &path, root, None);
        assert_eq!(
            resolve(&file.requests[0], &s).unwrap_err(),
            Refusal::SystemEnvironment("PATH".into())
        );
        s.options.system_environment = true;
        let r = resolve(&file.requests[0], &s).unwrap();
        assert!(r.url.len() > "http://h/".len());
        assert!(r.has_secrets());
    }

    #[test]
    fn dynamic_values_and_notes() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1_798_106_096), "2026-12-24T09:54:56Z");
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
        let file = parse(
            "GET http://h/{{$random.integer(5, 6)}}/{{$random.hexadecimal(4)}}/{{$timestamp}}/{{$randomInt}}/{{$random.alphabetic(3)}} HTTP/2\n\n> {% x %}\n",
        );
        let root = Path::new("/w");
        let path = root.join("a.http");
        let r = resolve(&file.requests[0], &source(&file, &path, root, None)).unwrap();
        let parts: Vec<&str> = r.url.trim_start_matches("http://h/").split('/').collect();
        assert_eq!(parts[0], "5");
        assert_eq!(parts[1].len(), 4);
        assert!(parts[2].parse::<u64>().unwrap() > 1_700_000_000);
        assert!(parts[3].parse::<u64>().unwrap() < 1000);
        assert!(parts[4].chars().all(|c| c.is_ascii_alphabetic()));
        assert_eq!(r.notes.len(), 2);
        assert!(r.notes[0].contains("HTTP/1.1"));
        assert!(r.notes[1].starts_with("Line 3: a response handler script is not run"));
    }
}
