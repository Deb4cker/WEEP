//! Helix mode in the app (WEEP's own `weep.helix.enabled`, off by default):
//! `weep-helix`'s engine in vim mode's place. The two share one path
//! through the app, the engine speaking weep-vim's keys and effects: the
//! view's side is `editor/vim.rs` (the state holds either engine's view),
//! the workspace's `workspace/vim.rs` (the interceptor, the effects, the
//! status bar). Here is what differs:
//!
//! - **Which acts**: one modal mode at a time, Helix mode with both
//!   switched on (`weep_settings::helix::modal`), said once ([`tick`]).
//! - **The keys**: a keystroke as the engine's [`Key`] with Alt kept
//!   ([`key_of`]: Helix's `Alt-s`, `Alt-;`, `Alt-C`), and where it goes
//!   ([`route`]): a plain key to the engine, or in insert mode to the text
//!   input; an Alt chord to the engine only where the keymaps bind it; a
//!   Ctrl chord only when `weep.helix.ctrlKeys` (else
//!   `HELIX_CTRL_CHORDS`) names it, but every one while a prompt is open.
//! - **The config**: a Helix `config.toml`'s `[keys]` tables and the
//!   `[editor]` options the engine has ([`config_file`]):
//!   `weep.helix.configFile` if set, else `helix.toml` in WEEP's config
//!   folder, else Helix's own `~/.config/helix/config.toml` for its `[keys]`
//!   alone; read at the start and whenever it changes, never written. What
//!   it names that WEEP lacks is said once a load.
//! - **The tree**: [`Tree`], the document's syntax nodes and symbols as
//!   the engine's [`weep_helix::Syntax`].
//!
//! With the setting off nothing here runs.

use crate::settings::AppSettings;
use crate::vim::Route;
use crate::vim_rc::{expand, shown, stamp, Notice};
use gpui::{App, BorrowAppContext, Global, Keystroke};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use weep_helix::{Helix, Key, KeyCode, ObjectKind};
use weep_settings::helix::{BOTH_MODES_NOTICE, HELIX_CTRL_CHORDS};
use weep_syntax::symbols::{Symbol, SymbolKind};
use weep_vim::Mode;

/// The one [`Helix`] of the app: registers, keymaps, options.
#[derive(Default)]
pub struct HelixGlobal {
    pub helix: Helix,
}

impl Global for HelixGlobal {}

/// Whether Helix mode is the modal mode in use, read live.
pub fn enabled(cx: &App) -> bool {
    cx.try_global::<AppSettings>()
        .is_some_and(|s| s.settings.helix_acts())
}

/// Takes the global for `f`, made the first time it is asked for.
pub fn with<R>(cx: &mut App, f: impl FnOnce(&mut Helix, &mut App) -> R) -> R {
    if !cx.has_global::<HelixGlobal>() {
        cx.set_global(HelixGlobal::default());
    }
    cx.update_global::<HelixGlobal, R>(|g, cx| f(&mut g.helix, cx))
}

/// `weep.helix.keyHints`: the popup of a pending key's continuations.
pub fn key_hints(cx: &App) -> bool {
    cx.try_global::<AppSettings>()
        .is_some_and(|s| s.settings.weep_helix_key_hints())
}

/// The Ctrl chords Helix mode takes from the keymap.
pub fn ctrl_chords(cx: &App) -> Vec<char> {
    cx.try_global::<AppSettings>()
        .and_then(|s| s.settings.weep_helix_ctrl_keys())
        .unwrap_or_else(|| HELIX_CTRL_CHORDS.to_vec())
}

/// The char Shift makes of `c` on a US layout: an Alt chord comes with no
/// typed char, only its key and Shift (`Alt-:` as Alt+Shift+`;`).
pub fn us_shifted(c: char) -> char {
    const PAIRS: &str = "1!2@3#4$5%6^7&8*9(0)-_=+[{]}\\|;:'\",<.>/?`~";
    let mut chars = PAIRS.chars();
    while let (Some(plain), Some(shifted)) = (chars.next(), chars.next()) {
        if plain == c {
            return shifted;
        }
    }
    c.to_ascii_uppercase()
}

