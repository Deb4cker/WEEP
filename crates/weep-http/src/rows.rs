//! WEEP's own run.json type `weep.http`: a request file's request as a
//! run configuration, and the rows a request file's run icons start.
//!
//! ```json
//! { "type": "weep.http", "name": "login", "file": "api/users.http",
//!   "request": "login", "environmentName": "dev" }
//! ```
//!
//! `file` is relative to the workspace's root. `request` is a request's
//! name or `#3` for the third; without it every request of the file runs
//! in order. `environmentName` names one of the file's environments
//! (`environment` is Fleet's field for a row's variables); without it the
//! workspace's chosen one is used (the app adds it at the start).

use crate::call::Call;
use crate::parse::{self, HttpFile, Pick, Request};
use serde_json::{json, Value};
use std::ops::Range;
use std::path::Path;

pub const TYPE: &str = "weep.http";

pub fn is_row(kind: &str) -> bool {
    kind == TYPE
}

/// A row's own fields, variables already expanded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    pub file: Option<String>,
    pub request: Option<String>,
    pub environment: Option<String>,
}

/// The launcher's call a row makes.
pub fn call(fields: &Fields, root: &Path) -> Result<Call, String> {
    let file = fields
        .file
        .as_deref()
        .ok_or("A weep.http row needs \"file\": the request file, relative to the workspace")?;
    let file = root.join(file);
    // A request file outside the workspace is its own folder's: its
    // environment files are that folder's, a `< file` body may be a file
    // in or under it, and the workspace's files are none of its.
    let root = match file.parent() {
        Some(own) if !file.starts_with(root) => own,
        _ => root,
    };
    Ok(Call {
        root: root.to_path_buf(),
        file,
        request: fields.request.as_deref().map(Pick::parse),
        environment: fields.environment.clone(),
        ..Call::default()
    })
}

/// The file as a row names it: relative to the root with `/` where it is
/// inside, else whole.
fn file_field(path: &Path, root: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rel) => rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => path.display().to_string(),
    }
}

/// What a request's row and tab are called: its name, else the file's
/// name and its place. Never its address, which may carry a value.
pub fn row_name(path: &Path, request: &Request) -> String {
    match &request.name {
        Some(name) => name.text.clone(),
        None => format!(
            "{} #{}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            request.number
        ),
    }
}

/// The row that runs `request` of the file at `path`.
pub fn row(path: &Path, root: &Path, file: &HttpFile, request: &Request) -> Value {
    json!({
        "type": TYPE,
        "name": row_name(path, request),
        "file": file_field(path, root),
        "request": file.pick_of(request).text(),
    })
}

/// A request file's run icons: each request's line with the row it
/// starts. Reads `text` alone and starts nothing.
pub fn places(path: &Path, root: &Path, text: &str) -> Vec<(Range<usize>, Value)> {
    let file = parse::parse(text);
    file.requests
        .iter()
        .map(|request| (request.line.clone(), row(path, root, &file, request)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_requests_as_rows() {
        let root = Path::new("/w");
        let path = root.join("api").join("users.http");
        let text = "### login\nPOST http://h/login\n\n###\nGET http://h/{{token}}\n";
        let found = places(&path, root, text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, 10..29);
        assert_eq!(
            found[0].1,
            json!({"type": "weep.http", "name": "login", "file": "api/users.http", "request": "login"})
        );
        // No name: the file's name and the place, never the address.
        assert_eq!(
            found[1].1,
            json!({"type": "weep.http", "name": "users.http #2", "file": "api/users.http", "request": "#2"})
        );
    }

    #[test]
    fn a_row_as_the_launchers_call() {
        let root = Path::new("/w");
        let fields = Fields {
            file: Some("api/users.http".into()),
            request: Some("#2".into()),
            environment: Some("dev".into()),
        };
        let call = call(&fields, root).unwrap();
        assert_eq!(call.file, root.join("api/users.http"));
        assert_eq!(call.request, Some(Pick::Number(2)));
        assert_eq!(call.environment.as_deref(), Some("dev"));
        // A file outside the workspace runs in its own folder.
        let outside = Fields {
            file: Some("/elsewhere/api/a.http".into()),
            ..Fields::default()
        };
        let call = super::call(&outside, root).unwrap();
        assert_eq!(call.file, Path::new("/elsewhere/api/a.http"));
        assert_eq!(call.root, Path::new("/elsewhere/api"));
        assert_eq!(
            places(Path::new("/elsewhere/api/a.http"), root, "GET http://h/\n")[0].1["file"],
            "/elsewhere/api/a.http"
        );
        assert!(super::call(&Fields::default(), root)
            .unwrap_err()
            .contains("\"file\""));
        assert!(is_row("weep.http"));
        assert!(!is_row("command"));
    }
}
