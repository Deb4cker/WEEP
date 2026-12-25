# Helix mode

The Helix editor's modal, selection-first editing in WEEP's editors, built at the owner's ask
(2026-12-24) in the shape vim mode has: an engine without gpui (`crates/weep-helix`), and the
app side carried by vim mode's own files. Off by default (`weep.helix.enabled`). A deliberate
departure: Fleet has no Helix mode, so every id and key here is WEEP's own
(`docs/weep-ids.md`, "Helix mode").

## Sources

- **Helix's documentation** (helix-editor/helix `book/src`: `keymap.md`, `usage.md`,
  `textobjects.md`, `surround.md`, `commands.md`, `remapping.md`, `editor.md`), fetched
  2026-12-24. It gives the keys, the commands' names and one-line descriptions (which the key
  hints show), the config's form.
- **The real editor**, `hx` 25.07.1 from `nix-shell -p helix`, as the oracle: run headless in
  a PTY (`script`), a scratch HOME and XDG folders, `hx -c <a config with auto-info off>`, the
  keys piped in, `:w!`, and the file read. An Escape needs a pause after it, or the next key
  reads as an Alt chord.
- **None of Helix's code.** Helix is MPL-2.0: the behaviour was taken, and no code, test,
  theme or runtime query of it is in WEEP. The command names and their descriptions are
  Helix's, as a `config.toml` must name them.

## Decisions

1. **One path for both modal modes.** `weep-helix` depends on `weep-vim` and speaks its
   `Key`, `Effect`, `Outcome`, `Viewport`, `CaretShape` and `CommandLineView`. So the app's
   interceptor, its effects (`:w`, `:q`, splits, focus, tabs, actions by id), the status bar's
   pill, pending keys, prompt and messages, the caret shapes and the scrolls are vim mode's own
   code, fed by either engine. The view's state (`editor/vim.rs`' `VimState`) holds a
   `HelixView` in the `VimView`'s place. Vim mode's behaviour is untouched: its tests are
   green and with `weep.helix.enabled` off no line of Helix mode runs.
2. **What the engines share, and what not.** Shared from weep-vim: those types, and the plain
   helpers that are the same in both editors (`motion::scan_unmatched` for brackets,
   `number_at`/`add_to_number` for Ctrl+A, the argument text object). Not shared: registers
   (Helix's hold a value per selection), the word motions (Helix's select what they pass), the
   word and pair objects (they differ at the edges; the oracle said so), search (Helix's
   regex is Rust's, which is weep-text's own: no translation of Vim's pattern syntax).
3. **Selections are the engine's own.** weep-text's `Cursor` merges selections that touch;
   Helix keeps them apart (only overlapping ones merge). The view keeps its ranges (anchor and
   head as gaps, a cursor one char wide) and writes them to the `Cursor` after each key for
   drawing and for the app. A selection the app made meanwhile (a click, a drag, its own undo)
   is taken as the view's (`Helix::observe`).
4. **Insert mode is the editor's own typing.** In insert mode the `Cursor`'s carets are the
   truth, so the IME, dead keys, auto-pairs, the indenter and completion work as without the
   mode; the engine follows each selection's other end through the buffer's edit log and
   makes the insert one undo step on Escape.
5. **One modal mode at a time; Helix mode wins.** With `vimEmulationEnabled` and
   `weep.helix.enabled` both on, Helix mode acts (`weep_settings::helix::modal`, a tested
   plain function): it is the one WEEP's own key asked for, where Fleet's key may come along
   unasked in a Fleet settings file. A notification says so once a run. *Confirmed by the owner,
   2026-12-24.*
6. **Carets**: block in normal mode, bar in insert, underline in select, as asked. Helix's
   own default is a block in all three; its documentation's example config has these three.
   `[editor.cursor-shape]` and `:set cursor-shape.insert block` change them. *Confirmed by the owner,
   2026-12-24.*
7. **Ctrl chords**: by vim mode's rule, a list (`weep.helix.ctrlKeys`), default
   `dufboiaxwr`. Ctrl+C and Ctrl+S stay WEEP's copy and save (Helix's comment toggle is also
   Space `c`; its jumplist save has no other key). A listed chord is taken only where the
   engine binds it, and every Ctrl chord while a prompt is open. **Alt chords** need no list:
   one goes to the engine where its keymap binds it (`Alt-s`, `Alt-;`, `Alt-C`...), else on to
   WEEP's keymap; an Alt chord with Shift is read by the US layout (`Alt-:` is
   Alt+Shift+`;`). *Confirmed by the owner,
   2026-12-24.*
