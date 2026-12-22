use std::path::PathBuf;

use serde::de::value::{Error as ValueError, StrDeserializer};
use serde::de::IntoDeserializer;
use serde::{Deserialize, Deserializer, Serialize};

use crate::report::md_code;
use crate::sources::Preset;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocKind {
    Invariant,
    Contract,
    Spec,
    Adr,
    Runbook,
    View,
    Scratch,
    Doc,
}

impl DocKind {
    pub fn default_authority(self) -> Authority {
        match self {
            DocKind::Invariant | DocKind::Contract => Authority::Binding,
            DocKind::Spec | DocKind::Runbook | DocKind::Doc => Authority::Advisory,
            DocKind::Adr => Authority::Historical,
            DocKind::View | DocKind::Scratch => Authority::Ephemeral,
        }
    }

    /// Priority weight used by the context compiler when ranking docs within a token budget.
    pub fn rank_weight(self) -> u32 {
        match self {
            DocKind::Invariant => 100,
            DocKind::Contract => 95,
            DocKind::Spec => 75,
            DocKind::Adr => 60,
            DocKind::Runbook => 45,
            DocKind::Doc => 30,
            DocKind::View => 20,
            DocKind::Scratch => 5,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DocKind::Invariant => "invariant",
            DocKind::Contract => "contract",
            DocKind::Spec => "spec",
            DocKind::Adr => "adr",
            DocKind::Runbook => "runbook",
            DocKind::View => "view",
            DocKind::Scratch => "scratch",
            DocKind::Doc => "doc",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Authority {
    Binding,
    Advisory,
    Historical,
    Ephemeral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocStatus {
    Draft,
    Proposed,
    Accepted,
    Active,
    Approved,
    Implemented,
    Verified,
    Stale,
    Deprecated,
    Superseded,
    /// Shipped and kept for history, such as an archived OpenSpec change.
    Archived,
    /// A proposal that the team turned down. MADR, a common template for
    /// decision records, uses this status.
    Rejected,
    /// The frontmatter has a status that Ply doesn't list, such as `on hold`,
    /// so Ply can't say that the doc is in force. Only [`DocStatus::read`]
    /// returns it: no one can write it in a file.
    #[serde(skip_deserializing)]
    Unknown,
}

impl DocStatus {
    pub fn is_inactive(self) -> bool {
        matches!(
            self,
            DocStatus::Superseded
                | DocStatus::Deprecated
                | DocStatus::Archived
                | DocStatus::Rejected
        )
    }

    /// The status with this name, in any case.
    fn named(name: &str) -> Option<Self> {
        let name = name.to_lowercase();
        let name: StrDeserializer<'_, ValueError> = name.as_str().into_deserializer();
        Self::deserialize(name).ok()
    }

    /// Reads a status that was written for another convention, such as
    /// `Accepted` or MADR's `superseded by ADR-0123`. The first word decides,
    /// unless the rest puts it in doubt. Then the status is `Unknown`:
    ///
    /// - A status in force can be followed only by a date and by the docs that
    ///   the doc replaces. Any other text can take it back, as in `accepted,
    ///   replaced by ADR-7` or `active until May`, and Ply can't tell.
    /// - An inactive status can be followed only by a date, another inactive
    ///   status, and the docs that replace the doc. Any other text can keep a
    ///   part of it in force, as in `superseded, except for retries`.
    /// - After any other status, the rest can't name one that disagrees, or
    ///   say that only a part of the doc is meant.
    pub fn read(text: &str) -> Self {
        let text = without_link_targets(text);
        let text = text.trim_start_matches(|c: char| !c.is_alphanumeric());
        let end = text
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(text.len());
        let (first, rest) = text.split_at(end);
        let Some(first) = Self::named(first) else {
            return Self::Unknown;
        };
        let agrees = |word: &str| match Self::named(word) {
            Some(other) => other == first,
            None => !word.to_lowercase().starts_with("part"),
        };
        let holds = if first.is_current() {
            only_dates_or_replaces(rest)
        } else if first.is_inactive() {
            only_dates_or_replaced_by(rest)
        } else {
            words_of(rest).all(agrees)
        };
        if holds {
            first
        } else {
            Self::Unknown
        }
    }

    /// True when the doc says what holds now. A draft or a proposal says what
    /// might hold later, and a stale doc what held before. Both are live, so
    /// agents still see them, after the current docs. So is a doc whose status
    /// Ply doesn't know.
    pub fn is_current(self) -> bool {
        match self {
            DocStatus::Accepted
            | DocStatus::Active
            | DocStatus::Approved
            | DocStatus::Implemented
            | DocStatus::Verified => true,
            DocStatus::Draft
            | DocStatus::Proposed
            | DocStatus::Stale
            | DocStatus::Deprecated
            | DocStatus::Superseded
            | DocStatus::Archived
            | DocStatus::Rejected
            | DocStatus::Unknown => false,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DocStatus::Draft => "draft",
            DocStatus::Proposed => "proposed",
            DocStatus::Accepted => "accepted",
            DocStatus::Active => "active",
            DocStatus::Approved => "approved",
            DocStatus::Implemented => "implemented",
            DocStatus::Verified => "verified",
            DocStatus::Stale => "stale",
            DocStatus::Deprecated => "deprecated",
            DocStatus::Superseded => "superseded",
            DocStatus::Archived => "archived",
            DocStatus::Rejected => "rejected",
            DocStatus::Unknown => "unknown",
        }
    }

    /// The status as a reader sees it. A reader who doesn't know Ply's
    /// statuses can't tell that `proposed` isn't a rule, so the label says so.
    pub fn label(self) -> String {
        let status = self.as_str();
        if self.is_current() {
            status.to_string()
        } else {
            format!("{status}, not in force")
        }
    }

    /// The label, followed by the author's words when they say more than the
    /// status does. See [`Document::declared_status`]. The words are a code
    /// span, so they can't pass for the fields that Ply prints beside them.
    pub fn label_with(self, declared: Option<&str>) -> String {
        match declared {
            Some(words) => format!("{} ({})", self.label(), md_code(words)),
            None => self.label(),
        }
    }
}

fn words_of(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// `text` without the targets of its Markdown links, because a file's name,
/// such as `0012-use-active-record.md`, says nothing about the status.
fn without_link_targets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("](") {
        let Some((_, after)) = after.split_once(')') else {
            break;
        };
        out.push_str(before);
        out.push(']');
        rest = after;
    }
    out + rest
}

fn is_plain(c: char) -> bool {
    c.is_alphanumeric() || c.is_whitespace() || "()[],;:.-/#".contains(c)
}

fn is_number(word: &str) -> bool {
    word.chars().all(|c| c.is_ascii_digit())
}

/// Whether `words` are the numbers of one date, such as `2026-01-02` or
/// `1/2026`. The years of a range and a fraction such as `2/3` aren't: the
/// range can have ended, and the fraction says that work is left.
fn is_date(words: &[&str]) -> bool {
    words.len() <= 3
        && words
            .iter()
            .all(|w| is_number(w) && matches!(w.len(), 1 | 2 | 4))
        && words.iter().filter(|w| w.len() == 4).count() == 1
}

/// Whether the text after a status in force adds nothing but a date, or the
/// docs that this one replaces: `(2026-01-02)`, or `; supersedes ADR-0045`.
fn only_dates_or_replaces(rest: &str) -> bool {
    let mut replaces = false;
    let mut date = Vec::new();
    rest.chars().all(is_plain)
        && words_of(rest).all(|word| match word.to_lowercase().as_str() {
            "supersedes" | "replaces" => {
                replaces = true;
                true
            }
            "adr" | "and" => replaces,
            "on" | "since" => !replaces,
            _ if replaces => is_number(word),
            _ => {
                date.push(word);
                true
            }
        })
        && (date.is_empty() || is_date(&date))
}

/// Whether the text after an inactive status adds nothing but a date, another
/// inactive status, or the docs that replace this one: `since 2026-01-02`, or
/// `by ADR-0123`. The name of a doc has a number in it, so that `by ADR-7 for
/// retries only` isn't read as a list of docs.
fn only_dates_or_replaced_by(rest: &str) -> bool {
    let mut by = false;
    rest.chars().all(is_plain)
        && rest.split_whitespace().all(|word| {
            by |= words_of(word).any(|w| w.eq_ignore_ascii_case("by"));
            if by && word.contains(|c: char| c.is_ascii_digit()) {
                return true;
            }
            let words: Vec<&str> = words_of(word).collect();
            is_date(&words)
                || words.iter().all(|word| match word.to_lowercase().as_str() {
                    "by" | "on" | "since" | "replaced" => true,
                    "adr" | "and" => by,
                    word => DocStatus::named(word).is_some_and(DocStatus::is_inactive),
                })
        })
}

/// The `status` in a doc's frontmatter: what Ply takes it for, and what the
/// author wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeclaredStatus {
    pub status: DocStatus,
    /// The author's text, on one line and cut to a limit.
    text: String,
    /// Whether the text is the name of a status, in any case.
    named: bool,
}

impl DeclaredStatus {
    /// The author's text, when it isn't just the status's name.
    pub fn words(&self) -> Option<&str> {
        (!self.named).then_some(self.text.as_str())
    }

    /// Whether the text is the name of a status as Ply writes it.
    pub fn is_exact(&self) -> bool {
        self.named && self.text == self.status.as_str()
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

/// The most characters of the author's words that Ply repeats.
const MAX_STATUS_WORDS: usize = 80;

impl From<DocStatus> for DeclaredStatus {
    fn from(status: DocStatus) -> Self {
        Self {
            status,
            text: status.as_str().to_string(),
            named: true,
        }
    }
}

impl<'de> Deserialize<'de> for DeclaredStatus {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde_yaml::Value;

        let (raw, scalar) = match Value::deserialize(deserializer)? {
            Value::String(text) => (text, true),
            Value::Bool(value) => (value.to_string(), true),
            Value::Number(value) => (value.to_string(), true),
            // A list or a mapping, which no reading of its words can place.
            other => (serde_yaml::to_string(&other).unwrap_or_default(), false),
        };
        // The text goes to terminals and into agent context, so it stays on
        // one line, and nothing in it can reorder the text around it.
        let line: String = (raw.trim().chars())
            .map(|c| match c {
                '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => '\u{FFFD}',
                c if c.is_control() => ' ',
                c => c,
            })
            .collect();
        let mut text: String = line.chars().take(MAX_STATUS_WORDS).collect();
        if text.len() < line.len() {
            text.push('…');
        }
        let named = DocStatus::named(raw.trim());
        let status = match named {
            Some(status) => status,
            None if scalar => DocStatus::read(&raw),
            None => DocStatus::Unknown,
        };
        Ok(Self {
            status,
            text,
            named: named.is_some(),
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DocFrontmatter {
    pub id: Option<String>,
    pub kind: Option<DocKind>,
    pub status: Option<DeclaredStatus>,
    pub authority: Option<Authority>,
    #[serde(default)]
    pub owners: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub export: bool,
    pub version: Option<String>,
    #[serde(default)]
    pub anchors: Vec<String>,
    #[serde(default)]
    pub supersedes: Vec<String>,
    pub superseded_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnchorKind {
    Sym,
    File,
    Route,
    Proto,
    Table,
    Test,
    Ext,
    Doc,
}

impl AnchorKind {
    /// True for the kinds that resolve to one symbol in the index, and whose
    /// lock record holds that symbol's hashes: `sym`, `test`, `proto`, and
    /// `table`.
    pub fn names_symbol(&self) -> bool {
        matches!(self, Self::Sym | Self::Test | Self::Proto | Self::Table)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub kind: AnchorKind,
    pub target: String,
    pub raw: String,
    pub line: usize,
    pub section: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphQueryBlock {
    pub query: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub id: String,
    pub path: PathBuf,
    pub title: String,
    pub kind: DocKind,
    pub status: DocStatus,
    pub authority: Authority,
    pub owners: Vec<String>,
    pub tags: Vec<String>,
    pub export: bool,
    pub version: Option<String>,
    pub supersedes: Vec<String>,
    pub superseded_by: Option<String>,
    pub anchors: Vec<Anchor>,
    pub query_blocks: Vec<GraphQueryBlock>,
    pub body: String,
    /// Number of lines preceding `body` (YAML frontmatter lines), used to map
    /// file-relative anchor line numbers back to `body`.
    #[serde(default)]
    pub body_line_offset: usize,
    pub content_hash: String,
    pub approx_tokens: usize,
    /// False when a `lock = false` path rule matched the doc and the doc is not
    /// binding: its anchors are resolved, and no lock record is written for them.
    #[serde(default = "locked_by_default")]
    pub locked: bool,
    /// The glob of the path rule that matched the doc, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// True when the path rule set `status`, and not the frontmatter.
    #[serde(skip)]
    pub status_from_rule: bool,
    /// The inactive status that the path rule sets and that Ply didn't apply,
    /// because the doc is binding. `ply check` explains it in a note.
    #[serde(skip)]
    pub refused_status: Option<DocStatus>,
    /// The preset whose folder holds the doc, if any. With `authority`, it
    /// decides which brackets in the body are the tool's own syntax and not
    /// anchors.
    #[serde(skip)]
    pub preset: Option<Preset>,
    /// Why Ply read none of the doc's frontmatter, for a doc in a preset's
    /// folder whose frontmatter isn't Ply's. `ply check` explains it in a note.
    #[serde(skip)]
    pub unread_frontmatter: Option<String>,
    /// The `status` as the author wrote it, when it's more than the name of a
    /// status: `superseded by ADR-0123`, or `on hold`, which Ply doesn't list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_status: Option<String>,
}

fn locked_by_default() -> bool {
    true
}

/// How strongly a doc's claims are tied to something Ply can check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Evidence {
    /// No code anchors. Nothing detects when the claim stops being true.
    Prose,
    /// Anchored to code. A change to the code prompts a review of the claim.
    Anchored,
    /// Anchored to at least one test. The test fails when the claim stops being true.
    Tested,
}

impl Document {
    pub fn is_binding(&self) -> bool {
        self.authority == Authority::Binding
    }

    /// True when the document is superseded or deprecated and must be pruned from agent context.
    pub fn is_inactive(&self) -> bool {
        self.status.is_inactive() || self.superseded_by.is_some()
    }

    /// True when this doc has standing to retire another doc via `supersedes:`.
    ///
    /// Inactive docs, scratch/ephemeral docs, unaccepted drafts or proposals, and
    /// docs whose status Ply doesn't know cannot silently retire active docs through a one-way `supersedes:` link.
    pub fn can_supersede(&self) -> bool {
        !self.is_inactive()
            && self.kind != DocKind::Scratch
            && self.authority != Authority::Ephemeral
            && !matches!(
                self.status,
                DocStatus::Draft | DocStatus::Proposed | DocStatus::Unknown
            )
    }
}
