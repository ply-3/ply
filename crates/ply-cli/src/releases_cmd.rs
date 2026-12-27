//! `ply releases`: the running log of a repository's versions.
//!
//! `ply_core::releases` reads the changelog and joins it to the history. This
//! file asks git for the history and prints the log. It writes nothing and
//! needs no network, so a tag that another clone pushed shows after a fetch.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{anyhow, bail, Context, Result};
use clap::Args;
use ply_core::releases::{
    compare_versions, is_same_version, is_version, release_log, ChangeKind, Commit, Edit, Entry,
    History, HistoryState, Release, ReleaseLog, ReleaseState, Tag, CHANGELOG_NAMES,
};
use ply_core::{Authority, KnowledgeGraph, PlyConfig};
use ply_ui::render::{render_markdown, RenderContext};

use super::overview::display;
use super::{git_command, is_shallow_repository};

/// How many releases the list shows. A version or `--since` shows any other.
const LISTED: usize = 10;

#[derive(Args)]
pub(super) struct ReleasesCommand {
    /// Show one release in full: a version, or `unreleased`.
    #[arg(value_name = "VERSION")]
    version: Option<String>,
    /// Show every release after this version, such as the one that you run.
    #[arg(long, value_name = "VERSION", conflicts_with = "version")]
    since: Option<String>,
    /// Print only the release's notes, as Markdown. Fails if it has none.
    #[arg(long, requires = "version", conflicts_with_all = ["json", "since"])]
    notes: bool,
    /// The changelog's path from the root, if it isn't in one of the usual places.
    #[arg(long, value_name = "PATH")]
    file: Option<String>,
    /// Emit machine-readable JSON.
    #[arg(long)]
    json: bool,
    /// Add each entry to the JSON as HTML that is safe to put in a page.
    #[arg(long, requires = "json")]
    html: bool,
}

pub(super) fn cmd_releases(root: &Path, args: ReleasesCommand) -> Result<ExitCode> {
    let changelog = read_changelog(root, args.file.as_deref())?;
    let path = changelog.as_ref().map(|(path, _)| path.as_str());
    let history = read_history(root, path)?;
    let named = changelog
        .as_ref()
        .map(|(path, text)| (path.as_str(), text.as_str()));
    let mut log = release_log(named, &history);

    let whole = args.version.is_none() && args.since.is_none();
    if let Some(version) = &args.version {
        pick(&mut log, version)?;
    }
    if let Some(since) = &args.since {
        let since = bare(since);
        if !is_version(since) {
            bail!("`{}` isn't a version such as 1.2.0", display(since));
        }
        log.releases.retain(|release| {
            (release.version.as_deref())
                .is_some_and(|version| compare_versions(version, since).is_gt())
        });
    }

    if args.notes {
        for release in &log.releases {
            // A heading with nothing under it, or with an empty bullet, says
            // nothing.
            let described = release.entries.iter().any(Entry::has_words);
            let notes = release.notes.as_deref().filter(|_| described);
            match notes {
                Some(notes) => println!("{notes}"),
                None => bail!("{} has no entry in the changelog", release.name()),
            }
        }
    } else if args.json {
        if args.html {
            add_html(root, &mut log)?;
        }
        println!("{}", serde_json::to_string_pretty(&log)?);
    } else if whole {
        show_list(&log);
    } else {
        show_releases(&log, args.since.as_deref());
    }
    Ok(ExitCode::SUCCESS)
}

fn bare(version: &str) -> &str {
    version.strip_prefix(['v', 'V']).unwrap_or(version)
}

