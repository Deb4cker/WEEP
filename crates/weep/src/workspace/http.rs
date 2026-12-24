//! The HTTP client's app side (`docs/http.md`): a request file's requests
//! run through the common run seams (`pack::file_places` puts a run icon
//! on each request's line; a click starts a `weep.http` row, whose
//! launcher prints the response into a run tab). What is here is the
//! rest:
//!
//! - The environment the workspace's requests run with: chosen in Fleet's
//!   selector form (`weep/http/select-environment`, and a click on the
//!   status bar's item while a request file is the active editor), kept
//!   by its name in `layout.json`, handed to the launcher at each start.
//!   The values stay in the environment files, which only the launcher
//!   reads.
//! - The user's own `weep.http.*` keys on each start.
//! - `run/run-in-context` with the caret anywhere in a request.
//! - The request file's unsaved text written before a start.
//!
//! Rule 4: nothing here shows or runs until a request file is in the
//! workspace, and nothing is sent until the user starts a request.

use super::console::ConsoleStatus;
use super::settings_menu::Selects;
use super::*;
use crate::selector_popup::{Choice, Entry};
use weep_run::RunConfig;

/// The selector's and the status item's words for no environment.
const NONE: &str = "No Environment";

pub(super) struct State {
    /// The chosen environment's name.
    environment: Option<String>,
}

impl State {
    pub(super) fn load(root: &Path) -> State {
        State {
            environment: Layout::load_http_environment(root),
        }
    }
}

/// The selector's rows: no environment first, then the file's own.
fn environment_entries(names: &[String]) -> Vec<Entry> {
    let mut entries = vec![Entry::Choice(Choice {
        key: String::new(),
        name: NONE.to_string(),
    })];
    if !names.is_empty() {
        entries.push(Entry::Separator);
    }
    entries.extend(names.iter().map(|name| {
        Entry::Choice(Choice {
            key: name.clone(),
            name: name.clone(),
        })
    }));
    entries
}

/// The status item's text and tooltip.
fn status_words(chosen: Option<&str>) -> (String, String) {
    match chosen {
        Some(name) => (
            name.to_string(),
            format!("Requests run with the environment \"{name}\". Click to choose another"),
        ),
        None => (
            NONE.to_string(),
            "Requests run with no environment. Click to choose one".to_string(),
        ),
    }
}

/// The request the caret (a char offset) is in: the last that starts at
/// or before it, the first for a caret above them all.
fn request_at(file: &weep_http::HttpFile, caret: usize) -> Option<&weep_http::Request> {
    file.requests
        .iter()
        .rev()
        .find(|r| r.line.start <= caret)
        .or_else(|| file.requests.first())
}

impl Workspace {
    /// The active editor's file, when it is a request file.
    fn http_file(&self, cx: &App) -> Option<PathBuf> {
        let path = self.active_editor()?.read(cx).path(cx)?;
        crate::pack::requests_file(&path, &self.present).then_some(path)
    }

    /// The status bar's item, while a request file is the active editor.
    pub(in crate::workspace) fn http_status(&self, cx: &App) -> Option<ConsoleStatus> {
        self.http_file(cx)?;
        let (text, tooltip) = status_words(self.http.environment.as_deref());
        Some(ConsoleStatus {
            text: text.into(),
            tooltip: tooltip.into(),
            bad: false,
        })
    }

