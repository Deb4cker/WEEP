//! A tree's nodes without its parser ([`Nodes`]): what a caller keeps while
//! it edits the text, to ask about the text as it was (Helix mode's
//! tree-sitter keys run inside one edit of the buffer, where the document's
//! own tree is out of reach). Trees are cheap to clone.

use crate::structure::SyntaxTree;
use std::ops::Range;
use tree_sitter::Tree;

/// The file's own tree and its layers', as they were when taken.
#[derive(Clone)]
pub struct Nodes {
    tree: Tree,
    /// Each embedded range's tree with the bytes it spans.
    layers: Vec<(Tree, Range<usize>)>,
}

impl SyntaxTree {
    /// The nodes as they are now.
    pub fn nodes(&self) -> Nodes {
        Nodes {
            tree: self.tree().clone(),
            layers: self
                .layers()
                .iter()
                .filter_map(|l| {
                    let span = l.ranges.first()?.start..l.ranges.last()?.end;
                    Some((l.tree.clone(), span))
                })
                .collect(),
        }
    }
}

impl Nodes {
    /// The innermost layer that holds `range`, then the file's own tree.
    fn trees(&self, range: &Range<usize>) -> impl Iterator<Item = &Tree> {
        let mut inside: Vec<&(Tree, Range<usize>)> = self
            .layers
            .iter()
            .filter(|(_, span)| span.start <= range.start && range.end <= span.end)
            .collect();
        inside.sort_by_key(|(_, span)| span.len());
        inside
            .into_iter()
            .map(|(tree, _)| tree)
            .chain(std::iter::once(&self.tree))
    }

    /// [`SyntaxTree::expand`] on the kept trees.
    pub fn expand(&self, range: Range<usize>) -> Option<Range<usize>> {
        self.trees(&range)
            .find_map(|tree| SyntaxTree::expand_in(tree, range.clone()))
    }

    /// [`SyntaxTree::shrink`] on the kept trees.
    pub fn shrink(&self, range: Range<usize>, byte: usize) -> Option<Range<usize>> {
        self.trees(&range)
            .find_map(|tree| SyntaxTree::shrink_in(tree, range.clone(), byte))
    }

    /// The named node after (or before) the smallest named node that holds
    /// `range`, in its parent; with none there, the parent's own, and so on
    /// outwards. None at the tree's edge.
    pub fn sibling(&self, range: Range<usize>, next: bool) -> Option<Range<usize>> {
        self.trees(&range)
            .find_map(|tree| sibling_in(tree, range.clone(), next))
    }
}

fn sibling_in(tree: &Tree, range: Range<usize>, next: bool) -> Option<Range<usize>> {
    let root = tree.root_node();
    let mut node = root.descendant_for_byte_range(range.start, range.end)?;
    while !node.is_named() {
        node = node.parent()?;
    }
    loop {
        let sibling = if next {
            node.next_named_sibling()
        } else {
            node.prev_named_sibling()
        };
        if let Some(s) = sibling {
            return Some(s.start_byte()..s.end_byte());
        }
        node = node.parent()?;
    }
}

#[cfg(test)]
mod tests {
    use crate::{Language, SyntaxTree};

    #[test]
    fn kept_nodes_answer_as_the_tree_and_name_siblings() {
        let text = "fn a(x: u8, yy: u8) {}\nfn b() {}\n";
        let tree = SyntaxTree::parse(Language::Rust, text).unwrap();
        let nodes = tree.nodes();
        let x = text.find("x: u8").unwrap();
        let yy = text.find("yy: u8").unwrap();
        // The parameter `x: u8`, from its name.
        let param = nodes.expand(x..x + 1).unwrap();
        assert_eq!(&text[param.clone()], "x: u8");
        assert_eq!(nodes.expand(x..x + 1), tree.expand(x..x + 1));
        assert_eq!(nodes.sibling(param.clone(), true), Some(yy..yy + 6));
        assert_eq!(nodes.sibling(yy..yy + 6, false), Some(param.clone()));
        // The last parameter has no next one: the parameter list's does.
        let after = nodes.sibling(yy..yy + 6, true).unwrap();
        assert_eq!(&text[after], "{}");
        // A function's next sibling is the next function.
        let first = 0..text.find('\n').unwrap();
        let second = nodes.sibling(first.clone(), true).unwrap();
        assert_eq!(&text[second.clone()], "fn b() {}");
        assert_eq!(nodes.sibling(second.clone(), true), None);
        assert_eq!(nodes.shrink(first.clone(), 0), tree.shrink(first, 0));
    }
}
