//! Command line and terminal display for section search.
use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use clap::Args;
use ply_core::report::md_code;
use ply_core::search::{Search, SearchOutput, DEFAULT_LIMIT};
use ply_core::{Authority, DocKind, PlyConfig};

use super::overview::{display, unread};

#[derive(Args)]
pub(super) struct SearchCommand {
    /// Words to find, such as "session token".
    query: String,
    /// Keep this doc kind. Repeat to include more kinds.
    #[arg(long = "kind", value_parser = parse_kind)]
    kinds: Vec<DocKind>,
    /// Keep this authority. Repeat to include more authorities.
    #[arg(long = "authority", value_parser = parse_authority)]
    authorities: Vec<Authority>,
    /// Keep only docs with an anchor or mapping to this file or folder.
    #[arg(long = "for")]
    path: Option<String>,
    /// Rank drafts and proposals from this folder or doc first.
    #[arg(long, value_name = "PATH")]
    change: Option<String>,
    /// Also search archived, deprecated, rejected and superseded docs.
    #[arg(long)]
    include_inactive: bool,
    /// Most sections to show, from 1 to 1000.
    #[arg(long, default_value_t = DEFAULT_LIMIT)]
    limit: usize,
    /// Skip this many sections in the ranked results.
    #[arg(long, default_value_t = 0)]
    offset: usize,
    /// Emit machine-readable JSON.
    #[arg(long)]
    json: bool,
}

fn parse_kind(text: &str) -> Result<DocKind, serde_json::Error> {
    serde_json::from_value(text.into())
}

fn parse_authority(text: &str) -> Result<Authority, serde_json::Error> {
    serde_json::from_value(text.into())
}

pub(super) fn search(
    root: &Path,
    query: &Search,
    path: Option<&str>,
    change: Option<&str>,
) -> Result<SearchOutput> {
    let cfg = PlyConfig::load_or_default(root)?;
    let resolve =
        |flag, path: &str| super::target_paths(root, &cfg.project.code, flag, &[path.to_owned()]);
    let paths = path
        .map(|p| resolve("--for ", p))
        .transpose()?
        .unwrap_or_default();
    let change = change.map(|p| resolve("--change ", p)).transpose()?;
    query.run(root, &cfg, &paths, change.as_deref())
}

/// What the Markdown outside the doc roots holds. It comes before the docs,
/// where a reader who takes only the first lines still sees it.
fn show_outside(output: &SearchOutput) {
    let Some(unread) = unread(&output.unread_markdown) else {
        return;
    };
    let Some(outside) = &output.outside_matches else {
        println!("Not searched with a filter · {unread}");
        return;
    };
    let more = |n: usize, what: &str| (n > 0).then(|| format!("{n} {what}"));
    let not_listed: Vec<String> = [
        more(outside.inactive, "inactive (see --include-inactive)"),
        more(outside.excluded, "excluded by kind"),
        more(outside.not_searched, "that Ply can't read"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if outside.results.is_empty() {
        let result = match output.view.matched {
            _ if !not_listed.is_empty() => "Nothing to list",
            0 => "No match",
            _ => "No match as close as the best section of a doc",
        };
        println!("{result} in {unread}");
    } else {
        println!(
            "Outside the doc roots · {} of {} Markdown files match{}{}. Ply can't say whether a file there is current.",
            outside.files,
            output.unread_markdown.files,
            if outside.files == 1 { "es" } else { "" },
            if output.view.matched == 0 { "" } else { " as many words as the best section of a doc" },
        );
    }
    if !not_listed.is_empty() {
        println!("Not listed · {}", not_listed.join(" · "));
    }
    if outside.results.is_empty() {
        return;
    }
    println!("To search a file there as a doc, add it to docs in ply.toml.");
    for hit in &outside.results {
        println!(
            "\n{}:{}-{}  {}",
            display(&hit.path),
            hit.start_line,
            hit.end_line,
            display(hit.heading.as_deref().unwrap_or("(lead)"))
        );
        let status = (hit.status)
            .map(|status| format!(" · {}", status.label_with(hit.declared_status.as_deref())));
        println!(
            "  outside the doc roots{}",
            display(&status.unwrap_or_default())
        );
        println!("  {}", ply_core::format_relevance(&hit.relevance));
        println!("  {}", display(&hit.excerpt));
    }
}

pub(super) fn cmd_search(root: &Path, args: SearchCommand) -> Result<ExitCode> {
    let query = Search {
        query: args.query,
        kinds: args.kinds,
        authorities: args.authorities,
        include_inactive: args.include_inactive,
        offset: args.offset,
        limit: args.limit,
    };
    let output = search(root, &query, args.path.as_deref(), args.change.as_deref())?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        let docs = if output.searched_docs == 1 {
            "doc"
        } else {
            "docs"
        };
        let sections = if output.view.matched == 1 {
            "section"
        } else {
            "sections"
        };
        println!(
            "Search {:?} · {} of {} matching {sections} shown · {} {docs} searched, {} unlinked to code",
            output.query, output.view.returned, output.view.matched, output.searched_docs, output.unlinked_docs
        );
        show_outside(&output);
        for hit in &output.results {
            let declared = hit.declared_status.as_deref();
            let status = if hit.inactive {
                let declared = declared.map_or_else(|| hit.status.as_str().to_string(), md_code);
                format!("inactive (declared {declared})")
            } else {
                hit.status.label_with(declared)
            };
            println!(
                "\n{}:{}-{}  {}",
                hit.path,
                hit.start_line,
                hit.end_line,
                hit.heading.as_deref().unwrap_or("(lead)")
            );
            println!(
                "  {} · {} · {:?} · {:?} · progress {}",
                hit.kind.as_str(),
                status,
                hit.authority,
                hit.evidence,
                hit.progress
            );
            println!("  {}", ply_core::format_relevance(&hit.relevance));
            println!("  {}", hit.excerpt);
        }
        let next = output.view.offset + output.view.returned;
        if next < output.view.matched {
            println!("\nUse --offset {next} to read the next page.");
        }
    }
    Ok(ExitCode::SUCCESS)
}
