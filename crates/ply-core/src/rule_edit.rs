//! What changed in the text of a binding doc, for the pull request report.
//!
//! A reviewer who reads "rule wording edited" has to find the edit before
//! they can judge it, and one word is enough to weaken a rule. This module
//! finds the passages that differ between the base and the head, and marks the
//! words that were removed and added.
//!
//! The comparison ignores what [`crate::lock::doc_text_hash`] ignores: line
//! wrapping in prose and generated view text.

use pulldown_cmark::{Event, Parser, Tag};
use serde::Serialize;

use crate::parser::{frontmatter_block, MARKDOWN_OPTIONS};
use crate::render::{generated_line_ranges, hashable_body};
use crate::report::{diff_lines, md_text, EditOp};

/// How the text of one binding doc differs between the base and the head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleEdit {
    pub doc: String,
    /// The doc's path on the head, or on the base when the head has no such doc.
    pub doc_path: String,
    /// False when Ply found no earlier text to compare with, so that an empty
    /// `passages` doesn't read as "nothing changed".
    pub compared: bool,
    /// The changed passages in document order. Empty when the base already
    /// had the same text.
    pub passages: Vec<Passage>,
}

/// One run of changed lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Passage {
    /// The first line of `after` on the head. When `after` is empty, the first
    /// line of `before` on the base.
    pub line: usize,
    pub before: String,
    pub after: String,
    /// Whether a line of a code block changed, where whitespace counts.
    #[serde(skip)]
    literal: bool,
}

impl RuleEdit {
    /// Compares two versions of a doc's source. `None` for `new` means that
    /// the doc was deleted. `None` for `old` means that no earlier version was
    /// found.
    pub fn between(doc: &str, doc_path: &str, old: Option<&str>, new: Option<&str>) -> Self {
        Self {
            doc: doc.to_string(),
            doc_path: doc_path.to_string(),
            compared: old.is_some(),
            passages: old
                .map(|old| changed_passages(old, new.unwrap_or_default()))
                .unwrap_or_default(),
        }
    }
}

/// Classify lines in the complete authored body. An edit often starts in
/// the middle of a code block, where the changed lines alone look like prose.
/// Use the original lines, including indentation that CommonMark removes
/// from the parsed text of indented blocks and nested fences.
pub(crate) fn body_lines(body: &str) -> impl Iterator<Item = (&str, bool)> {
    let mut blocks = Parser::new_ext(body, MARKDOWN_OPTIONS)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(_))).then_some(range)
        })
        .peekable();
    let mut offset = 0;
    body.split_inclusive('\n').map(move |raw| {
        while blocks.next_if(|block| block.end <= offset).is_some() {}
        offset += raw.len();
        let literal = blocks.peek().is_some_and(|block| block.start < offset);
        let line = raw
            .strip_suffix("\r\n")
            .or_else(|| raw.strip_suffix('\n'))
            .unwrap_or(raw);
        (line, literal)
    })
}

#[derive(Clone, Copy)]
struct Line<'a> {
    number: usize,
    text: &'a str,
    literal: bool,
}

/// Keep the original line numbers and the frontmatter in the report. Only
/// the body is Markdown, and generated output must not open or close a fence.
fn authored_lines(raw: &str) -> Vec<Line<'_>> {
    let (_, body, offset) = frontmatter_block(raw);
    let mut generated = generated_line_ranges(body).into_iter().peekable();
    let clean = hashable_body(body);
    let mut lines = body_lines(&clean);
    raw.lines()
        .enumerate()
        .filter_map(|(idx, text)| {
            let literal = if let Some(at) = idx.checked_sub(offset) {
                while generated.next_if(|range| range.end <= at).is_some() {}
                if generated.peek().is_some_and(|range| range.contains(&at)) {
                    return None;
                }
                lines.next()?.1
            } else {
                false
            };
            Some(Line {
                number: idx + 1,
                text,
                literal,
            })
        })
        .collect()
}

