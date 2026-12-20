//! The comment that describes a symbol, in its author's words.
//!
//! The text comes from the file as it is now, so a description can't outlive
//! the code it sits on. Only a comment that touches the symbol counts: one
//! with a blank line below it is about the file or a section, and guessing
//! would put one symbol's description on another.

use crate::SymbolRecord;

/// How a language writes the comment that describes a symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comments {
    /// `//` lines and `/* */` blocks above the symbol.
    Slashes,
    /// `#` lines above the symbol.
    Hashes,
    /// A docstring, or `#` lines above the symbol.
    Docstrings,
    /// `--` lines and `/* */` blocks above the symbol.
    Dashes,
}

/// The longest description, in characters.
const MAX_CHARS: usize = 240;
/// How many lines of one comment are read. Only its first paragraph is used.
const MAX_LINES: usize = 400;

/// Text that starts a comment line for a tool and not for a reader. Each one
/// is as long as its tool allows: an author's sentence can wrap anywhere, so a
/// bare word such as `type:` can also start a line of prose.
const DIRECTIVES: &[&str] = &[
    "+build ",
    "nolint:",
    "nolint //",
    "lint:ignore",
    "lint:file-ignore",
    "eslint-disable",
    "eslint-enable",
    "eslint-env",
    "tslint:disable",
    "tslint:enable",
    "prettier-ignore",
    "biome-ignore",
    "@ts-",
    "istanbul ignore",
    "noqa:",
    "type: ignore",
    "pylint:",
    "mypy:",
    "ruff:",
    "rubocop:",
    "frozen_string_literal:",
    "typed: true",
    "typed: false",
    "typed: ignore",
    "typed: strict",
    "typed: strong",
];

/// Whether a tool reads the comment line `line`, and not a person.
fn is_directive(line: &str) -> bool {
    // `//go:noinline` has no space after its colon, and prose does.
    let go = (line.strip_prefix("go:")).is_some_and(|rest| rest.starts_with(char::is_alphabetic));
    // `/* eslint no-alert: 0 */` sets a rule.
    let eslint = (line.strip_prefix("eslint "))
        .and_then(|rest| rest.split_whitespace().next())
        .is_some_and(|rule| rule.contains(':'));
    go || eslint
        || matches!(line, "nolint" | "noqa")
        || DIRECTIVES.iter().any(|d| line.starts_with(d))
}

/// Whether `line` is an editor's folding marker, such as `// region Cards`.
/// A Go author starts the comment on a function `region` with that word, too.
fn is_fold(line: &str, name: &str) -> bool {
    let word = line.split_whitespace().next().unwrap_or_default();
    matches!(word.trim_start_matches('#'), "region" | "endregion") && word != name
}

/// The first paragraph of the comment that describes `symbol`, on one line.
/// `lines` is the text of the symbol's file.
pub fn description(lines: &[&str], symbol: &SymbolRecord) -> Option<String> {
    let comments = symbol.language()?.comments();
    let docstring = (comments == Comments::Docstrings)
        .then(|| docstring(lines, symbol))
        .flatten();
    let text = match docstring {
        Some(text) => text,
        None => above(lines, symbol.start_line, comments)?,
    };
    first_paragraph(&text, symbol.short_name())
}

/// The lines of the comment that ends directly above `start_line`, without
/// its markers.
fn above(lines: &[&str], start_line: usize, comments: Comments) -> Option<Vec<String>> {
    let last = start_line.checked_sub(2)?;
    let has_blocks = matches!(comments, Comments::Slashes | Comments::Dashes);
    if has_blocks && lines.get(last)?.trim().ends_with("*/") {
        return block_above(lines, last);
    }
    let marker = match comments {
        Comments::Slashes => "//",
        Comments::Dashes => "--",
        Comments::Hashes | Comments::Docstrings => "#",
    };
    let mut found: Vec<String> = Vec::new();
    for line in lines.get(..=last)?.iter().rev().take(MAX_LINES) {
        let Some(text) = line.trim().strip_prefix(marker) else {
            break;
        };
        // `//!` describes the file, and `#!` names an interpreter.
        if text.starts_with('!') {
            break;
        }
        // The third slash of a Rust doc comment.
        let text = match comments {
            Comments::Slashes => text.strip_prefix('/').unwrap_or(text),
            _ => text,
        };
        found.push(text.trim().to_string());
    }
    found.reverse();
    (!found.is_empty()).then_some(found)
}

