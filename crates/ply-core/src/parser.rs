use std::fs;
use std::ops::Range;
use std::path::Path;

use anyhow::{bail, Context, Result};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use serde::Deserialize;
use serde_yaml::Value;
use sha2::{Digest, Sha256};

use crate::model::{
    Anchor, AnchorKind, Authority, DeclaredStatus, DocFrontmatter, DocKind, DocStatus, Document,
    GraphQueryBlock,
};
use crate::sources::{DocRules, Preset};

/// Parses a Markdown document (with optional YAML frontmatter) into a typed Ply `Document`.
pub fn parse_document(repo_root: &Path, abs_path: &Path) -> Result<Document> {
    parse_document_with(repo_root, abs_path, &DocRules::none())
}

/// Parses a Markdown document, filling the fields that its frontmatter leaves
/// unset from the first path rule in `rules` that matches it.
pub fn parse_document_with(
    repo_root: &Path,
    abs_path: &Path,
    rules: &DocRules,
) -> Result<Document> {
    read_document(repo_root, abs_path, rules, false).map(|(doc, _)| doc)
}

pub(crate) fn read_document(
    repo_root: &Path,
    abs_path: &Path,
    rules: &DocRules,
    import_notes: bool,
) -> Result<(Document, Option<String>)> {
    let raw = fs::read_to_string(abs_path)
        .with_context(|| format!("failed to read doc {}", abs_path.display()))?;
    let rel_path = abs_path.strip_prefix(repo_root).unwrap_or(abs_path);
    parse_text(rel_path, &raw, rules, import_notes)
}

pub fn parse_document_str(rel_path: &Path, raw: &str) -> Result<Document> {
    parse_document_str_with(rel_path, raw, &DocRules::none())
}

/// Parses Markdown text. Frontmatter wins over the matching rule field by
/// field, and a field that neither sets takes the default: the kind from the
/// folder names, and the status `active`.
///
/// # Errors
///
/// Frontmatter that Ply can't read is an error, except in a folder that a
/// preset reads. The frontmatter there can be another tool's, such as one with
/// `kind: Flow`, and one such file must not stop every check. Ply then reads
/// the file as if it had no frontmatter, and `ply check` says so in a note. If
/// the frontmatter declares a binding doc, it's an error there too, because a
/// misspelled field must not make the doc advisory.
///
/// A `status` that Ply doesn't list doesn't stop it, because teams have their
/// own words for it: see [`DocStatus::read`]. A binding doc still needs a
/// status that Ply lists, because any other reading could retire the rule.
pub fn parse_document_str_with(rel_path: &Path, raw: &str, rules: &DocRules) -> Result<Document> {
    parse_text(rel_path, raw, rules, false).map(|(doc, _)| doc)
}

/// Reads a Markdown file that no doc root covers. Nobody wrote it for Ply, so
/// nothing in its frontmatter is an error. If Ply can't read all of it, only
/// the fields that can keep the file out of a search count, however they're
/// written: a retired file must not pass for a live one.
pub(crate) fn parse_outside(rel_path: &Path, raw: &str, rules: &DocRules) -> Option<Document> {
    let parse = |text: &str| parse_document_str_with(rel_path, text, rules).ok();
    if let Some(doc) = parse(raw).filter(|doc| doc.unread_frontmatter.is_none()) {
        return Some(doc);
    }
    let (yaml, body, lines) = frontmatter_block(raw);
    let yaml = yaml.unwrap_or_default();
    // Empty frontmatter always parses, and as many lines keep the line numbers.
    let empty = "\n".repeat(lines.saturating_sub(2));
    let mut doc = parse(&format!("---\n{empty}---\n{body}"))?;
    let fields = (flow_openers(yaml) <= MAX_FLOW_OPENERS)
        .then(|| serde_yaml::from_str::<Value>(yaml).ok())
        .flatten();
    let value = |key| match &fields {
        Some(fields) => fields.get(key).cloned().filter(says_something),
        None => value_from_lines(yaml, key).filter(says_something),
    };
    if let Some(kind) = value("kind").and_then(|v| DocKind::deserialize(v).ok()) {
        doc.kind = kind;
    }
    doc.superseded_by =
        value("superseded_by").map(|v| serde_yaml::to_string(&v).unwrap_or_default());
    // A word that Ply doesn't know can't bring back a file from a folder that
    // a rule retires.
    if !doc.status.is_inactive() {
        if let Some(said) = value("status").and_then(|v| DeclaredStatus::deserialize(v).ok()) {
            doc.status = said.status;
            doc.declared_status = said.words().map(str::to_string);
        }
    }
    Some(doc)
}

/// Whether a value in frontmatter is more than a field that a template left
/// empty.
fn says_something(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::String(text) => !text.is_empty(),
        Value::Sequence(items) => !items.is_empty(),
        _ => true,
    }
}

/// The text after `key` in frontmatter that isn't valid YAML, with the lines
/// that continue it.
fn value_from_lines(yaml: &str, key: &str) -> Option<Value> {
    const QUOTES: [char; 2] = ['"', '\''];
    // A whole mapping can be indented. Strip only its common margin so a
    // nested status or example cannot retire the file. Blank lines and
    // comments neither set the margin nor end a replacement list.
    let content = yaml.lines().filter(|line| {
        let text = line.trim_start();
        !text.is_empty() && !text.starts_with('#')
    });
    let margin = content
        .clone()
        .map(|line| line.len() - line.trim_start_matches([' ', '\t']).len())
        .min()?;
    let mut lines = content.map(|line| &line[margin..]).skip_while(|line| {
        !(line.split_once(':')).is_some_and(|(name, _)| {
            name.trim_end().trim_start_matches('{').trim_matches(QUOTES) == key
        })
    });
    let (_, first) = lines.next()?.split_once(':')?;
    let text = lines
        .take_while(|line| line.starts_with([' ', '\t', '-']))
        .fold(first.to_string(), |text, line| text + "\n" + line.trim());
    // The value can be YAML although the block isn't, and then YAML says where
    // a comment starts and whether the field is empty.
    let parsed = (flow_openers(&text) <= MAX_FLOW_OPENERS)
        .then(|| serde_yaml::from_str::<Value>(&text).ok())
        .flatten();
    match parsed {
        Some(value) if value.is_string() || !says_something(&value) => Some(value),
        _ => Some(Value::String(text.trim().trim_matches(QUOTES).to_string())),
    }
}

