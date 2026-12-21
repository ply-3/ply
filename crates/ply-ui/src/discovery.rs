//! Optional source navigation. This data never enters the anchor graph,
//! context compiler, lock, or published Pages snapshot.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use ply_ast::imports::local_imports;
use ply_core::{Authority, DocKind, Document};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use serde::Serialize;

use crate::snapshot::{with_inputs, Inputs, Snapshot};

/// Each key is an indexed path, including files with no known relationships.
pub type Discovery = BTreeMap<String, FileEvidence>;

#[derive(Debug, Default, Serialize)]
pub struct FileEvidence {
    pub definitions: Vec<Definition>,
    pub mentions: Vec<Mention>,
    pub imports: Vec<Import>,
    /// Additional observations past the per-list limits.
    pub omitted: usize,
}

#[derive(Debug, Serialize)]
pub struct Definition {
    pub name: String,
    pub kind: String,
    pub line: usize,
}

#[derive(Debug, Serialize)]
pub struct Import {
    pub path: String,
    pub line: usize,
}

#[derive(Debug, Serialize)]
pub struct Mention {
    pub doc_id: String,
    pub line: usize,
    /// A unique filename in inline code is weaker than the full path.
    pub filename_only: bool,
}

const LIMIT: usize = 64;
const DEFINITION_LIMIT: usize = 400;

/// Compute opt-in observations alongside an ordinary snapshot of the same inputs.
///
/// # Errors
///
/// Returns the same errors as [`crate::snapshot_for_repo`].
pub fn snapshot_with_discovery(root: &Path) -> Result<(Snapshot, Discovery)> {
    with_inputs(root, discover)
}

fn discover(inputs: &Inputs<'_>) -> Discovery {
    let index = inputs.page_syms;
    let mut files = Discovery::new();
    for path in index.files() {
        files
            .entry(path.to_string_lossy().replace('\\', "/"))
            .or_default();
    }
    for symbol in index.symbols() {
        let path = symbol.file.to_string_lossy().replace('\\', "/");
        let Some(file) = files.get_mut(&path) else {
            continue;
        };
        if file.definitions.len() >= DEFINITION_LIMIT || symbol.short_name().len() > 256 {
            file.omitted += 1;
        } else {
            file.definitions.push(Definition {
                name: symbol.short_name().into(),
                kind: symbol.kind.clone(),
                line: symbol.line,
            });
        }
    }
    for (path, imports) in local_imports(inputs.root, index) {
        let Some(file) = files.get_mut(&path) else {
            continue;
        };
        file.omitted += imports.len().saturating_sub(LIMIT);
        file.imports = imports
            .into_iter()
            .take(LIMIT)
            .map(|(path, line)| Import { path, line })
            .collect();
    }
    let mut names = BTreeMap::new();
    for path in files.keys() {
        if let Some(name) = path.rsplit('/').next() {
            names
                .entry(name.to_owned())
                .and_modify(|p| *p = None)
                .or_insert_with(|| Some(path.clone()));
        }
    }
    let inactive = inputs.kg.effective_inactive_docs();
    for doc in inputs.kg.sorted_docs() {
        if inactive.contains(doc.id.as_str())
            || doc.authority == Authority::Ephemeral
            || doc.kind == DocKind::Scratch
        {
            continue;
        }
        mentions(doc, &mut files, &names);
    }
    for file in files.values_mut() {
        file.mentions.sort_by_key(|m| m.filename_only);
    }
    files
}

// One observation per document/file pair. Prefer the first full path to
// any shorthand. Read the parsed body only, never frontmatter or source notes.
fn mentions(doc: &Document, files: &mut Discovery, names: &BTreeMap<String, Option<String>>) {
    let mut hits = BTreeMap::new();
    let mut blocked = 0usize;
    let breaks: Vec<_> = doc.body.match_indices('\n').map(|(i, _)| i).collect();
    for (event, range) in Parser::new(&doc.body).into_offset_iter() {
        let (text, inline) = match event {
            Event::Start(Tag::CodeBlock(_) | Tag::Image { .. } | Tag::Link { .. }) => {
                blocked += 1;
                continue;
            }
            Event::End(TagEnd::CodeBlock | TagEnd::Image | TagEnd::Link) => {
                blocked = blocked.saturating_sub(1);
                continue;
            }
            Event::Code(s) if blocked == 0 && !s.contains(char::is_whitespace) => (s, true),
            Event::Text(s) if blocked == 0 => (s, false),
            _ => continue,
        };
        let line = 1 + doc.body_line_offset + breaks.partition_point(|b| *b < range.start);
        for word in
            text.split(|c: char| !inline && (c.is_whitespace() || ",;()[]{}<>\"'|".contains(c)))
        {
            let token = word.trim_end_matches(['.', ':']);
            let token = token
                .rsplit_once(':')
                .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                .map_or(token, |(p, _)| p);
            let relative = token.strip_prefix("./").unwrap_or(token);
            let (path, short) = if relative.contains('/') || token.starts_with("./") {
                let Some((path, _)) = files.get_key_value(relative) else {
                    continue;
                };
                (path, false)
            } else if inline {
                let Some(Some(path)) = names.get(relative) else {
                    continue;
                };
                (path, path.contains('/'))
            } else {
                continue;
            };
            let hit = hits.entry(path.as_str()).or_insert((short, line));
            if !short && hit.0 {
                *hit = (false, line)
            }
        }
    }
    let found: Vec<_> = hits.into_iter().map(|(p, h)| (p.to_owned(), h)).collect();
    for (path, (filename_only, line)) in found {
        let Some(file) = files.get_mut(&path) else {
            continue;
        };
        if file.mentions.len() < LIMIT && doc.id.len() <= 1024 {
            file.mentions.push(Mention {
                doc_id: doc.id.clone(),
                line,
                filename_only,
            });
        } else {
            file.omitted += 1;
        }
    }
}
