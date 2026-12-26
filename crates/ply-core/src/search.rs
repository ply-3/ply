//! Offline section search shared by the CLI and MCP. A match is a reason
//! to read a passage. It never creates a link or upgrades evidence.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{bail, Result};
use ply_ast::SymbolIndex;
use serde::Serialize;

use crate::graph::{is_excluded, LinkQuery};
use crate::links::Files;
use crate::lock::FileAnchors;
use crate::parser::{parse_outside, DocOutline};
use crate::query::SCHEMA_VERSION;
use crate::sources::DocRules;
use crate::unread::{group, unread_files, UnreadMarkdown};
use crate::{
    Authority, DocKind, DocStatus, Document, Evidence, KnowledgeGraph, PlyConfig, Relevance,
    RelevanceOrigin, View,
};

pub const DEFAULT_LIMIT: usize = 10;
pub const MAX_LIMIT: usize = 1000;
/// The most files that a search lists from outside the doc roots.
pub const MAX_OUTSIDE: usize = 3;
/// The largest file that a search reads outside the doc roots, in bytes. Only
/// a tool writes a longer one, and parsing takes many times its size in memory.
const MAX_OUTSIDE_BYTES: u64 = 1 << 20;
/// The fewest files that are worth a thread of their own.
const MIN_SHARE: usize = 64;
/// The most terms to compare one by one with each word.
const FEW_TERMS: usize = 16;

/// Text, filters, and page shared by both callers. File arguments pass
/// through the same repository boundary checks as `ply context` first.
#[derive(Debug)]
pub struct Search {
    pub query: String,
    pub kinds: Vec<DocKind>,
    pub authorities: Vec<Authority>,
    pub include_inactive: bool,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Serialize)]
pub struct SearchOutput {
    pub schema_version: u32,
    pub query: String,
    pub searched_docs: usize,
    pub unlinked_docs: usize,
    /// The Markdown files that no doc root covers, whatever the filters are.
    pub unread_markdown: UnreadMarkdown,
    /// What matches in those files. `null` means that Ply didn't search them,
    /// because the search has a filter that they can't pass: Ply doesn't know
    /// their kind, authority, or links.
    pub outside_matches: Option<OutsideMatches>,
    pub view: View,
    pub results: Vec<SearchHit>,
}

#[derive(Debug, Serialize)]
pub struct SearchHit {
    pub doc_id: String,
    pub path: String,
    pub heading: Option<String>,
    pub start_line: usize,
    pub end_line: usize,
    pub excerpt: String,
    pub kind: DocKind,
    pub status: DocStatus,
    /// See [`Document::declared_status`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declared_status: Option<String>,
    pub current: bool,
    /// Includes retirement through another doc's `supersedes` declaration.
    pub inactive: bool,
    pub authority: Authority,
    pub evidence: Evidence,
    pub relevance: Vec<Relevance>,
    /// A doc's status and evidence cannot tell us whether the work shipped.
    pub progress: &'static str,
}

/// The files outside the doc roots with a section that matches at least as many
/// of the query's words as the best section of the docs does. A weaker match is left out,
/// because it would put a list above almost every page of results. The files
/// stay apart from the results, because Ply doesn't know that anybody keeps
/// them up to date.
#[derive(Debug, Default, Serialize)]
pub struct OutsideMatches {
    /// How many files there are. `results` holds the [`MAX_OUTSIDE`] best.
    pub files: usize,
    /// How many more there would be if they weren't retired.
    pub inactive: usize,
    /// How many more there would be if `exclude_kinds` didn't name their kind.
    pub excluded: usize,
    /// How many files Ply didn't search, because they're larger than 1 MiB,
    /// aren't UTF-8, or can't be opened.
    pub not_searched: usize,
    pub results: Vec<OutsideHit>,
}

/// The best section of one file. It has no authority and no evidence, because
/// Ply doesn't read the file as a doc.
#[derive(Debug, Serialize)]
pub struct OutsideHit {
    pub path: String,
    pub heading: Option<String>,
    pub start_line: usize,
    pub end_line: usize,
    pub excerpt: String,
    /// Present only if the file says that it isn't in force. Without it, Ply
    /// doesn't know. It's `superseded` if only `superseded_by` says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<DocStatus>,
    /// See [`Document::declared_status`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declared_status: Option<String>,
    pub relevance: Vec<Relevance>,
}

