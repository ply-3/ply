//! A repository's releases, from the changelog that people write and the git
//! history that they don't have to.
//!
//! The changelog holds what only a person can say: what a change means for
//! someone who upgrades. Git holds the rest: which versions have a tag, which
//! commit wrote each entry, and which merged changes no entry mentions. This
//! module reads the first and joins the second to it. It runs no command, so
//! the caller passes the [`History`].
//!
//! The log never fills a gap with a guess. A version without a tag says so, a
//! heading that Ply doesn't know keeps its author's words, and a shallow clone
//! reports no counts.

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag as Block, TagEnd};
use serde::Serialize;

use crate::parser::MARKDOWN_OPTIONS;

/// The version of the JSON that `ply releases --json` prints.
pub const RELEASES_SCHEMA_VERSION: u32 = 1;

/// Where a changelog usually is, in the order that Ply looks.
pub const CHANGELOG_NAMES: &[&str] = &[
    "CHANGELOG.md",
    "Changelog.md",
    "changelog.md",
    "CHANGES.md",
    "HISTORY.md",
    "RELEASES.md",
    "docs/CHANGELOG.md",
    "docs/changelog.md",
];

/// Every release, newest version first, with unreleased work at the top.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseLog {
    pub schema_version: u32,
    /// The changelog's path, or `None` when the repository has none.
    pub changelog: Option<String>,
    pub history: HistoryState,
    pub releases: Vec<Release>,
    /// The changelog's link definitions. An entry taken out of the file needs
    /// them to keep its links.
    #[serde(skip)]
    pub links: Links,
}

/// The lines of a changelog that define links, such as `[12]: https://…`, by
/// their labels.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links(HashMap<String, String>);

impl Links {
    fn of(text: &str) -> Self {
        let parser = Parser::new_ext(text, MARKDOWN_OPTIONS);
        let lines = (parser.reference_definitions().iter()).filter_map(|(label, link)| {
            let line = text.get(link.span.clone())?.trim();
            Some((Self::key(label), line.to_string()))
        });
        Self(lines.collect())
    }

    /// Markdown ignores the case and the spacing of a label.
    fn key(label: &str) -> String {
        let words: Vec<&str> = label.split_whitespace().collect();
        words.join(" ").to_lowercase()
    }

    /// `text`, followed by the definitions that it uses and doesn't hold.
    pub fn add_to(&self, text: &str) -> String {
        let mut used: Vec<&str> = Vec::new();
        for label in text
            .split('[')
            .skip(1)
            .filter_map(|rest| rest.split(']').next())
        {
            let Some(line) = self.0.get(&Self::key(label)) else {
                continue;
            };
            if !used.contains(&line.as_str()) && !text.contains(line) {
                used.push(line);
            }
        }
        if used.is_empty() {
            return text.to_string();
        }
        format!("{text}\n\n{}", used.join("\n"))
    }
}

/// How much of the git history the log could read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HistoryState {
    Complete,
    /// Some commits or tags might be missing, so the log counts nothing.
    Shallow,
    /// No git repository, or one with no commit.
    #[default]
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseState {
    /// Work after the newest version.
    Unreleased,
    Tagged,
    /// The changelog names the version, and this checkout has no tag for it.
    Untagged,
    /// The history can't say whether there's a tag.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Release {
    /// The version without a leading `v`. `None` for unreleased work.
    pub version: Option<String>,
    pub state: ReleaseState,
    /// The date in the changelog's heading, or else the tag's.
    pub date: Option<String>,
    /// Whether the heading says `[YANKED]`, for a version that nobody should
    /// install.
    pub yanked: bool,
    pub tag: Option<Tag>,
    /// The tag before this one on the branch, for a comparison link.
    pub previous_tag: Option<String>,
    /// The line of the changelog's heading. `None` when only git knows of the
    /// release.
    pub line: Option<usize>,
    /// The section as its author wrote it, without the heading.
    pub notes: Option<String>,
    pub entries: Vec<Entry>,
    /// How many commits the branch gained since `previous_tag`. `None` when
    /// the history can't say.
    pub commits: Option<usize>,
    /// The ones among them that left the changelog as it was and that no entry
    /// names, newest first.
    pub without_entry: Option<Vec<Commit>>,
}

impl Release {
    /// The version, or `Unreleased`.
    pub fn name(&self) -> &str {
        self.version.as_deref().unwrap_or("Unreleased")
    }
}

/// One change that the changelog describes: an item of a list, or a paragraph
/// between lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// What the heading above it means, when Ply knows the heading.
    pub kind: Option<ChangeKind>,
    /// The heading above it, in its author's words.
    pub group: Option<String>,
    /// Whether it's an item of a list.
    pub item: bool,
    /// The bold words that it starts with.
    pub title: Option<String>,
    /// The entry's Markdown, without the bullet.
    pub text: String,
    /// The entry as HTML that is safe to put in a page, when asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// Its first line in the changelog.
    pub line: usize,
    /// The commit of the pull request that the entry names at its end, as in
    /// `(#12)`, or else the one that brought its first line to the branch in
    /// these words. `None` when nobody committed it yet, or the history can't
    /// say.
    pub commit: Option<Commit>,
}

impl Entry {
    /// Whether a reader sees any word in it. An empty bullet, or one that holds
    /// only a comment, says nothing.
    pub fn has_words(&self) -> bool {
        Parser::new_ext(&self.text, MARKDOWN_OPTIONS).any(|event| match event {
            Event::Text(words) | Event::Code(words) => words.chars().any(char::is_alphanumeric),
            _ => false,
        })
    }
}

/// The headings of [Keep a Changelog](https://keepachangelog.com), and
/// `Upgrade` for what a person must do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Upgrade,
    Security,
    Added,
    Changed,
    Deprecated,
    Removed,
    Fixed,
}

