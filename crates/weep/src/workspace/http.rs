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
//! - The response as a document: the run tab's "Open response" row
//!   (`pack::run_offer`) writes the run's responses, in the request
//!   files' own form (`weep_http::show::response_document`), to a file in
//!   WEEP's cache (`http-responses/`, the owner's alone), opened
//!   read-only with its headers folded and its body painted by its
//!   content type through the request files' own layers; the file goes
//!   when its tab closes. Never inside the workspace.
//! - Editing help (`weep_http::edit`), through the hooks a SQL file's
//!   has (`workspace/sql_complete.rs`): completion of a `{{variable}}`'s
//!   name (the chosen environment's, the file's own, the dynamic ones), a
//!   method, a header's name and a few headers' values in the editor's
//!   popup; `go-to-declaration` on a `{{name}}` to the `@name` line or the
//!   environment file (the private one opened, its value not pointed at);
//!   a name nothing gives a value as a warning. The environment files are
//!   read for names off the main thread; no value is kept, shown or
//!   logged.
//!
//! Rule 4: nothing here shows or runs until a request file is open or in
//! the workspace, and nothing is sent until the user starts a request.

use super::console::ConsoleStatus;
use super::settings_menu::Selects;
use super::*;
use crate::document::{DocumentEvent, Problem, Severity};
use crate::editor::smart::Candidate;
use crate::selector_popup::{Choice, Entry};
use gpui::{Subscription, WeakEntity};
use std::sync::atomic::{AtomicU64, Ordering};
use weep_http::edit::{self, ItemKind};
use weep_lsp::lsp_types::{
    self as lsp, CompletionItem, CompletionItemKind, CompletionItemLabelDetails,
};
use weep_run::RunConfig;

/// The chars after which a request file's view asks for completion by
/// itself (beside a word typed): a variable's opening brace and a
/// dynamic variable's `$`.
const TRIGGERS: [char; 2] = ['{', '$'];

/// Bumped by each completion request; an older one's answer is dropped.
static EPOCH: AtomicU64 = AtomicU64::new(0);

/// The document's diagnostic source the unresolved names are under.
pub(super) const INSPECTIONS: &str = "weep-http-inspections";
/// How long after the last edit a request file is looked at again.
const INSPECT_DELAY: Duration = Duration::from_millis(500);

/// The folder of the response documents in WEEP's cache.
const RESPONSES: &str = "http-responses";

/// The response documents' folder, in WEEP's cache (the registries' rule,
/// which knows Windows' `%LOCALAPPDATA%`).
fn responses_dir() -> Option<PathBuf> {
    super::manifest::cache_dir(RESPONSES, |k| std::env::var_os(k))
}

/// Whether `path` is a response document WEEP wrote.
pub(super) fn is_response(path: &Path) -> bool {
    responses_dir().is_some_and(|dir| path.starts_with(dir))
}

/// A response document's file name for the run named `run`: the name
/// with what a file name cannot hold replaced.
fn response_file_name(run: &str) -> String {
    let mut name: String = run
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '#') {
                c
            } else {
                '_'
            }
        })
        .collect();
    name.truncate(name.char_indices().nth(60).map_or(name.len(), |(b, _)| b));
    let name = name.trim().trim_matches('.');
    let name = name.strip_suffix(".http").unwrap_or(name);
    let name = name.strip_suffix(".rest").unwrap_or(name);
    if name.is_empty() {
        "response.http".to_string()
    } else {
        format!("{name} response.http")
    }
}

/// The rows of a response document's status lines: where its headers
/// fold.
fn status_rows(document: &str) -> Vec<usize> {
    document
        .lines()
        .enumerate()
        .filter(|(row, line)| {
            weep_http::parse::is_status_line(line)
                && (*row == 0
                    || document
                        .lines()
                        .nth(row - 1)
                        .is_some_and(|above| above.starts_with("###")))
        })
        .map(|(row, _)| row)
        .collect()
}

