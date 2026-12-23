//! A read-only inventory of the corpus visible to an unfiltered search.
//! A mapping provides relevance, never evidence that a claim is checked.
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use serde::Serialize;

use crate::graph::is_excluded;
use crate::links::Files;
use crate::lock::{anchor_evidence, anchor_key};
use crate::parser::DocOutline;
use crate::query::SCHEMA_VERSION;
use crate::search::symbols_for_anchors;
use crate::unread::{unread_markdown, UnreadMarkdown};
use crate::{Authority, DocKind, DocStatus, Document, Evidence, KnowledgeGraph, PlyConfig};

#[derive(Debug, Serialize)]
pub struct Overview {
    pub schema_version: u32,
    pub doc_roots: Vec<String>,
    pub unlisted_preset_roots: Vec<String>,
    pub unread_markdown: UnreadMarkdown,
    pub discovered_docs: usize,
    pub inactive_docs: usize,
    pub excluded_docs: usize,
    pub searchable_docs: usize,
    pub by_kind: BTreeMap<&'static str, usize>,
    pub connected_docs: usize,
    pub anchored_docs: usize,
    pub mapped_only_docs: usize,
    pub unlinked_docs: usize,
    /// A broken reference can coexist with another working connection.
    pub unresolved_docs: usize,
    pub suggested_query: Option<String>,
    pub docs: Vec<OverviewDoc>,
}

/// One example of each type of connection and the first unresolved code
/// reference, if present. Full diagnostics belong to `ply check`.
#[derive(Debug, Serialize)]
pub struct OverviewDoc {
    pub path: String,
    pub kind: DocKind,
    pub status: DocStatus,
    pub authority: Authority,
    pub anchor: Option<String>,
    pub mapping: Option<String>,
    pub unresolved: Option<String>,
}

impl OverviewDoc {
    pub fn connected(&self) -> bool {
        self.anchor.is_some() || self.mapping.is_some()
    }
}

/// A copyable query must match indexed text and be safe inside shell quotes.
/// Only use words from a real heading, never a fallback ID or a body excerpt.
fn heading_query(doc: &Document) -> Option<String> {
    let outline = DocOutline::of(&doc.body, doc.body_line_offset);
    // A specific section usually gives a more useful first hit than a
    // page title or a generic heading like "Purpose".
    let mut fallback = None;
    for heading in outline.headings {
        let words: Vec<_> = heading
            .text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty() && word.len() <= 48)
            .take(5)
            .collect();
        if heading.level > 1 && words.len() >= 2 {
            return Some(words.join(" "));
        }
        if !words.is_empty() && fallback.is_none() {
            fallback = Some(words.join(" "));
        }
    }
    fallback
}

/// Read the same roots and resolve the same links as default `ply search`.
///
/// # Errors
///
/// An invalid config, graph, links file or index fails the whole inventory.
pub fn overview(root: &Path) -> Result<Overview> {
    let cfg = PlyConfig::load_or_default(root)?;
    let graph = KnowledgeGraph::build_from_repo(root, &cfg)?;
    let syms = symbols_for_anchors(root, &cfg, &graph)?;
    let inactive = graph.effective_inactive_docs();
    let mut files = Files::default();
    let mut by_kind = BTreeMap::new();
    let mut docs = Vec::new();
    let mut visible: Vec<_> = graph
        .docs
        .values()
        .filter(|d| !inactive.contains(d.id.as_str()) && !is_excluded(d, &cfg))
        .collect();
    // Show current rules first. Break ties by path even for generated IDs.
    visible.sort_unstable_by_key(|d| {
        (
            !d.status.is_current(),
            !d.is_binding(),
            Reverse(d.kind.rank_weight()),
            &d.path,
        )
    });
    let mut suggested_query = None;
    let mut fallback_query = None;
    for doc in visible {
        *by_kind.entry(doc.kind.as_str()).or_default() += 1;
        let mut row = OverviewDoc {
            path: doc.path.to_string_lossy().into_owned(),
            kind: doc.kind,
            status: doc.status,
            authority: doc.authority,
            anchor: None,
            mapping: None,
            unresolved: None,
        };
        for anchor in &doc.anchors {
            let Some(key) = anchor_key(anchor) else {
                continue;
            };
            if anchor_evidence(root, anchor, &syms) == Evidence::Prose {
                row.unresolved.get_or_insert(key);
            } else {
                row.anchor.get_or_insert(key);
            }
        }
        for code in graph.links.of(doc).flat_map(|link| &link.code) {
            if files.any(root, code) {
                row.mapping.get_or_insert_with(|| code.clone());
            } else {
                row.unresolved
                    .get_or_insert_with(|| format!("mapping {code}"));
            }
        }
        let query = if row.connected() {
            &mut fallback_query
        } else {
            &mut suggested_query
        };
        if query.is_none() {
            *query = heading_query(doc);
        }
        docs.push(row);
    }
    let connected_docs = docs.iter().filter(|d| d.connected()).count();
    let anchored_docs = docs.iter().filter(|d| d.anchor.is_some()).count();
    Ok(Overview {
        schema_version: SCHEMA_VERSION,
        doc_roots: cfg.doc_roots(root),
        unlisted_preset_roots: if cfg.project.docs_is_explicit {
            cfg.unlisted_preset_roots(root)
        } else {
            Vec::new()
        },
        unread_markdown: unread_markdown(root, &graph),
        discovered_docs: graph.docs.len(),
        inactive_docs: inactive.len(),
        excluded_docs: graph.docs.len() - inactive.len() - docs.len(),
        searchable_docs: docs.len(),
        by_kind,
        connected_docs,
        anchored_docs,
        mapped_only_docs: connected_docs - anchored_docs,
        unlinked_docs: docs.len() - connected_docs,
        unresolved_docs: docs.iter().filter(|d| d.unresolved.is_some()).count(),
        suggested_query: suggested_query.or(fallback_query),
        docs,
    })
}