/// A keystroke as the engine's key: vim mode's (`crate::vim::key_of`), and
/// an Alt chord by the char its key types without Alt.
pub fn key_of(k: &Keystroke) -> Option<Key> {
    if !k.modifiers.alt {
        return crate::vim::key_of(k);
    }
    let mut plain = k.clone();
    plain.modifiers.alt = false;
    // What Alt made of the key (a composed char on some layouts) is not it.
    plain.key_char = None;
    let mut key = crate::vim::key_of(&plain)?;
    if let KeyCode::Char(c) = key.code {
        if plain.modifiers.shift && !key.ctrl {
            key.code = KeyCode::Char(us_shifted(c.to_ascii_lowercase()));
        }
        key.shift = false;
    }
    key.alt = true;
    Some(key)
}

/// Where `key` goes in an editor with Helix mode on: `mode` the view's
/// mode in vim's terms (`HelixView::vim_mode`), `popup` a popup up that
/// Escape closes (its named keys stay its own), `takes` whether the engine
/// has a meaning for the key now (`Helix::takes`), `chords` the Ctrl chords
/// it may take.
pub fn route(key: Option<Key>, mode: Mode, popup: bool, takes: bool, chords: &[char]) -> Route {
    let Some(key) = key else {
        return Route::Keymap;
    };
    let engine = |yes: bool| if yes { Route::Engine } else { Route::Keymap };
    match key.code {
        KeyCode::Char(_) if key.alt => engine(takes),
        // A prompt's line editing has every Ctrl chord (Ctrl+E, Ctrl+K).
        KeyCode::Char(_) if key.ctrl && mode == Mode::CommandLine => Route::Engine,
        KeyCode::Char(c) if key.ctrl => engine(takes && chords.contains(&c)),
        KeyCode::Char(_) if mode == Mode::Insert => Route::TextInput,
        KeyCode::Char(_) => Route::Engine,
        _ if key.ctrl && !key.alt => Route::Keymap,
        _ if popup => Route::Keymap,
        _ => engine(takes),
    }
}

// ---- the tree ---------------------------------------------------------------------

/// The document's tree and symbols as they were before a key, in chars.
pub struct Tree {
    pub nodes: Option<weep_syntax::nodes::Nodes>,
    /// The text the tree is of, for bytes and chars both ways.
    pub text: String,
    pub functions: Vec<Range<usize>>,
    pub classes: Vec<Range<usize>>,
    pub comments: Vec<Range<usize>>,
}

/// Which of the engine's objects a symbol is, if any.
pub fn object_kind(kind: SymbolKind) -> Option<ObjectKind> {
    match kind {
        SymbolKind::Function | SymbolKind::Method => Some(ObjectKind::Function),
        SymbolKind::Struct
        | SymbolKind::Class
        | SymbolKind::Enum
        | SymbolKind::Trait
        | SymbolKind::Impl
        | SymbolKind::Type => Some(ObjectKind::Class),
        _ => None,
    }
}

impl Tree {
    /// From a text, its nodes, symbols and comments (byte ranges).
    pub fn new(
        text: String,
        nodes: Option<weep_syntax::nodes::Nodes>,
        symbols: &[Symbol],
        comments: Vec<Range<usize>>,
    ) -> Tree {
        let mut tree = Tree {
            nodes,
            text,
            functions: Vec::new(),
            classes: Vec::new(),
            comments: Vec::new(),
        };
        for s in symbols {
            let range = tree.chars(s.start..s.end.max(s.start));
            match object_kind(s.kind) {
                Some(ObjectKind::Function) => tree.functions.push(range),
                Some(ObjectKind::Class) => tree.classes.push(range),
                _ => {}
            }
        }
        tree.comments = comments.into_iter().map(|c| tree.chars(c)).collect();
        for list in [&mut tree.functions, &mut tree.classes, &mut tree.comments] {
            list.sort_by_key(|r| (r.start, r.end));
        }
        tree
    }