/// Visit the words of identifiers and prose in a single pass. Split before
/// the T in both sessionToken and HTTPToken, keeping UTF-8 byte offsets.
fn words(text: &str, mut visit: impl FnMut(usize, &str)) {
    let mut chars = text.char_indices().peekable();
    let mut start = 0;
    let mut previous = ' ';
    while let Some((i, c)) = chars.next() {
        let separator = !c.is_alphanumeric();
        let capital = c.is_uppercase()
            && (previous.is_lowercase()
                || previous.is_numeric()
                || chars.peek().is_some_and(|(_, next)| next.is_lowercase()));
        if separator || capital {
            if start < i {
                visit(start, &text[start..i]);
            }
            start = if separator { i + c.len_utf8() } else { i };
        }
        previous = c;
    }
    if start < text.len() {
        visit(start, &text[start..]);
    }
}

/// The search term that `word` is, in any case. Most words are ASCII, and
/// comparing those with a few terms needs no copy.
fn term_in<'a>(terms: &'a BTreeSet<String>, word: &str) -> Option<&'a str> {
    if terms.len() <= FEW_TERMS && word.is_ascii() {
        let mut terms = terms.iter().map(String::as_str);
        terms.find(|term| term.eq_ignore_ascii_case(word))
    } else {
        terms.get(&word.to_lowercase()).map(String::as_str)
    }
}

fn excerpt(line: &str, offset: usize) -> String {
    let start = line[..offset]
        .char_indices()
        .rev()
        .nth(59)
        .map_or(0, |(i, _)| i);
    let text = line[start..].trim();
    let end = text.char_indices().nth(180).map_or(text.len(), |(i, _)| i);
    format!(
        "{}{}{}",
        if start == 0 { "" } else { "…" },
        &text[..end],
        if end == text.len() { "" } else { "…" }
    )
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum Place {
    Selected,
    Current,
    Pending,
    Inactive,
}

// One copy per doc, even if every section matches. Only materialize the
// full result (including all matching anchors) for sections on this page.
struct Source<'a> {
    doc: &'a Document,
    place: Place,
    evidence: Evidence,
    relevance: Vec<Relevance>,
}

struct Ranked<'a> {
    source: Rc<Source<'a>>,
    section: Section<'a>,
    /// See [`Rarity::score`].
    score: (bool, u64),
}

impl Ranked<'_> {
    fn key(&self) -> impl Ord + '_ {
        (
            self.source.place,
            Reverse(self.score),
            &self.source.doc.path,
            self.section.start,
        )
    }

    fn into_hit(self) -> SearchHit {
        let source = self.source;
        let doc = source.doc;
        let mut relevance = source.relevance.clone();
        relevance.push(Relevance {
            origin: RelevanceOrigin::Search,
            detail: self.section.terms.join(" "),
        });
        SearchHit {
            doc_id: doc.id.clone(),
            path: doc.path.to_string_lossy().into_owned(),
            heading: self.section.heading,
            start_line: self.section.start,
            end_line: self.section.end,
            excerpt: self.section.excerpt,
            kind: doc.kind,
            status: doc.status,
            declared_status: doc.declared_status.clone(),
            current: source.place == Place::Current,
            inactive: source.place == Place::Inactive,
            authority: doc.authority,
            evidence: source.evidence,
            relevance,
            progress: "unknown",
        }
    }
}

/// How many of the searched sections hold each term of the query.
///
/// A question holds words such as "the" and "how" that most sections hold too.
/// If each word counts the same, a long section that holds only those ranks
/// ahead of the one that answers the question.
#[derive(Default)]
struct Rarity<'t> {
    sections: usize,
    holding: BTreeMap<&'t str, usize>,
}

impl<'t> Rarity<'t> {
    fn count(&mut self, section: &Section<'t>) {
        for term in &section.terms {
            *self.holding.entry(term).or_default() += 1;
        }
    }

