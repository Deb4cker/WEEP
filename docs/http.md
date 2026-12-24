# The HTTP client

Built on 2026-12-24 by `lane/http-client`. This is the record of the HTTP client
(`docs/roadmap.md`, "What the IDEs share, and its form in WEEP": "The HTTP client | None |
Missing"; "Services (L: Docker under Fleet's `docker/*` ids, an HTTP client) goes beside the web
pack"): `.http` and `.rest` files whose requests run on a click, as every JetBrains IDE has it.
Docker is not part of it (no Docker on this machine). It holds the sources, the decisions, each
step as built, what makes the tool show, the network, the ids, what was seen, what is left and
what is out. Keep it current, in the form of `docs/go.md`.

## Sources

- **Fleet 1.48's own data** (`tools/fleet-probe/out/`, read in the main checkout): **nothing**.
  No plugin of the 88 in `plugins.txt` is an HTTP client; `actions.txt`, `settings.txt`,
  `theme-text-attributes.txt` and `icons.txt` have no entry with `http` or `rest` in it, and
  `documentation.yaml.md` names `http` only inside three URLs of other plugins' prose. So Fleet
  gives no id, key, run.json type, file type name or text-attribute key for this, and every name
  below is WEEP's own, under `weep/` and `weep.` (`docs/weep-ids.md`).
- **The probe of WebStorm**, for behaviour only (`../../jetbrains-probe/webstorm`): the help pages
  `exploring-http-syntax.txt` (the request's parts, comments, names, the short GET form, `###`,
  line continuation of the address, `< file` bodies, multipart, the tags `@no-redirect`,
  `@no-log`, `@no-cookie-jar`, `@no-auto-encoding`, `@timeout`, `@connection-timeout`, the 60
  second defaults, `> {% %}`, `>>` and `>>!`), `http-client-variables.txt` (the kinds of variable
  and their order, the two environment files, files in parent folders, in-place variables, the
  dynamic variables), `http-client-in-product-code-editor.txt`, `http-response-handling-examples.txt`
  and `http-client-cli.txt`; and `reports/02-run-tools.md` (the plugin `restClient` is in all
  eight IDEs; its 28 action ids; "the file format is public; requests via an HTTP crate; JS
  handlers need a JS engine"). No size, colour, word or picture of the IDE is taken: the
  response's words, the selector's rows, the notes and the refusals are WEEP's.
- **The open specification** of the format (JetBrains' `http-request-in-editor-spec`), as
  known, for the grammar: `###` separators, `Method SP Target SP Version`, headers, a blank
  line, the message body, `< path`, `> {% %}` and `> path`, `<> path`, `{{variable}}`.
- **The crates**: `ureq` 3.6.0 (MIT OR Apache-2.0), already the workspace's client for the
  registries and the pack index, with its features `rustls` and `gzip` as the workspace sets
  them; nothing new came into `Cargo.lock` but `weep-http` itself and the grammar crate.

## What the roadmap's rules already decide

- **Rule 1** (Fleet first): Fleet has nothing, so the names are WEEP's. The forms are Fleet's:
  a run icon in the gutter, a run configuration (`run.json`), the run tool's tab, Fleet's
  selector, a status bar item, Settings rows.
- **Rule 2** (common before particular): no new tool. A request is a run configuration of a
  type of WEEP's own, started through the same seams a `package.json` script's or a
  `launchSettings.json` profile's icon uses (`pack::file_places`), run in the run tool.
- **Rule 3** (open data): the format is published; the client is an HTTP library. What needs a
  JavaScript engine (response handler scripts) is out.
- **Rule 4** (quiet): nothing shows or runs until a `.http` or `.rest` file is in the
  workspace; nothing is sent until the user starts a request; the keys that widen what a
  request may reach are read from the user's own settings alone.
- **Rule 5** (Fleet's forms): no dialog. The environment is chosen in Fleet's selector; the
  response is text in a run tab.
- **Rule 8** (packs): the language row is the bundled pack `http`.

## Decisions

1. **A request is a run configuration.** WEEP's own run.json type `weep.http` (`file`,
   `request`, `environmentName`). A request file's run icons each start such a row made in
   memory, never written to run.json; a user may also write one in `.weep/run.json`, where it
   is in the Run & Debug popup, takes `dependsOn` and reruns as any row does.
2. **WEEP itself is the launcher**, as for `weep.cmake`: the row's command is WEEP's own
   program called with `--weep-http`, which reads the request file and its environments,
   sends the request and prints the response. So the response's tab is the run tool's (its
   command line, output, Rerun and Stop), Stop kills the process and with it the connection,
   and no second response view was built. The command line carries the file, the request's
   name or place and the environment's name, never a value.
3. **Nothing is sent that the user did not start.** Opening, editing, highlighting and the run
   icons read text only. There is no "run on open", no preview request, no schema fetch.
4. **A name nothing gives refuses the request.** `{{name}}` with no value is not sent with the
   braces in it (the IDE sends it and offers to define it): the run says which names and how
   to give them.
5. **The order of variables** is the help page's: the chosen environment over the file's
   in-place variables; within the environment files the private one over the public one (the
   page says both ways in two places; the example and the page on environment files have the
   private one win) and a nearer folder's over a farther one's, from the request file's folder
   up to the workspace's root and no further.
6. **The private environment file is only ever read**, and only by the launcher at a start and
   by the selector for its environments' names. Its values are never on a command line, in a
   tab's title, in a notification, in `layout.json` or in a log: what the run says of the
   request is the request line **as written** (`GET {{base}}/users?t={{token}}`), and a
   failure's words go through a mask of every private value in its plain, percent-encoded and
   Base64 forms. The **response** is shown as the server sent it; a server that echoes a
   header back shows it in the tab (for the owner).
7. **A `< file` body only from inside the workspace** (after links are followed) unless the
   user's own `weep.http.filesOutsideWorkspace` is on; the private environment file is never a
   body, whatever the settings say; 64 MiB at most.
8. **`{{$env.NAME}}` is off** unless the user's own `weep.http.systemEnvironment` is on: a
   cloned repository's request file would otherwise send a token from this machine's
   environment on one click. With the key on, such a value is masked as a private one is.
9. **No cookie jar, no history, no response file.** WEEP writes nothing about a request:
   `>> file` and `>>! file` are read and passed over with a note, `@no-log` and
   `@no-cookie-jar` are read and change nothing. Each request is one connection with nothing
   kept from the one before.
10. **HTTP/1.1, `http` and `https` only.** A request that names `HTTP/2` is sent as HTTP/1.1
    and the run says so; `GRAPHQL`, `WEBSOCKET` and `GRPC` requests and any other scheme are
    refused in words. TLS is rustls with the bundled roots, as the workspace's other clients.
11. **Redirects** are followed (10 at most, the `Authorization` header not carried to another
    host: `ureq`'s default) unless the request says `@no-redirect` or the user's
    `weep.http.followRedirects` is off; the addresses passed through are listed.
12. **Time limits** of 60 seconds for the connection and 60 for the answer (the help page's
    defaults), the user's `weep.http.timeout` for both, a request's `@timeout` and
    `@connection-timeout` over them.
13. **The response as text**: the status line, the headers, the body (text by the content
    type's charset; JSON laid out two spaces a level by a formatter of WEEP's own that changes
    only the blanks between tokens, so keys keep their order and numbers their digits; a
    binary body by its size alone; 16 MiB read at most, the cut said), then the time and the
    size.
14. **One environment a workspace**, not one a file, kept by its name in `layout.json`
    (`httpEnvironment`); a row's own `environmentName` goes over it.
15. **The grammar is WEEP's own** (`crates/tree-sitter-http-request`): see step 2 for why
    crates.io's `tree-sitter-http` was not taken.
16. **Address encoding** is the least that makes a URL: blanks, controls, quotes, brackets and
    whatever is not ASCII are percent-encoded, an existing escape and every character with a
    meaning in a URL stay, a fragment is dropped; `@no-auto-encoding` sends the address as
    written. (The IDE encodes more inside query values, `@#$` for one.)
17. **`Authorization: Basic user password`** (two words) is sent as the Base64 of
    `user:password`, as the format has it; `Digest user password` is sent as written with a
    note.

### For the owner

- Decision 2: the response in the run tool's tab as plain text (no colours in the body, no
  folding of headers, no second tab per response). A read-only editor tab with JSON's colours
  is the alternative; it would be a new surface.
- Decision 4: an unresolved variable refuses the request.
- Decision 6, last sentence: the response is not masked.
- Decisions 7 and 8: the two keys and their defaults; and that there is **no key that turns
  the HTTP client itself on**: the click on a request is the user's ask, as a click on a
  `command` row's `curl` is. Rule 4's "nothing goes to the network unless a `weep.` key turns
  it on" is read as being about what WEEP does by itself.
- Decision 9: nothing is written. A cookie jar and a history would each be a file to design.
- Decision 14: one environment a workspace.
- The row's field is `environmentName`, since `environment` is Fleet's field for a row's
  variables.
- The settings rows sit in Settings' "Run and Debug" group, shown only where a request file is.
- The status bar's item takes the place a SQL file's connection has (the last item).

## Steps

| Step | What | State |
|---|---|---|
| 1 | `crates/weep-http`: the parser, environments, the resolved request, the sender, the response as text, the row and the launcher | Built, tested against a local server |
| 2 | The pack `http`, the grammar, highlighting, the JSON body as a layer, folds, symbols | Built, tested |
| 3 | The app: run icons, the row's start, the environment's selector and status item, the settings rows, `run/run-in-context` in a request | Built; seen in both skins |
| 4 | The quiet test | Run (below) |

### Step 1: `crates/weep-http`

Free of gpui; `serde`, `serde_json`, `ureq`, `base64`.

- `parse`: a file read line by line, nothing fails. `HttpFile` holds the in-place variables
  (`@name = value`) and the requests; a `Request` its place (from 1), its name (`### name`,
  `# @name name`, `# @name = name`), the request line's chars and row (where the run icon
  stands), the method (none for the short form, which is a GET), the target with its indented
  continuation lines joined, the version, the headers, the body's parts (`Text` with its
  chars; `File` for `< path`, and `<@ path` whose text gets the variables put in), the tags
  and what was read and is not run (`Skipped`: a pre-request script `< {% %}`, a response
  handler `> {% %}` over one line or many, `> file.js`, `>> file`, `>>! file`, `<> file`,
  `import` and `run` lines, a line among the headers that is no header), each with its chars
  and its reason in WEEP's words. A multipart body's lines are joined with CRLF. `Pick` names a
  request by its name or `#3`; `pick_of` gives the name where it is the only one of that name.
- `env`: `http-client.env.json` and `http-client.private.env.json` in the request file's
  folder and each folder above it up to the root. `Variables::get` takes a name or a dotted
  path into an object. A private value is marked and `Debug` never prints it; a file that is
  no JSON object is a problem said by its path and serde's line and column, never its text.
- `resolve`: `resolve(request, source) -> Result<Resolved, Refusal>`. The dynamic variables
  `$uuid`, `$random.uuid`, `$timestamp`, `$isoTimestamp`, `$randomInt`, `$random.integer`,
  `$random.float`, `$random.alphabetic`, `$random.alphanumeric`, `$random.hexadecimal`,
  `$random.email`, `$projectRoot`, and `$env.NAME` behind its key; a target that is a path
  alone takes the `Host` header; `Resolved::mask`.
- `send`: `send(resolved, settings) -> Call`; `Call::poll` gives the `Outcome` once
  (`Response`, `Failed` with masked words, `Cancelled`), `Call::cancel` answers at once. The
  worker thread (named `weep-http`) reads the body in pieces, so a cancel or the size limit
  stops it there; a cancel while the connection or the headers are awaited ends the thread at
  the time limit (ureq has no way to break a blocked call). The launcher does not need it:
  its process is killed.
- `show`: `shown(response)`, `pretty_json`, the size's and the time's words.
- `rows`, `call`, `launcher`: the run.json type, the launcher's command line (parsed back
  whole, tested), `launcher::main` (answers only to `--weep-http`) and `launcher::run`. Exit
  0 when every request was answered whatever its status, 1 when one was not sent or not
  answered, 2 when the call names nothing to send. A row without `request` runs every request
  of the file in order. `WEEP_HTTP_LAUNCHER` names another launcher (the tests' and probes'
  way; `src/bin/launcher.rs` builds one as `weep-http-launcher`).

Tests: 21 in the crate (the parser's chars, half-typed text, CRLF, scripts and tags, picks;
environments' order and that a secret is never printed; resolution, the address, the body
file's guard with a link out of the workspace, `$env`, dynamic values; bodies by type and
charset; JSON laid out; the call's arguments) and 9 in `tests/server.rs` against an HTTP
server on 127.0.0.1 made in the test: a GET as written with its headers and no cookie, a
body with POST, PUT, PATCH, DELETE and GET, the request's own `User-Agent`, redirects
followed, refused by the tag and by the settings, a redirect loop, Latin-1, a binary body, a
418, a body cut at the limit, a server that never answers (the settings' limit, the tag's,
a cancel), a failure that never carries a private value, and the launcher's run with
environment files (the request line as written, the handler's note, the values on the wire,
a body file, the refusals with the server not asked, every request of a file in order, the
program itself). No outside host is asked.

### Step 2: the pack, the grammar, highlighting

- **The grammar is WEEP's own**, `crates/tree-sitter-http-request` (grammar name `http`, MIT,
  a path crate outside the workspace as `crates/tree-sitter-jig`, its generated `parser.c`
  checked in; tree-sitter CLI 0.26.8 from nixpkgs, ABI 15; regenerate in its folder with
  `nix-shell -p tree-sitter nodejs --run 'tree-sitter generate --abi 15 && tree-sitter test'`).
  crates.io has `tree-sitter-http` 0.1.0 (MIT, published 2026-10-12) and it was **not taken**:
  it names no repository, ships no `grammar.js`, node types or queries, has 98 downloads, and
  depends on tree-sitter 0.26 where the workspace has 0.27. The maintained grammar for these
  files (rest-nvim's) is not on crates.io, and a lane takes nothing from the network but
  nixpkgs' packages. No external scanner: a newline is a token, every line-ending rule has a
  twin only the file's end can follow, so a file whose last line is being typed parses with no
  error node. Its nodes: `request_separator` (`separator_name`), `comment` (`tag`: `tag_name`,
  `tag_value`), `variable_declaration` (`variable_name`, `variable_value`), `request`
  (`method`, `target`, `http_version`, `header`: `header_name`, `header_value`; `body`;
  `input_file`, `response_handler` and `pre_request_script` with `script`, `handler_file`,
  `response_redirect`, each with `path`), `variable` (`{{name}}`) in targets, header values,
  variable values and bodies. 16 corpus cases (`test/corpus/requests.txt`).
- **The colours**, the crate's `queries/highlights.scm` on capture names `weep-syntax` already
  maps, so on Fleet's text-attribute keys and no new one: the method `keyword`, the target
  `link`, the version `number`, a header's name `identifier.field`, its value `string`, a
  separator and a comment `comment`, a separator's name `markup.heading`, a tag's name
  `metadata`, a variable's name `identifier.variable`, a dynamic one (`{{$uuid}}`)
  `identifier.this`, the braces and the script marks `punctuation`, `<`, `>`, `>>`, `=`
  `punctuation.operator`. Fleet has no key of its own for any of this; nothing was measured.
- **Layers** (`weep-syntax`'s `http.rs`): a request's body is a layer by its `Content-Type`
  (holding `json`: JSON; `xml` or `html`: HTML; any other type: no layer), and without the
  header by its first character (`{` or `[`: JSON; a tag: HTML). `{{variables}}` and `< file`
  lines stay the request file's nodes and are left out of the layer's text; a body layer's
  syntax errors are never problems. A `{% %}` script's inside is a JavaScript layer (coloured,
  never run), whose syntax errors are said.
- **Folds**: a request over several lines, a script over several lines, and the layers' own.
  **Symbols** (goto/symbol, the Symbols tool): one per request, named by `# @name`, else the
  separator's name, else `METHOD target`. The file's syntax errors are not problems.
- **The pack** `packs/http` ("HTTP Client"): one row, id `http`, name "HTTP", extensions `http`
  and `rest`, the grammar `http`, `# ` comments, the run type `weep.http`; no server, toolchain,
  adapter or formatter. In `table.rs`' `PACKS` and `PARTS` (last), the order tests, the grammar
  list of `weep-pack`'s tests and the Plugins tab's list. The file's icon is the text icon; no
  snippet language id was added.

Tests: `crates/weep-syntax/tests/http.rs` (12: the row, a sample's tree, the key of each part,
the JSON and JavaScript layers, a text body with none, the rule without a `Content-Type`, XML
as HTML, layer errors no problems, 17 half-typed texts with no error node, folds, symbols, a
reparse while typing equal to a fresh parse) and the grammar's corpus.

Where the grammar reads otherwise than a user may expect (the parser of `weep-http` agrees on
the first two): a body ends only at `###` or the file's end, so a `#` line, an `@var` line or
a second request line after the blank line is body text; under the request line with no blank
line every line is a header or a comment; methods are upper case only; in a body a line
starting `> ` or `>>` is a handler or a redirect even inside XML text; a Markdown fence marked
`rest` is now painted as a request file (the row's extension), though some mean
reStructuredText by it.

### Step 3: the app

- **Run icons**: `pack::file_places` names a request file's places (`weep_http::rows::places`:
  each request's line with its row), so the common code of `workspace/cargo.rs` puts the
  icons on, follows the edits and reads the text again after each, as for a
  `launchSettings.json`. A click opens the icon's menu ("Run 'name'"), Shift+click runs, as
  every run icon. Never debugged. The row's name, which is the tab's title, is the request's
  name, else the file's name and the request's place (`users.http #3`): never the address.
- **The start**: `weep_run::http` resolves the row to the launcher's call
  (`RunConfig::command`); `workspace/runs.rs`' `config_command` adds the chosen environment
  and the user's four keys (`weep_run::http::apply`, `workspace/http.rs`' `http_start`), and
  `launch_config` first writes the request file's unsaved text (`http_before_start`), since
  the launcher reads the file. `main.rs` answers `--weep-http` before anything else starts.
- **`run/run-in-context`** (Ctrl+Shift+R) with the caret anywhere in a request runs that
  request (`http_request_at_caret`), not only on its first line.
- **The environment**: `weep/http/select-environment` opens Fleet's selector ("HTTP
  Environment": "No Environment", then the names from the active request file's environment
  files); the status bar's last item shows the chosen name while a request file is the active
  editor and opens the selector on a click. The choice is the workspace's
  (`layout.json`, `httpEnvironment`).
- **Settings**: four rows in "Run and Debug", shown where a request file is
  (`pack::HTTP_KEYS` through the lookups rows' rule).
- **Goto**: the action is offered where a request file is (`pack::LANGUAGE_ACTIONS`).

Tests in `crates/weep`: `workspace/http.rs` (the selector's rows, the status item's words,
the request at a caret); `pack.rs` (a request file's places only where one is in the
workspace; the keys' rows).

### Step 4: the quiet test

Run on Linux, 2026-12-24: `quiet.py --weep <this lane's release>,<f7261460's release>
--displays 240 --jobs 8`, every scene (59 on each build, all exit 0) on the Fleet fixture,
which has no request file, under `strace`.

- **Programs**: the two builds start the same set (`cargo`, `rustc`, `rust-analyzer` and its
  proc-macro server, `git`, `harper-ls`, the terminal scenes' shell and what it runs); none
  is started by one build only. The launcher (`weep --weep-http`) is started in no scene.
- **Threads**: the sender's thread exists only inside the launcher's process, which only a
  started request makes; WEEP's own process gains none.
- **Shots**: 425 on each build, 374 equal to the pixel. Of the 51 others, three are the
  Plugins tab's count of bundled packs (one more: this pack), which is meant. The rest are a
  caret's blink (4 by 44 pixels), the terminal's prompt (the two builds' scratch folders
  have different names) and scenes caught mid-step on a machine under other lanes' load
  (a search field shot before its text arrived, in one build or the other). Those eight
  scenes played again three at a time differed in five other shots, the same kinds, and the
  one large difference had changed sides: timing, not the build.

## What makes the tool show

| Thing | Shows or runs when |
|---|---|
| The colours, folds and symbols of a request file; the status bar's "HTTP" | A `.http` or `.rest` file opened |
| The run icons on its requests | A `.http` or `.rest` file in the workspace and one opened; read from its text, nothing started |
| The status bar's environment item | A request file is the active editor |
| `weep/http/select-environment` in Goto; the four Settings rows | A `.http` or `.rest` file in the workspace |
| The environment files read | The selector opened (names only), or a request started (by the launcher) |
| A request sent | Only on the user's start: the icon's menu or Shift+click, `run/run-in-context`, Rerun in its tab, a `weep.http` row started from the Run & Debug popup or as another row's `dependsOn` |
| The launcher's process | From such a start to the response's end; one thread more inside it while the request is on its way |

No thread, timer or process is added to a WEEP in which no request was started.

## The network

| What goes out | When | WEEP's guard |
|---|---|---|
| The request as written, to the host it names | The user's start of that request | Nothing before the start; an unresolved name, `$env` without its key, a body file outside the workspace or the private file as a body refuse it; `http` and `https` only |
| Requests to the addresses a 3xx answer names | While following that request's redirects | 10 at most; `Authorization` not carried to another host; `@no-redirect` or `weep.http.followRedirects` |
| A DNS lookup of the request's host | With the request | None beyond the above |
| A proxy | `ureq` reads the usual proxy variables of the process's environment | The user's own environment |
| Cookies | Never: none kept, none sent but a `Cookie` header the request writes itself | No jar |
| The private environment file's values | Only inside the request the user started, where the request file puts them | Never elsewhere (decision 6) |

The keys `weep.http.filesOutsideWorkspace` and `weep.http.systemEnvironment` are read from the
user's own settings (`AppSettings.settings`), never with a workspace's `.weep/settings.json`
over them. A workspace's run.json row of type `weep.http` runs, as every row, only on the
user's start, and can name neither key: the launcher's flags for them come from the app.

## Ids

In `docs/weep-ids.md`, "The HTTP client". All WEEP's own: the action
`weep/http/select-environment`; the settings `weep.http.followRedirects`, `weep.http.timeout`,
`weep.http.filesOutsideWorkspace`, `weep.http.systemEnvironment`; the run.json type
`weep.http` with `file`, `request`, `environmentName`; the launcher's flag `--weep-http`; the
variable `WEEP_HTTP_LAUNCHER`; `layout.json`'s `httpEnvironment`; the pack id `http`, the row
id `http` (VS Code's for these files) and the grammar name `http`. The file names
`http-client.env.json` and `http-client.private.env.json` are the format's.

## What was seen

Linux, 2026-12-24, through `xprobe.py` (2560x1600 at scale 2) on a
fixture workspace (`api/users.http` with four requests, the two environment
files) against a local server on 127.0.0.1 (Python 3.13's `http.server`), in
the `fleet` skin and the `tui` skin:

- The file's highlighting: the separators' names, the methods, the URLs, the
  header names and values, `{{variables}}` (a `$` one apart), the `# @tags`,
  the JSON body as JSON and the handler script as JavaScript.
- A run icon on each request's line (four), in the gutter in `fleet` and
  before the line number in `tui`. Its menu holds "Run 'List the users'" with
  the run action's key and the common hint line; there is no Debug row.
- The status bar's item: "No Environment" at first, its tooltip, and after
  the selector ("HTTP Environment", "No Environment" above the line, `dev`
  and `staging` below) `dev`. The choice is in `layout.json` as
  `httpEnvironment` and is still there after the next save of the layout
  (the first probe found it dropped; `entry_json` keeps it now).
- Shift+click on an icon and `run/run-in-context` with the caret in a
  request: a run tab named after the request (`List the users`, `create`,
  `users.http #3`), the line `http api/users.http create --environment dev`,
  the request line as written, the notes (the handler script on line 18 is
  not run), the status line, the headers, the JSON body laid out, the time
  and the size.
- `# @no-redirect` on `/old`: `302 Found` with its `location`, not followed.
- `{{missing}}`: "Not sent: no value for {{missing}}. ..." and exit 1, the
  tab marked failed in both skins; nothing reached the server.
- The private file's token is in no tab title, no command line, no
  `layout.json`, no log: `grep -r` for it over the probe's whole scratch
  folder finds nothing.
- Settings, searched for "HTTP": the four rows under Run and Debug. Plugins:
  the bundled "HTTP Client" row and its page.
- A workspace with no request file (a `main.rs` and a README): no status
  item, and Settings searched for "HTTP" says "No settings found".

Found by looking and fixed: a file named on the command line opened before
the index knew its language was here, so it had no icons until reopened
(`places_indexed` gives such documents their places when the index is read);
and the chosen environment was dropped by the layout's next save.

Not seen: macOS and Windows (nothing here is written per system; neither was
run). A request to a real server over TLS was not made (the lane's rule
allows no network use); the TLS path is ureq's with rustls, as the pack
index's is.

## Left

- Stopping a request while it is still connecting ends only at the
  connection's time limit: the sender's thread is blocking. In the app the
  run tab's Stop kills the launcher's process, which ends at once; the limit
  is the crate's own (`Call::cancel`).
- The response is the run tab's plain text: no colours, no folding, no
  "open in editor", no saving. A response view of its own is a later step.
- One environment for the workspace, not one per file.
- Environment files are found from the request file's folder up to the
  workspace's root, the nearest winning; a request file outside the
  workspace has no icons.
- A request file made after the workspace was opened gets its icons, its
  status item and its settings rows when the index is next read (as every
  language's tools do).
- No file icon of its own, no snippets, no completion of header names or
  variables, no "Go to Declaration" on a variable.
- Body charsets other than UTF-8 are read as UTF-8 with the bad bytes
  replaced; a body that is not text is told by its length only.
- `multipart/form-data` is sent as written (the file's own boundary lines);
  its `< file` parts are read as any body part is.
- A Markdown fence named `http` or `rest` is highlighted by this grammar now.
- The handler script's layer is JavaScript without the client's globals:
  nothing is said of them, and nothing is run.
- Docker and the other Services rows are not part of this.

## Out, and why

- **Response handler and pre-request scripts** (`> {% %}`, `> file.js`, `< {% %}`): they are
  JavaScript against the IDE's `client`, `request` and `response` objects (rule 3: WEEP has no
  JavaScript engine, and running a workspace's script on a response is code execution a click
  on "run a request" does not ask for). They are read, coloured and passed over with a note.
  With them go global variables (`client.global.set`), tests (`client.test`), per-request
  variables set by a script, and `request.iteration()`.
- **A response written to a file** (`>>`, `>>!`) and **references to kept responses** (`<>`):
  WEEP writes nothing about a request (decision 9).
- **A cookie jar and the request history** (decision 9).
- **`import` and `run`** of another file's requests.
- **GraphQL, WebSocket and gRPC requests, HTTP/2 and HTTP/3**: other protocols or a client
  `ureq` is not.
- **OAuth 2 and the other `Security` blocks of an environment file** (`$auth`), Digest and
  NTLM authentication worked out, client certificates and the `SSLConfiguration` block.
- **Conversion** from and to cURL and Postman, the OpenAPI and endpoint tools, "Generate
  request", live templates.
- **The command line client** (`ijhttp`): WEEP's launcher is not a tool for scripts.
- **The Services tree**: responses live in run tabs.
- **Docker** (not this lane's: no Docker on this machine).