    fn byte(&self, at: usize) -> usize {
        self.text
            .char_indices()
            .nth(at)
            .map_or(self.text.len(), |(b, _)| b)
    }

    fn bytes(&self, range: Range<usize>) -> Range<usize> {
        self.byte(range.start)..self.byte(range.end)
    }

    fn chars(&self, range: Range<usize>) -> Range<usize> {
        let end = range.end.min(self.text.len());
        let start = range.start.min(end);
        let before = self.text[..start].chars().count();
        before..before + self.text[start..end].chars().count()
    }
}

impl weep_helix::Syntax for Tree {
    fn expand(&self, range: Range<usize>) -> Option<Range<usize>> {
        let found = self.nodes.as_ref()?.expand(self.bytes(range))?;
        Some(self.chars(found))
    }

    fn shrink(&self, range: Range<usize>, at: usize) -> Option<Range<usize>> {
        let found = self
            .nodes
            .as_ref()?
            .shrink(self.bytes(range), self.byte(at))?;
        Some(self.chars(found))
    }

    fn sibling(&self, range: Range<usize>, next: bool) -> Option<Range<usize>> {
        let found = self.nodes.as_ref()?.sibling(self.bytes(range), next)?;
        Some(self.chars(found))
    }

    fn objects(&self, kind: ObjectKind) -> Vec<Range<usize>> {
        match kind {
            ObjectKind::Function => self.functions.clone(),
            ObjectKind::Class => self.classes.clone(),
            ObjectKind::Comment => self.comments.clone(),
        }
    }
}

// ---- the config ------------------------------------------------------------------

/// WEEP's own config file's name in its config folder.
const CONFIG_NAME: &str = "helix.toml";

/// The lines of a load's notification at most, "and N more" one of them.
const SHOWN_LINES: usize = 3;

/// The config Helix mode reads, and whether its `[editor]` options are
/// taken too: `setting` (`weep.helix.configFile`) when given, whether or
/// not it is there yet; else `helix.toml` in WEEP's config folder; else
/// Helix's own `config.toml` in `helix_dir` (its config folder), for its
/// `[keys]` tables alone, whichever `exists` first.
pub fn config_file(
    setting: Option<&str>,
    config: Option<&Path>,
    home: Option<&Path>,
    helix_dir: Option<&Path>,
    exists: impl Fn(&Path) -> bool,
) -> Option<(PathBuf, bool)> {
    if let Some(setting) = setting {
        return expand(setting, home, config).map(|p| (p, true));
    }
    let own = config.map(|c| (c.join(CONFIG_NAME), true));
    let helix = helix_dir.map(|d| (d.join("config.toml"), false));
    [own, helix].into_iter().flatten().find(|(p, _)| exists(p))
}

/// The file `weep/helix/edit-config` opens: the setting's or WEEP's own
/// `helix.toml`, made when missing; never Helix's own file, which WEEP
/// only reads.
pub fn config_file_to_edit(
    setting: Option<&str>,
    config: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    match setting {
        Some(setting) => expand(setting, home, config),
        None => config.map(|c| c.join(CONFIG_NAME)),
    }
}

/// Helix's own config folder: `$XDG_CONFIG_HOME/helix`, else
/// `~/.config/helix` (`%AppData%\helix` on Windows).
pub fn helix_dir(
    xdg: Option<&Path>,
    appdata: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    if cfg!(windows) {
        return appdata.map(|a| a.join("helix"));
    }
    xdg.map(|x| x.join("helix"))
        .or_else(|| home.map(|h| h.join(".config").join("helix")))
}

/// What a new `helix.toml` starts with.
pub const CONFIG_TEMPLATE: &str =
    "# WEEP's Helix mode reads this file as Helix reads its config.toml:\n\
# the [keys.normal], [keys.select] and [keys.insert] tables, and the\n\
# [editor] options it has (docs/helix.md lists them).\n\
#\n\
# [keys.normal]\n\
# C-s = \":w\"\n\
# g = { a = \"code_action\" }\n";