fn block_above(lines: &[&str], last: usize) -> Option<Vec<String>> {
    let mut found: Vec<String> = Vec::new();
    for line in lines.get(..=last)?.iter().rev().take(MAX_LINES) {
        let line = line.trim();
        let opens = line.contains("/*");
        // Code before the marker means that the comment is about that code.
        if opens && !line.starts_with("/*") {
            return None;
        }
        let text = line.strip_suffix("*/").unwrap_or(line);
        found.push(text.trim_start_matches(['/', '*']).trim().to_string());
        if opens {
            found.reverse();
            return Some(found);
        }
    }
    None
}

/// The docstring of a Python function or class.
fn docstring(lines: &[&str], symbol: &SymbolRecord) -> Option<Vec<String>> {
    let body = lines.get(symbol.line.checked_sub(1)?..symbol.end_line.min(lines.len()))?;
    // The signature can span lines. It ends at the first line that ends with
    // a colon, with any comment after the colon left out.
    let signature = body.iter().position(|line| {
        let code = line.split(" #").next().unwrap_or(line);
        code.trim_end().ends_with(':')
    })?;
    let mut rest = body
        .get(signature + 1..)?
        .iter()
        .skip_while(|line| line.trim().is_empty());
    let first = rest.next()?.trim().trim_start_matches(['r', 'R', 'u', 'U']);
    let quotes = ["\"\"\"", "'''"]
        .into_iter()
        .find(|q| first.starts_with(q))?;
    let mut found: Vec<String> = Vec::new();
    for line in std::iter::once(&first[quotes.len()..])
        .chain(rest.map(|line| line.trim()))
        .take(MAX_LINES)
    {
        if let Some((text, _)) = line.split_once(quotes) {
            found.push(text.trim().to_string());
            return Some(found);
        }
        found.push(line.trim().to_string());
    }
    None
}

fn first_paragraph(comment: &[String], name: &str) -> Option<String> {
    let paragraph: Vec<&str> = comment
        .iter()
        .map(String::as_str)
        .filter(|line| !is_directive(line))
        .skip_while(|line| line.is_empty() || is_fold(line, name))
        // A JSDoc tag, or a heading such as `# Errors`, ends the paragraph.
        .take_while(|line| !line.is_empty() && !line.starts_with('@') && !line.starts_with("# "))
        .collect();
    // A ruled line, such as `// -----`, frames the title of a section. One in
    // a later paragraph, as under `Parameters` in a docstring, doesn't.
    let is_rule = |text: &str| {
        text.chars().count() >= 3
            && text
                .chars()
                .all(|c| matches!(c, '-' | '=' | '*' | '#' | '/' | '_' | '~'))
    };
    if paragraph.iter().any(|line| is_rule(line)) {
        return None;
    }
    let words: Vec<&str> = (paragraph.iter())
        .flat_map(|line| line.split_whitespace())
        .collect();
    let text = words.join(" ");
    (!text.is_empty()).then(|| shorten(&text))
}

