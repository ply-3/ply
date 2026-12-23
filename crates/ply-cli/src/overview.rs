//! Bounded terminal summary. The JSON inventory includes all searchable docs.
use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use ply_core::overview::{overview, Overview, OverviewDoc};
use ply_core::unread::UnreadMarkdown;

pub(super) fn cmd_overview(root: &Path, json: bool) -> Result<ExitCode> {
    let report = overview(root)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        show(&report);
    }
    Ok(ExitCode::SUCCESS)
}

fn count(n: usize) -> String {
    format!("{n} doc{}", if n == 1 { "" } else { "s" })
}

// Paths and passages come from the repository. Keep each on one terminal line,
// and replace the characters that end a line, reorder the text around them, or
// hide text as invisible tags.
pub(super) fn display(text: &str) -> String {
    (text.chars())
        .map(|c| match c {
            '\t' => ' ',
            '\u{61C}'
            | '\u{200E}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{E0000}'..='\u{E007F}' => '\u{FFFD}',
            c if c.is_control() => '\u{FFFD}',
            c => c,
        })
        .collect()
}

/// How many Markdown files Ply doesn't read as docs, and where they are.
pub(super) fn unread(markdown: &UnreadMarkdown) -> Option<String> {
    if markdown.files == 0 {
        return None;
    }
    let mut places: Vec<String> = (markdown.places.iter())
        .map(|place| match place.files {
            1 => display(&place.path),
            files => format!("{} ({files})", display(&place.path)),
        })
        .collect();
    if markdown.more_places > 0 {
        places.push(format!("and {} more", markdown.more_places));
    }
    Some(format!(
        "{} Markdown file{} outside the doc roots: {}",
        markdown.files,
        if markdown.files == 1 { "" } else { "s" },
        places.join(", ")
    ))
}

fn label(doc: &OverviewDoc) -> String {
    let path = display(&doc.path);
    if doc.status.is_current() {
        path
    } else {
        format!("{path} ({})", doc.status.label())
    }
}

fn show(r: &Overview) {
    println!(
        "Discovered  {} · {} searchable",
        count(r.discovered_docs),
        r.searchable_docs
    );
    if !r.doc_roots.is_empty() {
        println!("  Doc roots · {}", display(&r.doc_roots.join(", ")));
    }
    if !r.by_kind.is_empty() {
        let kinds = r
            .by_kind
            .iter()
            .map(|(kind, n)| format!("{kind} {n}"))
            .collect::<Vec<_>>();
        println!("  Searchable by kind · {}", kinds.join(" · "));
    }
    if r.inactive_docs + r.excluded_docs > 0 {
        println!(
            "  Outside default search · {} inactive · {} excluded by kind",
            r.inactive_docs, r.excluded_docs
        );
    }
    if !r.unlisted_preset_roots.is_empty() {
        println!(
            "  Outside project.docs in ply.toml · {}",
            display(&r.unlisted_preset_roots.join(", "))
        );
    }

    if let Some(unread) = unread(&r.unread_markdown) {
        println!("  Not read · {unread}");
        println!("  To include one, add it to docs in ply.toml.");
    }

    if r.searchable_docs == 0 {
        if r.doc_roots.is_empty() {
            println!("\nNo doc roots configured. Set project.docs in ply.toml.");
        } else {
            println!("\nAdd a Markdown file under a doc root or edit project.docs in ply.toml.");
        }
        if r.inactive_docs > 0 {
            println!("Use ply search --include-inactive with a topic to search the history.");
        }
        println!("Use ply --help for commands.");
        return;
    }

    println!(
        "\nConnected   {} of {} · {} anchored · {} by mapping only",
        r.connected_docs, r.searchable_docs, r.anchored_docs, r.mapped_only_docs
    );
    for doc in r.docs.iter().filter(|d| d.connected()).take(2) {
        if let Some(anchor) = &doc.anchor {
            println!("  {} → {}", label(doc), display(anchor));
        } else if let Some(mapping) = &doc.mapping {
            println!("  {} → {} (mapping)", label(doc), display(mapping));
        }
    }

    println!(
        "\nMissing     {} without a code link",
        count(r.unlinked_docs)
    );
    for doc in r.docs.iter().filter(|d| !d.connected()).take(3) {
        println!("  {}", label(doc));
    }
    if r.unlinked_docs > 3 {
        println!("  … and {} more", r.unlinked_docs - 3);
    }
    if r.unresolved_docs > 0 {
        println!(
            "  Unresolved references in {} · run ply check",
            count(r.unresolved_docs)
        );
        for (doc, target) in r
            .docs
            .iter()
            .filter_map(|d| Some((d, d.unresolved.as_ref()?)))
            .take(2)
        {
            println!("  {} → {}", label(doc), display(target));
        }
    }

    println!();
    if let Some(query) = &r.suggested_query {
        println!("Try  ply search \"{query}\" --limit 1");
    } else {
        println!("Use ply search with a topic from your docs.");
    }
    if r.unlinked_docs > 0 {
        println!("Unlinked docs are searchable. Add a mapping in .ply/links.toml for context,\nor use ply symbols to find an anchor for drift checks.");
    } else if r.unresolved_docs == 0 {
        println!("Run ply check to verify anchors and review drift.");
    }
    println!("Use ply overview --json for the full list or ply --help for commands.");
}