/// Writes a response document for the owner alone; the folder is made
/// for it and is its alone.
fn write_response(folder: &Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    let path = folder.join(name);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    options.open(&path)?.write_all(text.as_bytes())?;
    Ok(path)
}

fn item_kind(kind: ItemKind) -> CompletionItemKind {
    match kind {
        ItemKind::Environment | ItemKind::InPlace => CompletionItemKind::VARIABLE,
        ItemKind::Dynamic => CompletionItemKind::FUNCTION,
        ItemKind::Method => CompletionItemKind::KEYWORD,
        ItemKind::Header => CompletionItemKind::FIELD,
        ItemKind::Value => CompletionItemKind::VALUE,
    }
}

/// The editor's candidates for the items, in their order on equal scores.
fn candidates(completion: edit::Completion) -> Vec<Candidate> {
    let replace = completion.replace;
    completion
        .items
        .into_iter()
        .enumerate()
        .map(|(i, it)| Candidate {
            item: CompletionItem {
                kind: Some(item_kind(it.kind)),
                label_details: it.detail.map(|detail| CompletionItemLabelDetails {
                    detail: None,
                    description: Some(detail.to_string()),
                }),
                sort_text: Some(format!("{i:05}")),
                filter_text: Some(it.label.clone()),
                insert_text: Some(it.insert),
                insert_text_format: Some(lsp::InsertTextFormat::PLAIN_TEXT),
                label: it.label,
                ..Default::default()
            },
            server: None,
            replace: Some(replace.clone()),
            additional: Vec::new(),
        })
        .collect()
}

/// Whether a completion popup comes by itself with `before` the two
/// chars before the caret: after a name's char, a `{{`, a `$` in a
/// variable, or a media type's `/`.
fn typed(before: (Option<char>, Option<char>)) -> bool {
    match before {
        (Some('{'), Some('{')) => true,
        (_, Some('{')) => false,
        (_, Some(c)) => c.is_alphanumeric() || matches!(c, '_' | '-' | '$' | '.' | '/'),
        _ => false,
    }
}

/// The selector's and the status item's words for no environment.
const NONE: &str = "No Environment";

pub(super) struct State {
    /// The chosen environment's name.
    environment: Option<String>,
    /// The request files' documents watched for names nothing gives, and
    /// the environment files' for their saves.
    docs: Vec<(WeakEntity<Document>, Subscription)>,
    /// The response documents opened, for the next one's folder.
    responses: usize,
}