fn parse_text(
    rel_path: &Path,
    raw: &str,
    rules: &DocRules,
    import_notes: bool,
) -> Result<(Document, Option<String>)> {
    // Use the same path in early errors, search results and the graph.
    let path = ply_ast::repository_path(rel_path);
    let rel_path = path.as_path();
    let preset = rules.preset_of(rel_path);
    let mut unread_frontmatter = None;
    let (frontmatter, body, body_line_offset, note) =
        match split_frontmatter(raw, preset, import_notes) {
            Ok(parts) => parts,
            Err(err) => {
                let (yaml, body, offset) = frontmatter_block(raw);
                if preset.is_none() || declares_binding(yaml.unwrap_or_default()) {
                    return Err(err.context(format!(
                        "could not read the frontmatter of {}",
                        rel_path.display()
                    )));
                }
                unread_frontmatter = Some(format!("{err:#}"));
                (DocFrontmatter::default(), body, offset, None)
            }
        };
    let rule = rules.matching(rel_path);

    let fallback_id = rel_path
        .with_extension("")
        .to_string_lossy()
        .replace('\\', "/");
    let id = frontmatter.id.clone().unwrap_or(fallback_id);

    let kind = frontmatter
        .kind
        .or(rule.and_then(|r| r.kind))
        .unwrap_or_else(|| infer_kind_from_path(rel_path));
    // Binding authority is always declared, never inferred. A doc becomes
    // binding only when its frontmatter states `kind` or `authority`, so a file
    // that lands in the wrong directory cannot bind agents by accident. A path
    // rule is inference too, and validation rejects a rule with a binding kind.
    let authority = frontmatter.authority.unwrap_or_else(|| {
        let default = kind.default_authority();
        if frontmatter.kind.is_none() && default == Authority::Binding {
            Authority::Advisory
        } else {
            default
        }
    });
    // An inactive doc leaves the lock, the check, and agent context, so one
    // line in `ply.toml` could switch off a binding doc without touching it.
    // Only an edit to a doc retires it: its own, or a binding one that
    // supersedes it.
    let rule_status = rule.and_then(|r| r.status);
    let refused_status = rule_status.filter(|s| {
        authority == Authority::Binding && s.is_inactive() && frontmatter.status.is_none()
    });
    let (declared, declared_status) = match &frontmatter.status {
        Some(declared) => (Some(declared.status), declared.words().map(str::to_string)),
        None => (None, None),
    };
    // A word that Ply doesn't know can't bring back a doc from a folder that a
    // rule retires.
    let status_from_rule = refused_status.is_none()
        && rule_status.is_some_and(|s| {
            declared.is_none() || (declared == Some(DocStatus::Unknown) && s.is_inactive())
        });
    let status = if status_from_rule {
        rule_status
    } else {
        declared
    }
    .unwrap_or(DocStatus::Active);

    let mut anchors = Vec::new();
    for a in &frontmatter.anchors {
        if let Some(parsed) = parse_anchor_token(a, 1, None) {
            anchors.push(parsed);
        }
    }

    let (title, inline_anchors, query_blocks) =
        scan_markdown_body(body, body_line_offset, preset, authority);
    anchors.extend(inline_anchors);

    let title = title.unwrap_or_else(|| id.clone());
    // A binding doc is always locked: unreported drift on it is what the lock
    // exists to prevent.
    let locked = authority == Authority::Binding || rule.and_then(|r| r.lock).unwrap_or(true);
    let content_hash = sha256_short(body);
    let approx_tokens = (body.len() / 4).max(1);

    let document = Document {
        id,
        path,
        title,
        kind,
        status,
        authority,
        owners: frontmatter.owners,
        tags: frontmatter.tags,
        export: frontmatter.export,
        version: frontmatter.version,
        supersedes: frontmatter.supersedes,
        superseded_by: frontmatter.superseded_by,
        anchors,
        query_blocks,
        body: body.to_string(),
        body_line_offset,
        content_hash,
        approx_tokens,
        locked,
        rule: rule.map(|r| r.path.clone()),
        status_from_rule,
        refused_status,
        preset,
        unread_frontmatter,
        declared_status,
    };
    Ok((document, note))
}

/// The most `[` and `{` characters that frontmatter may hold. `serde_yaml`
/// takes time that grows with the square of the nesting depth of flow
/// collections, so 64,000 unclosed `[` take seconds. Counting every bracket,
/// quoted or not, bounds the depth, and no quoting can hide one from the count.
/// Real frontmatter holds a few.
const MAX_FLOW_OPENERS: usize = 1024;

fn flow_openers(yaml: &str) -> usize {
    (yaml.bytes().filter(|b| matches!(b, b'[' | b'{'))).count()
}

fn split_frontmatter(
    raw: &str,
    preset: Option<Preset>,
    import_notes: bool,
) -> Result<(DocFrontmatter, &str, usize, Option<String>)> {
    let (yaml, body, offset) = frontmatter_block(raw);
    let yaml_str = yaml.unwrap_or_default();
    let openers = flow_openers(yaml_str);
    if openers > MAX_FLOW_OPENERS {
        bail!(
            "the frontmatter has {openers} `[` and `{{` characters, and Ply reads at most \
             {MAX_FLOW_OPENERS}: the YAML parser's time grows with the square of their nesting"
        );
    }
    if yaml_str.trim().is_empty() {
        return Ok((DocFrontmatter::default(), body, offset, None));
    }
    // The opening delimiter occupies the first line of the file.
    let text = format!("\n{yaml_str}");
    let parsed = serde_yaml::from_str(&text)
        .context("invalid YAML frontmatter")
        .and_then(|fields| with_usable_status(fields, preset));
    let foreign = match &parsed {
        Ok(fields) => has_unknown_status(fields),
        Err(_) => true,
    };
    if import_notes && foreign {
        if let Some((fields, note)) =
            with_supersedes_note(&text, preset).or_else(|| foreign_header(&text))
        {
            return Ok((fields, body, offset, Some(note)));
        }
    }
    Ok((parsed?, body, offset, None))
}

fn has_unknown_status(fields: &DocFrontmatter) -> bool {
    (fields.status.as_ref()).is_some_and(|s| s.status == DocStatus::Unknown)
}

fn declares_binding_field(fields: &DocFrontmatter) -> bool {
    fields.authority == Some(Authority::Binding)
        || matches!(fields.kind, Some(DocKind::Invariant | DocKind::Contract))
}

/// Refuses a status that Ply can only guess at where a guess does harm. In a
/// binding doc, it could retire a rule. In a preset's folder, the word is the
/// other tool's, and the path already says whether the doc is in force.
fn with_usable_status(fields: DocFrontmatter, preset: Option<Preset>) -> Result<DocFrontmatter> {
    if let Some(declared) = &fields.status {
        let text = declared.text();
        if declares_binding_field(&fields) && declared.words().is_some() {
            bail!(
                "`status: {text}` isn't the name of a status, and a binding doc needs one, such \
                 as `active` or `superseded`"
            );
        }
        if preset.is_some() && !declared.is_exact() {
            bail!("Ply doesn't list the status `{text}`");
        }
    }
    Ok(fields)
}