/// Keeps one release, or says which one is the newest.
fn pick(log: &mut ReleaseLog, version: &str) -> Result<()> {
    let wanted = bare(version);
    let newest = (log.releases.iter())
        .find_map(|release| release.version.clone())
        .map(|newest| format!(". The newest one is {newest}"));
    // The exact spelling first, because a changelog can have 1.2 and 1.2.0.
    let exact = |release: &Release| match &release.version {
        Some(version) => version == wanted,
        None => version.eq_ignore_ascii_case("unreleased"),
    };
    let close = |release: &Release| {
        is_version(wanted)
            && (release.version.as_deref()).is_some_and(|other| is_same_version(other, wanted))
    };
    let found =
        (log.releases.iter().position(exact)).or_else(|| log.releases.iter().position(close));
    log.releases = found
        .map(|at| log.releases.swap_remove(at))
        .into_iter()
        .collect();
    if log.releases.is_empty() {
        bail!(
            "no release `{}` in the changelog or the tags{}",
            display(version),
            newest.unwrap_or_default()
        );
    }
    Ok(())
}

/// The changelog's path from the root, and its text. The path is where a link
/// leads, because git keeps the file's history there. A link that leads out of
/// the repository isn't read, because the log can end up on a public page.
fn read_changelog(root: &Path, named: Option<&str>) -> Result<Option<(String, String)>> {
    let real_root = root.canonicalize()?;
    let found = match named {
        Some(path) => Some(path),
        // The directory listing says how the file spells its name, also where
        // the file system ignores case.
        None => (CHANGELOG_NAMES.iter().copied()).find(|name| is_spelled(root, name)),
    };
    let Some(path) = found else {
        return Ok(None);
    };
    let real = (root.join(path).canonicalize()).with_context(|| format!("can't open `{path}`"))?;
    let Ok(inside) = real.strip_prefix(&real_root) else {
        bail!("`{path}` is outside the repository");
    };
    let bytes = fs::read(&real).with_context(|| format!("can't read `{path}`"))?;
    let text = String::from_utf8(bytes).map_err(|_| anyhow!("`{path}` isn't UTF-8 text"))?;
    let text = text.trim_start_matches('\u{FEFF}').replace("\r\n", "\n");
    Ok(Some((inside.to_string_lossy().replace('\\', "/"), text)))
}

fn is_spelled(root: &Path, rel: &str) -> bool {
    let path = root.join(rel);
    let Some(dir) = path.parent() else {
        return false;
    };
    path.is_file()
        && fs::read_dir(dir).is_ok_and(|mut entries| {
            entries.any(|entry| {
                entry.is_ok_and(|e| Some(e.file_name().as_os_str()) == path.file_name())
            })
        })
}

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    // In a partial clone, git would fetch what it lacks. This command stays
    // offline and leaves out what it can't read.
    let mut command = git_command(root);
    let out = (command.env("GIT_NO_LAZY_FETCH", "1").args(args))
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

/// The commit, its date, and its message. Every field ends with a NUL, which
/// no message can hold.
const COMMIT: &str = "--format=%H%x00%cs%x00%s%x00%b";

fn commits(out: &[u8]) -> Vec<Commit> {
    let text = String::from_utf8_lossy(out);
    let fields: Vec<&str> = text.split('\0').collect();
    (fields.as_chunks::<4>().0.iter())
        .map(|f| Commit::new(f[0].to_string(), f[1].to_string(), f[2], f[3]))
        .collect()
}

fn read_history(root: &Path, changelog: Option<&str>) -> Result<History> {
    if git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_none() {
        return Ok(History::default());
    }
    let shallow = is_shallow_repository(root);
    let mut history = History {
        state: if shallow {
            HistoryState::Shallow
        } else {
            HistoryState::Complete
        },
        tags: read_tags(root).context("git couldn't list the tags")?,
        ..History::default()
    };
    // A shallow clone credits its oldest commit with every line before it.
    if shallow {
        return Ok(history);
    }
    history.branch = git(
        root,
        &["log", "-z", "--no-show-signature", "--first-parent", COMMIT],
    )
    .map(|out| commits(&out))
    .context("git couldn't read the history")?;
    if let Some(path) = changelog {
        history.changelog_edits = read_edits(root, path);
        if history.changelog_edits.is_none() {
            eprintln!("git couldn't read the changelog's history, so the log can't say which commit wrote an entry.");
        }
    } else {
        history.changelog_edits = Some(Vec::new());
    }
    Ok(history)
}