    /// The natural logarithm of the number of sections divided by the number
    /// that hold the term. It's in whole thousandths, so that a sum doesn't
    /// depend on how a platform rounds. A term that every section holds still
    /// counts for something.
    fn weight(&self, term: &str) -> u64 {
        self.holding.get(term).map_or(0, |&holding| {
            let ratio = self.sections as f64 / holding as f64;
            1 + (ratio.ln() * 1000.0).round() as u64
        })
    }

    /// Where a section goes in its lifecycle group: whether it holds every
    /// term, and then the weight of the terms that it holds. A term counts
    /// twice if it's in the heading.
    fn score(&self, section: &Section, terms: usize) -> (bool, u64) {
        let held = section.terms.iter().chain(&section.in_heading);
        let weight = held.map(|term| self.weight(term)).sum();
        (section.terms.len() == terms, weight)
    }
}

/// Emits the sections that match, and returns how many sections there are.
///
/// A heading owns the text up to the next heading at any level. A nested
/// requirement therefore matches once, without also returning every parent.
fn sections<'t>(
    doc: &Document,
    terms: &'t BTreeSet<String>,
    mut emit: impl FnMut(Section<'t>),
) -> usize {
    let mut count = 0;
    let outline = DocOutline::of(&doc.body, doc.body_line_offset);
    let lines: Vec<_> = doc.body.lines().collect();
    let mut headings = outline.headings.into_iter().peekable();
    let mut start = outline.first_line;
    while start <= outline.last_line {
        let heading = headings.next_if(|h| h.line == start).map(|h| h.text);
        let end = headings.peek().map_or(outline.last_line, |h| h.line - 1);
        count += 1;
        let mut found = BTreeSet::new();
        let mut in_heading = Vec::new();
        let mut sample = None;
        let mut most = 0;
        let section = &lines[start - outline.first_line..=end - outline.first_line];
        for (i, line) in section.iter().enumerate() {
            let mut first = None;
            let mut line_terms = BTreeSet::new();
            words(line, |offset, word| {
                if let Some(term) = term_in(terms, word) {
                    first.get_or_insert(offset);
                    line_terms.insert(term);
                }
            });
            found.extend(line_terms.iter().copied());
            if i == 0 && heading.is_some() {
                in_heading = found.iter().copied().collect();
            } else if let Some(offset) = first.filter(|_| line_terms.len() > most) {
                most = line_terms.len();
                sample = Some(excerpt(line, offset));
                if most == terms.len() {
                    break;
                }
            }
        }
        if !found.is_empty() {
            // For a heading-only match, show the first line of its answer.
            let excerpt = sample.unwrap_or_else(|| {
                excerpt(
                    section
                        .iter()
                        .skip(1)
                        .find(|s| !s.trim().is_empty())
                        .unwrap_or(&section[0]),
                    0,
                )
            });
            emit(Section {
                heading,
                start,
                end,
                excerpt,
                terms: found.into_iter().collect(),
                in_heading,
            });
        }
        start = end + 1;
    }
    count
}

struct Section<'t> {
    heading: Option<String>,
    start: usize,
    end: usize,
    excerpt: String,
    /// The terms that the section holds, in order.
    terms: Vec<&'t str>,
    /// The ones that its heading holds.
    in_heading: Vec<&'t str>,
}

/// Search and the overview can both skip indexing code for prose-only
/// repositories, even when mappings or file anchors are present.
pub(crate) fn symbols_for_anchors(
    root: &Path,
    cfg: &PlyConfig,
    graph: &KnowledgeGraph,
) -> Result<SymbolIndex> {
    if graph
        .docs
        .values()
        .any(|d| d.anchors.iter().any(|a| a.kind.names_symbol()))
    {
        SymbolIndex::build_from_repo(root, &cfg.project.code)
    } else {
        Ok(SymbolIndex::default())
    }
}

/// Where a match goes in the list: the words that it matches and the ones in
/// its heading, most first, then whether it says that it isn't in force, then
/// its path.
type OutsideRank = ((Reverse<usize>, Reverse<usize>), bool, String);

/// What a search learns about one file outside the doc roots.
enum Outside {
    NoMatch,
    NotSearched,
    Inactive,
    Excluded,
    Match(OutsideRank, Box<OutsideHit>),
}