/// Cuts `text` after the last sentence that fits, or else after the last word.
fn shorten(text: &str) -> String {
    let Some((limit, _)) = text.char_indices().nth(MAX_CHARS) else {
        return text.to_string();
    };
    let fits = &text[..limit];
    if let Some(end) = fits.rfind(". ") {
        return fits[..=end].to_string();
    }
    let end = fits.rfind(' ').unwrap_or(limit);
    format!("{}…", &fits[..end])
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::SymbolIndex;

    /// The description of the symbol `name` in `src`, indexed as `file`.
    fn described(file: &str, src: &str, name: &str) -> Option<String> {
        let index = SymbolIndex::index_single_source(Path::new("."), Path::new(file), src).unwrap();
        let symbol = (index.symbols().iter())
            .find(|s| s.short_name() == name)
            .unwrap_or_else(|| panic!("no symbol {name} in {file}"));
        description(&src.lines().collect::<Vec<_>>(), symbol)
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    /// The description is what a reader gets instead of a bare name, so each
    /// language's own way of writing one has to work.
    #[test]
    fn every_language_describes_a_symbol_with_its_own_comments() {
        for (file, src, name) in [
            ("src/a.rs", "/// Charges a card.\n#[must_use]\npub fn charge() {}\n", "charge"),
            ("a.go", "package a\n\n// Charges a card.\nfunc Charge() {}\n", "Charge"),
            ("a.ts", "/**\n * Charges a card.\n * @param id the card\n */\nexport function charge(id: string) {}\n", "charge"),
            ("a.js", "// Charges a card.\nfunction charge() {}\n", "charge"),
            ("a.py", "@traced\ndef charge(\n    card,\n):  # noqa\n    \"\"\"Charges a card.\n\n    Retries once.\n    \"\"\"\n    return 1\n", "charge"),
            ("b.py", "# Charges a card.\ndef charge():\n    return 1\n", "charge"),
            ("a.rb", "# Charges a card.\ndef charge\nend\n", "charge"),
            ("a.proto", "syntax = \"proto3\";\n\n// Charges a card.\nmessage Charge { string id = 1; }\n", "Charge"),
            ("a.sql", "-- Charges a card.\nCREATE TABLE charge (id text);\n", "charge"),
        ] {
            assert_eq!(described(file, src, name), some("Charges a card."), "{file}");
        }
    }

    /// A comment about something else on the wrong symbol is worse than none.
    #[test]
    fn a_comment_that_is_not_about_the_symbol_is_left_out() {
        for (why, src) in [
            (
                "a blank line separates it",
                "// About the file.\n\nfunc Charge() {}\n",
            ),
            (
                "it follows other code",
                "var x = 1 /* about x */\nfunc Charge() {}\n",
            ),
            (
                "it follows other code",
                "var x = 1 // about x\nfunc Charge() {}\n",
            ),
            (
                "it's a section title",
                "// ------\n// Charges\n// ------\nfunc Charge() {}\n",
            ),
            ("it's for a tool", "//go:noinline\nfunc Charge() {}\n"),
        ] {
            let src = format!("package a\n\n{src}");
            assert_eq!(described("a.go", &src, "Charge"), None, "{why}: {src}");
        }
    }

    /// NumPy and reStructuredText docstrings underline the titles of their
    /// later sections. Only a ruler in the paragraph that is shown makes it a
    /// title.
    #[test]
    fn a_ruler_in_a_later_paragraph_keeps_the_description() {
        for ruler in ["----------", "==========", "~~~~~~~~~~"] {
            let src = format!(
                "def charge(card):\n    \"\"\"Charges a card.\n\n    Parameters\n    {ruler}\n    card : str\n    \"\"\"\n"
            );
            assert_eq!(
                described("a.py", &src, "charge"),
                some("Charges a card."),
                "{ruler}"
            );
        }
        let title = "# Cards\n# -----\ndef charge():\n    return 1\n";
        assert_eq!(described("a.py", title, "charge"), None);
    }

    /// An author's line can wrap before any word, and the rest of the sentence
    /// without that line says something else.
    #[test]
    fn prose_that_starts_like_a_directive_is_kept() {
        for word in [
            "region",
            "endregion",
            "type:",
            "typed:",
            "go:",
            "lint:",
            "nolint",
            "noqa",
            "eslint",
            "istanbul",
            "frozen_string_literal",
        ] {
            let src = format!(
                "package a\n\n// Charge finds the nearest\n// {word} of the card.\nfunc Charge() {{}}\n"
            );
            assert_eq!(
                described("a.go", &src, "Charge"),
                Some(format!("Charge finds the nearest {word} of the card.")),
            );
        }
        let named = "package a\n\n// region returns the card's region.\nfunc region() {}\n";
        assert_eq!(
            described("a.go", named, "region"),
            some("region returns the card's region.")
        );
    }

    #[test]
    fn a_line_for_a_tool_is_left_out_of_the_description() {
        for line in [
            "//go:noinline",
            "//nolint",
            "//nolint:errcheck",
            "//nolint // the caller checks",
            "//lint:ignore U1000 used by a plugin",
            "// eslint-disable-next-line no-alert",
            "/* eslint no-alert: 0 */",
            "// prettier-ignore",
            "// istanbul ignore next",
        ] {
            let alone = format!("{line}\nfunction charge() {{}}\n");
            assert_eq!(described("a.js", &alone, "charge"), None, "{line}");
            if line.starts_with("//") {
                let below = format!("// Charges a card.\n{alone}");
                assert_eq!(
                    described("a.js", &below, "charge"),
                    some("Charges a card."),
                    "{line}"
                );
            }
        }
        for line in [
            "# type: ignore",
            "# noqa: E501",
            "# typed: strict",
            "# region Cards",
        ] {
            let src = format!("{line}\ndef charge():\n    return 1\n");
            assert_eq!(described("a.py", &src, "charge"), None, "{line}");
        }
    }

    #[test]
    fn a_long_comment_ends_at_a_sentence() {
        let first = format!("{}.", "word ".repeat(30).trim_end());
        let src = format!("/// {first} {}\npub fn charge() {{}}\n", "more ".repeat(60));
        assert_eq!(described("src/a.rs", &src, "charge"), some(&first));

        let src = format!("/// {}\npub fn charge() {{}}\n", "é".repeat(MAX_CHARS * 2));
        let cut = described("src/a.rs", &src, "charge").unwrap();
        assert_eq!(cut.chars().count(), MAX_CHARS + 1, "{cut}");
    }
}