fn read_tags(root: &Path) -> Option<Vec<Tag>> {
    // `*objectname` is the commit behind an annotated tag.
    let format =
        "--format=%(refname:strip=2)%00%(*objectname)%00%(objectname)%00%(creatordate:short)";
    let out = git(root, &["for-each-ref", format, "refs/tags"])?;
    let tags = (String::from_utf8_lossy(&out).lines())
        .filter_map(|line| {
            let mut fields = line.split('\0');
            let (name, behind, own) = (fields.next()?, fields.next()?, fields.next()?);
            Some(Tag {
                name: name.to_string(),
                commit: if behind.is_empty() { own } else { behind }.to_string(),
                date: fields.next()?.to_string(),
            })
        })
        .collect();
    Some(tags)
}

/// How many times the changelog can have had another name.
const RENAMES: usize = 8;

/// What each commit on the branch did to the changelog, newest first, also
/// under the names that it had before.
fn read_edits(root: &Path, path: &str) -> Option<Vec<Edit>> {
    let mut edits: Vec<Edit> = Vec::new();
    let mut from = "HEAD".to_string();
    let mut path = path.to_string();
    for _ in 0..=RENAMES {
        let spec = format!(":(literal){path}");
        let mut patches = read_patches(root, &["log", "--first-parent", &from], &[&spec])?;
        // The newest commit that moved the file here from another name. Older
        // ones are about a file that had this name before.
        let moved = (patches.iter().enumerate())
            .filter(|(_, patch)| patch.creates)
            .find_map(|(at, patch)| {
                let parent = format!("{}^1", patch.edit.commit);
                let before = old_name(root, &parent, &patch.edit.commit, &path)?;
                Some((at, parent, before))
            });
        let Some((at, parent, before)) = moved else {
            edits.extend(patches.into_iter().map(|patch| patch.edit));
            break;
        };
        patches.truncate(at + 1);
        let commit = patches.pop()?.edit.commit;
        edits.extend(patches.into_iter().map(|patch| patch.edit));
        let old = format!(":(literal){before}");
        let command = ["log", "-1", "--first-parent", "-M", &commit];
        edits.push(read_patches(root, &command, &[&spec, &old])?.pop()?.edit);
        (from, path) = (parent, before);
    }
    Some(edits)
}

/// The name that `commit` moved to `path`, if it moved one there.
fn old_name(root: &Path, parent: &str, commit: &str, path: &str) -> Option<String> {
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "-M",
        "-O/dev/null",
        "--name-status",
        "--diff-filter=R",
        parent,
        commit,
    ];
    let out = git(root, &args)?;
    let text = String::from_utf8_lossy(&out);
    let fields: Vec<&str> = text.split('\0').collect();
    // `git -C` runs in the root, and the names start at the top of the work
    // tree, which can be a folder above it.
    let prefix = git(root, &["rev-parse", "--show-prefix"])?;
    let prefix = String::from_utf8_lossy(&prefix).trim_end().to_string();
    (fields.as_chunks::<3>().0.iter())
        .find(|[_, _, new]| new.strip_prefix(prefix.as_str()) == Some(path))
        .and_then(|[_, old, _]| old.strip_prefix(prefix.as_str()))
        .map(str::to_string)
}

/// Runs a `git log` command for its patches. A merge is compared with its first
/// parent, so an entry from a branch belongs to the merge, which names the pull
/// request. The options undo what a person's settings change in the output.
fn read_patches(root: &Path, command: &[&str], specs: &[&str]) -> Option<Vec<Patch>> {
    let settings = ["-c", "log.showRoot=true", "-c", "log.diffMerges=separate"];
    let format = [
        "-m",
        "--patch",
        "--unified=0",
        "--inter-hunk-context=0",
        "--text",
        "-O/dev/null",
        "--no-show-signature",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--format=commit %H",
        "--",
    ];
    let args = [&settings[..], command, &format[..], specs].concat();
    Some(parse_patches(&String::from_utf8_lossy(&git(root, &args)?)))
}