/// The notification for a load of `path` that passed over `said`: its
/// title and its text, the first lines and how many more. None with
/// nothing passed over.
pub fn summary(path: &Path, home: Option<&Path>, said: &[String]) -> Option<(String, String)> {
    let n = said.len();
    if n == 0 {
        return None;
    }
    let title = format!("Helix config: {} not used", shown(path, home));
    let first = if n <= SHOWN_LINES { n } else { SHOWN_LINES - 1 };
    let mut lines: Vec<String> = said[..first].to_vec();
    if first < n {
        lines.push(format!("and {} more", n - first));
    }
    Some((title, lines.join("\n")))
}

/// What a load found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loaded {
    /// Helix mode is off: nothing was read.
    Off,
    /// No config: the default keymaps and options.
    Missing,
    /// `path` was read, that many of its lines passed over.
    Read { path: PathBuf, skipped: usize },
}

#[derive(Default)]
struct ConfigState {
    on: bool,
    /// The file last read (None: none was found) and its time then.
    read: Option<(Option<PathBuf>, Option<SystemTime>)>,
    /// A load's lines waiting for a workspace window to tell them.
    notice: Option<Notice>,
    /// Both modes on was said this run.
    said_both: bool,
}

impl Global for ConfigState {}

fn setting(cx: &App) -> Option<String> {
    cx.try_global::<AppSettings>()
        .and_then(|s| s.settings.weep_helix_config_file())
}

/// The config for the current settings.
pub fn current_config_file(cx: &App) -> Option<(PathBuf, bool)> {
    let config = weep_settings::weep_config_dir();
    let home = crate::open_path::home();
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let helix = helix_dir(xdg.as_deref(), appdata.as_deref(), home.as_deref());
    config_file(
        setting(cx).as_deref(),
        config.as_deref(),
        home.as_deref(),
        helix.as_deref(),
        Path::is_file,
    )
}

/// The file `weep/helix/edit-config` opens for the current settings.
pub fn config_file_for_edit(cx: &App) -> Option<PathBuf> {
    let config = weep_settings::weep_config_dir();
    let home = crate::open_path::home();
    config_file_to_edit(setting(cx).as_deref(), config.as_deref(), home.as_deref())
}

/// At the start, after the settings: the config when Helix mode is on.
pub fn init(cx: &mut App) {
    cx.set_global(ConfigState::default());
    tick(cx);
}

/// The settings' poll, once a second: Helix mode turned on or its config
/// changed reads it again; both modes on is said once a run.
pub fn tick(cx: &mut App) {
    let Some(state) = cx.try_global::<ConfigState>() else {
        return;
    };
    if !enabled(cx) {
        if state.on {
            cx.global_mut::<ConfigState>().on = false;
        }
        return;
    }
    let file = current_config_file(cx).map(|(p, _)| p);
    let now = (file.clone(), file.as_deref().and_then(stamp));
    if !state.on || state.read.as_ref() != Some(&now) {
        load(cx);
    }
    let both = cx
        .try_global::<AppSettings>()
        .is_some_and(|s| s.settings.vim_emulation_enabled());
    let state = cx.global_mut::<ConfigState>();
    if both && !state.said_both && state.notice.is_none() {
        state.said_both = true;
        state.notice = Some(Notice {
            title: "Helix mode".into(),
            text: BOTH_MODES_NOTICE.into(),
        });
    }
    flush_notice(cx);
}