fn changed_passages(old: &str, new: &str) -> Vec<Passage> {
    let old_lines = authored_lines(old);
    let new_lines = authored_lines(new);
    let old_text: Vec<&str> = old_lines.iter().map(|line| line.text).collect();
    let new_text: Vec<&str> = new_lines.iter().map(|line| line.text).collect();

    let mut passages = Vec::new();
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut close = |before: &mut Vec<Line>, after: &mut Vec<Line>| {
        if before.is_empty() && after.is_empty() {
            return;
        }
        let said = |lines: &[Line]| {
            lines
                .iter()
                .find(|line| line.literal || !line.text.trim().is_empty())
                .map(|line| line.number)
        };
        let text = |lines: &[Line]| {
            // Blank lines between paragraphs are no text on this side.
            if said(lines).is_none() {
                return String::new();
            }
            let mut text = lines
                .iter()
                .map(|line| line.text)
                .collect::<Vec<_>>()
                .join("\n");
            // Distinguish blank lines of a code block from no lines at all.
            if lines.iter().all(|line| line.text.is_empty()) {
                text.push('\n');
            }
            text
        };
        let (old, new) = (text(before), text(after));
        let literal = before.iter().chain(after.iter()).any(|line| line.literal);
        if literal || !old.split_whitespace().eq(new.split_whitespace()) {
            passages.push(Passage {
                line: said(after).or_else(|| said(before)).unwrap_or(1),
                before: old,
                after: new,
                literal,
            });
        }
        before.clear();
        after.clear();
    };

    let (mut i, mut j) = (0, 0);
    for op in diff_lines(&old_text, &new_text) {
        match op {
            EditOp::Context(_) => {
                // A blank line can turn indented prose into a code block.
                if old_lines[i].literal == new_lines[j].literal {
                    close(&mut before, &mut after);
                } else {
                    before.push(old_lines[i]);
                    after.push(new_lines[j]);
                }
                i += 1;
                j += 1;
            }
            EditOp::Delete(_) => {
                before.push(old_lines[i]);
                i += 1;
            }
            EditOp::Insert(_) => {
                after.push(new_lines[j]);
                j += 1;
            }
        }
    }
    close(&mut before, &mut after);
    passages
}

/// Markdown collapses spaces. Show indentation, tabs, repeated spaces and
/// blank lines explicitly, escaping all repository text as for prose.
fn mark_literal(passage: &Passage) -> String {
    let mut parts = Vec::new();
    for (mark, text) in [
        (Mark::Removed, &passage.before),
        (Mark::Added, &passage.after),
    ] {
        if text.is_empty() {
            continue;
        }
        let visible = |line: &str| {
            if line.is_empty() {
                return "↵".to_string();
            }
            let mut out = String::new();
            let mut chars = line.chars().peekable();
            let mut space = true;
            while let Some(ch) = chars.next() {
                out.push(match ch {
                    ' ' if space || chars.peek().is_none_or(|next| next.is_whitespace()) => '·',
                    '\t' => '→',
                    _ => ch,
                });
                space = ch.is_whitespace();
            }
            md_text(&out)
        };
        let text = if text.trim_matches('\n').is_empty() {
            &text[..text.len() - 1]
        } else {
            text
        };
        let lines = text.split('\n').map(visible).collect::<Vec<_>>();
        parts.push(mark.wrap(&lines.join("<br>")));
    }
    parts.join("<br>")
}

/// One word of a passage.
#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    starts_line: bool,
}

fn words(text: &str) -> Vec<Word<'_>> {
    text.lines()
        .flat_map(|line| {
            line.split_whitespace().enumerate().map(|(idx, text)| Word {
                text,
                starts_line: idx == 0,
            })
        })
        .collect()
}

/// The tags around a run of words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Kept,
    Removed,
    Added,
}

impl Mark {
    fn wrap(self, text: &str) -> String {
        match self {
            Mark::Kept => text.to_string(),
            Mark::Removed => format!("<del>{text}</del>"),
            Mark::Added => format!("<ins><b>{text}</b></ins>"),
        }
    }
}