struct Patch {
    edit: Edit,
    /// Whether the commit adds the file, new or under a new name.
    creates: bool,
}

/// Reads patches with no context lines. Each hunk says how many lines it
/// removes and adds, so a changelog that quotes a patch can't be read as one.
fn parse_patches(text: &str) -> Vec<Patch> {
    let mut patches: Vec<Patch> = Vec::new();
    let mut left = (0usize, 0usize);
    for line in text.lines() {
        if left == (0, 0) {
            if let Some(id) = line.strip_prefix("commit ") {
                patches.push(Patch {
                    edit: Edit {
                        commit: id.to_string(),
                        ..Edit::default()
                    },
                    creates: false,
                });
                continue;
            }
        }
        let Some(Patch { edit, creates }) = patches.last_mut() else {
            continue;
        };
        if left.0 > 0 && line.starts_with('-') {
            edit.removed.push(line[1..].to_string());
            left.0 -= 1;
        } else if left.1 > 0 && line.starts_with('+') {
            edit.added.push(line[1..].to_string());
            left.1 -= 1;
        } else if let Some(hunk) = line.strip_prefix("@@ -") {
            left = hunk_size(hunk).unwrap_or_default();
        } else if line.starts_with("new file mode ") {
            *creates = true;
        }
    }
    patches
}

/// Reads `3,2 +4 @@` as 2 lines removed and 1 added.
fn hunk_size(hunk: &str) -> Option<(usize, usize)> {
    let mut ranges = hunk.split(' ');
    let size = |range: &str| match range.split_once(',') {
        Some((_, size)) => size.parse().ok(),
        None => Some(1),
    };
    Some((size(ranges.next()?)?, size(ranges.next()?)?))
}