// A snapshot of an unconfigured repository may encounter a human explanation
// in this field. Check every other field and keep the note outside the body,
// so its text cannot create anchors, change hashes or retire a doc.
fn with_supersedes_note(text: &str, preset: Option<Preset>) -> Option<(DocFrontmatter, String)> {
    #[derive(serde::Deserialize)]
    struct Annotated {
        supersedes: serde_yaml::Value,
        #[serde(flatten)]
        fields: DocFrontmatter,
    }

    let Annotated { supersedes, fields } = serde_yaml::from_str(text).ok()?;
    let serde_yaml::Value::String(note) = supersedes else {
        return None;
    };
    if declares_binding_field(&fields) {
        return None;
    }
    let fields = with_usable_status(fields, preset).ok()?;
    Some((fields, format!("Supersedes: {note}")))
}

// Other tools also use status and an empty supersedes. A flat header with
// foreign keys can even contain unquoted prose that isn't YAML. Show the
// original header, but give it no standing to guide agents or retire a doc.
// Any other Ply field, complex key, duplicate or nested line fails closed.
fn foreign_header(text: &str) -> Option<(DocFrontmatter, String)> {
    let mut keys = std::collections::HashSet::new();
    let mut foreign = false;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (key, value) = line.split_once(':')?;
        if key.is_empty()
            || !key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || !keys.insert(key)
        {
            return None;
        }
        match key {
            "status" => {}
            "supersedes" if value.trim().is_empty() => {}
            "id" | "kind" | "authority" | "owners" | "tags" | "export" | "version" | "anchors"
            | "supersedes" | "superseded_by" => return None,
            _ => foreign = true,
        }
    }
    if !foreign || !keys.contains("status") || declares_binding(text) {
        return None;
    }
    let fields = DocFrontmatter {
        status: Some(DocStatus::Archived.into()),
        ..DocFrontmatter::default()
    };
    Some((
        fields,
        format!(
            "Unrecognized metadata. Kept in the archive.\n{}",
            text.trim()
        ),
    ))
}

/// True when the text of a frontmatter block declares a binding doc, with
/// `kind: invariant`, `kind: contract`, or `authority: binding`. It reads
/// words and not YAML, because it answers for blocks that don't parse. The
/// value can be what doesn't parse, so `Invariant` and `invariants` count too.
fn declares_binding(yaml: &str) -> bool {
    let yaml = yaml.to_lowercase();
    let words: Vec<&str> = yaml
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    words.windows(2).any(|pair| match pair[0] {
        "kind" => pair[1].starts_with("invariant") || pair[1].starts_with("contract"),
        "authority" => pair[1] == "binding",
        _ => false,
    })
}

/// The text of a doc's YAML block, if it has one, the body after it, and the
/// number of lines before the body.
pub(crate) fn frontmatter_block(raw: &str) -> (Option<&str>, &str, usize) {
    let normalized = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let Some(rest) = normalized
        .strip_prefix("---\n")
        .or_else(|| normalized.strip_prefix("---\r\n"))
    else {
        return (None, normalized, 0);
    };

    let mut pos = 0usize;
    let mut yaml_lines = 0usize;
    while pos <= rest.len() {
        let remaining = &rest[pos..];
        let (line, next_pos) = match remaining.find('\n') {
            Some(nl) => (&remaining[..nl], pos + nl + 1),
            None => (remaining, rest.len() + 1),
        };
        let line_no_cr = line.strip_suffix('\r').unwrap_or(line);
        if line_no_cr == "---" {
            let yaml_str = &rest[..pos];
            let body = if next_pos <= rest.len() {
                &rest[next_pos..]
            } else {
                ""
            };
            return (Some(yaml_str), body, 1 + yaml_lines + 1);
        }
        yaml_lines += 1;
        pos = next_pos;
    }

    (None, normalized, 0)
}

/// Infers a doc kind from the names of the directories that contain the file.
/// Only whole directory names count, so `docs/quadrant-notes.md` is not an ADR.
fn infer_kind_from_path(rel_path: &Path) -> DocKind {
    let dirs = rel_path.parent().into_iter().flat_map(Path::components);
    for dir in dirs {
        let kind = match dir.as_os_str().to_string_lossy().to_lowercase().as_str() {
            "invariant" | "invariants" => DocKind::Invariant,
            "contract" | "contracts" => DocKind::Contract,
            "adr" | "adrs" | "decisions" => DocKind::Adr,
            "spec" | "specs" | "rfc" | "rfcs" => DocKind::Spec,
            "runbook" | "runbooks" => DocKind::Runbook,
            "scratch" => DocKind::Scratch,
            _ => continue,
        };
        return kind;
    }
    DocKind::Doc
}

/// Parses a Markdown fence opening/closing marker (` ``` ` or `~~~`, 3+ chars) at the start of `trimmed`.
pub(crate) fn fence_marker(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first as u8).count();
    (count >= 3).then_some((first, count))
}

/// Updates fenced code block state for `trimmed`, returning `true` if `trimmed` is inside or delimits a fence.
pub(crate) fn step_fence(open_fence: &mut Option<(char, usize)>, trimmed: &str) -> bool {
    if let Some((fence_ch, fence_len)) = *open_fence {
        if let Some((ch, len)) = fence_marker(trimmed) {
            if ch == fence_ch && len >= fence_len && trimmed[len..].trim().is_empty() {
                *open_fence = None;
            }
        }
        return true;
    }

    if let Some((ch, len)) = fence_marker(trimmed) {
        if !(ch == '`' && trimmed[len..].contains('`')) {
            *open_fence = Some((ch, len));
            return true;
        }
    }

    false
}

/// Returns the ATX heading level (`1..=6`) for a trimmed line starting with `# `..`###### `.
pub(crate) fn heading_level(trimmed: &str) -> Option<usize> {
    let level = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&level) && trimmed.as_bytes().get(level) == Some(&b' ') {
        Some(level)
    } else {
        None
    }
}

/// A heading of a doc body: an ATX heading from `#` to `######` on a line
/// that CommonMark reads as a heading, so a `#` line in a fenced code block
/// isn't one, and neither is a setext heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// The file line, counted from the top of the file as anchor lines are.
    pub line: usize,
    pub level: usize,
    /// The heading line, trimmed, as an anchor's `section` holds it.
    pub text: String,
}