/// Reads the config again over the default keymaps and options. What it
/// found; what it passed over goes on stderr and into the notice.
pub fn load(cx: &mut App) -> Loaded {
    if !enabled(cx) {
        return Loaded::Off;
    }
    let found = current_config_file(cx);
    let file = found.as_ref().map(|(p, _)| p.clone());
    let editor = found.as_ref().is_some_and(|(_, e)| *e);
    let stamp_then = file.as_deref().and_then(stamp);
    let text = file.as_deref().map(std::fs::read_to_string);
    let said = with(cx, |helix, _| match &text {
        Some(Ok(text)) => helix.load_config(text, editor),
        Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            helix.reset_config();
            Vec::new()
        }
        Some(Err(e)) => vec![format!("cannot read the file: {e}")],
        None => {
            helix.reset_config();
            Vec::new()
        }
    });
    let state = cx.global_mut::<ConfigState>();
    state.on = true;
    state.read = Some((file.clone(), stamp_then));
    let Some(path) = file.filter(|_| text.as_ref().is_some_and(|t| t.is_ok() || !said.is_empty()))
    else {
        return Loaded::Missing;
    };
    for line in &said {
        eprintln!("weep: {}: {line}", path.display());
    }
    let home = crate::open_path::home();
    if let Some((title, text)) = summary(&path, home.as_deref(), &said) {
        state.notice = Some(Notice { title, text });
    }
    Loaded::Read {
        skipped: said.len(),
        path,
    }
}

/// The notice waiting, taken.
pub fn take_notice(cx: &mut App) -> Option<Notice> {
    cx.default_global::<ConfigState>().notice.take()
}