fn add_html(root: &Path, log: &mut ReleaseLog) -> Result<()> {
    let cfg = PlyConfig::load_or_default(root)?;
    let graph = KnowledgeGraph::build_from_repo(root, &cfg)?;
    let ids_by_path: HashMap<String, String> = (graph.sorted_docs().into_iter())
        .map(|doc| {
            (
                doc.path.to_string_lossy().replace('\\', "/"),
                doc.id.clone(),
            )
        })
        .collect();
    let ids: HashSet<String> = ids_by_path.values().cloned().collect();
    let cx = RenderContext {
        doc_path: log.changelog.as_deref().unwrap_or_default(),
        anchor_states: &HashMap::new(),
        doc_ids_by_path: &ids_by_path,
        doc_ids: &ids,
        regions: &[],
        preset: None,
        authority: Authority::Advisory,
    };
    for entry in log.releases.iter_mut().flat_map(|r| &mut r.entries) {
        entry.html = Some(render_markdown(&log.links.add_to(&entry.text), &cx));
    }
    Ok(())
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn show_heading(release: &Release) {
    let mut facts = vec![display(release.name())];
    facts.extend(release.date.as_deref().map(display));
    facts.extend(release.yanked.then(|| "yanked".to_string()));
    match (release.state, &release.tag) {
        (_, Some(tag)) => facts.push(format!("tag {}", display(&tag.name))),
        (ReleaseState::Untagged, None) => {
            let name = display(release.name());
            facts.push(format!("no tag `v{name}` or `{name}`"));
        }
        _ => {}
    }
    if let (Some(commits), Some(previous)) = (release.commits, &release.previous_tag) {
        let since = format!("since {}", display(previous));
        facts.push(format!("{} {since}", plural(commits, "commit")));
    }
    println!("\n{}", facts.join(" · "));
}

/// How many entries each heading has, such as `2 added, 1 fixed`.
fn counts(entries: &[Entry]) -> Option<String> {
    let items: Vec<&Entry> = entries.iter().filter(|entry| entry.item).collect();
    let count = |kind| items.iter().filter(|entry| entry.kind == kind).count();
    let mut parts: Vec<String> = (ChangeKind::ALL.iter())
        .map(|kind| (count(Some(*kind)), *kind))
        .filter(|(n, _)| *n > 0)
        .map(|(n, kind)| match kind {
            ChangeKind::Upgrade => plural(n, "upgrade note"),
            _ => format!("{n} {}", kind.as_str()),
        })
        .collect();
    match (count(None), parts.is_empty()) {
        (0, _) => {}
        (n, true) => parts.push(plural(n, "change")),
        (n, false) => parts.push(format!("{n} other")),
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn show_history(state: HistoryState) {
    match state {
        HistoryState::Complete => {}
        HistoryState::Shallow => println!(
            "This clone is shallow, so tags and commits can be missing. Run `git fetch --unshallow --tags` for the rest."
        ),
        HistoryState::None => println!("No git history here, so Ply can't check tags or commits."),
    }
}

fn show_list(log: &ReleaseLog) {
    let versions = (log.releases.iter())
        .filter(|release| release.version.is_some())
        .count();
    let source = log
        .changelog
        .as_deref()
        .map_or_else(|| "no changelog".to_string(), display);
    println!("Releases · {} · {source}", plural(versions, "version"));
    show_history(log.history);
    if log.releases.is_empty() {
        println!("Ply reads versions from a changelog such as CHANGELOG.md and from tags such as v1.2.0.");
        return;
    }
    for release in log.releases.iter().take(LISTED) {
        show_heading(release);
        match counts(&release.entries) {
            Some(counts) => println!("  {counts}"),
            None if release.entries.is_empty() => println!("  no entries"),
            None => {}
        }
        if let Some(quiet) = release.without_entry.as_deref().filter(|q| !q.is_empty()) {
            println!("  {} that no entry names", plural(quiet.len(), "commit"));
        }
    }
    if let Some(more) = log.releases.len().checked_sub(LISTED + 1) {
        println!(
            "\n{} not shown. Use --since or --json.",
            plural(more + 1, "older release")
        );
    }
    println!("\nTo read one release, run `ply releases <version>`.");
}

fn show_releases(log: &ReleaseLog, since: Option<&str>) {
    show_history(log.history);
    if let (true, Some(since)) = (log.releases.is_empty(), since) {
        println!("No release after {}.", display(bare(since)));
    }
    for release in &log.releases {
        show_heading(release);
        let mut group = None;
        for entry in &release.entries {
            if entry.group != group {
                group.clone_from(&entry.group);
                println!("\n{}", display(group.as_deref().unwrap_or("Notes")));
            }
            show_entry(entry);
        }
        let quiet = release.without_entry.as_deref().unwrap_or_default();
        if !quiet.is_empty() {
            println!("\nCommits that no entry names");
        }
        for commit in quiet {
            println!("  - {} ({})", display(&commit.subject), source(commit));
        }
    }
}

fn show_entry(entry: &Entry) {
    let bullet = if entry.item { "- " } else { "  " };
    let mut lines: Vec<String> = entry.text.lines().map(display).collect();
    if let (Some(last), Some(commit)) = (lines.last_mut(), &entry.commit) {
        last.push_str(&format!(" ({})", source(commit)));
    }
    for (at, line) in lines.iter().enumerate() {
        println!("  {}{line}", if at == 0 { bullet } else { "  " });
    }
}

fn source(commit: &Commit) -> String {
    let short = commit.commit.get(..7).unwrap_or(&commit.commit);
    match commit.pull_request {
        Some(number) => format!("#{number}, {short}"),
        None => short.to_string(),
    }
}
