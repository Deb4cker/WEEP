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
    fn a_file_outside_the_root_reads_its_own_folder() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join(PUBLIC), r#"{"x": {"a": 1}}"#).unwrap();
        let all = read(&other.path().join("a.http"), root.path());
        assert_eq!(all.names(), ["x"]);
    }
}