/// The headings of a doc body and the lines that each one's section spans.
/// The PR report's section text and the slices of `ply context` both read
/// sections from here, so they agree on what a section is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocOutline {
    pub headings: Vec<Heading>,
    /// The file line of the body's first line.
    pub first_line: usize,
    /// The file line of the body's last line.
    pub last_line: usize,
}

impl DocOutline {
    /// The outline of `body`, whose first line is file line `line_offset + 1`.
    pub fn of(body: &str, line_offset: usize) -> Self {
        let lines: Vec<&str> = body.lines().collect();
        let headings = heading_lines(body, &Layout::of(body).headings)
            .into_iter()
            .map(|(idx, level)| Heading {
                line: line_offset + idx + 1,
                level,
                text: lines[idx].trim().to_string(),
            })
            .collect();
        Self {
            headings,
            first_line: line_offset + 1,
            last_line: line_offset + lines.len(),
        }
    }

    /// The last line of the section that heading `i` starts: the line before
    /// the next heading of the same or a higher level, or the body's last
    /// line. A section holds its subsections.
    pub fn section_end(&self, i: usize) -> usize {
        let level = self.headings[i].level;
        self.headings[i + 1..]
            .iter()
            .find(|h| h.level <= level)
            .map_or(self.last_line, |h| h.line - 1)
    }
}

/// The 0-based index and level of each line of `body` that is a heading,
/// given where CommonMark starts each heading.
fn heading_lines(body: &str, starts: &[usize]) -> Vec<(usize, usize)> {
    let mut starts = starts.iter().peekable();
    let mut found = Vec::new();
    let mut line_end = 0;
    for (idx, line) in body.lines().enumerate() {
        line_end += body[line_end..]
            .find('\n')
            .map_or(body.len() - line_end, |i| i + 1);
        let mut heading_here = false;
        while starts.next_if(|&&start| start < line_end).is_some() {
            heading_here = true;
        }
        if let Some(level) = heading_level(line.trim()).filter(|_| heading_here) {
            found.push((idx, level));
        }
    }
    found
}

fn scan_markdown_body(
    body: &str,
    line_offset: usize,
    preset: Option<Preset>,
    authority: Authority,
) -> (Option<String>, Vec<Anchor>, Vec<GraphQueryBlock>) {
    let mut title = None;
    let mut current_section: Option<String> = None;
    let mut anchors = Vec::new();
    let mut query_blocks = Vec::new();

    let mut open_fence: Option<(char, usize)> = None;
    let mut in_graph_fence = false;
    let mut graph_buf = String::new();
    let mut graph_start_line = 0;
    // Text that `ply render` writes produces no anchors.
    // Sorted and disjoint, so one cursor walks them with the lines.
    let mut generated = crate::render::generated_line_ranges(body)
        .into_iter()
        .peekable();
    let layout = Layout::of(body);
    let mut spans = spans_in(body, &layout.literal, preset, authority)
        .into_iter()
        .peekable();
    let mut headings = heading_lines(body, &layout.headings).into_iter().peekable();
    let mut line_spans = Vec::new();
    let mut line_end = 0;

    for (idx, line) in body.lines().enumerate() {
        let line_no = line_offset + idx + 1;
        let trimmed = line.trim();
        line_end += body[line_end..]
            .find('\n')
            .map_or(body.len() - line_end, |i| i + 1);
        line_spans.clear();
        while let Some(span) = spans.next_if(|s| s.start < line_end) {
            line_spans.push(span);
        }
        // CommonMark decides which lines are headings, as it decides which
        // text holds anchors, so a `# ` line in code is not one.
        let heading = headings
            .next_if(|&(at, _)| at == idx)
            .map(|(_, level)| level);

        let was_in_fence = open_fence.is_some();
        if step_fence(&mut open_fence, trimmed) {
            if !was_in_fence {
                if trimmed == "```ply-graph" {
                    in_graph_fence = true;
                    graph_buf.clear();
                    graph_start_line = line_no;
                }
            } else if open_fence.is_none() {
                if in_graph_fence {
                    query_blocks.push(GraphQueryBlock {
                        query: graph_buf.trim().to_string(),
                        line: graph_start_line,
                    });
                    in_graph_fence = false;
                }
            } else if in_graph_fence {
                graph_buf.push_str(line);
                graph_buf.push('\n');
            }
        }
        if let Some(level) = heading {
            if level == 1 && title.is_none() {
                title = Some(trimmed[1..].trim().to_string());
            }
            current_section = Some(trimmed.to_string());
        }

        while generated.next_if(|r| r.end <= idx).is_some() {}
        if generated.peek().is_some_and(|r| r.contains(&idx)) {
            continue;
        }
        // CommonMark, not the fence reading above, decides what is code, so
        // an anchor on a line that this loop reads as fenced still counts
        // when CommonMark reads it as text, as after an indented fence.
        for span in &line_spans {
            if let Some(anchor) =
                parse_anchor_token(span_text(body, span), line_no, current_section.clone())
            {
                anchors.push(anchor);
            }
        }
    }

    (title, anchors, query_blocks)
}

/// The Markdown extensions that Ply reads. `ply check` and `ply ui` parse a
/// doc with the same options, so they agree on what is code.
pub const MARKDOWN_OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_FOOTNOTES);

/// The byte ranges of the anchors in `body`, in order, each from its `[[` to
/// its `]]`. A doc's anchors and the anchors that `ply ui` marks both come
/// from here.
///
/// An anchor is a `[[` and the first `]]` after it on the same line, as
/// CommonMark reads them:
///
/// - Text in a code span, a code block, raw HTML, a link destination, a link
///   reference definition, or an autolink is shown as written or not shown,
///   so no part of an anchor may be in one.
/// - A backslash before the `[[` makes the bracket text, so `\[[x]]` is not
///   an anchor.
/// - A `[[` with another `[[` between it and its `]]` is text, so in
///   `[[1, 2], [[sym:a]]` the anchor is `[[sym:a]]`. Brackets that touch the
///   opening pair belong to the target, as in `[[[x]y]]`.
/// - The text between the brackets must be an anchor token: see
///   [`parse_anchor_token`].
/// - In a doc that the Kiro preset reads, `#[[file:x]]` and `#[[folder:x]]`
///   are Kiro's references. Kiro gives the agent the file's text as it is, so
///   there is nothing for the doc to drift from, and Kiro resolves the path.
///   In a binding doc, `#[[file:x]]` is an anchor: the doc is a rule, and a
///   change to the file can break it.
///
/// `preset` and `authority` are those of the [`Document`] that holds `body`.
pub fn anchor_spans(body: &str, preset: Option<Preset>, authority: Authority) -> Vec<Range<usize>> {
    spans_in(body, &Layout::of(body).literal, preset, authority)
}