    /// A click on the status bar's last item: a request file's
    /// environment, else a SQL file's connection.
    pub(in crate::workspace) fn file_status_clicked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.http_file(cx).is_some() && self.console_status(cx).is_none() {
            self.select_http_environment(&SelectHttpEnvironment, window, cx);
        } else {
            self.console_status_clicked(window, cx);
        }
    }

    /// `weep/http/select-environment`: the environments of the active
    /// request file (its folder's environment files and those above it),
    /// in Fleet's selector. Reads the files' names of environments; no
    /// value is shown.
    fn select_http_environment(
        &mut self,
        _: &SelectHttpEnvironment,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.present.runs_type(weep_run::http::TYPE) {
            cx.propagate();
            return;
        }
        let Some(path) = self.http_file(cx) else {
            self.notify(
                Level::Info,
                "No request file",
                Some(
                    "Open a .http or .rest file to choose the environment its requests run with"
                        .into(),
                ),
                cx,
            );
            return;
        };
        let environments = weep_http::env::read(&path, &self.root);
        let current = self.http.environment.clone().unwrap_or_default();
        self.open_selector(
            Selects::HttpEnvironment,
            "HTTP Environment",
            "Select environment",
            environment_entries(environments.names()),
            current,
            "No environments found",
            cx,
        );
    }

    /// The selector's choice: kept with the workspace's layout.
    pub(super) fn http_environment_chosen(&mut self, key: &str, cx: &mut Context<Self>) {
        let name = Some(key).filter(|k| !k.is_empty());
        self.http.environment = name.map(str::to_string);
        Layout::save_http_environment(&self.root, name);
        cx.notify();
    }

    /// What a `weep.http` row's start adds to its call: the chosen
    /// environment and the user's own settings (never a workspace's).
    pub(super) fn http_start(&self, cx: &App) -> weep_run::http::Start {
        let settings = Self::settings(cx);
        weep_run::http::Start {
            environment: self.http.environment.clone(),
            follow_redirects: settings.weep_http_follow_redirects(),
            timeout: settings.weep_http_timeout(),
            outside_files: settings.weep_http_files_outside_workspace(),
            system_environment: settings.weep_http_system_environment(),
        }
    }

    /// Before a `weep.http` row starts: its request file's unsaved text is
    /// written, since the launcher reads the file.
    pub(super) fn http_before_start(&mut self, config: &RunConfig, cx: &mut Context<Self>) {
        if !weep_run::http::is_row(&config.kind) {
            return;
        }
        let Some(file) = config.rest.get("file").and_then(|v| v.as_str()) else {
            return;
        };
        let path = self.root.join(file);
        let open: Vec<EntityId> = self
            .documents
            .iter()
            .filter(|d| d.read(cx).path.as_deref() == Some(path.as_path()))
            .map(|d| d.entity_id())
            .collect();
        self.save_documents(&open, cx);
    }

    /// In a request file, the row of the request the caret is in
    /// (`run/run-in-context` anywhere in a request, not only on its
    /// first line).
    pub(super) fn http_request_at_caret(&self, cx: &App) -> Option<RunConfig> {
        let path = self.http_file(cx)?;
        let editor = self.active_editor()?.read(cx);
        let text = editor.document.read(cx).buffer.text();
        let file = weep_http::parse(&text);
        let request = request_at(&file, editor.cursor.selection.head)?;
        let row = weep_http::rows::row(&path, &self.root, &file, request);
        serde_json::from_value(row).ok()
    }
}

/// The HTTP client's action on the workspace's root.
pub(in crate::workspace) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::select_http_environment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selector_lists_no_environment_then_the_files_own() {
        let entries = environment_entries(&["dev".to_string(), "prod".to_string()]);
        assert_eq!(entries.len(), 4);
        assert!(matches!(&entries[0], Entry::Choice(c) if c.key.is_empty() && c.name == NONE));
        assert_eq!(entries[1], Entry::Separator);
        assert!(matches!(&entries[3], Entry::Choice(c) if c.key == "prod"));
        assert_eq!(environment_entries(&[]).len(), 1);
    }

    #[test]
    fn the_status_item_names_the_environment() {
        assert_eq!(status_words(None).0, "No Environment");
        let (text, tooltip) = status_words(Some("dev"));
        assert_eq!(text, "dev");
        assert!(tooltip.contains("\"dev\""));
    }

    #[test]
    fn the_caret_anywhere_in_a_request_names_it() {
        let text = "# top\n### a\nGET http://h/1\nX: y\n\nbody\n\n### b\nGET http://h/2\n";
        let file = weep_http::parse(text);
        let at = |needle: &str| {
            let caret = text.find(needle).unwrap();
            request_at(&file, caret).map(|r| r.number)
        };
        assert_eq!(at("# top"), Some(1));
        assert_eq!(at("GET http://h/1"), Some(1));
        assert_eq!(at("body"), Some(1));
        // The second's separator is still the first's end.
        assert_eq!(at("### b"), Some(1));
        assert_eq!(at("GET http://h/2"), Some(2));
        assert_eq!(request_at(&file, text.len()).map(|r| r.number), Some(2));
        assert!(request_at(&weep_http::parse(""), 0).is_none());
    }
}