impl ChangeKind {
    pub const ALL: [ChangeKind; 7] = [
        ChangeKind::Upgrade,
        ChangeKind::Security,
        ChangeKind::Added,
        ChangeKind::Changed,
        ChangeKind::Deprecated,
        ChangeKind::Removed,
        ChangeKind::Fixed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Upgrade => "upgrade",
            ChangeKind::Security => "security",
            ChangeKind::Added => "added",
            ChangeKind::Changed => "changed",
            ChangeKind::Deprecated => "deprecated",
            ChangeKind::Removed => "removed",
            ChangeKind::Fixed => "fixed",
        }
    }

    /// Reads a heading, also as release tools such as release-please write it.
    fn of(heading: &str) -> Option<Self> {
        let words = heading
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        Some(match words.as_str() {
            "upgrade" | "upgrading" | "upgrade notes" | "breaking" | "breaking changes"
            | "migration" => ChangeKind::Upgrade,
            "security" => ChangeKind::Security,
            "added" | "feature" | "features" | "new features" => ChangeKind::Added,
            "changed" | "changes" | "improved" | "improvements" | "performance improvements" => {
                ChangeKind::Changed
            }
            "deprecated" | "deprecations" => ChangeKind::Deprecated,
            "removed" => ChangeKind::Removed,
            "fixed" | "fixes" | "bug fixes" => ChangeKind::Fixed,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tag {
    pub name: String,
    /// The commit that the tag points at.
    pub commit: String,
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub commit: String,
    pub date: String,
    pub subject: String,
    /// The number in a subject that GitHub wrote for a merge.
    pub pull_request: Option<u64>,
}

impl Commit {
    /// Reads the pull request from the message. GitHub's merge commits say
    /// only the branch in the subject, and the title in the body's first line.
    pub fn new(commit: String, date: String, subject: &str, body: &str) -> Self {
        let merged = subject
            .strip_prefix("Merge pull request #")
            .and_then(|rest| rest.split(' ').next())
            .and_then(|number| number.parse().ok());
        if merged.is_some() {
            let title = body.lines().map(str::trim).find(|line| !line.is_empty());
            return Self {
                commit,
                date,
                subject: title.unwrap_or(subject).to_string(),
                pull_request: merged,
            };
        }
        let squashed = subject.trim_end().strip_suffix(')').and_then(|rest| {
            let (title, number) = rest.rsplit_once("(#")?;
            Some((title.trim_end(), number.parse().ok()?))
        });
        let (subject, pull_request) = match squashed {
            Some((title, number)) => (title, Some(number)),
            None => (subject, None),
        };
        Self {
            commit,
            date,
            subject: subject.to_string(),
            pull_request,
        }
    }
}

/// What git knows, as far as the log needs it.
#[derive(Debug, Clone, Default)]
pub struct History {
    pub state: HistoryState,
    /// Every tag, in any order. The log uses the ones that name a version.
    pub tags: Vec<Tag>,
    /// The commits of the branch, newest first, following first parents.
    pub branch: Vec<Commit>,
    /// The commits among `branch` that changed the changelog, newest first.
    /// `None` when git couldn't read them, as in a partial clone.
    pub changelog_edits: Option<Vec<Edit>>,
}

/// What one commit did to the changelog.
#[derive(Debug, Clone, Default)]
pub struct Edit {
    pub commit: String,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// Joins a changelog, as its path and text, to the history.
pub fn release_log(changelog: Option<(&str, &str)>, history: &History) -> ReleaseLog {
    let text = changelog.map_or("", |(_, text)| text);
    let links = Links::of(text);
    let tags = VersionTags::of(&history.tags);
    let mut releases: Vec<Release> = (read_changelog(text).into_iter())
        .map(|section| section.release(&tags, history.state, &links))
        .collect();
    let mut known: HashSet<String> = (releases.iter())
        .filter_map(|release| release.version.as_deref().map(version_key))
        .collect();
    for (version, tag) in &tags.0 {
        if known.insert(version_key(version)) {
            releases.push(Release::from_tag(version, tag));
        }
    }
    if history.state == HistoryState::Complete {
        credit_entries(&mut releases, text, history);
        count_changes(&mut releases, &tags, history);
    }
    releases.sort_by(|a, b| match (&a.version, &b.version) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(a), Some(b)) => compare_versions(b, a),
    });
    ReleaseLog {
        schema_version: RELEASES_SCHEMA_VERSION,
        changelog: changelog.map(|(path, _)| path.to_string()),
        history: history.state,
        releases,
        links,
    }
}

/// The tags that name a version, the most exact first: a project can move
/// `v1.2` to each patch, so `v1.2.0` says more about 1.2.0.
struct VersionTags<'a>(Vec<(&'a str, &'a Tag)>);

impl<'a> VersionTags<'a> {
    fn of(tags: &'a [Tag]) -> Self {
        let mut tags: Vec<(&str, &Tag)> = (tags.iter())
            .filter_map(|tag| Some((tag_version(&tag.name)?, tag)))
            .collect();
        tags.sort_by_key(|(version, _)| Reverse(version.len()));
        Self(tags)
    }

    /// The tag with the same spelling, or else a more exact one, as `v1.2.0` is
    /// for a heading that says 1.2. The tag `v1.2` says too little for a
    /// heading that says 1.2.0, because a project can move it to 1.2.1.
    fn find(&self, version: &str) -> Option<&'a Tag> {
        let same = |(other, _): &&(&str, &Tag)| *other == version;
        let key = version_key(version);
        (self.0.iter().find(same))
            .or_else(|| {
                (self.0.iter())
                    .find(|(other, _)| other.len() > version.len() && version_key(other) == key)
            })
            .map(|(_, tag)| *tag)
    }
}

/// Whether two spellings name one version, as 1.2 and 1.2.0 do.
pub fn is_same_version(a: &str, b: &str) -> bool {
    version_key(a) == version_key(b)
}

/// The same text for every spelling of one version.
fn version_key(version: &str) -> String {
    let mut parts = numbers(version).unwrap_or_default();
    parts.resize(4, 0);
    let rest = version.find(['-', '+']).map_or("", |at| &version[at..]);
    format!("{parts:?}{rest}")
}

impl Release {
    fn new(version: Option<String>, state: ReleaseState) -> Self {
        Self {
            version,
            state,
            date: None,
            yanked: false,
            tag: None,
            previous_tag: None,
            line: None,
            notes: None,
            entries: Vec::new(),
            commits: None,
            without_entry: None,
        }
    }

    fn from_tag(version: &str, tag: &Tag) -> Self {
        Self {
            date: Some(tag.date.clone()),
            tag: Some(tag.clone()),
            ..Self::new(Some(version.to_string()), ReleaseState::Tagged)
        }
    }
}

/// Gives each entry the commit that made the change, as far as anyone can say.
///
/// An entry that ends in `(#12)` names its pull request, which is the only way
/// to know it when someone writes the entry later. Any other entry gets the
/// commit that wrote its first line. A release moves entries under new
/// headings, so a commit that removes a line and adds the same line wrote
/// nothing. Going back from the newest commit, the author is the first one that
/// adds the line without removing it. Ply doesn't use `git blame` for this: its
/// search for moved lines can match the blank lines around an entry, and then
/// it names the commit of the release.
fn credit_entries(releases: &mut [Release], text: &str, history: &History) {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut times: HashMap<&str, usize> = HashMap::new();
    for line in &lines {
        *times.entry(line).or_default() += 1;
    }
    let commits: HashMap<&str, &Commit> = (history.branch.iter())
        .map(|commit| (commit.commit.as_str(), commit))
        .collect();
    let pulls: HashMap<u64, &Commit> = (history.branch.iter().rev())
        .filter_map(|commit| Some((commit.pull_request?, commit)))
        .collect();
    // How often each commit added a line, less how often it removed it.
    let mut edits: HashMap<&str, Vec<(&str, isize)>> = HashMap::new();
    for edit in history.changelog_edits.iter().flatten() {
        let added = edit.added.iter().map(|line| (line, 1));
        let removed = edit.removed.iter().map(|line| (line, -1));
        for (line, change) in added.chain(removed) {
            // A line that the changelog holds twice, such as "Bug fixes", says
            // nothing about which entry a commit wrote.
            let line = line.trim();
            if times.get(line) != Some(&1) {
                continue;
            }
            let changes = edits.entry(line).or_default();
            match changes.last_mut().filter(|(id, _)| *id == edit.commit) {
                Some((_, net)) => *net += change,
                None => changes.push((&edit.commit, change)),
            }
        }
    }
    for entry in releases.iter_mut().flat_map(|r| &mut r.entries) {
        if let Some((text, number)) = own_pull_request(&entry.text) {
            if let Some(commit) = pulls.get(&number) {
                entry.text = text;
                entry.commit = Some((*commit).clone());
                continue;
            }
        }
        let line = lines.get(entry.line - 1).copied().unwrap_or_default();
        entry.commit = edits
            .get(line)
            .and_then(|changes| changes.iter().find(|(_, net)| *net != 0))
            // The newest change removed it, so today's line isn't committed.
            .filter(|(_, net)| *net > 0)
            .and_then(|(id, _)| commits.get(id))
            .map(|commit| (*commit).clone());
    }
}

/// Splits `Text. (#12)` into the text and the number of the pull request that
/// made the whole change. With a list or a second paragraph below, a number at
/// the end is about that part, so only the first line counts.
fn own_pull_request(text: &str) -> Option<(String, u64)> {
    let first = text.find('\n').unwrap_or(text.len());
    let nested = text[first..].lines().any(|line| {
        let line = line.trim_start();
        let word = line.split(' ').next().unwrap_or_default();
        let number = word.strip_suffix(['.', ')']).unwrap_or_default();
        matches!(word, "-" | "*" | "+")
            || (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
    }) || text.contains("\n\n");
    let (head, rest) = text.split_at(if nested { first } else { text.len() });
    let (before, label) = last_group(head)?;
    // release-please writes the commit after the pull request.
    let is_commit = label.len() >= 7 && label.bytes().all(|b| b.is_ascii_hexdigit());
    let (before, label) = if is_commit {
        last_group(before)?
    } else {
        (before, label)
    };
    let number = label.strip_prefix('#')?.parse().ok()?;
    Some((format!("{before}{rest}"), number))
}

/// Splits `Text (label)` or `Text ([label](address))` into its two parts.
fn last_group(text: &str) -> Option<(&str, &str)> {
    let inner = text.trim_end().strip_suffix(')')?;
    let (before, label) = match inner.strip_suffix(')') {
        Some(link) => link.rsplit_once("](")?.0.rsplit_once("([")?,
        None => inner.rsplit_once('(')?,
    };
    Some((before.trim_end(), label))
}

/// Every number that a text writes as `#12` or in the address of a pull
/// request. A number that is part of something else names no pull request of
/// this repository: `other/lib#12`, the address `setup.md#12-notes`, the color
/// `#12ab00`, or the character `&#12;`.
fn pull_requests_in(text: &str) -> impl Iterator<Item = u64> + '_ {
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let alone = move |at: usize| {
        let before = &text[..at];
        !before.ends_with("](") && !before.ends_with(|c| word(c) || matches!(c, '&' | '/'))
    };
    (text.match_indices('#').filter(move |(at, _)| alone(*at)))
        .chain(text.match_indices("/pull/"))
        .filter_map(move |(at, mark)| {
            let rest = &text[at + mark.len()..];
            let digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            let more = digits.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
            let number = &rest[..rest.len() - digits.len()];
            (!more).then(|| number.parse().ok()).flatten()
        })
}

/// Gives each release the commits that reached the branch after the tag before
/// it. The branch has one order, so each tag on it ends one release and starts
/// the next. A tag on another branch gets no count.
fn count_changes(releases: &mut Vec<Release>, version_tags: &VersionTags, history: &History) {
    let place: HashMap<&str, usize> = (history.branch.iter().enumerate())
        .map(|(at, commit)| (commit.commit.as_str(), at))
        .collect();
    let mut tags: Vec<(usize, &str, &Tag)> = (version_tags.0.iter())
        .filter_map(|(version, tag)| Some((*place.get(tag.commit.as_str())?, *version, *tag)))
        .collect();
    // Of the tags on one commit, a release names it better than its candidate.
    tags.sort_by(|(a, one, _), (b, other, _)| {
        (a.cmp(b))
            .then_with(|| compare_versions(other, one))
            .then_with(|| other.len().cmp(&one.len()))
    });
    let entries = || releases.iter().flat_map(|release| &release.entries);
    let named: HashSet<u64> = entries()
        .flat_map(|entry| pull_requests_in(&entry.text))
        .collect();
    let described: Option<HashSet<String>> = history.changelog_edits.as_ref().map(|edits| {
        (edits.iter().map(|edit| edit.commit.clone()))
            .chain(entries().filter_map(|entry| Some(entry.commit.as_ref()?.commit.clone())))
            .collect()
    });
    let changes = |range: Range<usize>| {
        let commits = &history.branch[range];
        let quiet = described.as_ref().map(|described| {
            (commits.iter())
                .filter(|commit| !described.contains(&commit.commit))
                .filter(|commit| !commit.pull_request.is_some_and(|n| named.contains(&n)))
                .cloned()
                .collect()
        });
        (Some(commits.len()), quiet)
    };
    for release in releases.iter_mut() {
        let Some(at) = (release.tag.as_ref()).and_then(|tag| place.get(tag.commit.as_str())) else {
            continue;
        };
        // Two tags can name one commit, so look for the next commit.
        let next = tags.partition_point(|(other, _, _)| other <= at);
        if let Some((before, _, tag)) = tags.get(next) {
            release.previous_tag = Some(tag.name.clone());
            (release.commits, release.without_entry) = changes(*at..*before);
        }
    }

    let Some((newest, newest_version, tag)) = tags.first() else {
        return;
    };
    let pending = 0..*newest;
    let Some(owner) = pending_owner(releases, newest_version) else {
        return;
    };
    let release = match owner {
        Pending::Release(at) => &mut releases[at],
        Pending::Nobody if pending.is_empty() => return,
        Pending::Nobody => {
            releases.push(Release::new(None, ReleaseState::Unreleased));
            let last = releases.len() - 1;
            &mut releases[last]
        }
    };
    release.previous_tag = Some(tag.name.clone());
    (release.commits, release.without_entry) = changes(pending);
}

enum Pending {
    Release(usize),
    Nobody,
}

/// Which release has the work after the newest tag: a version that has its
/// section and waits for its tag, or else what isn't released. `None` when two
/// of them share that work, because no tag says where one ends.
fn pending_owner(releases: &[Release], newest: &str) -> Option<Pending> {
    let waiting: Vec<usize> = (0..releases.len())
        .filter(|&at| releases[at].state == ReleaseState::Untagged)
        .filter(|&at| {
            let version = releases[at].version.as_deref().unwrap_or_default();
            compare_versions(version, newest).is_gt()
        })
        .collect();
    let unreleased = releases.iter().position(|r| r.version.is_none());
    let more = unreleased.is_some_and(|at| !releases[at].entries.is_empty());
    match (waiting[..].as_ref(), unreleased) {
        ([], Some(at)) => Some(Pending::Release(at)),
        ([], None) => Some(Pending::Nobody),
        ([at], _) if !more => Some(Pending::Release(*at)),
        _ => None,
    }
}

/// The version that a tag names: `v1.2.0` or `1.2.0`. A tag such as
/// `parser-v1.2.0` belongs to one package of several, and a repository's
/// changelog doesn't say which one it's about.
fn tag_version(name: &str) -> Option<&str> {
    let version = name.strip_prefix(['v', 'V']).unwrap_or(name);
    is_version(version).then_some(version)
}

/// Whether `text` is a version of two to four numbers, such as `1.2.0-rc.1`.
pub fn is_version(text: &str) -> bool {
    numbers(text).is_some()
}

fn numbers(text: &str) -> Option<Vec<u64>> {
    let core = text.split(['-', '+']).next()?;
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+');
    if !text.chars().all(safe) {
        return None;
    }
    let parts: Vec<u64> = core
        .split('.')
        .map(|part| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten()
        })
        .collect::<Option<_>>()?;
    (2..=4).contains(&parts.len()).then_some(parts)
}