/// True when the brackets in `span` are a reference that only Kiro reads.
fn is_kiro_reference(body: &str, span: &Range<usize>, authority: Authority) -> bool {
    let text = span_text(body, span);
    body[..span.start].ends_with('#')
        && (text.starts_with("folder:")
            || (text.starts_with("file:") && authority != Authority::Binding))
}

/// The anchor spans of `body`, given its literal ranges.
fn spans_in(
    body: &str,
    literal: &[Range<usize>],
    preset: Option<Preset>,
    authority: Authority,
) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut line_start = 0;
    for line in body.split_inclusive('\n') {
        let mut from = 0;
        // The first `]]` after the last `[[` looked at. A later `[[` before
        // it closes there too, so each byte is searched once.
        let mut close: Option<usize> = None;
        while let Some(found) = line[from..].find("[[") {
            let open = from + found;
            let at = line_start + open;
            if let Some(code) = covering(literal, at) {
                // Every `[[` up to the end of this code is code too.
                from = (code.end - line_start).clamp(open + 1, line.len());
                continue;
            }
            if escaped(line, open) {
                from = open + 1;
                continue;
            }
            let end = match close.filter(|&c| c >= open + 2) {
                Some(c) => c + 2,
                None => match line[open + 2..].find("]]") {
                    Some(c) => {
                        close = Some(open + 2 + c);
                        open + 2 + c + 2
                    }
                    None => break,
                },
            };
            if let Some(next) = line[open + 2..end - 2].find("[[") {
                from = open + 2 + next;
                continue;
            }
            let span = at..line_start + end;
            from = end;
            if overlaps(literal, &span) {
                continue;
            }
            if preset == Some(Preset::Kiro) && is_kiro_reference(body, &span, authority) {
                continue;
            }
            if parse_anchor_token(span_text(body, &span), 0, None).is_some() {
                spans.push(span);
            }
        }
        line_start += line.len();
    }
    spans
}

/// The text between the brackets of an anchor span.
fn span_text<'a>(body: &'a str, span: &Range<usize>) -> &'a str {
    body[span.start + 2..span.end - 2].trim()
}

/// What the line scanner reads from CommonMark's reading of a doc body.
struct Layout {
    /// Sorted, disjoint byte ranges that Markdown shows as written or not at
    /// all: code spans, code blocks, raw HTML, autolinks, link reference
    /// definitions, and the part of a link or image after its label.
    literal: Vec<Range<usize>>,
    /// The byte where each heading starts, in order.
    headings: Vec<usize>,
}

impl Layout {
    fn of(body: &str) -> Self {
        let parser = Parser::new_ext(body, MARKDOWN_OPTIONS);
        // A repeated label's later definitions are not listed, so brackets
        // in them still read as anchors.
        let mut ranges: Vec<Range<usize>> = parser
            .reference_definitions()
            .iter()
            .map(|(_, def)| def.span.clone())
            .collect();
        let mut headings = Vec::new();
        // For each open link or image: where its label's text ends so far.
        let mut links: Vec<usize> = Vec::new();
        for (event, range) in parser.into_offset_iter() {
            match &event {
                // An autolink's text is its destination.
                Event::Start(Tag::Link {
                    link_type: LinkType::Autolink,
                    ..
                }) => ranges.push(range.clone()),
                Event::Start(Tag::Heading { .. }) => headings.push(range.start),
                _ => {}
            }
            match &event {
                Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                    if let Some(label_end) = links.last_mut() {
                        *label_end = (*label_end).max(range.end);
                    }
                    links.push(range.start + 1);
                    continue;
                }
                Event::End(TagEnd::Link | TagEnd::Image) => {
                    // The `]` that closes the label is the label's, as the
                    // last bracket of `[[file:a.rs]](a.rs)` is the anchor's.
                    let label_end = links.pop().unwrap_or(range.start);
                    let after_label = body[label_end.min(range.end)..range.end]
                        .find(']')
                        .map_or(label_end, |i| label_end + i + 1);
                    ranges.push(after_label.min(range.end)..range.end);
                    continue;
                }
                _ => {}
            }
            if let Some(label_end) = links.last_mut() {
                *label_end = (*label_end).max(range.end);
            }
            match event {
                Event::Start(Tag::CodeBlock(_))
                | Event::Code(_)
                | Event::Html(_)
                | Event::InlineHtml(_) => ranges.push(range),
                _ => {}
            }
        }
        Self {
            literal: merged(ranges),
            headings,
        }
    }
}

/// `ranges` sorted, with overlapping ranges joined and empty ones dropped.
fn merged(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|r| !r.is_empty());
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// The range of `ranges` that holds byte `at`, if any.
fn covering(ranges: &[Range<usize>], at: usize) -> Option<&Range<usize>> {
    let after = ranges.partition_point(|r| r.start <= at);
    ranges[..after].last().filter(|r| r.end > at)
}

/// True when `span` shares a byte with one of `ranges`.
fn overlaps(ranges: &[Range<usize>], span: &Range<usize>) -> bool {
    let after = ranges.partition_point(|r| r.start < span.end);
    ranges[..after].last().is_some_and(|r| r.end > span.start)
}

/// True when an odd number of backslashes directly precedes byte `at`.
fn escaped(line: &str, at: usize) -> bool {
    line.as_bytes()[..at]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count()
        % 2
        == 1
}

pub fn parse_anchor_token(raw: &str, line: usize, section: Option<String>) -> Option<Anchor> {
    if raw.is_empty() {
        return None;
    }
    let (kind, target) = if let Some(rest) = raw.strip_prefix("sym:") {
        (AnchorKind::Sym, rest.trim())
    } else if let Some(rest) = raw.strip_prefix("file:") {
        (AnchorKind::File, rest.trim())
    } else if let Some(rest) = raw.strip_prefix("route:") {
        (AnchorKind::Route, rest.trim())
    } else if let Some(rest) = raw.strip_prefix("proto:") {
        (AnchorKind::Proto, rest.trim())
    } else if let Some(rest) = raw.strip_prefix("table:") {
        (AnchorKind::Table, rest.trim())
    } else if let Some(rest) = raw.strip_prefix("test:") {
        (AnchorKind::Test, rest.trim())
    } else if let Some(rest) = raw.strip_prefix("ext:") {
        (AnchorKind::Ext, rest.trim())
    } else {
        (AnchorKind::Doc, raw.trim())
    };

    if target.is_empty() {
        return None;
    }
    // Brackets in prose, such as the matrix `[[32, 2]]`, aren't a doc link.
    // The cost: a doc whose ID holds a comma can't be linked.
    if kind == AnchorKind::Doc && target.contains(',') {
        return None;
    }

    Some(Anchor {
        kind,
        target: target.to_string(),
        raw: raw.to_string(),
        line,
        section,
    })
}