8. **The IDE's keys are WEEP's actions** by their Fleet ids (below, "Space mode"), not
   pickers of Helix's own: WEEP's Goto panel, tools and popups take over from there with their
   own keys.
9. **The config is read, never written.** `weep.helix.configFile`, else `helix.toml` in
   WEEP's config folder (with its `[editor]` options), else Helix's own `config.toml` for its
   `[keys]` tables alone: a Helix user's remappings come along, their Helix options
   (`mouse`, `bufferline`, a theme) do not reach into WEEP.

## What is in

Helix's keymap page, section by section. "Built" is checked against `hx` where an edit can
show it (`tests/real_hx.rs`, 230 cases) or by the tables (`tests/table.rs`, `tests/app.rs`).

| Section | Built | Not built |
|---|---|---|
| Movement | `h j k l` and the arrows, `w b e W B E`, `t f T F` (across lines), `G`, `Alt-.`, Home, End, Ctrl+B/F, Page Up/Down, Ctrl+U/D, Ctrl+I/Tab, Ctrl+O, Ctrl+S | `j` and `k` go by text lines, not a wrapped line's rows |
| Changes | `r R ~` `` ` `` `` Alt-` `` `i a I A o O . u U Alt-u Alt-U y p P " > < = d Alt-d c Alt-c Ctrl+A Ctrl+X Q q` | `.` repeats the last insert (as Helix's); `Alt-u`/`Alt-U` are undo and redo steps (WEEP's history is no tree); `=` is `reformat-code` on the file |
| Shell | `\|`, `Alt-\|`, `!`, `Alt-!`, `$` through the app's shell (10 s, a failure said) | |
| Selection manipulation | `s S Alt-s Alt-minus Alt-_ & _ ; Alt-; Alt-: , Alt-, C Alt-C ( ) Alt-( Alt-) % x X Alt-x J Alt-J K Alt-K`, Ctrl+C (when listed), `Alt-o Alt-i Alt-p Alt-n` and the Alt arrows, `Alt-e Alt-b` | `Alt-a` (all siblings), `Alt-I` (all children) |
| Search | `/ ? n N * Alt-*`, the register `/`, smart case, wrap around | |
| View mode `z`, `Z` | `z c t b`, `j k` and the arrows, Ctrl+B/F/U/D, Page Up/Down; `Z` sticky | `m` (sideways), the search keys inside `Z` |
| Goto mode `g` | `g e f h l s t c b d D y r i a n p . j k \|`, a count before `g` | `w` (the two-char jump labels), `m` (last modified file) |
| Match mode `m` | `mm`, `ms`, `mr`, `md`, `ma`, `mi` with `w W p`, the pairs `( [ { < ' "` `` ` ``, `m` (closest pair), `a` (argument, from the text), `f t c` (function, type, comment: from the tree) | `T` (test), `g` (change), `e` (entry), `x` (XML element) |
| Window mode Ctrl+W | `w v s q o h j k l` and the arrows, each also with Ctrl | `f F` (goto file in a split), `H J K L` (swap), `n` (new scratch splits) |
| Space mode | every row but those right | `'` (last picker), `E` (file explorer at the buffer's folder; `e` opens the Files tool) |
| Space `G` debug | `l r b c h i o n v t` | `s` (threads), `e E` (exception breakpoints), Ctrl+C/Ctrl+L (conditional and log breakpoints), the sticky menu |
| Popup, completion menu, signature help | WEEP's own popups with their own keys; Ctrl+X in insert mode opens completion | Helix's keys in them |
| Unimpaired `[` `]` | `d` (problems), `f` `t` `c` (tree), `a` (argument), `p` (paragraph), Space (a line above or below) | `D` (first, last problem), `g G` (changes: WEEP has no next-change action to run), `T` (tests), `e`, `x` |
| Insert mode | Escape, Ctrl+S, Ctrl+X, Ctrl+R, Ctrl+W and Alt+Backspace, Alt+D and Alt+Delete, Ctrl+U, Ctrl+K, Ctrl+H and Backspace, Ctrl+D and Delete, Ctrl+J and Enter, Tab, the arrows, Page Up/Down, Home, End | by default Ctrl+K, Ctrl+H, Ctrl+J and Ctrl+S stay WEEP's (`weep.helix.ctrlKeys`) |
| Select mode `v` | every movement extends (`h j k l w b e W B E t f T F n N`, Home, End, `g g e h l s j k \|`, `Alt-e Alt-b`), `v` and Escape leave | |
| Picker | WEEP's Goto panel and tools | Helix's picker and its keys |
| Prompt | Escape, Enter, the arrows, Ctrl+B/F, Alt+B/F, Ctrl+A/E, Home, End, Ctrl+W, Alt+D, Ctrl+U, Ctrl+K, Ctrl+H, Ctrl+D, Ctrl+S (the word under the cursor), Ctrl+R (a register), Up/Down and Ctrl+P/N (history); a regex prompt shows its result as typed | Tab's completion |