/// One passage as a single line of Markdown, with the removed words struck
/// through and the added words underlined in bold. Every word comes from the
/// repository under review, so all of it goes through [`md_text`].
pub(crate) fn mark_words(passage: &Passage) -> String {
    // A word diff cannot show these edits to a code block. Retain the line
    // layout when splitting into words would lose spacing, or all words are
    // unchanged. Spacing in prose says nothing, so its words are marked.
    let loses_spacing = |text: &str| {
        text.ends_with('\n')
            || text.lines().any(|line| {
                line.is_empty() || line.trim() != line || line.contains("  ") || line.contains('\t')
            })
    };
    if passage.literal
        && (loses_spacing(&passage.before)
            || loses_spacing(&passage.after)
            || passage
                .before
                .split_whitespace()
                .eq(passage.after.split_whitespace()))
    {
        return mark_literal(passage);
    }
    let old = words(&passage.before);
    let new = words(&passage.after);
    let old_texts: Vec<&str> = old.iter().map(|word| word.text).collect();
    let new_texts: Vec<&str> = new.iter().map(|word| word.text).collect();
    let ops = diff_lines(&old_texts, &new_texts);
    let kept = ops
        .iter()
        .filter(|op| matches!(op, EditOp::Context(_)))
        .count();

    let mut marked: Vec<(Mark, Word<'_>)> = Vec::with_capacity(ops.len());
    if kept * 2 < old.len().min(new.len()) {
        // Two texts that share only a few words are a rewrite. Word marks
        // would interleave them, so the old text goes before the new text.
        marked.extend(old.iter().map(|word| (Mark::Removed, *word)));
        marked.extend(new.iter().map(|word| (Mark::Added, *word)));
    } else {
        let (mut old, mut new) = (old.iter(), new.iter());
        let mut added: Vec<(Mark, Word<'_>)> = Vec::new();
        for op in ops {
            match op {
                EditOp::Delete(_) => marked.extend(old.next().map(|word| (Mark::Removed, *word))),
                EditOp::Insert(_) => added.extend(new.next().map(|word| (Mark::Added, *word))),
                EditOp::Context(_) => {
                    old.next();
                    // Within one change, the removed words go first.
                    marked.append(&mut added);
                    marked.extend(new.next().map(|word| (Mark::Kept, *word)));
                }
            }
        }
        marked.append(&mut added);
    }

    let mut out = String::new();
    for run in marked.chunk_by(|a, b| a.0 == b.0 && !b.1.starts_line) {
        if !out.is_empty() {
            out.push_str(if run[0].1.starts_line { "<br>" } else { " " });
        }
        let text: Vec<&str> = run.iter().map(|(_, word)| word.text).collect();
        out.push_str(&run[0].0.wrap(&md_text(&text.join(" "))));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "---\nid: inv/charge\nauthority: binding\n---\n\n# Charge once\n\nA retry must persist the key\nbefore it calls the provider.\n\n1. Every charge is logged.\n";

    fn edit(new: &str) -> RuleEdit {
        RuleEdit::between("inv/charge", "docs/charge.md", Some(RULE), Some(new))
    }

    fn marked(new: &str) -> Vec<String> {
        edit(new).passages.iter().map(mark_words).collect()
    }

    /// One word is enough to weaken a rule, and the report is where a reviewer
    /// looks for it. The word is marked even when the paragraph around it was
    /// wrapped again, which a line diff shows as a rewrite.
    #[test]
    fn a_weakened_word_is_the_only_one_marked_in_a_rewrapped_paragraph() {
        let same_lines = RULE.replace("must", "should");
        let rewrapped = RULE.replace(
            "A retry must persist the key\nbefore it calls the provider.",
            "A retry should persist\nthe key before it calls\nthe provider.",
        );
        assert_eq!(
            marked(&same_lines),
            ["A retry <del>must</del> <ins><b>should</b></ins> persist the key"]
        );
        assert_eq!(
            marked(&rewrapped),
            ["A retry <del>must</del> <ins><b>should</b></ins> persist<br>the key before it calls<br>the provider."]
        );
    }

    /// Prose is indented in a nested list, and it can hold a hard break or a
    /// blank line. The changed word must stand out there too.
    #[test]
    fn a_weakened_word_is_marked_whatever_the_spacing_of_the_prose() {
        let word = "<del>must</del> <ins><b>should</b></ins>";
        for prose in [
            "1. Keys:\n   - A key must rotate.",
            "- A key\n  that must rotate.",
            "A key must rotate.  \nIt has an owner.",
            "Keys expire.  A key must rotate.",
            "A key must\trotate.",
        ] {
            let old = format!("{RULE}\n{prose}\n");
            let new = format!("{RULE}\n{}\n", prose.replace("must", "should"));
            let edit = RuleEdit::between("a", "a.md", Some(&old), Some(&new));
            assert_eq!(edit.passages.len(), 1, "{prose}");
            let shown = mark_words(&edit.passages[0]);
            assert!(shown.contains(word), "{prose}: {shown}");
            assert_eq!(shown.matches("<del>").count(), 1, "{prose}: {shown}");
        }
        // The edit also joins two paragraphs, so it spans a blank line.
        let old = format!("{RULE}\nA key must rotate.\n\nA log must stay.\n");
        let new = format!("{RULE}\nA key should rotate.\nA log should stay.\n");
        let edit = RuleEdit::between("a", "a.md", Some(&old), Some(&new));
        let shown: String = edit.passages.iter().map(mark_words).collect();
        assert_eq!(shown.matches(word).count(), 2, "{shown}");
    }

    /// The lock's text hash ignores both, so the report must not send a
    /// reviewer to them.
    #[test]
    fn wrapping_and_generated_text_are_not_edits() {
        let rewrapped = RULE.replace("the key\nbefore it", "the key before\nit");
        assert_ne!(RULE, rewrapped);
        assert_eq!(edit(&rewrapped).passages, []);

        let view = |row: &str, rule: &str| {
            format!(
                "# T\n\n```ply-graph\nview: symbols\n```\n\n{}\n{row}\n{}\n\nKeys {rule}.\n",
                crate::render::BEGIN_MARKER,
                crate::render::END_MARKER,
            )
        };
        let between = |old: &str, new: &str| RuleEdit::between("a", "a.md", Some(old), Some(new));
        let old = view("| a |", "rotate");
        assert_eq!(between(&old, &view("| a |\n| b |", "rotate")).passages, []);

        // An edit after the view is still found, at its line in the file.
        let new = view("| a |\n| b |", "stay");
        let passages = between(&old, &new).passages;
        assert_eq!(passages.len(), 1);
        let line = new.lines().position(|line| line == "Keys stay.").unwrap() + 1;
        assert_eq!(
            (passages[0].line, &*passages[0].after),
            (line, "Keys stay.")
        );
    }

    /// Each case would have the same hash and no passage if the parser
    /// treated a changed line in isolation as a paragraph.
    #[test]
    fn literal_whitespace_survives_the_hash_and_the_report() {
        let hash = |raw: &str| {
            let doc = crate::parser::parse_document_str(std::path::Path::new("a.md"), raw).unwrap();
            crate::lock::doc_text_hash(&doc)
        };
        let between = |old: &str, new: &str| RuleEdit::between("a", "a.md", Some(old), Some(new));
        for (body, from, to, visible) in [
            ("~~~\nold\n~~~", "old", "new\n", "new<br>↵"),
            ("~~~\na b\n~~~", "a b", "a  b", "a··b"),
            ("    one\n    two", "    two", "      two", "······two"),
            ("> ```\n> x\n> ```", "> x", "> \tx", "→x"),
            ("```\nfirst\nlast\n```", "first", "first\n", "↵"),
            ("```\nline\n```", "line", "line  ", "line··"),
            ("```\nfoo bar\n```", "foo bar", "foo\nbar", "foo<br>bar"),
            ("```\n\n```", "\n\n", "\n \n", "·"),
        ] {
            let old = format!("{RULE}\n## Example\n\n{body}\n");
            let new = old.replace(body, &body.replace(from, to));
            let crlf = new.replace('\n', "\r\n");
            assert_ne!(hash(&old), hash(&new), "{body}");
            assert_eq!(hash(&crlf), hash(&new), "{body}");
            assert!(between(&crlf, &new).passages.is_empty());
            let passages = between(&old, &crlf).passages;
            assert_eq!(passages.len(), 1, "{body}");
            let shown = mark_words(&passages[0]);
            assert!(shown.contains(visible), "{body}: {shown}");
            assert_ne!(passages[0].before, passages[0].after, "{body}");
        }
    }

    #[test]
    fn a_literal_change_after_a_generated_view_uses_the_original_line_number() {
        let view = |rows: &str, indent: &str| {
            format!(
            "{RULE}\n```ply-graph\nview: symbols\n```\n\n{}\n{rows}\n{}\n\n~~~\n{indent}<!-- @acme\n~~~\n",
            crate::render::BEGIN_MARKER,
            crate::render::END_MARKER,
        )
        };
        let old = view("one", " ");
        let new = view("one\ntwo", "  ");
        let edit = RuleEdit::between("a", "a.md", Some(&old), Some(&new));
        assert_eq!(edit.passages.len(), 1);
        let passage = &edit.passages[0];
        assert_eq!(new.lines().nth(passage.line - 1), Some("  <!-- @acme"));
        let marked = mark_words(passage);
        assert!(
            marked.contains("··&lt;") && !marked.contains("@acme"),
            "{marked}"
        );
    }

    /// The frontmatter decides whether a rule binds at all.
    #[test]
    fn a_downgrade_in_the_frontmatter_is_an_edit() {
        let passages = edit(&RULE.replace("authority: binding", "authority: advisory")).passages;
        assert_eq!(passages.len(), 1);
        assert_eq!(passages[0].line, 3);
        assert_eq!(
            mark_words(&passages[0]),
            "authority: <del>binding</del> <ins><b>advisory</b></ins>"
        );
    }

    /// Marks on the few words that two sentences share would make both
    /// unreadable.
    #[test]
    fn a_rewrite_shows_the_old_text_and_then_the_new_text() {
        let new = RULE.replace(
            "1. Every charge is logged.",
            "The team reads logs when there is time.",
        );
        assert_eq!(
            marked(&new),
            ["<del>1. Every charge is logged.</del><br><ins><b>The team reads logs when there is time.</b></ins>"]
        );
    }

    #[test]
    fn a_deleted_doc_shows_its_text_and_a_missing_base_is_not_a_match() {
        let deleted = RuleEdit::between("a", "a.md", Some("Keys rotate.\n"), None);
        assert!(deleted.compared);
        assert_eq!(deleted.passages.len(), 1);
        assert_eq!(mark_words(&deleted.passages[0]), "<del>Keys rotate.</del>");
        assert_eq!(deleted.passages[0].after, "");

        let unknown = RuleEdit::between("a", "a.md", None, Some("Keys rotate.\n"));
        assert!(!unknown.compared && unknown.passages.is_empty());
    }
}
