//! Insert mode: the cursor's carets are the truth here, so typing goes
//! through weep-text's own commands (auto-pairs, the indenter, one undo
//! group) and whatever else edits at the carets (completion, the IME) is
//! followed. The selection each caret came from is kept by its other end,
//! moved through the edits, and is the selection again on Escape.

use crate::engine::{Exec, Mode};
use crate::keymap::Binding;
use crate::text::Range;
use weep_text::{Buffer, Cursor};
use weep_vim::{Key, KeyCode};

impl Exec<'_> {
    /// Moves the kept ends through what was edited since the last key.
    pub(crate) fn track_insert(&mut self) {
        let Some(ins) = &mut self.view.insert else {
            return;
        };
        let now = self.buf.version();
        if ins.version == now {
            return;
        }
        match self.buf.edits_since(ins.version) {
            Some(edits) => {
                for e in edits {
                    for a in ins.anchors.iter_mut().flatten() {
                        let end = e.offset + e.old_len;
                        if *a > end || (*a == end && (e.old_len > 0 || !ins.append)) {
                            *a = *a + e.new_len - e.old_len;
                        } else if *a > e.offset {
                            *a = e.offset + if ins.append { 0 } else { e.new_len };
                        }
                    }
                }
            }
            None => ins.anchors.iter_mut().for_each(|a| *a = None),
        }
        ins.version = now;
    }

    pub(crate) fn insert_key(&mut self, key: Key) -> bool {
        if let Some(ins) = &mut self.view.insert {
            ins.keys.push(key);
        }
        let mut path = self.view.path.clone();
        path.push(key);
        match self.hx.keymaps.lookup(Mode::Insert, &path).cloned() {
            Some(Binding::Menu(_)) => {
                self.view.typed.push(key);
                self.view.path = path;
                true
            }
            Some(binding) => {
                self.view.typed.clear();
                self.view.path.clear();
                self.run_in_insert(&binding);
                true
            }
            None => {
                // Keys held for a longer binding (`jk`) are typed after all.
                let held = std::mem::take(&mut self.view.path);
                self.view.typed.clear();
                if !held.is_empty() {
                    for k in held {
                        self.type_key(k);
                    }
                    if self.hx.keymaps.lookup(Mode::Insert, &[key]).is_some() {
                        if let Some(ins) = &mut self.view.insert {
                            ins.keys.pop();
                        }
                        return self.insert_key(key);
                    }
                }
                self.type_key(key)
            }
        }
    }

    /// A key with no binding in insert mode: a char is typed, anything
    /// else is the app's.
    fn type_key(&mut self, key: Key) -> bool {
        match key.code {
            KeyCode::Char(c) if !key.ctrl && !key.alt => {
                self.cur
                    .type_char(self.buf, c, self.ctx.auto_pairs, self.ctx.indenter);
                true
            }
            _ => {
                if let Some(ins) = &mut self.view.insert {
                    ins.keys.pop();
                }
                false
            }
        }
    }

    /// A binding run from insert mode: the commands that know the mode act
    /// on the carets; any other sees a cursor at each caret, and insert
    /// mode goes on after it unless it left the mode.
    fn run_in_insert(&mut self, binding: &Binding) {
        let aware = match binding {
            Binding::Command(ix) => INSERT_AWARE.contains(&crate::commands::COMMANDS[*ix].name),
            _ => false,
        };
        if aware {
            return self.run(binding);
        }
        let carets: Vec<usize> = self.cur.selections().iter().map(|s| s.head).collect();
        let primary = self.cur.primary_order();
        let ranges = carets.iter().map(|&c| Range::point(c)).collect();
        self.set_sel(ranges, primary);
        self.run(binding);
        if self.view.mode == Mode::Insert && self.view.insert.is_some() {
            let carets: Vec<usize> = self.view.sel.iter().map(Range::cursor).collect();
            let sels = carets
                .iter()
                .map(|&c| weep_text::Selection::caret(c))
                .collect();
            self.cur.set_selections(self.buf, sels, self.view.primary);
            if let Some(ins) = &mut self.view.insert {
                ins.anchors = vec![None; carets.len()];
                ins.version = self.buf.version();
            }
        }
    }

    /// A caret movement in insert mode: the selections behind the carets
    /// are let go.
    pub(crate) fn insert_move(&mut self, f: impl Fn(&mut Cursor, &Buffer)) {
        f(self.cur, self.buf);
        if let Some(ins) = &mut self.view.insert {
            ins.anchors.iter_mut().for_each(|a| *a = None);
        }
    }

    /// Escape: the carets become selections again and the typing one undo
    /// step.
    pub(crate) fn leave_insert(&mut self) {
        self.track_insert();
        let Some(ins) = self.view.insert.take() else {
            self.view.mode = Mode::Normal;
            return;
        };
        let carets: Vec<usize> = self.cur.selections().iter().map(|s| s.head).collect();
        let primary = self.cur.primary_order();
        let ranges: Vec<Range> = if ins.anchors.len() == carets.len() {
            carets
                .iter()
                .zip(&ins.anchors)
                .map(|(&c, a)| match a {
                    Some(a) if ins.append && *a < c => Range::new(*a, c),
                    Some(a) if !ins.append && *a > c => Range::new(*a, c),
                    _ => Range::point(c),
                })
                .collect()
        } else {
            carets.iter().map(|&c| Range::point(c)).collect()
        };
        self.buf.merge_undo_steps(ins.depth);
        self.cur.commit();
        self.view.mode = Mode::Normal;
        self.set_sel(ranges, primary);
        if self.hx.replaying == 0 {
            let mut keys = ins.keys;
            // Without the key that left the mode.
            keys.pop();
            self.hx.last_insert = Some((ins.started, keys));
        }
    }

    /// A register's values typed at the carets, each caret its own.
    pub(crate) fn insert_values(&mut self, values: &[String]) {
        let n = self.cur.selections().len();
        if values.len() == n && n > 1 {
            self.cur.paste(self.buf, &values.join("\n"));
        } else {
            self.cur.insert(self.buf, &values.join("\n"));
        }
    }

    pub(crate) fn insert_newline(&mut self) {
        if self.view.mode == Mode::Insert {
            self.cur.newline_with(self.buf, self.ctx.indenter);
        }
    }
    pub(crate) fn insert_tab(&mut self) {
        if self.view.mode == Mode::Insert {
            let unit = self.buf.indent.unit();
            self.cur.insert(self.buf, &unit);
        }
    }
    pub(crate) fn smart_tab(&mut self) {
        if self.view.mode == Mode::Insert {
            self.cur.tab(self.buf);
        }
    }
    pub(crate) fn delete_char_backward(&mut self) {
        if self.view.mode == Mode::Insert {
            self.cur.backspace_with(self.buf, self.ctx.auto_pairs);
        }
    }
    pub(crate) fn delete_char_forward(&mut self) {
        if self.view.mode == Mode::Insert {
            self.cur.delete(self.buf);
        }
    }
    pub(crate) fn delete_word_backward(&mut self) {
        if self.view.mode == Mode::Insert {
            self.cur.delete_word_backward(self.buf);
        }
    }
    pub(crate) fn delete_word_forward(&mut self) {
        if self.view.mode != Mode::Insert {
            return;
        }
        // Up to the next word's end, as Helix's does (weep-text's own
        // takes the blanks after the word too).
        let edits = self
            .cur
            .selections()
            .iter()
            .map(|s| {
                let word = crate::movement::word_move(
                    self.buf,
                    Range::point(s.head),
                    1,
                    crate::movement::Word::NextEnd,
                    false,
                );
                (s.head..word.head.max(s.head), String::new())
            })
            .filter(|(r, _)| !r.is_empty())
            .collect();
        self.cur.replace_ranges_in_place(self.buf, edits);
    }
    pub(crate) fn kill_to_line_start(&mut self) {
        if self.view.mode == Mode::Insert {
            self.cur.delete_to_line_start(self.buf);
        }
    }
    pub(crate) fn kill_to_line_end(&mut self) {
        if self.view.mode == Mode::Insert {
            self.cur.delete_to_line_end(self.buf);
        }
    }
    pub(crate) fn commit_undo_checkpoint(&mut self) {
        if let Some(ins) = &mut self.view.insert {
            self.buf.merge_undo_steps(ins.depth);
            self.cur.commit();
            ins.depth = self.buf.undo_depth();
        }
    }
}

/// The commands that act on insert mode's carets themselves.
const INSERT_AWARE: &[&str] = &[
    "normal_mode",
    "insert_newline",
    "insert_tab",
    "smart_tab",
    "insert_register",
    "completion",
    "commit_undo_checkpoint",
    "delete_char_backward",
    "delete_char_forward",
    "delete_word_backward",
    "delete_word_forward",
    "kill_to_line_start",
    "kill_to_line_end",
    "move_char_left",
    "move_char_right",
    "move_line_up",
    "move_line_down",
    "move_visual_line_up",
    "move_visual_line_down",
    "goto_line_start",
    "goto_line_end",
    "goto_line_end_newline",
    "page_up",
    "page_down",
    "no_op",
];
