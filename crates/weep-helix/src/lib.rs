//! WEEP's Helix mode without gpui: the Helix editor's selection-first
//! modal editing as an engine over weep-text.
//!
//! Helix's documentation gives the behaviour (its keymap, its commands'
//! names, its config's `[keys]` tables) and the real editor is the oracle
//! (`tests/real_hx.rs` drives `hx` in a PTY when it is on PATH); none of
//! its code is here. [`Helix`] holds what every view shares (registers,
//! keymaps, options, a macro being recorded); a [`HelixView`] per editor
//! view holds its mode and its selections, each a [`Range`] with an anchor
//! and a head. [`Helix::feed`] takes a [`Key`] and returns an [`Outcome`]:
//! whether the key was taken and the [`Effect`]s only the app can carry
//! out.
//!
//! The keys, effects, viewport and caret shapes are weep-vim's own types,
//! so an app carries both modes through one path; the engines share
//! nothing else but weep-vim's plain helpers (text objects, bracket scans,
//! the number under a caret).

mod commands;
mod config;
mod engine;
mod insert;
pub mod keymap;
pub mod movement;
mod prompt;
pub mod text;

pub use commands::{Command, COMMANDS};
pub use engine::{Context, Helix, HelixView, Info, Mode, ObjectKind, Options, Syntax};
pub use keymap::{key_name, keys_text, parse_key, parse_keys, Binding, Keymaps, Menu};
pub use prompt::{reflow, APP_OPTIONS, TYPABLE};
pub use text::Range;
pub use weep_vim::{
    CaretShape, CommandLineView, Effect, Focus, Key, KeyCode, Outcome, ScrollTo, Viewport,
};

/// Which of the two modal modes acts, by the two settings: one at a time,
/// and with both on Helix mode, the one turned on by WEEP's own key (vim
/// mode's is Fleet's, which a Fleet settings file may carry along).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modal {
    Off,
    Vim,
    Helix,
}

pub fn modal(vim_enabled: bool, helix_enabled: bool) -> Modal {
    match (vim_enabled, helix_enabled) {
        (_, true) => Modal::Helix,
        (true, false) => Modal::Vim,
        (false, false) => Modal::Off,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_mode_at_a_time_and_helix_wins() {
        assert_eq!(modal(false, false), Modal::Off);
        assert_eq!(modal(true, false), Modal::Vim);
        assert_eq!(modal(false, true), Modal::Helix);
        assert_eq!(modal(true, true), Modal::Helix);
    }
}
