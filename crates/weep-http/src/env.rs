//! Environments: `http-client.env.json` and `http-client.private.env.json`
//! beside a request file and in the folders above it, up to the
//! workspace's root.
//!
//! Each file is an object of environments, each an object of variables.
//! A nearer folder's value goes over a farther one's, and the private
//! file's over the public one's. The private file is only ever read: its
//! values are marked [`Value::secret`], never printed by `Debug`, and the
//! resolver hands them on as what must be masked wherever a request is
//! shown.

use serde_json::Value as Json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const PUBLIC: &str = "http-client.env.json";
pub const PRIVATE: &str = "http-client.private.env.json";

/// Whether `path` is the private environment file by its name.
pub fn is_private(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == PRIVATE)
}

/// Whether `path` is one of the two environment files by its name.
pub fn is_environment_file(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n == PUBLIC || n == PRIVATE)
}

/// A variable's value and whether the private file gave it.
#[derive(Clone, PartialEq)]
pub struct Value {
    pub json: Json,
    pub secret: bool,
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.secret {
            f.write_str("Value(secret)")
        } else {
            write!(f, "Value({})", self.json)
        }
    }
}

/// One environment's variables.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variables(BTreeMap<String, Value>);

impl Variables {
    /// A variable by its name, or by a dotted path into an object
    /// (`client.host.url`); a whole name with dots in it is looked for
    /// first.
    pub fn get(&self, name: &str) -> Option<Value> {
        if let Some(v) = self.0.get(name) {
            return Some(v.clone());
        }
        let mut parts = name.split('.');
        let first = self.0.get(parts.next()?)?;
        let mut json = &first.json;
        for part in parts {
            json = match json {
                Json::Object(map) => map.get(part)?,
                Json::Array(list) => list.get(part.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(Value {
            json: json.clone(),
            secret: first.secret,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// For tests and callers that have values of their own.
    pub fn insert(&mut self, name: &str, json: Json, secret: bool) {
        self.0.insert(name.to_string(), Value { json, secret });
    }
}

/// The key of an environment's TLS block, as the JetBrains client names
/// it. WEEP reads one field of it, `verifyHostCertificate`, and only from
/// the private file.
pub const SSL: &str = "SSLConfiguration";

/// What an environment says of the server's certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostCheck {
    /// Checked: nothing says otherwise.
    Verify,
    /// The private file's `"verifyHostCertificate": false`.
    Skip,
    /// The public file asks to skip the check; it is not obeyed: a
    /// workspace's shared file must not turn the check off.
    PublicIgnored,
}

impl Variables {
    /// Whether this environment turns the certificate's check off, and
    /// whether it may.
    pub fn host_check(&self) -> HostCheck {
        let Some(block) = self.0.get(SSL) else {
            return HostCheck::Verify;
        };
        match (block.json.get("verifyHostCertificate"), block.secret) {
            (Some(Json::Bool(false)), true) => HostCheck::Skip,
            (Some(Json::Bool(false)), false) => HostCheck::PublicIgnored,
            _ => HostCheck::Verify,
        }
    }

    /// Whether the environment names a client certificate, which WEEP
    /// does not send.
    pub fn names_client_certificate(&self) -> bool {
        self.0
            .get(SSL)
            .is_some_and(|block| block.json.get("clientCertificate").is_some())
    }

    /// The variables' names, without the TLS block: for completion. Never
    /// a value.
    pub fn names(&self) -> Vec<&str> {
        self.0
            .keys()
            .map(String::as_str)
            .filter(|name| *name != SSL)
            .collect()
    }
}

/// A value as the text put into a request: a string as it is, anything
/// else as its JSON.
pub fn text_of(json: &Json) -> String {
    match json {
        Json::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The environments a request file may run with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Environments {
    /// In the files' order, the nearest folder's first.
    names: Vec<String>,
    by_name: BTreeMap<String, Variables>,
    /// A file that could not be read as environments: its path and why.
    /// Never a private file's text.
    pub problems: Vec<(PathBuf, String)>,
}

impl Environments {
    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn get(&self, name: &str) -> Option<&Variables> {
        self.by_name.get(name)
    }

    fn add(&mut self, path: &Path, secret: bool) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let map = match serde_json::from_str::<Json>(&text) {
            Ok(Json::Object(map)) => map,
            Ok(_) => {
                self.problems
                    .push((path.to_path_buf(), "not an object of environments".into()));
                return;
            }
            // serde_json's message names a line and a column, never the text.
            Err(e) => {
                self.problems.push((path.to_path_buf(), e.to_string()));
                return;
            }
        };
        for (name, variables) in map {
            let Json::Object(variables) = variables else {
                continue;
            };
            if !self.names.contains(&name) {
                self.names.push(name.clone());
            }
            let into = self.by_name.entry(name).or_default();
            for (key, json) in variables {
                into.0.insert(key, Value { json, secret });
            }
        }
    }
}

/// The folders whose environment files count for `file`, the farthest
/// first: the workspace's root down to the file's own folder, or the
/// file's folder alone when it is outside the root.
fn folders(file: &Path, root: &Path) -> Vec<PathBuf> {
    let Some(own) = file.parent() else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = own
        .ancestors()
        .take_while(|a| a.starts_with(root))
        .map(Path::to_path_buf)
        .collect();
    if out.is_empty() {
        out.push(own.to_path_buf());
    }
    out.reverse();
    out
}

/// Where a variable of an environment is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    pub path: PathBuf,
    /// The private file: opened, its value never pointed at.
    pub private: bool,
    /// The chars of the variable's name in a public file's text.
    pub name: Option<std::ops::Range<usize>>,
}

/// The chars of key `name` (without its quotes) inside the object of
/// `environment` in an environment file's text. A small reader of JSON's
/// strings and braces: serde gives no places.
fn key_range(text: &str, environment: &str, name: &str) -> Option<std::ops::Range<usize>> {
    let chars: Vec<char> = text.chars().collect();
    let mut depth = 0usize;
    let mut in_environment = false;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' | '[' => depth += 1,
            '}' | ']' => depth = depth.saturating_sub(1),
            '"' => {
                let start = i + 1;
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                let end = i.min(chars.len());
                let mut after = end + 1;
                while chars.get(after).is_some_and(|c| c.is_whitespace()) {
                    after += 1;
                }
                if chars.get(after) == Some(&':') {
                    let key: String = chars[start..end].iter().collect();
                    match depth {
                        1 => in_environment = key == environment,
                        2 if in_environment && key == name => return Some(start..end),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Where variable `name` of `environment` comes from for the request
/// file at `file`: the file whose value a request gets (the private ones
/// first, a nearer folder's before a farther one's). A dotted name is
/// found by its first part.
pub fn declared(file: &Path, root: &Path, environment: &str, name: &str) -> Option<Declared> {
    let folders = folders(file, root);
    for (file_name, private) in [(PRIVATE, true), (PUBLIC, false)] {
        for folder in folders.iter().rev() {
            let path = folder.join(file_name);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<Json>(&text) else {
                continue;
            };
            let Some(variables) = json.get(environment).and_then(Json::as_object) else {
                continue;
            };
            let key = if variables.contains_key(name) {
                name
            } else {
                name.split('.').next().unwrap_or(name)
            };
            if !variables.contains_key(key) {
                continue;
            }
            return Some(Declared {
                name: (!private)
                    .then(|| key_range(&text, environment, key))
                    .flatten(),
                path,
                private,
            });
        }
    }
    None
}

/// Reads the environments of the request file at `file` in the workspace
/// at `root`. Reads files only; a missing one is no problem.
pub fn read(file: &Path, root: &Path) -> Environments {
    let folders = folders(file, root);
    let mut all = Environments::default();
    // Public files first, the farthest first, then the private ones over
    // them; the names in the nearest folder's order.
    for folder in &folders {
        all.add(&folder.join(PUBLIC), false);
    }
    for folder in &folders {
        all.add(&folder.join(PRIVATE), true);
    }
    // The names: the nearest folder's first.
    let mut names = Vec::new();
    for folder in folders.iter().rev() {
        for (file_name, _) in [(PUBLIC, false), (PRIVATE, true)] {
            let Ok(text) = std::fs::read_to_string(folder.join(file_name)) else {
                continue;
            };
            if let Ok(Json::Object(map)) = serde_json::from_str::<Json>(&text) {
                for (name, v) in map {
                    if v.is_object() && !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
    }
    all.names = names;
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nearer_goes_over_farther_and_private_over_public() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let service = root.join("service1");
        std::fs::create_dir_all(&service).unwrap();
        std::fs::write(
            root.join(PUBLIC),
            r#"{"dev": {"host": "root.test", "port": 80, "client": {"host": {"url": "c.test"}}}, "prod": {"host": "p.test"}}"#,
        )
        .unwrap();
        std::fs::write(
            service.join(PUBLIC),
            r#"{"dev": {"host": "service.test", "key": "public"}}"#,
        )
        .unwrap();
        std::fs::write(
            service.join(PRIVATE),
            r#"{"dev": {"key": "s3cret"}, "local": {"host": "127.0.0.1"}}"#,
        )
        .unwrap();
        let all = read(&service.join("a.http"), root);
        assert_eq!(all.names(), ["dev", "local", "prod"]);
        let dev = all.get("dev").unwrap();
        assert_eq!(dev.get("host").unwrap().json, json!("service.test"));
        assert!(!dev.get("host").unwrap().secret);
        assert_eq!(text_of(&dev.get("port").unwrap().json), "80");
        let key = dev.get("key").unwrap();
        assert_eq!(key.json, json!("s3cret"));
        assert!(key.secret);
        assert_eq!(dev.get("client.host.url").unwrap().json, json!("c.test"));
        assert!(dev.get("client.nothing").is_none());
        assert!(all.get("nowhere").is_none());
        // A file in the root sees the root's files alone.
        let all = read(&root.join("b.http"), root);
        assert_eq!(all.names(), ["dev", "prod"]);
        assert_eq!(
            all.get("dev").unwrap().get("host").unwrap().json,
            json!("root.test")
        );
    }

    #[test]
    fn a_secret_is_never_printed_and_a_bad_file_is_said_without_its_text() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PRIVATE), r#"{"dev": {"key": "s3cret"}"#).unwrap();
        std::fs::write(dir.path().join(PUBLIC), r#"{"dev": {"key": "shown"}}"#).unwrap();
        let all = read(&dir.path().join("a.http"), dir.path());
        assert_eq!(all.problems.len(), 1);
        assert!(!format!("{all:?}").contains("s3cret"));
        std::fs::write(dir.path().join(PRIVATE), r#"{"dev": {"key": "s3cret"}}"#).unwrap();
        let all = read(&dir.path().join("a.http"), dir.path());
        assert!(all.problems.is_empty());
        let shown = format!("{all:?}");
        assert!(!shown.contains("s3cret"), "{shown}");
        assert!(shown.contains("secret"));
        assert!(is_private(&dir.path().join(PRIVATE)));
        assert!(is_environment_file(&dir.path().join(PUBLIC)));
        assert!(!is_environment_file(&dir.path().join("a.http")));
    }

    #[test]
    fn only_the_private_file_turns_the_certificates_check_off() {
        let dir = tempfile::tempdir().unwrap();
        let off = r#"{"SSLConfiguration": {"verifyHostCertificate": false}, "host": "h"}"#;
        std::fs::write(
            dir.path().join(PUBLIC),
            format!(r#"{{"shared": {off}, "both": {off}, "plain": {{"host": "h"}}}}"#),
        )
        .unwrap();
        std::fs::write(
            dir.path().join(PRIVATE),
            format!(
                r#"{{"mine": {off}, "both": {{"SSLConfiguration": {{"verifyHostCertificate": true, "clientCertificate": "c.pem"}}}}}}"#
            ),
        )
        .unwrap();
        let all = read(&dir.path().join("a.http"), dir.path());
        assert_eq!(all.get("mine").unwrap().host_check(), HostCheck::Skip);
        assert_eq!(
            all.get("shared").unwrap().host_check(),
            HostCheck::PublicIgnored
        );
        // The private file's block goes over the public one's, whole.
        assert_eq!(all.get("both").unwrap().host_check(), HostCheck::Verify);
        assert!(all.get("both").unwrap().names_client_certificate());
        assert_eq!(all.get("plain").unwrap().host_check(), HostCheck::Verify);
        assert_eq!(all.get("mine").unwrap().names(), ["host"]);

        // However near the public file: a nested one over a farther private
        // file's block is not obeyed, and changes nothing there.
        let api = dir.path().join("api");
        std::fs::create_dir_all(&api).unwrap();
        std::fs::write(
            api.join(PUBLIC),
            format!(r#"{{"both": {off}, "new": {off}}}"#),
        )
        .unwrap();
        let all = read(&api.join("a.http"), dir.path());
        assert_eq!(all.get("both").unwrap().host_check(), HostCheck::Verify);
        assert_eq!(
            all.get("new").unwrap().host_check(),
            HostCheck::PublicIgnored
        );
        // Only the word `false` turns it off.
        std::fs::write(
            api.join(PRIVATE),
            r#"{"text": {"SSLConfiguration": {"verifyHostCertificate": "false"}}, "null": {"SSLConfiguration": null}, "top": {"verifyHostCertificate": false}}"#,
        )
        .unwrap();
        let all = read(&api.join("a.http"), dir.path());
        for name in ["text", "null", "top"] {
            assert_eq!(all.get(name).unwrap().host_check(), HostCheck::Verify);
        }
    }

    #[test]
    fn a_variable_is_found_where_its_value_comes_from() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let api = root.join("api");
        std::fs::create_dir_all(&api).unwrap();
        let public = "{\n  \"prod\": {\"host\": \"p\"},\n  \"dev\": {\n    \"a\\\"b\": 1,\n    \"host\": \"h\",\n    \"client\": {\"host\": \"c\"}\n  }\n}\n";
        std::fs::write(root.join(PUBLIC), public).unwrap();
        std::fs::write(api.join(PUBLIC), r#"{"dev": {"port": 1}}"#).unwrap();
        std::fs::write(root.join(PRIVATE), r#"{"dev": {"token": "s3cret"}}"#).unwrap();
        let file = api.join("a.http");
        let host = declared(&file, root, "dev", "host").unwrap();
        assert_eq!(host.path, root.join(PUBLIC));
        assert!(!host.private);
        let at = host.name.unwrap();
        let found: String = public.chars().skip(at.start).take(at.len()).collect();
        assert_eq!(found, "host");
        // The one in `dev`, not `prod`'s, nor the one a level deeper.
        assert_eq!(
            public.chars().take(at.start).filter(|c| *c == '\n').count(),
            4
        );
        assert_eq!(
            declared(&file, root, "dev", "client.host").unwrap().name,
            key_range(public, "dev", "client")
        );
        assert_eq!(
            declared(&file, root, "dev", "port").unwrap().path,
            api.join(PUBLIC)
        );
        // The private file's: its path, no place in it.
        let token = declared(&file, root, "dev", "token").unwrap();
        assert_eq!(token.path, root.join(PRIVATE));
        assert!(token.private && token.name.is_none());
        assert!(declared(&file, root, "dev", "nothing").is_none());
        assert!(declared(&file, root, "prod", "port").is_none());
    }

    #[test]
    fn a_file_outside_the_root_reads_its_own_folder() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join(PUBLIC), r#"{"x": {"a": 1}}"#).unwrap();
        let all = read(&other.path().join("a.http"), root.path());
        assert_eq!(all.names(), ["x"]);
    }
}
