//! The bundle that `ply context` gives an agent for each source file.
//!
//! The same docs appear in many bundles, so a snapshot with every bundle's
//! text would grow with the number of files times the token budget. Each doc's
//! text is in the snapshot once, as [`DocView::markdown`], and a bundle points
//! into it.

use std::collections::{BTreeSet, HashMap};

use ply_core::{
    Authority, CompiledContext, ContextSlice, DocKind, DocStatus, Evidence, OmittedDoc,
};
use serde::Serialize;

use crate::snapshot::{DocView, Inputs, Snapshot};

#[derive(Debug, Clone, Default, Serialize)]
pub struct ContextView {
    /// Every indexed source file, by path.
    pub files: Vec<ContextFile>,
    /// Each distinct bundle once.
    pub bundles: Vec<BundleView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContextFile {
    pub path: String,
    /// The file's bundle, as an index into [`ContextView::bundles`].
    pub bundle: usize,
    /// How many current docs are linked to the file. With none, the bundle
    /// holds only the repo-wide docs, and every such file shares it.
    pub linked_docs: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct BundleView {
    pub tokens_used: usize,
    pub token_budget: usize,
    pub over_budget: bool,
    /// What every doc in the repository would cost instead.
    pub naive_repo_doc_tokens: usize,
    pub slices: Vec<SliceView>,
    pub omitted: Vec<OmittedDoc>,
    /// The bundle's Markdown, in order. [`Snapshot::bundle_markdown`] joins it.
    pub parts: Vec<BundlePart>,
}

/// A doc in a bundle, without its text.
#[derive(Debug, Clone, Serialize)]
pub struct SliceView {
    pub doc_id: String,
    pub title: String,
    pub path: String,
    pub kind: DocKind,
    pub status: DocStatus,
    pub authority: Authority,
    pub evidence: Evidence,
    pub editable_by_agent: bool,
    pub reason: String,
    pub approx_tokens: usize,
    pub doc_tokens: usize,
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum BundlePart {
    Text {
        text: String,
    },
    /// The bytes from `start` to `end` of [`DocView::markdown`], for the doc
    /// at index `doc` of [`Snapshot::docs`]. They are bytes of UTF-8, so a
    /// script that counts UTF-16 units must convert them.
    Doc {
        doc: usize,
        start: usize,
        end: usize,
    },
}

impl Snapshot {
    /// The Markdown of the bundle at index `bundle`.
    pub fn bundle_markdown(&self, bundle: usize) -> Option<String> {
        (self.context.bundles.get(bundle)?.parts.iter())
            .map(|part| match part {
                BundlePart::Text { text } => Some(text.as_str()),
                BundlePart::Doc { doc, start, end } => {
                    self.docs.get(*doc)?.markdown.get(*start..*end)
                }
            })
            .collect()
    }
}

pub(crate) fn context_view(inputs: &Inputs<'_>, docs: &[DocView]) -> ContextView {
    let files: BTreeSet<String> = (inputs.page_syms.files().iter())
        .map(|file| file.to_string_lossy().replace('\\', "/"))
        .collect();
    let doc_at: HashMap<&str, usize> = (docs.iter().enumerate())
        .map(|(at, doc)| (doc.id.as_str(), at))
        .collect();
    let mut compiler = inputs
        .kg
        .context_compiler(inputs.root, inputs.syms, inputs.cfg);
    let mut compile = |paths: &[String]| compiler.compile(paths, None, None);

    let mut view = ContextView::default();
    let mut bundle_at: HashMap<String, usize> = HashMap::new();
    let mut add = |compiled: &CompiledContext| {
        let markdown = compiled.markdown();
        *bundle_at.entry(markdown).or_insert_with_key(|markdown| {
            view.bundles.push(BundleView {
                tokens_used: compiled.tokens_used,
                token_budget: compiled.token_budget,
                over_budget: compiled.over_budget,
                naive_repo_doc_tokens: compiled.naive_repo_doc_tokens,
                slices: compiled.slices.iter().map(slice_view).collect(),
                omitted: compiled.omitted.clone(),
                parts: parts(markdown, &compiled.slices, docs, &doc_at),
            });
            view.bundles.len() - 1
        })
    };

    let mut repo_wide = None;
    for path in files {
        let compiled = compile(std::slice::from_ref(&path));
        let linked_docs: usize = compiled
            .coverage
            .targets
            .iter()
            .map(|t| t.linked_docs)
            .sum();
        // The bundle of a file that no doc links to names the file, and differs
        // from every other such bundle only there.
        let bundle = if linked_docs == 0 {
            *repo_wide.get_or_insert_with(|| add(&compile(&[])))
        } else {
            add(&compiled)
        };
        view.files.push(ContextFile {
            path,
            bundle,
            linked_docs,
        });
    }
    view
}

/// `markdown` with the text of each slice replaced by a range of its doc. Text
/// that isn't one range of the doc, such as a partial slice, stays as text.
fn parts(
    markdown: &str,
    slices: &[ContextSlice],
    docs: &[DocView],
    doc_at: &HashMap<&str, usize>,
) -> Vec<BundlePart> {
    let mut out = Vec::new();
    let mut rest = markdown;
    for slice in slices {
        let body = slice.body.trim();
        let Some(&doc) = doc_at.get(slice.doc_id.as_str()) else {
            continue;
        };
        let (Some(start), Some(at)) = (docs[doc].markdown.find(body), rest.find(body)) else {
            continue;
        };
        out.push(BundlePart::Text {
            text: rest[..at].to_string(),
        });
        out.push(BundlePart::Doc {
            doc,
            start,
            end: start + body.len(),
        });
        rest = &rest[at + body.len()..];
    }
    out.push(BundlePart::Text {
        text: rest.to_string(),
    });
    out
}

fn slice_view(slice: &ContextSlice) -> SliceView {
    SliceView {
        doc_id: slice.doc_id.clone(),
        title: slice.title.clone(),
        path: slice.path.clone(),
        kind: slice.kind,
        status: slice.status,
        authority: slice.authority,
        evidence: slice.evidence,
        editable_by_agent: slice.editable_by_agent,
        reason: slice.reason.clone(),
        approx_tokens: slice.approx_tokens,
        doc_tokens: slice.doc_tokens,
        partial: slice.partial,
    }
}