pub fn sha256_short(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hex::encode(hasher.finalize());
    digest[..12].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deep flow nesting makes YAML parsing quadratic, so 64,000 unclosed `[`
    /// took seconds. The count is checked before the YAML parser runs.
    #[test]
    fn frontmatter_with_too_many_brackets_is_rejected_before_yaml_parsing() {
        let over = format!("---\nid: \"{}\"\n---\n", "[".repeat(MAX_FLOW_OPENERS + 1));
        let err = parse_document_str(Path::new("docs/x.md"), &over).expect_err("over the cap");
        assert!(
            format!("{err:#}").contains("Ply reads at most 1024"),
            "{err:#}"
        );

        // At the cap, a quoted string of brackets is still ordinary YAML.
        let at = format!("---\nid: \"{}\"\n---\n", "[".repeat(MAX_FLOW_OPENERS));
        let doc = parse_document_str(Path::new("docs/x.md"), &at).expect("at the cap");
        assert_eq!(doc.id.len(), MAX_FLOW_OPENERS);
    }

    #[test]
    fn parses_frontmatter_and_anchors() {
        let md = r#"---
id: inv/idempotent-writes
kind: invariant
status: active
authority: binding
export: true
version: "2.4.0"
---

# Idempotent Writes

Bound to [[sym:BillingService::charge]] and [[ext:checkout::spec/retries]].

```ply-graph
callers(sym:BillingService::charge, depth=2)
```
"#;
        let doc = parse_document_str(Path::new("docs/invariants/idempotent.md"), md).unwrap();
        assert_eq!(doc.id, "inv/idempotent-writes");
        assert_eq!(doc.kind, DocKind::Invariant);
        assert_eq!(doc.anchors.len(), 2);
        assert_eq!(doc.anchors[0].kind, AnchorKind::Sym);
        assert_eq!(doc.anchors[0].target, "BillingService::charge");
        assert_eq!(doc.anchors[1].kind, AnchorKind::Ext);
        assert_eq!(doc.query_blocks.len(), 1);
    }

    /// A repository has many docs, and a YAML mistake stops every command.
    /// The error said only "at line 2", counted from the first line of
    /// YAML, so the author had to find the file and then the line.
    #[test]
    fn a_frontmatter_error_names_the_file_and_its_line() {
        let raw = "---\nid: a\nkind: [spec\n---\n# A\n";
        let err = format!(
            "{:#}",
            parse_document_str(Path::new("docs/a.md"), raw).unwrap_err()
        );
        assert!(err.contains("docs/a.md"), "{err}");
        assert!(err.contains("line 3 column"), "{err}");
    }

    /// Guarantee 2 of `inv/zero-ceremony`: plain Markdown with no frontmatter
    /// and no anchors is a valid doc.
    #[test]
    fn plain_markdown_without_frontmatter_parses() {
        let doc =
            parse_document_str(Path::new("docs/guide.md"), "# Guide\n\nSome *text*.\n").unwrap();
        assert_eq!(doc.id, "docs/guide");
        assert_eq!(doc.title, "Guide");
        assert_eq!(doc.kind, DocKind::Doc);
        assert!(doc.anchors.is_empty());
    }

    /// Guarantee 2 of `inv/zero-ceremony`, through the function that the doc
    /// anchors: the test above parses a string, so it never reads a file or
    /// turns an absolute path into the doc's repository-relative ID.
    #[test]
    fn plain_markdown_file_without_frontmatter_parses() {
        let root = std::env::temp_dir().join(format!("ply-plain-file-{}", std::process::id()));
        let path = root.join("docs/guide.md");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(&path, "# Guide\n\nSome *text*.\n").unwrap();
        let parsed = parse_document(&root, &path);
        std::fs::remove_dir_all(&root).unwrap();

        let doc = parsed.expect("plain Markdown is a valid doc");
        assert_eq!(doc.id, "docs/guide");
        assert_eq!(doc.path, Path::new("docs/guide.md"));
        assert_eq!(doc.title, "Guide");
        assert_eq!(doc.kind, DocKind::Doc);
        assert!(doc.anchors.is_empty());
    }

    /// Substring matching once made `docs/quadrant-notes.md` an ADR. Kind
    /// inference uses whole directory names only.
    #[test]
    fn kind_inference_uses_directory_names_not_substrings() {
        let kind = |p: &str| parse_document_str(Path::new(p), "# T\n").unwrap().kind;
        assert_eq!(kind("docs/quadrant-notes.md"), DocKind::Doc);
        assert_eq!(kind("docs/contractors.md"), DocKind::Doc);
        assert_eq!(kind("docs/adrs/001-x.md"), DocKind::Adr);
        assert_eq!(kind("docs/specs/x.md"), DocKind::Spec);
    }

    /// A doc binds agents only when a human declared it binding. A file that is
    /// dropped into `docs/invariants/` without frontmatter stays advisory.
    #[test]
    fn binding_authority_is_declared_never_inferred() {
        let inferred = parse_document_str(Path::new("docs/invariants/x.md"), "# X\n").unwrap();
        assert_eq!(inferred.kind, DocKind::Invariant);
        assert_eq!(inferred.authority, Authority::Advisory);

        let declared = parse_document_str(
            Path::new("docs/invariants/x.md"),
            "---\nkind: invariant\n---\n# X\n",
        )
        .unwrap();
        assert_eq!(declared.authority, Authority::Binding);
    }

    #[test]
    fn empty_frontmatter_and_trailing_blank_lines_compute_exact_line_offsets() {
        let empty = "---\n---\n# Empty\n[[sym:foo]]\n";
        let doc = parse_document_str(Path::new("docs/empty.md"), empty).unwrap();
        assert_eq!(doc.body_line_offset, 2);
        assert_eq!(doc.anchors.len(), 1);
        assert_eq!(doc.anchors[0].line, 4);

        let trailing_blank = "---\nid: x\n\n---\n# Blank\n[[sym:bar]]\n";
        let doc2 = parse_document_str(Path::new("docs/blank.md"), trailing_blank).unwrap();
        assert_eq!(doc2.id, "x");
        assert_eq!(doc2.body_line_offset, 4);
        assert_eq!(doc2.anchors[0].line, 6);
    }

    #[test]
    fn four_dashes_or_suffixed_dashes_do_not_close_frontmatter() {
        let with_hr = "---\nid: x\n----\n---foo\n---\n# Title\n[[sym:foo]]\n";
        let doc = parse_document_str(Path::new("docs/hr.md"), with_hr);
        // Because `----` and `---foo` do not close the frontmatter early, YAML fails
        // on invalid syntax rather than silently truncating at `----`.
        assert!(doc.is_err());

        let valid_yaml_comment_or_unclosed = "---\n----\n# Title\n[[sym:foo]]\n";
        let doc2 = parse_document_str(
            Path::new("docs/unclosed.md"),
            valid_yaml_comment_or_unclosed,
        )
        .unwrap();
        assert_eq!(doc2.body_line_offset, 0);
        assert_eq!(doc2.anchors[0].line, 4);
    }

    #[test]
    fn inline_code_spans_follow_commonmark_backtick_run_matching() {
        let md = concat!(
            "# Inline\n\n",
            "Ignore `` `[[sym:decoy_nested]]` `` and `[[sym:decoy_single]]`.\n",
            "Unmatched ` keep [[sym:real_after_unmatched]].\n",
        );
        let doc = parse_document_str(Path::new("docs/inline.md"), md).unwrap();
        let targets: Vec<&str> = doc.anchors.iter().map(|a| a.target.as_str()).collect();
        assert_eq!(targets, vec!["real_after_unmatched"]);
    }

    /// Text that Markdown shows as written is an example, not a claim about
    /// the code. Ply reads a doc as CommonMark does, so the indented code block,
    /// the code span across lines, and the fence in a block quote that the old
    /// line scanner read as text are code, and an indented ```` ``` ````, which
    /// it read as opening a fence, is text.
    #[test]
    fn anchors_are_read_where_commonmark_reads_text() {
        let cases: &[(&str, &[&str])] = &[
            (
                "Code:\n\n    [[sym:in_indented_code]]\n\nafter [[sym:a]]\n",
                &["a@5"],
            ),
            (
                "A span `across\n[[sym:in_span]] lines` and [[sym:a]]\n",
                &["a@2"],
            ),
            (
                "> ```\n> [[sym:in_quoted_fence]]\n> ```\n\n[[sym:a]]\n",
                &["a@5"],
            ),
            ("- item\n\n  ```\n  [[sym:in_list_fence]]\n  ```\n", &[]),
            ("    ```\n[[sym:a]]\n", &["a@2"]),
            (
                "<div>\n[[sym:in_html_block]]\n</div>\n\n[[sym:a]]\n",
                &["a@5"],
            ),
            (
                "<b title=\"[[sym:in_attribute]]\">x</b> <!-- [[sym:in_comment]] --> [[sym:a]]\n",
                &["a@1"],
            ),
            ("[label]([[sym:in_destination]]) and [[sym:a]]\n", &["a@1"]),
            ("[see [[sym:a]]](https://example.com)\n", &["a@1"]),
            ("| x |\n|---|\n| [[sym:a]] |\n", &["a@3"]),
            ("[[sym:x `y` z]] [[sym:a]]\n", &["a@1"]),
            // A bracket that isn't an anchor doesn't hide the anchor after it.
            (
                "The matrix [[1, 2], [3, 4] is solved by [[sym:solve]].\n",
                &["solve@1"],
            ),
            ("[[foo `x` [[sym:a]]\n", &["a@1"]),
            // A link's label is text, its closing bracket included, so an
            // anchor can be a link.
            (
                "See [[file:src/x.rs]](src/x.rs) and [[sym:b]]\n",
                &["src/x.rs@1", "b@1"],
            ),
            ("[[sym:a]][ref]\n\n[ref]: https://example.com\n", &["a@1"]),
            // A defined label makes `[sym:b]` a link, whose label holds all of it.
            ("[[sym:b]]\n\n[sym:b]: https://example.com\n", &["b@1"]),
            // A link reference definition isn't shown, and an autolink's text
            // is its destination.
            (
                "[ref]: [[sym:in_ref_def]]\n\n[[sym:a]] [x][ref]\n",
                &["a@3"],
            ),
            (
                "<https://example.com/[[sym:in_autolink]]> [[sym:a]]\n",
                &["a@1"],
            ),
            // CommonMark reads emphasis in a dunder name. It is still one anchor.
            ("[[sym:Foo::__init__]]\n", &["Foo::__init__@1"]),
        ];
        for (md, want) in cases {
            let doc = parse_document_str(Path::new("docs/x.md"), md).unwrap();
            let got: Vec<String> = doc
                .anchors
                .iter()
                .map(|a| format!("{}@{}", a.target, a.line))
                .collect();
            assert_eq!(&got, want, "{md:?}");
        }
    }

    /// A heading is a heading where CommonMark reads one, as an anchor is an
    /// anchor where CommonMark reads text: after an indented
    /// ```` ``` ````, which is text, and not in an indented code block.
    #[test]
    fn headings_are_read_where_commonmark_reads_them() {
        let doc = parse_document_str(
            Path::new("docs/x.md"),
            "- item\n\n      ```\n# Second\n[[sym:b]]\n\n    # code\n\n[[sym:c]]\n",
        )
        .unwrap();
        assert_eq!(doc.title, "Second");
        let sections: Vec<(&str, Option<&str>)> = doc
            .anchors
            .iter()
            .map(|a| (a.target.as_str(), a.section.as_deref()))
            .collect();
        assert_eq!(sections, [("b", Some("# Second")), ("c", Some("# Second"))]);
    }

    /// A backslash makes a bracket text, as everywhere in Markdown, so a writer
    /// can show `[[...]]` without making an anchor.
    #[test]
    fn a_backslash_before_the_brackets_makes_them_text() {
        let doc = parse_document_str(
            Path::new("docs/x.md"),
            "\\[[sym:escaped]] [\\[sym:escaped_inner]] \\\\[[sym:a]] \\[[[sym:b]]\n",
        )
        .unwrap();
        let targets: Vec<&str> = doc.anchors.iter().map(|a| a.target.as_str()).collect();
        assert_eq!(targets, ["a", "b"]);
    }

    /// Matrices and code parameters, such as `[[32, 2]]`, made one repository
    /// fail `ply check` with 25 broken doc links. Text with a comma isn't a doc
    /// link. An anchor with a kind keeps its comma, so `ply check` reports it.
    #[test]
    fn brackets_with_a_comma_are_prose_not_a_doc_link() {
        let doc = parse_document_str(
            Path::new("docs/x.md"),
            "[[32, 2]] and [[0, f_z, -f_y], [f_z, 0, -f_x]] cite [[adr/001]] and [[sym:f(a, b)]]\n",
        )
        .unwrap();
        let got: Vec<(AnchorKind, &str)> = doc
            .anchors
            .iter()
            .map(|a| (a.kind.clone(), a.target.as_str()))
            .collect();
        assert_eq!(
            got,
            [(AnchorKind::Doc, "adr/001"), (AnchorKind::Sym, "f(a, b)")]
        );
        assert!(parse_anchor_token("32, 2", 1, None).is_none());
    }

    #[test]
    fn fences_and_headings_track_length_tildes_and_levels_1_to_6() {
        let md = concat!(
            "#### Level Four\n\n",
            "````markdown\n",
            "```rust\n",
            "[[sym:decoy_in_4tick]]\n",
            "```\n",
            "````not_closing\n",
            "[[sym:still_in_4tick]]\n",
            "````\n\n",
            "~~~sh\n",
            "[[sym:decoy_in_tilde]]\n",
            "~~~\n\n",
            "###### Level Six\n",
            "[[sym:real_in_h6]]\n",
        );
        let doc = parse_document_str(Path::new("docs/fences.md"), md).unwrap();
        assert_eq!(doc.anchors.len(), 1);
        assert_eq!(doc.anchors[0].target, "real_in_h6");
        assert_eq!(doc.anchors[0].section.as_deref(), Some("###### Level Six"));
    }

    fn doc_with_status(yaml: &str) -> Document {
        // A scalar that isn't a string must not hide the status.
        let raw = format!("---\nversion: 1.0\nstatus: {yaml}\ndate: 2026-01-02\n---\n# T\n");
        let doc = parse_document_str(Path::new("docs/decisions/1.md"), &raw).unwrap();
        assert_eq!(doc.version.as_deref(), Some("1.0"));
        doc
    }

    /// The name of a status is one in any case. MADR's template and the texts
    /// that teams add to it say which status they mean.
    #[test]
    fn a_status_from_another_convention_is_read_when_its_meaning_is_clear() {
        use DocStatus::{Accepted, Active, Deprecated, Proposed, Rejected, Superseded};
        for (yaml, status) in [
            ("accepted", Accepted),
            ("Accepted", Accepted),
            ("\" PROPOSED \"", Proposed),
            ("rejected", Rejected),
        ] {
            let doc = doc_with_status(yaml);
            assert_eq!((doc.status, doc.declared_status), (status, None), "{yaml}");
        }
        for (words, status) in [
            ("superseded by ADR-0123", Superseded),
            (
                "superseded by [ADR-0005](0005-use-active-record.md)",
                Superseded,
            ),
            ("superseded by 0005-use-postgres.md", Superseded),
            ("superseded by ADR-1 and RFC-2 on 2026-01-02", Superseded),
            ("Deprecated, superseded by ADR-9", Deprecated),
            ("deprecated since 2026-01-02", Deprecated),
            ("accepted; supersedes ADR-0045", Accepted),
            (
                "accepted, replaces [ADR-4](0004-partial-reads.md)",
                Accepted,
            ),
            ("Accepted (2026-01-02)", Accepted),
            ("active since 1/2026", Active),
            ("Proposed by the storage team", Proposed),
        ] {
            let doc = doc_with_status(&format!("\"{words}\""));
            assert_eq!(doc.status, status, "{words}");
            assert_eq!(doc.declared_status.as_deref(), Some(words));
        }
    }

    /// Agents follow a doc that looks in force. When the author's text puts
    /// that in doubt, Ply must say that it doesn't know. A doc that is retired
    /// only in part isn't retired, or its live half would leave agent context.
    #[test]
    fn a_status_in_doubt_is_never_read_as_in_force_or_as_retired() {
        for words in [
            "accepted, then superseded by ADR-7",
            "accepted, replaced by ADR-7",
            "accepted, ADR-7 supersedes this",
            "accepted (withdrawn)",
            "accepted in part",
            "accepted?",
            "~~accepted~~",
            "approved pending security review",
            "accepted; supersedes ADR-4, withdrawn",
            "active until May",
            "active until 2027",
            "active 2019-2021",
            "implemented (3/7)",
            "implemented 2026-01-02 (3/7)",
            "verified 999/1024",
            "superseded 2/3",
            "not accepted",
            "partially superseded by ADR-0084",
            "superseded in part by ADR-0084",
            "superseded, except for retries",
            "superseded by ADR-7 for retries only",
            "deprecated for new services; still applies to billing",
            "Superseded (not yet)",
            "deprecated?",
            "rejected, but later revived",
            "rejected, accepted",
            "deprecated, then accepted again",
            "on hold",
            // Nobody can claim the value that stands for "Ply can't tell".
            "unknown",
            "",
        ] {
            let doc = doc_with_status(&format!("\"{words}\""));
            assert_eq!(doc.status, DocStatus::Unknown, "{words}");
            assert_eq!(doc.declared_status.as_deref(), Some(words));
        }
        // Nor can a value of another type stop every command.
        for (yaml, words) in [
            ("true", "true"),
            ("[accepted]", "- accepted"),
            ("{is: accepted}", "is: accepted"),
        ] {
            let doc = doc_with_status(yaml);
            assert_eq!(doc.status, DocStatus::Unknown, "{yaml}");
            assert_eq!(doc.declared_status.as_deref(), Some(words));
        }
        assert!(!DocStatus::Unknown.is_current() && !DocStatus::Unknown.is_inactive());
        assert!(DocStatus::Rejected.is_inactive() && !DocStatus::Rejected.is_current());
    }

    /// A guess about a binding doc's status could retire the rule, or keep a
    /// retired one. The name of a status in another case is not a guess.
    #[test]
    fn a_binding_doc_needs_the_name_of_a_status() {
        let parse = |yaml: &str| {
            parse_document_str(Path::new("docs/r.md"), &format!("---\n{yaml}\n---\n# R\n"))
        };
        for binding in ["kind: invariant", "kind: contract", "authority: binding"] {
            for status in ["superseded by ADR-1", "on hold", "active until May"] {
                let err = parse(&format!("{binding}\nstatus: {status}")).unwrap_err();
                let err = format!("{err:#}");
                assert!(err.contains("docs/r.md") && err.contains(status), "{err}");
            }
            let doc = parse(&format!("{binding}\nstatus: Active")).unwrap();
            assert!(doc.is_binding() && doc.status == DocStatus::Active);
        }
    }

    /// The words go to a terminal and into agent context, so they stay on one
    /// line and can't grow without a limit.
    #[test]
    fn the_authors_words_stay_on_one_short_line() {
        let long = format!("\"on\\nhold\\e[31m\\u202E {}\"", "x".repeat(500));
        let raw = format!("---\nstatus: {long}\n---\n# T\n");
        let doc = parse_document_str(Path::new("docs/a.md"), &raw).unwrap();
        let words = doc.declared_status.unwrap();
        assert!(words.starts_with("on hold [31m\u{FFFD} xx") && words.ends_with('…'));
        assert_eq!(words.chars().count(), 81);
    }
}