fn flush_notice(cx: &mut App) {
    if cx.global::<ConfigState>().notice.is_none() {
        return;
    }
    let window = cx
        .active_window()
        .into_iter()
        .chain(cx.windows())
        .find_map(|w| w.downcast::<crate::workspace::Workspace>());
    let Some(window) = window else {
        return;
    };
    let Some(notice) = take_notice(cx) else {
        return;
    };
    let _ = window.update(cx, |this, _, cx| this.helix_notice(notice, cx));
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Modifiers;

    fn stroke(key: &str, alt: bool, shift: bool, ctrl: bool) -> Keystroke {
        Keystroke {
            modifiers: Modifiers {
                alt,
                shift,
                control: ctrl,
                ..Default::default()
            },
            key: key.into(),
            key_char: None,
        }
    }

    #[test]
    fn an_alt_chord_keeps_alt_and_takes_shift_into_its_char() {
        assert_eq!(
            key_of(&stroke("o", true, false, false)),
            Some(weep_helix::parse_keys("<A-o>")[0])
        );
        assert_eq!(
            key_of(&stroke("c", true, true, false)),
            Some(weep_helix::parse_keys("<A-C>")[0])
        );
        assert_eq!(
            key_of(&stroke(";", true, false, false)),
            Some(weep_helix::parse_keys("<A-;>")[0])
        );
        assert_eq!(
            key_of(&stroke(";", true, true, false)),
            Some(weep_helix::parse_keys("<A-:>")[0])
        );
        assert_eq!(
            key_of(&stroke("9", true, true, false)),
            Some(weep_helix::parse_keys("<A-(>")[0])
        );
        assert_eq!(
            key_of(&stroke("-", true, false, false)),
            Some(weep_helix::parse_keys("<A-minus>")[0])
        );
        assert_eq!(
            key_of(&stroke("-", true, true, false)),
            Some(weep_helix::parse_keys("<A-_>")[0])
        );
        assert_eq!(
            key_of(&stroke(".", true, false, false)),
            Some(weep_helix::parse_keys("<A-.>")[0])
        );
        assert_eq!(
            key_of(&stroke("`", true, false, false)),
            Some(weep_helix::parse_keys("<A-`>")[0])
        );
        assert_eq!(
            key_of(&stroke("backspace", true, false, false)),
            Some(weep_helix::parse_keys("<A-backspace>")[0])
        );
        // Without Alt it is vim mode's key.
        let w = stroke("w", false, false, true);
        assert_eq!(key_of(&w), crate::vim::key_of(&w));
        assert_eq!(key_of(&w), Some(Key::ctrl('w')));
    }

    #[test]
    fn keys_go_to_the_engine_the_text_input_or_the_keymap() {
        let key = |s: &str| Some(weep_helix::parse_keys(s)[0]);
        let chords = HELIX_CTRL_CHORDS;
        // Plain keys: the engine's, insert mode's the text input's.
        assert_eq!(
            route(key("w"), Mode::Normal, false, true, chords),
            Route::Engine
        );
        assert_eq!(
            route(key("Y"), Mode::Normal, false, false, chords),
            Route::Engine
        );
        assert_eq!(
            route(key("w"), Mode::Insert, false, true, chords),
            Route::TextInput
        );
        assert_eq!(
            route(key("w"), Mode::CommandLine, false, true, chords),
            Route::Engine
        );
        // An Alt chord only where the keymaps bind it.
        assert_eq!(
            route(key("<A-s>"), Mode::Normal, false, true, chords),
            Route::Engine
        );
        assert_eq!(
            route(key("<A-q>"), Mode::Normal, false, false, chords),
            Route::Keymap
        );
        assert_eq!(
            route(key("<A-s>"), Mode::Insert, false, false, chords),
            Route::Keymap
        );
        // A Ctrl chord only when listed, and bound.
        assert_eq!(
            route(key("<C-d>"), Mode::Normal, false, true, chords),
            Route::Engine
        );
        assert_eq!(
            route(key("<C-c>"), Mode::Normal, false, true, chords),
            Route::Keymap
        );
        assert_eq!(
            route(key("<C-s>"), Mode::Normal, false, true, chords),
            Route::Keymap
        );
        assert_eq!(
            route(key("<C-a>"), Mode::Insert, false, false, chords),
            Route::Keymap
        );
        assert_eq!(
            route(key("<C-c>"), Mode::Normal, false, true, &['c']),
            Route::Engine
        );
        assert_eq!(
            route(key("<C-e>"), Mode::CommandLine, false, true, chords),
            Route::Engine
        );
        // Named keys: a popup's first.
        assert_eq!(
            route(key("<esc>"), Mode::Insert, false, true, chords),
            Route::Engine
        );
        assert_eq!(
            route(key("<esc>"), Mode::Insert, true, true, chords),
            Route::Keymap
        );
        assert_eq!(
            route(key("<ret>"), Mode::Insert, true, true, chords),
            Route::Keymap
        );
        assert_eq!(
            route(key("<F5>"), Mode::Normal, false, false, chords),
            Route::Keymap
        );
        assert_eq!(
            route(key("<C-left>"), Mode::Normal, false, true, chords),
            Route::Keymap
        );
        assert_eq!(
            route(None, Mode::Normal, false, true, chords),
            Route::Keymap
        );
    }

    #[test]
    fn the_config_is_the_settings_then_weeps_then_helixs_keys() {
        let config = Path::new("/c/weep");
        let home = Path::new("/home/u");
        let helix = Path::new("/home/u/.config/helix");
        let all = |_: &Path| true;
        let none = |_: &Path| false;
        assert_eq!(
            config_file(
                Some("~/h.toml"),
                Some(config),
                Some(home),
                Some(helix),
                none
            ),
            Some((PathBuf::from("/home/u/h.toml"), true))
        );
        assert_eq!(
            config_file(
                Some("mine.toml"),
                Some(config),
                Some(home),
                Some(helix),
                none
            ),
            Some((PathBuf::from("/c/weep/mine.toml"), true))
        );
        assert_eq!(
            config_file(None, Some(config), Some(home), Some(helix), all),
            Some((PathBuf::from("/c/weep/helix.toml"), true))
        );
        // Helix's own file: its keys alone.
        let only_helix = |p: &Path| p.starts_with("/home/u/.config/helix");
        assert_eq!(
            config_file(None, Some(config), Some(home), Some(helix), only_helix),
            Some((PathBuf::from("/home/u/.config/helix/config.toml"), false))
        );
        assert_eq!(
            config_file(None, Some(config), Some(home), Some(helix), none),
            None
        );
        // Edited: never Helix's own.
        assert_eq!(
            config_file_to_edit(None, Some(config), Some(home)),
            Some(PathBuf::from("/c/weep/helix.toml"))
        );
        assert_eq!(
            config_file_to_edit(Some("~/h.toml"), Some(config), Some(home)),
            Some(PathBuf::from("/home/u/h.toml"))
        );
        if !cfg!(windows) {
            assert_eq!(helix_dir(None, None, Some(home)), Some(helix.to_path_buf()));
            assert_eq!(
                helix_dir(Some(Path::new("/x")), None, Some(home)),
                Some(PathBuf::from("/x/helix"))
            );
        }
    }

    #[test]
    fn a_loads_passed_over_lines_are_summed_up() {
        let path = Path::new("/home/u/h.toml");
        let home = Some(Path::new("/home/u"));
        assert_eq!(summary(path, home, &[]), None);
        let said: Vec<String> = (1..=5).map(|i| format!("line {i}")).collect();
        let (title, text) = summary(path, home, &said).unwrap();
        assert!(
            title.contains("~/h.toml") || title.contains("~\\h.toml"),
            "{title}"
        );
        assert_eq!(text, "line 1\nline 2\nand 3 more");
        // The template is a config that names nothing WEEP lacks.
        let mut helix = Helix::new();
        assert!(helix.load_config(CONFIG_TEMPLATE, true).is_empty());
    }

    #[test]
    fn every_action_the_default_keys_ask_for_is_one_weep_has() {
        use weep_helix::{Context, Effect, HelixView, Mode};
        let fresh = Helix::new();
        let mut asked = Vec::new();
        for mode in [Mode::Normal, Mode::Select, Mode::Insert] {
            for (keys, _) in fresh.bindings(mode) {
                let mut helix = Helix::new();
                let mut view = HelixView::new();
                let mut editor = weep_text::TextEditor::new("fn a() {}\nfn b() {}\n");
                let ctx = Context::default();
                if mode != Mode::Normal {
                    let enter = if mode == Mode::Select { "v" } else { "i" };
                    helix.feed_keys(&mut view, &mut editor, &ctx, &weep_helix::parse_keys(enter));
                }
                let out = helix.feed_keys(&mut view, &mut editor, &ctx, &keys);
                for effect in out.effects {
                    if let Effect::Action(id) = effect {
                        asked.push((weep_helix::keys_text(&keys), id));
                    }
                }
            }
        }
        assert!(asked.len() > 30, "{asked:?}");
        for (keys, id) in &asked {
            assert!(
                crate::keymap::action_for(id).is_some(),
                "{keys} asks for {id}"
            );
        }
        for line in [":fmt", ":theme", ":config-open", ":config-reload"] {
            let mut helix = Helix::new();
            let mut view = HelixView::new();
            let mut editor = weep_text::TextEditor::new("a\n");
            let keys = weep_helix::parse_keys(&format!("{line}<ret>"));
            let out = helix.feed_keys(&mut view, &mut editor, &Context::default(), &keys);
            let [Effect::Action(id)] = &out.effects[..] else {
                panic!("{line}: {:?}", out.effects);
            };
            assert!(
                crate::keymap::action_for(id).is_some(),
                "{line} asks for {id}"
            );
        }
    }

    #[test]
    fn the_tree_answers_in_chars() {
        let text = "// é\nfn a(x: u8, yy: u8) {}\nstruct S;\n".to_string();
        let tree = weep_syntax::SyntaxTree::parse(weep_syntax::Language::Rust, &text).unwrap();
        let symbols = tree.symbols(&text);
        let comments = tree.comments(&text);
        let t = Tree::new(text.clone(), Some(tree.nodes()), &symbols, comments);
        use weep_helix::Syntax;
        let chars = |s: &str| {
            let at = text.find(s).unwrap();
            let start = text[..at].chars().count();
            start..start + s.chars().count()
        };
        assert_eq!(t.objects(ObjectKind::Comment), vec![chars("// é")]);
        assert_eq!(
            t.objects(ObjectKind::Function),
            vec![chars("fn a(x: u8, yy: u8) {}")]
        );
        assert_eq!(t.objects(ObjectKind::Class), vec![chars("struct S;")]);
        let x = chars("x: u8");
        assert_eq!(t.expand(x.start..x.start + 1), Some(x.clone()));
        assert_eq!(t.sibling(x.clone(), true), Some(chars("yy: u8")));
        assert_eq!(t.sibling(chars("yy: u8"), false), Some(x));
    }
}