impl State {
    pub(super) fn load(root: &Path) -> State {
        State {
            environment: Layout::load_http_environment(root),
            docs: Vec::new(),
            responses: 0,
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
        // A response document is no file to run or to choose for.
        (crate::pack::requests_file(&path) && !is_response(&path)).then_some(path)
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
        // Where a request file is: one in the workspace, or the one open.
        if !self.present.runs_type(weep_run::http::TYPE) && self.http_file(cx).is_none() {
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
        // What has a value depends on the environment.
        self.http_inspect_all(cx);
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
            ca_file: settings.weep_http_ca_file(),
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

impl Workspace {
    /// The click on a run tab's "Open response": the run's responses as
    /// a read-only document in WEEP's cache, its headers folded.
    pub(super) fn http_open_response(
        &mut self,
        view: &Entity<crate::run_tool::RunView>,
        cx: &mut Context<Self>,
    ) {
        let (output, name) = {
            let view = view.read(cx);
            (view.step_output(), view.name().to_string())
        };
        let Some(text) = weep_http::show::response_document(&output) else {
            return;
        };
        let Some(dir) = responses_dir() else {
            self.notify_error(
                "Cannot open the response",
                "WEEP has no cache folder to keep it in".to_string(),
                cx,
            );
            return;
        };
        self.http.responses += 1;
        let folder = dir.join(format!("{}-{}", std::process::id(), self.http.responses));
        let path = match write_response(&folder, &response_file_name(&name), &text) {
            Ok(path) => path,
            Err(e) => {
                self.notify_error(
                    "Cannot open the response",
                    format!("{}: {e}", dir.display()),
                    cx,
                );
                return;
            }
        };
        self.record_history(cx);
        self.open_path(path.clone(), false, cx);
        let editor = self
            .active_editor()
            .filter(|e| e.read(cx).path(cx).as_deref() == Some(path.as_path()))
            .cloned();
        if let Some(editor) = editor {
            let rows = status_rows(&text);
            editor.update(cx, |e, cx| {
                for row in rows.into_iter().rev() {
                    e.fold_at_row(row, cx);
                }
                e.goto(0, 0, cx);
            });
        }
        self.focus_active_editor(cx);
    }

    /// A document no tab shows any more: a response document's file goes
    /// with its tab, and its folder.
    pub(super) fn http_document_closed(&mut self, path: &Path) {
        if !is_response(path) {
            return;
        }
        let _ = std::fs::remove_file(path);
        if let Some(folder) = path.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }

    /// The window closes or WEEP quits: its response documents' files go
    /// as if their tabs had closed.
    pub(super) fn http_drop_responses(&mut self, cx: &App) {
        let open: Vec<PathBuf> = self
            .documents
            .iter()
            .filter_map(|d| d.read(cx).path.clone())
            .collect();
        for path in open {
            self.http_document_closed(&path);
        }
    }

    fn is_http_editor(&self, editor: &Entity<EditorView>, cx: &App) -> bool {
        editor
            .read(cx)
            .path(cx)
            .is_some_and(|p| crate::pack::requests_file(&p) && !is_response(&p))
    }

    /// Whether `editor` shows a request file, set up here for completion.
    pub(super) fn http_editor_created(
        &mut self,
        editor: &Entity<EditorView>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_http_editor(editor, cx) {
            return false;
        }
        editor.update(cx, |e, cx| {
            e.set_smart(true, TRIGGERS.to_vec(), Vec::new(), cx)
        });
        true
    }

    /// A request file's view: its requests go to no server.
    pub(super) fn http_owns(&self, editor: &Entity<EditorView>, cx: &App) -> bool {
        self.is_http_editor(editor, cx)
    }

    /// Completion at the caret of a request file's view. The chosen
    /// environment's files are read off the main thread for its
    /// variables' names; nothing of their values leaves that thread.
    pub(super) fn http_completion(
        &mut self,
        editor: &Entity<EditorView>,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = editor.read(cx).path(cx) else {
            return;
        };
        let (text, caret, version) = editor.update(cx, |e, cx| {
            let caret = e.caret(cx);
            let b = &e.document.read(cx).buffer;
            (b.text(), caret, b.version())
        });
        let mut before = text.chars().take(caret).skip(caret.saturating_sub(2));
        let before = match (before.next(), before.next()) {
            (one, None) => (None, one),
            two => two,
        };
        if !explicit && !typed(before) {
            return;
        }
        let root = self.root.clone();
        let chosen = self.http.environment.clone();
        let epoch = EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
        let editor = editor.clone();
        cx.spawn(async move |this, cx| {
            let completion = cx
                .background_spawn(async move {
                    let environments = chosen
                        .as_deref()
                        .map(|_| weep_http::env::read(&path, &root));
                    let variables = environments
                        .as_ref()
                        .zip(chosen.as_deref())
                        .and_then(|(all, name)| all.get(name));
                    edit::complete(&text, caret, variables)
                })
                .await;
            if EPOCH.load(Ordering::SeqCst) != epoch {
                return;
            }
            let candidates = candidates(completion);
            let _ = this.update(cx, |_, cx| {
                editor.update(cx, |e, cx| {
                    e.show_completions(candidates, version, false, explicit, cx)
                })
            });
        })
        .detach();
    }

    /// `go-to-declaration` (and Ctrl+click) on a `{{name}}` of a request
    /// file: the environment file that gives the chosen environment's
    /// value (the public one at the name; the private one opened, nothing
    /// in it selected), else the file's own `@name` line. Whether the
    /// place was a variable's (the servers are not asked then).
    pub(super) fn http_declaration(
        &mut self,
        editor: &Entity<EditorView>,
        offset: Option<usize>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_http_editor(editor, cx) {
            return false;
        }
        let Some(path) = editor.read(cx).path(cx) else {
            return false;
        };
        let (text, caret) = editor.update(cx, |e, cx| {
            let caret = offset.unwrap_or_else(|| e.caret(cx));
            (e.document.read(cx).buffer.text(), caret)
        });
        let Some(used) = edit::use_at(&text, caret) else {
            return false;
        };
        if used.name.starts_with('$') {
            return true;
        }
        // The environment's value goes over the file's own, so its place
        // is the declaration where it has one.
        let from_environment = self
            .http
            .environment
            .as_deref()
            .and_then(|chosen| weep_http::env::declared(&path, &self.root, chosen, &used.name));
        if let Some(declared) = from_environment {
            self.record_history(cx);
            self.open_path(declared.path.clone(), false, cx);
            let opened = self
                .active_editor()
                .filter(|e| e.read(cx).path(cx).as_deref() == Some(declared.path.as_path()))
                .cloned();
            if let (Some(opened), Some(name)) = (opened, declared.name) {
                opened.update(cx, |e, cx| e.select_range(name, cx));
            }
            self.focus_active_editor(cx);
            return true;
        }
        match edit::declared_in_file(&text, &used.name) {
            Some(name) => {
                self.record_history(cx);
                editor.update(cx, |e, cx| e.select_range(name, cx));
            }
            None => self.notify(
                Level::Info,
                "No declaration",
                Some(match self.http.environment.as_deref() {
                    Some(chosen) => format!(
                        "{{{{{}}}}} is in no \"@name = value\" line of this file and not in the environment \"{chosen}\"",
                        used.name
                    ),
                    None => format!(
                        "{{{{{}}}}} is in no \"@name = value\" line of this file, and no environment is chosen",
                        used.name
                    ),
                }),
                cx,
            ),
        }
        true
    }

    /// A document was made: a response document is read-only; a request
    /// file's is looked at for names nothing gives a value, now and after
    /// its edits; an environment file's save has them all looked at again.
    pub(super) fn http_document_opened(&mut self, doc: &Entity<Document>, cx: &mut Context<Self>) {
        let Some(path) = doc.read(cx).path.clone() else {
            return;
        };
        if is_response(&path) {
            doc.update(cx, |d, cx| d.hold_read_only(cx));
            return;
        }
        let environment_file = weep_http::env::is_environment_file(&path);
        if !environment_file && !crate::pack::requests_file(&path) {
            return;
        }
        let events = cx.subscribe(
            doc,
            move |this, doc, event: &DocumentEvent, cx| match event {
                DocumentEvent::Saved if environment_file => this.http_inspect_all(cx),
                DocumentEvent::Changed if !environment_file => {
                    this.http_inspect(&doc, INSPECT_DELAY, cx)
                }
                _ => {}
            },
        );
        self.http.docs.retain(|(d, _)| d.upgrade().is_some());
        self.http.docs.push((doc.downgrade(), events));
        if !environment_file {
            self.http_inspect(doc, Duration::ZERO, cx);
        }
    }

    /// Every open request file looked at again: the environment was
    /// chosen, or an environment file saved.
    fn http_inspect_all(&mut self, cx: &mut Context<Self>) {
        let docs: Vec<Entity<Document>> = self
            .http
            .docs
            .iter()
            .filter_map(|(d, _)| d.upgrade())
            .collect();
        for doc in docs {
            let request_file = doc
                .read(cx)
                .path
                .as_deref()
                .is_some_and(|p| !weep_http::env::is_environment_file(p));
            if request_file {
                self.http_inspect(&doc, Duration::ZERO, cx);
            }
        }
    }

    /// Looks at a request file after `delay`, unless it was edited
    /// meanwhile: each `{{name}}` nothing gives a value is a warning.
    fn http_inspect(&mut self, doc: &Entity<Document>, delay: Duration, cx: &mut Context<Self>) {
        let Some(path) = doc.read(cx).path.clone() else {
            return;
        };
        let version = doc.read(cx).buffer.version();
        let doc = doc.clone();
        cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let Ok(Some((text, root, chosen))) = this.update(cx, |this, cx| {
                let d = doc.read(cx);
                (d.buffer.version() == version).then(|| {
                    (
                        d.buffer.text(),
                        this.root.clone(),
                        this.http.environment.clone(),
                    )
                })
            }) else {
                return;
            };
            let found = cx
                .background_spawn(async move {
                    let environments = chosen
                        .as_deref()
                        .map(|_| weep_http::env::read(&path, &root));
                    let variables = chosen.as_deref().map(|name| {
                        let found = environments.as_ref().and_then(|all| all.get(name));
                        (name, found.cloned().unwrap_or_default())
                    });
                    edit::unresolved(&text, variables.as_ref().map(|(name, v)| (*name, v)))
                })
                .await;
            let _ = this.update(cx, |_, cx| {
                doc.update(cx, |d, cx| {
                    if d.buffer.version() == version {
                        let problems = found
                            .into_iter()
                            .map(|u| Problem {
                                range: u.range,
                                message: u.message,
                                severity: Severity::Warning,
                                unused: false,
                                deprecated: false,
                                diagnostic: None,
                            })
                            .collect();
                        d.set_diagnostics_from(INSPECTIONS, version, problems, cx);
                    }
                })
            });
        })
        .detach();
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
    fn a_response_document_is_named_for_its_run_and_folds_at_its_status_lines() {
        assert_eq!(
            response_file_name("List the users"),
            "List the users response.http"
        );
        assert_eq!(
            response_file_name("users.http #3"),
            "users.http #3 response.http"
        );
        assert_eq!(response_file_name("a/b\\c:d"), "a_b_c_d response.http");
        assert_eq!(response_file_name("../.."), "_ response.http");
        assert_eq!(response_file_name(""), "response.http");
        assert!(response_file_name(&"x".repeat(500)).len() < 80);
        assert_eq!(
            status_rows("HTTP/1.1 200 OK\na: b\n\nHTTP/1.1 500 in a body\n"),
            [0]
        );
        assert_eq!(
            status_rows("### a\nHTTP/1.1 200 OK\n\nx\n\n### b\nHTTP/1.1 404 Not Found\n"),
            [1, 6]
        );
    }

    #[test]
    fn the_popup_comes_by_itself_after_a_names_char_or_two_braces() {
        assert!(typed((Some('{'), Some('{'))));
        assert!(!typed((Some(' '), Some('{'))));
        assert!(typed((Some('{'), Some('$'))));
        assert!(typed((Some(' '), Some('G'))));
        assert!(typed((Some('n'), Some('/'))));
        assert!(!typed((Some(':'), Some(' '))));
        assert!(!typed((None, None)));
    }

    #[test]
    fn the_items_keep_their_order_and_say_where_a_name_is_from() {
        let mut variables = weep_http::env::Variables::default();
        variables.insert("base", serde_json::json!("http://h"), false);
        variables.insert("token", serde_json::json!("s3cret"), true);
        let text = "@own = 1\nGET {{";
        let c = candidates(edit::complete(text, text.chars().count(), Some(&variables)));
        assert_eq!(c[0].item.label, "base");
        assert_eq!(c[0].item.insert_text.as_deref(), Some("base}}"));
        assert_eq!(c[0].item.kind, Some(CompletionItemKind::VARIABLE));
        assert_eq!(
            c[0].item
                .label_details
                .as_ref()
                .unwrap()
                .description
                .as_deref(),
            Some("environment")
        );
        assert_eq!(c[2].item.label, "own");
        assert_eq!(c[0].replace, Some(15..15));
        // Names only: the private file's value is nowhere in the rows.
        assert!(!format!("{c:?}").contains("s3cret"));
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