/// The text of a file outside the doc roots, or `None` if Ply doesn't search
/// it. That must not stop the search.
fn read_outside(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > MAX_OUTSIDE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    // In UTF-16, no word would match, and that isn't the same as no match.
    let utf16 = bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]);
    (!utf16).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

impl Search {
    /// The best section of each file in `unread` that matches at least `need`
    /// terms, for the [`MAX_OUTSIDE`] best files.
    fn outside(
        &self,
        root: &Path,
        cfg: &PlyConfig,
        terms: &BTreeSet<String>,
        need: usize,
        unread: &[PathBuf],
    ) -> OutsideMatches {
        let rules = cfg.sources.doc_rules(root);
        let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let share = unread.len().div_ceil(threads).max(MIN_SHARE);
        let found: Vec<_> = std::thread::scope(|scope| {
            let workers: Vec<_> = (unread.chunks(share))
                .map(|paths| {
                    let look =
                        |path: &PathBuf| self.look_outside(root, path, cfg, &rules, terms, need);
                    scope.spawn(move || paths.iter().map(look).collect::<Vec<_>>())
                })
                .collect();
            (workers.into_iter())
                .flat_map(|worker| {
                    (worker.join()).unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .collect()
        });
        let mut out = OutsideMatches::default();
        let mut hits = Vec::new();
        for file in found {
            match file {
                Outside::NoMatch => {}
                Outside::NotSearched => out.not_searched += 1,
                Outside::Inactive => out.inactive += 1,
                Outside::Excluded => out.excluded += 1,
                Outside::Match(place, hit) => hits.push((place, hit)),
            }
        }
        hits.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        out.files = hits.len();
        out.results = (hits.into_iter().take(MAX_OUTSIDE))
            .map(|(_, hit)| *hit)
            .collect();
        out
    }

    /// Searches one file, and keeps its best section. One section for each
    /// file, because the list says where to look, and a long changelog could
    /// fill it alone.
    fn look_outside(
        &self,
        root: &Path,
        path: &Path,
        cfg: &PlyConfig,
        rules: &DocRules,
        terms: &BTreeSet<String>,
        need: usize,
    ) -> Outside {
        let Some(raw) = read_outside(&root.join(path)) else {
            return Outside::NotSearched;
        };
        // No section holds more terms than its file, so most files need no
        // parsing.
        let mut held = BTreeSet::new();
        words(&raw, |_, word| held.extend(term_in(terms, word)));
        if held.len() < need {
            return Outside::NoMatch;
        }
        let Some(doc) = parse_outside(path, &raw, rules) else {
            return Outside::NotSearched;
        };
        let rank = |s: &Section| (Reverse(s.terms.len()), Reverse(s.in_heading.len()));
        let mut best: Option<Section> = None;
        sections(&doc, terms, |section| {
            if section.terms.len() >= need && best.as_ref().is_none_or(|b| rank(&section) < rank(b))
            {
                best = Some(section);
            }
        });
        let Some(section) = best else {
            return Outside::NoMatch;
        };
        if doc.is_inactive() && !self.include_inactive {
            return Outside::Inactive;
        }
        if is_excluded(&doc, cfg) {
            return Outside::Excluded;
        }
        // `superseded_by` retires a file whatever its status says.
        let status = if doc.is_inactive() && !doc.status.is_inactive() {
            DocStatus::Superseded
        } else {
            doc.status
        };
        let status = Some(status).filter(|s| !s.is_current());
        let path = doc.path.to_string_lossy().into_owned();
        let place = (rank(&section), status.is_some(), path.clone());
        let hit = OutsideHit {
            path,
            heading: section.heading.map(|heading| excerpt(&heading, 0)),
            start_line: section.start,
            end_line: section.end,
            excerpt: section.excerpt,
            status,
            declared_status: doc.declared_status.filter(|_| status.is_some()),
            relevance: vec![Relevance {
                origin: RelevanceOrigin::Search,
                detail: section.terms.join(" "),
            }],
        };
        Outside::Match(place, Box::new(hit))
    }

    /// Search the repository after resolving any path and change arguments.
    /// A target may have both a lexical and a canonical spelling.
    ///
    /// # Errors
    ///
    /// Reject an empty query, invalid page, unknown change, or unreadable repository.
    pub fn run(
        &self,
        root: &Path,
        cfg: &PlyConfig,
        targets: &[String],
        change: Option<&[String]>,
    ) -> Result<SearchOutput> {
        if !(1..=MAX_LIMIT).contains(&self.limit) {
            bail!("limit must be from 1 to {MAX_LIMIT}");
        }
        let mut terms = BTreeSet::new();
        words(&self.query, |_, word| {
            terms.insert(word.to_lowercase());
        });
        if terms.is_empty() {
            bail!("search query must contain at least one letter or number");
        }

        let graph = KnowledgeGraph::build_from_repo(root, cfg)?;
        let selection = change
            .map(|paths| graph.select_change(paths, cfg))
            .transpose()?;
        let inactive = graph.effective_inactive_docs();
        let syms = symbols_for_anchors(root, cfg, &graph)?;
        let mut files = Files::default();
        let mut anchors = FileAnchors::new(root);
        let link_targets = graph.link_targets(root, targets, &anchors, &mut files);
        let mut searched_docs = 0;
        let mut unlinked_docs = 0;
        let mut ranked = Vec::new();
        let mut rarity = Rarity::default();
        for doc in graph.docs.values() {
            let retired = inactive.contains(doc.id.as_str());
            if (retired && !self.include_inactive)
                || is_excluded(doc, cfg)
                || (!self.kinds.is_empty() && !self.kinds.contains(&doc.kind))
                || (!self.authorities.is_empty() && !self.authorities.contains(&doc.authority))
            {
                continue;
            }
            let mut relevance = Vec::new();
            if !targets.is_empty() {
                let links = graph.direct_links(
                    &mut anchors,
                    doc,
                    &syms,
                    targets,
                    LinkQuery::Search,
                    &link_targets,
                );
                if links.linked_targets.is_empty() {
                    continue;
                }
                relevance = links.relevance;
            }
            searched_docs += 1;
            let evidence = anchors.evidence(doc, &syms);
            if targets.is_empty()
                && evidence == Evidence::Prose
                && !graph.links.link_to_code(root, doc, &mut files)
            {
                unlinked_docs += 1;
            }
            let current = !retired && doc.status.is_current();
            let place =
                if let Some(change) = selection.as_ref().filter(|s| s.docs.contains(&doc.id)) {
                    relevance.push(Relevance {
                        origin: RelevanceOrigin::SelectedChange,
                        detail: change.path.clone(),
                    });
                    Place::Selected
                } else if retired {
                    Place::Inactive
                } else if current {
                    Place::Current
                } else {
                    Place::Pending
                };
            let source = Rc::new(Source {
                doc,
                place,
                evidence,
                relevance,
            });
            let count = sections(doc, &terms, |section| {
                rarity.count(&section);
                ranked.push(Ranked {
                    source: Rc::clone(&source),
                    section,
                    score: (false, 0),
                });
            });
            rarity.sections += count;
        }
        for hit in &mut ranked {
            hit.score = rarity.score(&hit.section, terms.len());
        }
        ranked.sort_unstable_by(|a, b| a.key().cmp(&b.key()));
        let matched = ranked.len();
        let best = (ranked.iter().map(|r| r.section.terms.len()).max()).unwrap_or_default();
        let unread = unread_files(root, &graph);
        let results: Vec<_> = ranked
            .into_iter()
            .skip(self.offset)
            .take(self.limit)
            .map(Ranked::into_hit)
            .collect();
        Ok(SearchOutput {
            schema_version: SCHEMA_VERSION,
            query: self.query.clone(),
            searched_docs,
            unlinked_docs,
            unread_markdown: group(&unread),
            outside_matches: (self.kinds.is_empty()
                && self.authorities.is_empty()
                && targets.is_empty())
            .then(|| self.outside(root, cfg, &terms, best.max(1), &unread)),
            view: View {
                collapsed: None,
                include_evidence: None,
                min_severity: None,
                offset: self.offset,
                limit: self.limit,
                matched,
                returned: results.len(),
            },
            results,
        })
    }
}
