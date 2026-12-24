//! The HTTP client's request files (`.http`, `.rest`; `docs/http.md`), on
//! WEEP's own grammar (`crates/tree-sitter-http-request`, whose highlight
//! query paints them): which language a body is, a file's requests as its
//! symbols, and what folds.

use crate::structure::line_region_fold;
use crate::symbols::{symbol, Symbol, SymbolKind};
use crate::Fold;
use tree_sitter::Node;

/// A request file's injections.
///
/// - A body is JSON where the request's `Content-Type` says `json`, and
///   HTML (the nearest grammar WEEP has for XML too) where it says `xml`
///   or `html`. Under any other `Content-Type` it is text: the pattern
///   names a language nothing knows, and as the later pattern it wins.
/// - A body of a request with no `Content-Type` is told by how it starts:
///   `{` (not a `{{variable}}`) or `[` is JSON, a tag HTML.
/// - A body's layers are fragments (`weep.fragment`): a `{{variable}}`, a
///   node of the host's and so no part of the layer's text, leaves a hole
///   where a value stood, and the JSON round it is no whole document. Their
///   syntax errors are not said. `weep.named-children` keeps the body's own
///   tokens (a `{` is one, where a `{{` might have begun) in the text.
/// - A script's inside (`> {% … %}`, `< {% … %}`) is JavaScript, a whole
///   program: its errors are said and a comment toggle there is `//`.
pub(crate) const INJECTIONS: &str = r#"
((body) @injection.content
 (#match? @injection.content "^\\s*(\\{[^{]|\\[)")
 (#set! injection.language "json")
 (#set! weep.named-children)
 (#set! weep.fragment))

((body) @injection.content
 (#match? @injection.content "^\\s*<[A-Za-z!?]")
 (#set! injection.language "html")
 (#set! weep.named-children)
 (#set! weep.fragment))

((request
   (header (header_name) @_name)
   (body) @injection.content)
 (#match? @_name "^(?i)content-type$")
 (#set! injection.language "text"))

((request
   (header (header_name) @_name (header_value) @_value)
   (body) @injection.content)
 (#match? @_name "^(?i)content-type$")
 (#match? @_value "(?i)json")
 (#set! injection.language "json")
 (#set! weep.named-children)
 (#set! weep.fragment))

((request
   (header (header_name) @_name (header_value) @_value)
   (body) @injection.content)
 (#match? @_name "^(?i)content-type$")
 (#match? @_value "(?i)(xml|html)")
 (#set! injection.language "html")
 (#set! weep.named-children)
 (#set! weep.fragment))

((script) @injection.content
 (#set! injection.language "javascript"))
"#;

/// A request over several lines folds from the end of its first line to
/// its last line of text; a script over several lines between its `{%`
/// and its `%}`.
pub(crate) fn fold(node: Node<'_>, text: &str) -> Option<Fold> {
    match node.kind() {
        "request" => line_region_fold(node, text),
        "response_handler" | "pre_request_script" => {
            let open = node.child(0)?;
            let last = node.child(node.child_count().checked_sub(1)?)?;
            // An open script folds to its end.
            let (close, end_row) = if last.kind() == "%}" {
                (last.start_byte(), last.start_position().row)
            } else {
                let inside = text.get(open.end_byte()..node.end_byte())?;
                let end = open.end_byte() + inside.trim_end().len();
                let rows = text.get(node.start_byte()..end)?.matches('\n').count();
                (end, node.start_position().row + rows)
            };
            let start_row = node.start_position().row;
            (end_row > start_row).then(|| Fold {
                start_row,
                end_row,
                inner: open.end_byte()..close,
                ends: node.start_byte()..close,
                dashed: false,
            })
        }
        _ => None,
    }
}

/// A request file's requests, one symbol each: named by the `# @name` tag
/// above it, else by its separator's name (`### name`), else `METHOD target`
/// as written (the target's lines joined).
pub(crate) fn walk(root: Node<'_>, text: &str, out: &mut Vec<Symbol>) {
    // The name the lines above the next request gave it: the tag's wins.
    let mut tagged: Option<Node<'_>> = None;
    let mut separated: Option<Node<'_>> = None;
    let mut cursor = root.walk();
    for item in root.named_children(&mut cursor) {
        match item.kind() {
            "request_separator" => {
                tagged = None;
                separated = named_child(item, "separator_name");
            }
            "comment" => {
                let tag = named_child(item, "tag");
                let name = tag
                    .filter(|tag| {
                        named_child(*tag, "tag_name").is_some_and(|n| slice(n, text) == "@name")
                    })
                    .and_then(|tag| named_child(tag, "tag_value"));
                tagged = name.or(tagged);
            }
            "request" => {
                let named = tagged.take().or(separated.take());
                let (at, name) = match named {
                    Some(node) => (node.byte_range(), slice(node, text).to_string()),
                    None => first_line(item, text),
                };
                let mut one = symbol(item, name, None, SymbolKind::Function, item, 0, None);
                one.range = at;
                out.push(one);
            }
            _ => {}
        }
    }
}

/// A request's `METHOD target` and the bytes of it.
fn first_line(request: Node<'_>, text: &str) -> (std::ops::Range<usize>, String) {
    let method = named_child(request, "method");
    let target = named_child(request, "target");
    let start = method
        .or(target)
        .map_or(request.start_byte(), |n| n.start_byte());
    let end = target.or(method).map_or(start, |n| n.end_byte());
    // A target over several lines is one address.
    let target: String = target
        .map(|t| slice(t, text).split_whitespace().collect())
        .unwrap_or_default();
    let name = match method {
        Some(method) if target.is_empty() => slice(method, text).to_string(),
        Some(method) => format!("{} {target}", slice(method, text)),
        None => target,
    };
    (start..end, name)
}

fn named_child<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut cursor = node.walk();
    let found = node.named_children(&mut cursor).find(|c| c.kind() == kind);
    found
}

fn slice<'a>(node: Node<'_>, text: &'a str) -> &'a str {
    text.get(node.byte_range()).unwrap_or("")
}