/// Orders two versions as Semantic Versioning does. A pre-release comes before
/// its release, and build metadata doesn't count.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let core = |text: &str| {
        let mut parts = numbers(text).unwrap_or_default();
        parts.resize(4, 0);
        parts
    };
    let pre = |text: &str| -> Option<String> {
        let text = text.split('+').next().unwrap_or(text);
        text.split_once('-').map(|(_, pre)| pre.to_string())
    };
    core(a).cmp(&core(b)).then_with(|| match (pre(a), pre(b)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => compare_pre_releases(&a, &b),
    })
}

fn compare_pre_releases(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.split('.'), b.split('.'));
    loop {
        let (a, b) = match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a), Some(b)) => (a, b),
        };
        let order = match (a.parse::<u64>(), b.parse::<u64>()) {
            (Ok(a), Ok(b)) => a.cmp(&b),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => a.cmp(b),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// One version's part of the changelog.
#[derive(Debug)]
struct Section {
    version: Option<String>,
    date: Option<String>,
    yanked: bool,
    line: usize,
    notes: String,
    entries: Vec<Entry>,
}

impl Section {
    fn release(self, tags: &VersionTags, history: HistoryState, links: &Links) -> Release {
        let tag = (self.version.as_deref()).and_then(|version| tags.find(version));
        let state = match (&self.version, tag, history) {
            (None, _, _) => ReleaseState::Unreleased,
            (Some(_), Some(_), _) => ReleaseState::Tagged,
            (Some(_), None, HistoryState::Complete) => ReleaseState::Untagged,
            (Some(_), None, _) => ReleaseState::Unknown,
        };
        Release {
            date: self.date.or_else(|| tag.map(|tag| tag.date.clone())),
            tag: tag.cloned(),
            line: Some(self.line),
            yanked: self.yanked,
            notes: Some(links.add_to(&self.notes)),
            entries: self.entries,
            ..Release::new(self.version, state)
        }
    }
}

/// A block at the top level of the changelog.
enum Top {
    Heading {
        level: HeadingLevel,
        text: String,
        range: Range<usize>,
    },
    Entry {
        item: bool,
        title: Option<String>,
        range: Range<usize>,
    },
}

/// Reads the sections that name a version, or unreleased work, in the order of
/// the file. What comes before the first one introduces the file, and isn't a
/// change. Neither is a section about something else, such as `## Older
/// versions`, at the level of the versions or above it.
fn read_changelog(text: &str) -> Vec<Section> {
    let lines = LineStarts::of(text);
    let mut sections: Vec<Section> = Vec::new();
    let mut level = None;
    // The headings between the version and the entry, the outermost first.
    let mut groups: Vec<(HeadingLevel, String)> = Vec::new();
    // Where the open section's notes start.
    let mut open: Option<usize> = None;
    for block in top_blocks(text) {
        match block {
            Top::Heading {
                level: at,
                text: heading,
                range,
            } => {
                let deeper = level.is_some_and(|top| at > top);
                let named = section_heading(&heading)
                    // Some tools write a patch release one level down. Without a
                    // date, a deeper heading such as "3.0 clients" is a topic.
                    .filter(|named| !deeper || named.date.is_some());
                if let Some(named) = named {
                    close(&mut sections, text, open, range.start);
                    level.get_or_insert(at);
                    groups.clear();
                    open = Some(range.end);
                    sections.push(Section {
                        version: named.version,
                        date: named.date,
                        yanked: named.yanked,
                        line: lines.line_of(range.start),
                        notes: String::new(),
                        entries: Vec::new(),
                    });
                } else if deeper || (level == Some(at) && ChangeKind::of(&heading).is_some()) {
                    groups.retain(|(above, _)| *above < at);
                    groups.push((at, heading.trim().to_string()));
                } else {
                    close(&mut sections, text, open.take(), range.start);
                }
            }
            Top::Entry { item, title, range } => {
                let Some(section) = sections.last_mut().filter(|_| open.is_some()) else {
                    continue;
                };
                section.entries.push(Entry {
                    kind: (groups.iter().rev()).find_map(|(_, words)| ChangeKind::of(words)),
                    group: groups.last().map(|(_, words)| words.clone()),
                    item,
                    title,
                    text: entry_text(&text[range.clone()], item),
                    html: None,
                    line: lines.line_of(range.start),
                    commit: None,
                });
            }
        }
    }
    close(&mut sections, text, open, text.len());
    sections
}

/// Gives the last section its notes, from `open` to `end`, if it's still open.
fn close(sections: &mut [Section], text: &str, open: Option<usize>, end: usize) {
    if let (Some(section), Some(start)) = (sections.last_mut(), open) {
        section.notes = text.get(start..end).unwrap_or_default().trim().to_string();
    }
}

fn top_blocks(text: &str) -> Vec<Top> {
    let mut blocks = Vec::new();
    // How many blocks are open. The items of a top-level list are entries.
    let mut depth = 0usize;
    let mut in_list = false;
    let mut heading: Option<(HeadingLevel, String)> = None;
    // The words of a bold run that opens the current entry.
    let mut lead = Lead::Closed;
    for (event, range) in Parser::new_ext(text, MARKDOWN_OPTIONS).into_offset_iter() {
        match &event {
            Event::Start(tag) => {
                let top = depth == 0 || (depth == 1 && in_list);
                match tag {
                    Block::Heading { level, .. } if depth == 0 => {
                        heading = Some((*level, String::new()));
                    }
                    Block::List(_) if depth == 0 => in_list = true,
                    Block::HtmlBlock | Block::FootnoteDefinition(_) if depth == 0 => {}
                    Block::Strong if matches!(lead, Lead::Open) => {
                        lead = Lead::Bold(String::new());
                    }
                    Block::Paragraph if depth > 0 => {}
                    _ if top => {
                        blocks.push(Top::Entry {
                            item: in_list,
                            title: None,
                            range,
                        });
                        lead = Lead::Open;
                    }
                    _ if matches!(lead, Lead::Open) => lead = Lead::Closed,
                    _ => {}
                }
                depth += 1;
            }
            Event::End(tag) => {
                depth = depth.saturating_sub(1);
                match tag {
                    TagEnd::Heading(_) if depth == 0 => {
                        if let Some((level, text)) = heading.take() {
                            blocks.push(Top::Heading { level, text, range });
                        }
                    }
                    TagEnd::List(_) if depth == 0 => in_list = false,
                    TagEnd::Strong => {
                        if let Lead::Bold(words) = std::mem::replace(&mut lead, Lead::Closed) {
                            if let Some(Top::Entry { title, .. }) = blocks.last_mut() {
                                *title = Some(words);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(words) | Event::Code(words) => {
                if let Some((_, text)) = &mut heading {
                    text.push_str(words);
                }
                match &mut lead {
                    Lead::Bold(text) => text.push_str(words),
                    Lead::Open => lead = Lead::Closed,
                    Lead::Closed => {}
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Lead::Bold(text) = &mut lead {
                    text.push(' ');
                }
            }
            _ => {}
        }
    }
    blocks
}

enum Lead {
    /// An entry started, and nothing in it was read yet.
    Open,
    Bold(String),
    Closed,
}

/// The entry's Markdown, with the bullet and its indentation gone, so that the
/// text stands alone.
fn entry_text(source: &str, item: bool) -> String {
    let source = source.trim_end();
    if !item {
        return source.to_string();
    }
    let marker = source
        .find(|c: char| c.is_whitespace())
        .unwrap_or(source.len());
    let content = source[marker..].trim_start_matches([' ', '\t']);
    let indent = source.len() - content.len();
    let mut lines = content.lines();
    let mut out = lines.next().unwrap_or_default().to_string();
    for line in lines {
        // A tab reaches the next column that is a multiple of four.
        let rest = line.trim_start_matches([' ', '\t']);
        let columns = line[..line.len() - rest.len()]
            .chars()
            .fold(
                0usize,
                |at, c| {
                    if c == '\t' {
                        at / 4 * 4 + 4
                    } else {
                        at + 1
                    }
                },
            );
        out.push('\n');
        out.push_str(&" ".repeat(columns.saturating_sub(indent)));
        out.push_str(rest);
    }
    out.trim().to_string()
}

/// What a heading says about a release.
#[derive(Debug, PartialEq, Eq)]
struct Named {
    /// `None` for unreleased work.
    version: Option<String>,
    date: Option<String>,
    yanked: bool,
}

/// Reads a heading that names a version or unreleased work.
fn section_heading(text: &str) -> Option<Named> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')'))
        .map(|word| word.trim_matches(['[', ']', ':', ',']))
        .filter(|word| !word.is_empty())
        .collect();
    let is = |word: &str, other: &str| word.eq_ignore_ascii_case(other);
    let skip = words
        .first()
        .is_some_and(|w| is(w, "version") || is(w, "release"));
    let (first, rest) = words[usize::from(skip)..].split_first()?;
    let version = if is(first, "unreleased") {
        None
    } else {
        let version = first.strip_prefix(['v', 'V']).unwrap_or(first);
        Some(is_version(version).then(|| version.to_string())?)
    };
    Some(Named {
        version,
        date: (rest.iter().find(|word| is_date(word))).map(ToString::to_string),
        yanked: rest.iter().any(|word| is(word, "yanked")),
    })
}

/// Whether a word is a date such as `2026-12-23`.
fn is_date(word: &str) -> bool {
    word.len() == 10
        && word.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

/// Finds the line of a byte without a scan from the start each time.
struct LineStarts(Vec<usize>);

impl LineStarts {
    fn of(text: &str) -> Self {
        let next = text.match_indices('\n').map(|(at, _)| at + 1);
        Self(std::iter::once(0).chain(next).collect())
    }

    fn line_of(&self, byte: usize) -> usize {
        self.0.partition_point(|start| *start <= byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
# Changelog

About this file.

## Unreleased

### Fixed

- **Pipe**: no panic.

## [0.2.0] - 2026-12-19

Read this first.

### Added

- **Search `docs`**: finds
  a section.

  More about it.
- Plain entry with **bold** later.

### House rules

- Kept.

## 0.1.0 (2026-12-16)

First.

[0.2.0]: https://example.org
";

    fn commit(id: &str, subject: &str) -> Commit {
        Commit::new(id.into(), "2026-12-20".into(), subject, "")
    }

    fn tag(name: &str, commit: &str) -> Tag {
        Tag {
            name: name.into(),
            commit: commit.into(),
            date: "2026-12-18".into(),
        }
    }

    fn history(tags: Vec<Tag>, branch: &[(&str, &str)], changed: &[&str]) -> History {
        History {
            state: HistoryState::Complete,
            tags,
            branch: branch.iter().map(|(id, s)| commit(id, s)).collect(),
            changelog_edits: Some(changed.iter().map(|id| edit(id, &[], &[])).collect()),
        }
    }

    fn edit(id: &str, added: &[&str], removed: &[&str]) -> Edit {
        let lines = |lines: &[&str]| lines.iter().map(ToString::to_string).collect();
        Edit {
            commit: id.into(),
            added: lines(added),
            removed: lines(removed),
        }
    }

    fn log(text: &str, history: &History) -> ReleaseLog {
        release_log(Some(("CHANGELOG.md", text)), history)
    }

    fn names(log: &ReleaseLog) -> Vec<&str> {
        log.releases.iter().map(Release::name).collect()
    }

    #[test]
    fn a_changelog_becomes_releases_with_typed_entries() {
        let log = log(LOG, &History::default());
        assert_eq!(names(&log), ["Unreleased", "0.2.0", "0.1.0"]);
        let [unreleased, second, first] = &log.releases[..] else {
            panic!("three releases");
        };
        assert_eq!(unreleased.entries[0].kind, Some(ChangeKind::Fixed));
        assert_eq!(unreleased.entries[0].title.as_deref(), Some("Pipe"));
        assert_eq!(unreleased.entries[0].text, "**Pipe**: no panic.");
        assert_eq!(unreleased.entries[0].line, 9);

        assert_eq!(second.date.as_deref(), Some("2026-12-19"));
        let shown: Vec<_> = (second.entries.iter())
            .map(|e| (e.kind, e.group.as_deref(), e.item, e.title.as_deref()))
            .collect();
        let added = Some(ChangeKind::Added);
        assert_eq!(
            shown,
            [
                (None, None, false, None),
                (added, Some("Added"), true, Some("Search docs")),
                (added, Some("Added"), true, None),
                // Ply doesn't know this heading, so it keeps the words.
                (None, Some("House rules"), true, None),
            ]
        );
        assert_eq!(
            second.entries[1].text,
            "**Search `docs`**: finds\na section.\n\nMore about it."
        );
        assert!(second
            .notes
            .as_deref()
            .unwrap()
            .starts_with("Read this first."));
        assert_eq!(first.entries[0].text, "First.");
    }

    #[test]
    fn every_common_heading_names_its_version() {
        for (heading, version, date) in [
            ("1.2.0", Some("1.2.0"), None),
            ("v1.2.0 (2026-12-19)", Some("1.2.0"), Some("2026-12-19")),
            ("[1.2.0] - 2026-12-19", Some("1.2.0"), Some("2026-12-19")),
            ("Version 1.2", Some("1.2"), None),
            ("1.2.0-rc.1", Some("1.2.0-rc.1"), None),
            (
                "[1.2.0] - 2026-12-19 [YANKED]",
                Some("1.2.0"),
                Some("2026-12-19"),
            ),
            ("[Unreleased]", None, None),
        ] {
            let found = section_heading(heading);
            let expected = Named {
                version: version.map(String::from),
                date: date.map(String::from),
                yanked: heading.contains("YANKED"),
            };
            assert_eq!(found, Some(expected), "{heading}");
        }
        for heading in [
            "Added",
            "2026-12-19",
            "1. Setup",
            "Upgrade to 2.0",
            "",
            "1..2",
        ] {
            assert_eq!(section_heading(heading), None, "{heading}");
        }
    }

    // release-please writes a patch as `###` under a `##` minor. A topic that
    // starts with a number isn't a release.
    #[test]
    fn a_deeper_heading_is_a_release_only_with_a_date() {
        let text =
            "## 1.1.0 (2026-01-02)\n\n### 3.0 clients\n\n- a\n\n### 1.0.1 (2026-01-01)\n\n- b\n";
        let log = log(text, &History::default());
        assert_eq!(names(&log), ["1.1.0", "1.0.1"]);
        assert_eq!(
            log.releases[0].entries[0].group.as_deref(),
            Some("3.0 clients")
        );
    }

    #[test]
    fn a_version_heading_in_a_code_block_is_not_a_release() {
        let text = "## 1.0.0\n\n- a\n\n```md\n## 9.9.9\n```\n\n- b\n";
        let log = log(text, &History::default());
        assert_eq!(names(&log), ["1.0.0"]);
        assert_eq!(log.releases[0].entries.len(), 3);
    }

    #[test]
    fn versions_sort_as_semantic_versions() {
        let mut versions = [
            "1.10.0",
            "1.9.0",
            "1.10.0-rc.2",
            "1.10.0-rc.10",
            "1.10.0-beta",
        ];
        versions.sort_by(|a, b| compare_versions(a, b));
        assert_eq!(
            versions,
            [
                "1.9.0",
                "1.10.0-beta",
                "1.10.0-rc.2",
                "1.10.0-rc.10",
                "1.10.0"
            ]
        );
    }

    #[test]
    fn merged_work_without_an_entry_is_listed() {
        let branch = [
            ("e", "Fix a typo (#5)"),
            ("d", "Stop the panic (#4)"),
            ("c", "Release 0.2.0 (#3)"),
            ("b", "Rename a helper (#2)"),
            ("a", "Release 0.1.0 (#1)"),
        ];
        let tags = vec![tag("v0.2.0", "c"), tag("v0.1.0", "a"), tag("nightly", "d")];
        let log = log(LOG, &history(tags, &branch, &["d", "c", "a"]));
        let quiet = |at: usize| -> Vec<u64> {
            let list = log.releases[at].without_entry.as_ref().unwrap();
            list.iter().filter_map(|c| c.pull_request).collect()
        };
        assert_eq!(log.releases[0].commits, Some(2));
        assert_eq!(quiet(0), [5]);
        assert_eq!(log.releases[1].commits, Some(2));
        assert_eq!(quiet(1), [2]);
        assert_eq!(log.releases[1].previous_tag.as_deref(), Some("v0.1.0"));
        // No tag says where the first release starts.
        assert_eq!(log.releases[2].commits, None);
        assert_eq!(log.releases[2].without_entry, None);
    }

    #[test]
    fn an_entry_belongs_to_the_commit_that_wrote_its_words() {
        let text = "## 1.0.0\n\n- Moved.\n- Reworded.\n- Bug fixes.\n- Not committed.\n\n## 0.9.0\n\n- Bug fixes.\n";
        let branch = [("c", "Release"), ("b", "Reword"), ("a", "Write")];
        let mut history = history(vec![], &branch, &[]);
        history.changelog_edits = Some(vec![
            edit(
                "c",
                &["- Moved.", "- Bug fixes."],
                &["- Moved.", "- Not committed."],
            ),
            edit("b", &["- Reworded."], &["- Words."]),
            edit(
                "a",
                &["- Moved.", "- Words.", "- Bug fixes.", "- Not committed."],
                &[],
            ),
        ]);
        let log = log(text, &history);
        let credits: Vec<_> = (log.releases[0].entries.iter())
            .map(|entry| entry.commit.as_ref().map(|c| c.commit.as_str()))
            .collect();
        assert_eq!(credits, [Some("a"), Some("b"), None, None]);
    }

    #[test]
    fn a_tag_without_a_section_is_still_a_release() {
        let branch = [("b", "Two"), ("a", "One")];
        let tags = vec![tag("1.1.0", "b"), tag("1.0.0", "a")];
        let log = release_log(None, &history(tags, &branch, &[]));
        assert_eq!(names(&log), ["1.1.0", "1.0.0"]);
        assert_eq!(log.changelog, None);
        assert_eq!(log.releases[0].notes, None);
        assert_eq!(log.releases[0].date.as_deref(), Some("2026-12-18"));
        assert_eq!(log.releases[0].commits, Some(1));
    }

    #[test]
    fn a_version_that_waits_for_its_tag_owns_the_pending_work() {
        let text = "## 0.3.0\n\n- c\n\n## 0.2.0\n\n- b\n";
        let branch = [("c", "Prepare 0.3.0"), ("b", "Two")];
        let log = log(text, &history(vec![tag("v0.2.0", "b")], &branch, &["c"]));
        assert_eq!(names(&log), ["0.3.0", "0.2.0"]);
        assert_eq!(log.releases[0].state, ReleaseState::Untagged);
        assert_eq!(log.releases[0].commits, Some(1));
    }

    #[test]
    fn work_after_the_newest_tag_needs_no_heading() {
        let branch = [("c", "Three"), ("b", "Two")];
        let log = release_log(None, &history(vec![tag("v0.2.0", "b")], &branch, &[]));
        assert_eq!(names(&log), ["Unreleased", "0.2.0"]);
        assert_eq!(log.releases[0].without_entry.as_ref().unwrap().len(), 1);
    }

    #[test]
    fn a_shallow_history_counts_nothing_and_never_says_untagged() {
        let mut shallow = history(
            vec![tag("v0.2.0", "b")],
            &[("c", "Three"), ("b", "Two")],
            &[],
        );
        shallow.state = HistoryState::Shallow;
        let log = log(LOG, &shallow);
        assert!(log.releases.iter().all(|r| r.commits.is_none()));
        assert_eq!(log.releases[1].state, ReleaseState::Tagged);
        assert_eq!(log.releases[2].state, ReleaseState::Unknown);
    }

    #[test]
    fn a_commit_names_its_pull_request() {
        let read = |subject, body| {
            let commit = Commit::new("a".into(), "d".into(), subject, body);
            (commit.subject, commit.pull_request)
        };
        assert_eq!(read("Fix it (#12)", ""), ("Fix it".into(), Some(12)));
        assert_eq!(
            read("Merge pull request #7 from o/branch", "\nThe title\n\nMore"),
            ("The title".into(), Some(7))
        );
        assert_eq!(
            read("Close #3 (again)", ""),
            ("Close #3 (again)".into(), None)
        );
    }

    // The notes become the text of a published release.
    #[test]
    fn a_section_about_something_else_is_in_no_release() {
        for (other, versions) in [
            ("## Older versions", vec!["2.0.0", "1.9.0"]),
            ("# 1.x series", vec!["2.0.0", "1.9.0"]),
        ] {
            let text =
                format!("## 2.0.0\n\n- b\n\n{other}\n\n- see HISTORY.md\n\n## 1.9.0\n\n- a\n");
            let log = log(&text, &History::default());
            assert_eq!(names(&log), versions, "{other}");
            assert_eq!(log.releases[0].notes.as_deref(), Some("- b"), "{other}");
            assert_eq!(log.releases[0].entries.len(), 1, "{other}");
        }
        let log = log("## 1.0.0\n\n# Appendix\n\nMore.\n", &History::default());
        assert_eq!(log.releases[0].notes.as_deref(), Some(""));
        assert!(log.releases[0].entries.is_empty());
    }

    #[test]
    fn a_topic_under_a_known_heading_keeps_its_kind() {
        let text = "## 1.0.0\n\n### Added\n\n#### API\n\n- a\n\n### Fixed\n\n- b\n";
        let log = log(text, &History::default());
        let kinds: Vec<_> = (log.releases[0].entries.iter())
            .map(|entry| (entry.kind, entry.group.as_deref()))
            .collect();
        assert_eq!(
            kinds,
            [
                (Some(ChangeKind::Added), Some("API")),
                (Some(ChangeKind::Fixed), Some("Fixed"))
            ]
        );
    }

    #[test]
    fn an_entry_can_name_the_pull_request_that_it_describes() {
        let text = "## Unreleased\n\n- Late. (#5)\n- An issue. (#99)\n";
        let branch = [
            ("c", "Write it down (#6)"),
            ("b", "Fix it (#5)"),
            ("a", "One"),
        ];
        let mut history = history(vec![tag("v0.1.0", "a")], &branch, &[]);
        history.changelog_edits =
            Some(vec![edit("c", &["- Late. (#5)", "- An issue. (#99)"], &[])]);
        let log = log(text, &history);
        let release = &log.releases[0];
        let pull = |at: usize| release.entries[at].commit.as_ref().unwrap().pull_request;
        assert_eq!(
            (pull(0), release.entries[0].text.as_str()),
            (Some(5), "Late.")
        );
        // No pull request on the branch has this number, so it stays text.
        assert_eq!(pull(1), Some(6));
        assert_eq!(release.entries[1].text, "An issue. (#99)");
        assert_eq!(release.commits, Some(2));
        assert_eq!(release.without_entry.as_deref(), Some(&[][..]));
    }

    #[test]
    fn a_number_inside_something_else_names_no_pull_request() {
        let named = |text: &str| -> Vec<u64> { pull_requests_in(text).collect() };
        for text in [
            "other/lib#5",
            "[a](x.md#5-setup)",
            "[a](#5)",
            "[a](docs/#5)",
            "#5a9a9a",
            "&#5;",
            "#",
        ] {
            assert!(named(text).is_empty(), "{text}");
        }
        assert_eq!(named("(#5, #6)"), [5, 6]);
        assert_eq!(named("#5. See **#6**"), [5, 6]);
        assert_eq!(named("[a](https://example.org/pull/7/files)"), [7]);
    }

    #[test]
    fn a_commit_that_an_entry_names_anywhere_is_not_listed_as_unnamed() {
        let text = "\
## Unreleased

- Parser:
  - fix a (#5)
  - fix b (#6)
- fix c ([#7](https://example.org/pull/7)) ([abc1234](https://example.org/commit/abc1234))
- d and e (#8, #9)
- Whole change (#4)
  - a detail
";
        let branch = [
            ("j", "Write (#10)"),
            ("i", "I (#9)"),
            ("h", "H (#8)"),
            ("g", "G (#7)"),
            ("f", "F (#6)"),
            ("e", "E (#5)"),
            ("d", "D (#4)"),
            ("c", "C (#3)"),
            ("a", "A"),
        ];
        let history = history(vec![tag("v0.1.0", "a")], &branch, &["j"]);
        let log = log(text, &history);
        let release = &log.releases[0];
        let quiet: Vec<_> = (release.without_entry.iter().flatten())
            .map(|commit| commit.pull_request)
            .collect();
        assert_eq!(quiet, [Some(3)]);
        let shown: Vec<_> = (release.entries.iter())
            .map(|e| (e.commit.as_ref().and_then(|c| c.pull_request), &e.text[..]))
            .collect();
        assert_eq!(
            shown,
            [
                // Each part names its own, so nothing names the whole.
                (None, "Parser:\n- fix a (#5)\n- fix b (#6)"),
                (Some(7), "fix c"),
                (None, "d and e (#8, #9)"),
                (Some(4), "Whole change\n- a detail"),
            ]
        );
    }

    #[test]
    fn a_release_names_its_commit_better_than_its_candidate() {
        let branch = [("c", "Three"), ("b", "Two"), ("a", "One")];
        let tags = vec![
            tag("v1.0.0", "a"),
            tag("v1.1.0-rc.1", "b"),
            tag("v1.1.0", "b"),
        ];
        let log = release_log(None, &history(tags, &branch, &[]));
        assert_eq!(log.releases[0].previous_tag.as_deref(), Some("v1.1.0"));
    }

    #[test]
    fn work_that_two_versions_share_belongs_to_neither() {
        let branch = [("c", "Three"), ("b", "Two"), ("a", "One")];
        for text in [
            "## 0.3.0\n\n- c\n\n## 0.2.0\n\n- b\n\n## 0.1.0\n",
            "## Unreleased\n\n- c\n\n## 0.2.0\n\n- b\n\n## 0.1.0\n",
        ] {
            let log = log(text, &history(vec![tag("v0.1.0", "a")], &branch, &[]));
            assert!(log.releases.iter().all(|r| r.commits.is_none()), "{text}");
        }
    }

    #[test]
    fn a_tag_can_spell_the_version_in_another_way() {
        let branch = [("b", "Two"), ("a", "One")];
        let moved = history(vec![tag("v1.2", "b"), tag("v1.2.0", "a")], &branch, &[]);
        let one = log("## 1.2.0\n\n- a\n", &moved);
        assert_eq!(one.releases[0].tag.as_ref().unwrap().name, "v1.2.0");
        assert_eq!(names(&one), ["1.2.0"]);
        // The tag v1.2 moved on to 1.2.1, so 1.2.0 has no tag.
        let ahead = history(vec![tag("v1.2", "b"), tag("v1.2.1", "b")], &branch, &[]);
        let gone = log("## 1.2.1\n\n- b\n\n## 1.2.0\n\n- a\n", &ahead);
        assert_eq!(names(&gone), ["1.2.1", "1.2.0"]);
        assert_eq!(gone.releases[1].state, ReleaseState::Untagged);
        let short = history(vec![tag("v1.2.0", "b")], &branch, &[]);
        let two = log("## 1.2\n\n- a\n", &short);
        assert_eq!(names(&two), ["1.2"]);
        assert_eq!(two.releases[0].state, ReleaseState::Tagged);
    }

    #[test]
    fn without_the_changelogs_history_nothing_is_called_undescribed() {
        let branch = [("b", "Two"), ("a", "One")];
        let mut history = history(vec![tag("v0.1.0", "a")], &branch, &[]);
        history.changelog_edits = None;
        let log = log("## Unreleased\n\n- b\n", &history);
        assert_eq!(log.releases[0].commits, Some(1));
        assert_eq!(log.releases[0].without_entry, None);
        assert_eq!(log.releases[0].entries[0].commit, None);
    }

    #[test]
    fn notes_and_entries_keep_their_links() {
        let text = "## 1.1.0\n\n- See [#12][12].\n\n## 1.0.0\n\n- a\n\n[12]: https://example.org/12\n[13]: https://example.org/13\n";
        let log = log(text, &History::default());
        let notes = log.releases[0].notes.as_deref().unwrap();
        assert_eq!(notes, "- See [#12][12].\n\n[12]: https://example.org/12");
        assert!(log
            .links
            .add_to(&log.releases[0].entries[0].text)
            .ends_with("/12"));
    }

    #[test]
    fn a_nested_list_stays_nested_with_tabs() {
        assert_eq!(entry_text("- a\n\t- b\n  - c", true), "a\n  - b\n- c");
    }
}