**The model**: selections with an anchor and a head, every command on every selection, the
primary selection (`(`, `)`, `,`, `Alt-,`), counts, the registers (`"a`..., `_` the black
hole, `#` the selection indices, `.` the selections' text, `%` the file's path, `+` and `*`
the system clipboard, `/` the search, `:` the command line, `@` the macro), a value per
selection (a paste gives each selection its own when the counts fit, else all joined; yanked
whole lines paste as lines), macros (`Q`, `q`, a count, `"x`), the jumplist (Ctrl+O, Ctrl+I,
Ctrl+S, pushed by `G`, `gg`, `ge`, searches and `:<n>`), `Alt-.`.

**Typable commands** (`:`): `write`/`w` (and `!`), `update`/`u`, `quit`/`q` (and `!`),
`write-quit`/`wq`/`x` (and `!`), `write-all`/`wa`, `write-quit-all`/`wqa`/`xa`,
`quit-all`/`qa` (and `!`), `buffer-close`/`bc` (and `!`), `buffer-close-others`/`bco`,
`buffer-next`/`bn`, `buffer-previous`/`bp`, `open`/`o`/`edit`/`e`, `new`/`n`,
`vsplit`/`vs`, `hsplit`/`hs`/`sp`, `reload`/`rl`, `format`/`fmt`, `theme` (a bundled
theme's name writes the `theme` setting; none opens the Theme selector),
`set-option`/`set`, `get-option`/`get`, `toggle-option`/`toggle`, `sort`, `rsort`,
`reflow` (hard wrap at `text-width` or the width given), `goto`/`g` and `:<n>`, `pipe`,
`pipe-to`, `run-shell-command`/`sh`, `insert-output`, `append-output`, `earlier`, `later`
(steps), `clipboard-yank`, `clipboard-paste-after`/`-before`/`-replace`, `yank-join`,
`clear-register`, `indent-style`, `character-info`, `config-open`, `config-reload`, `echo`,
`noop`. `lsp-restart` answers that WEEP has no action that restarts a language server. The
buffers are WEEP's tabs; `:w` saves as `save` does, `:q` closes the tab by `closing.rs`'
rules.

**Options** (`:set`, `:get`, `:toggle`, a config's `[editor]`): `auto-info`, `scrolloff`,
`search.smart-case`, `search.wrap-around`, `text-width`, `line-number` (`relative` numbers
the gutter from the cursor), `cursor-shape.normal`, `.insert`, `.select`. Every other
`[editor]` key is passed over and listed once a load: WEEP's own settings decide the rest
(mouse, line numbers' gutter, soft wrap, auto-pairs, auto-format, the status line, themes).

**The config's keys**: `[keys.normal]`, `[keys.select]`, `[keys.insert]`: a key (Helix's
notation: `C-`, `A-`, `S-`, `ret`, `space`, `minus`, `lt`...) to a command's name, a typable
command (`":w"`), a macro (`"@miw"`), a list of them, or a table of keys (a minor mode of
one's own, or more keys in `g`, Space...), over the defaults. A command WEEP lacks leaves its
key as it was and is named in the load's notification.

### Space mode and the IDE's keys

| Helix | WEEP's action |
|---|---|
| Space `f`, `F` | `goto/file` |
| Space `e` | `files/jump-to-tool` |
| Space `b`; `ga` | `goto/recent-file` |
| Space `j` | `weep/recent-locations` |
| Space `s`, `S` | `goto/symbol-in-file`, `goto/symbol` |
| Space `d`, `D` | `weep/problems/jump-to-tool` |
| Space `g` | `weep/goto/git` |
| Space `a` | `quick-fixes` |
| Space `r` | `rename` |
| Space `k` | `show-documentation` |
| Space `h`; `gr` | `find-usages` (Helix selects the references; WEEP lists them) |
| Space `/` | `search/jump-to-tool` |
| Space `?` | `goto/action` |
| Space `c`, `Alt-c`; Ctrl+C | `comment-line` |
| Space `C` | `comment-block` |
| Space `y Y p P R` | the system clipboard |
| Space `w` | window mode |
| Space `G` | `debug/debug-in-context` (`l`), `run/rerun` (`r`), `debug/toggle-breakpoint` (`b`), `debug/resume` (`c`), `debug/pause` (`h`), `debug/step-into` (`i`), `debug/step-out` (`o`), `debug/step-over` (`n`), `debug/jump-to-tool` (`v`), `debug/stop` (`t`) |
| `gd` | Smart Mode's go to declaration (as vim mode's `gd`) |
| `gD`, `gy` | `go-to-type-declaration` |
| `gi` | `go-to-sub` |
| `]d`, `[d` | `editor/go-to-next-problem`, `editor/go-to-previous-problem` |
| `=`, `:format` | `reformat-code` |
| `gn`, `gp`, `:bn`, `:bp` | the next and previous tab |

A test (`crates/weep/src/helix.rs`) feeds every default binding to the engine and checks that
each action it asks for is one WEEP has.

## The app

- **Keys** (`workspace/vim.rs`, `crate::helix::route`): the interceptor that runs before the
  keymap asks the route: a plain key to the engine (in insert mode to the text input, which
  hands typed chars to the engine), an Alt chord to the engine where bound, a Ctrl chord by
  the list, a named key to an open popup first (Escape closes completion, a second leaves
  insert mode, as with vim mode).
- **The status bar**: the pill `NOR`, `INS`, `SEL` in vim's normal, insert and visual
  colours; the keys pending before the caret's place; the prompt in place of the bar's content
  with its name (`:`, `select:`, `split:`, `keep:`, `remove:`, `search:`, `rsearch:`,
  `pipe:`...); a message or error in place of the crumbs; the recording tag (`@`).
- **The key hints** (`weep.helix.keyHints`, Helix's `auto-info`): data from the engine
  (`Helix::info`: the menu's name, a row per key with Helix's description), drawn in vim
  mode's message box at the status bar's right end, in both skins.
- **Carets and selections**: each selection drawn as a selection, its head's cell as the
  mode's caret.
- **The tree** (`crate::helix::Tree`): the document's syntax nodes (`weep-syntax`'s new
  `nodes`, the trees kept without their parser), its symbols (functions and methods; structs,
  classes, enums, traits, impls and type aliases as Helix's "type") and comments, built only
  before a key that may ask (`Helix::wants_syntax`).
- **Settings**: General has "Helix mode", "Helix key hints" and "Helix config file" after
  vim's rows.
- **Not done in the app**: the Keymap tab lists nothing of Helix mode (vim's rows are made of
  the vimrc's mappings and vim's Ctrl chords and did not come apart cheaply: left); lists and
  fields have no Helix keys (`weep.vim.lists`, `weep.vim.fields` are vim's and rest while
  Helix mode acts); no state is kept between runs (registers, histories).

## Out, and why

- **Helix's themes**: WEEP's themes are Fleet's format (`weep-theme`); `:theme` takes a
  bundled theme's name.
- **`languages.toml`**, **tree-sitter runtime queries** (`textobjects.scm`, `indents.scm`,
  `injections.scm`) and **LSP configuration** as Helix's file formats: WEEP's languages are
  packs (`docs/plugins.md`), its text objects come from its own tree and symbols, its
  servers from the packs' rows. Helix's queries are MPL-2.0 and stay out.
- **Pickers, the file explorer, the bufferline, the status line's elements, the gutters'
  layout, mouse options**: WEEP's own forms.
- **DAP and LSP of Helix's own**: WEEP's debugger and Smart Mode, reached by action ids.

## Tested, and seen

- `cargo test -p weep-helix`: unit tests of the ranges, the word and find motions, the key
  notation and the default keymaps; `tests/table.rs` (133 rows of text, keys and the text with
  its selections marked); `tests/app.rs` (effects, key hints, the prompt, modes and shapes, a
  config's remappings and what it passes over, the tree's keys on a toy tree, a selection the
  app made, which keys the engine takes, registers and the clipboard, macros, paging).
- `tests/real_hx.rs`: 230 cases of text and keys run in the real `hx` 25.07.1 in a PTY and
  compared with the engine's text, all equal; skipped with a message when `hx` or `script` is
  not on PATH (run: `nix-shell -p helix`, then the built test). What the oracle corrected
  while building: `J` joins once whatever the count on one line; a word object's "around"
  takes the blanks after, else before; `mi"` with the cursor on a quote finds nothing; `mim`
  on a bracket takes the pair around it; `S` keeps an empty piece at the start; `&` aligns by
  the selections' ends; `%s` leaves the first match the primary; insert mode's `Alt-d` stops
  at the word's end.
- `weep-settings` (which mode acts, the keys), `weep-syntax` (`nodes`: siblings, the kept
  trees answer as the tree), `weep` (`helix.rs`: Alt chords as keys, the route, the config's
  path rule, a load's summary, the tree in chars, every asked action exists).
- Screens (`tools/fleet-probe/scenes/helix.json`, `xprobe.py`, both skins): see the record
  below.

### Seen on the screens (2026-12-24)

WEEP alone (Fleet has no Helix mode), release build, `xprobe.py` on Xvfb at scale 2, a small
Rust file, the scene `tools/fleet-probe/scenes/helix.json` in the Fleet skin and the same
scene with `"weep.skin": "tui"`:

- **Normal mode**: the pill `NOR`, a block on the cursor's char; after `w` twice the word `main`
  selected with the block on its last char, the status bar's position that char's (1:7, not
  the gap after it).
- **Select mode** (`v`, `j`): the pill `SEL` in vim's visual colour, the selection over two
  lines, an underline under the head's char.
- **Insert mode** (`i`, a typed `X`): the pill `INS`, a bar caret, the text typed through
  WEEP's own input.
- **Several selections**: `%`, `s`, `left`, Enter gives two selections, "2 carets" in the
  status bar, each with its head's cell marked; while the `select:` prompt is open the
  matches show as typed. `C` twice gives three cursors in a column, "3 carets". `Alt-s` on
  two lines selected with `x` splits them in two (the Alt chord reaches the engine).
- **Key hints**: after `g`, `m`, Space and Ctrl+W a box at the status bar's right end with
  the menu's name, a row per key in the link colour and Helix's description; the pending key
  (`g`, `m`, `space`, `C-w`) before the position in the bar. In the tui skin the same box on
  the grid. A notification in the tui skin's bottom right corner lay over the box's lower
  rows (seen with rust-analyzer's "Failed to discover workspace"); since the same day the box
  moves clear of it (`hints_shift`, `workspace/vim.rs`), seen in both skins.
- **The command line**: `:wq` and `search:right` in the status bar's place with a caret;
  `:nope` answers "no such command: 'nope'" in the error colour; `Q` shows "Recording to
  register [@]" and the recording tag beside the pill.
- **Both modes on** and a `helix.toml` with a remapping, an unknown command and an option
  WEEP does not take: one notification says Helix mode is the one in use, one names
  `keys.normal.Z`'s unknown command and the `[editor]` option passed over (`mouse`), each with
  "Edit Helix Config File"; the remapped `q` extends the line selection; `:config-open` opens
  the file in a tab.

What the first look found and was fixed: the status bar's position was the head's gap (one
past the block); it is the block's char now, and the scroll follows it. The gutter's line numbers were
hidden with the mode on (vim's `nonumber` rule reached it); they follow `editor.lineNumbers`
now.

With the mode off (the default settings, the same file, `wd` typed): no pill, the keys typed
as text, the gutter and caret as before. `quiet.py` against a build of the base commit was not
run: no such build was at hand (the main checkout's binary is older than the base).

## Left

- The Keymap tab's rows for Helix mode; Helix keys in lists and fields.
- `gw`, `Alt-a`, `Alt-I`, `]g`/`[g` (needs a next-change action in WEEP), `]T`/`[T`, the
  `x`, `e`, `T` and `g` objects, window swaps, the debug submenu's rest, Tab completion in
  the prompt, a `:lsp-restart`.
- `j`/`k` by wrapped rows; `=` on the selection alone; an undo tree for `:earlier 5m`.
- Registers and histories kept between runs, as vim mode's `vim-state`.
- A layout other than US for Alt+Shift chords.
