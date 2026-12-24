use std::io::Write;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use serde::Serialize;

#[path = "proto_stability/corpus.rs"]
mod corpus;
#[path = "proto_stability/format.rs"]
mod format;
#[path = "proto_stability/measure.rs"]
mod measure;
#[cfg(test)]
#[path = "proto_stability/tests.rs"]
mod tests;

const MODULES: &str = include_str!("../../../eval/proto/modules.txt");

#[derive(Serialize)]
struct Report {
    files: usize,
    symbols: usize,
    syntax_errors: usize,
    google: measure::Row,
    llvm: measure::Row,
    control: measure::Control,
}

fn run(cache: &Path, executable: &Path) -> Result<Report> {
    format::check_version(executable)?;
    let sources = corpus::load(cache, MODULES)?;
    let scratch = corpus::Scratch::new()?;
    let root = scratch.stage("original", &sources)?;
    let before = measure::snapshot(&root, &sources).context("indexing original corpus")?;

    let variant = |name: &str, files: &corpus::Sources| -> Result<measure::Snapshot> {
        let root = scratch.stage(name, files)?;
        let after = measure::snapshot(&root, files)?;
        measure::validate_variant(&before, &after)?;
        Ok(after)
    };
    let row = |name: &str, style: format::Style| -> Result<measure::Row> {
        let files = format::formatted(executable, style, &sources)?;
        let after = variant(name, &files)?;
        Ok(measure::compare(&before, &after))
    };

    let google = row("google", format::Style::Google).context("measuring Google style")?;
    let llvm = row("llvm", format::Style::Llvm).context("measuring LLVM style")?;
    let after = variant("control", &format::control(&sources)).context("indexing control")?;
    let control = measure::control(&before, &after).context("measuring control")?;

    Ok(Report {
        files: sources.len(),
        symbols: before.symbols(),
        syntax_errors: before.syntax_errors(),
        google,
        llvm,
        control,
    })
}

fn main() -> Result<()> {
    const USAGE: &str = "usage: proto_stability CACHE_ROOT CLANG_FORMAT_EXECUTABLE";
    let mut args = std::env::args_os().skip(1);
    let cache = args.next().context(USAGE)?;
    let executable = args.next().context(USAGE)?;
    ensure!(args.next().is_none(), USAGE);

    let report = run(Path::new(&cache), Path::new(&executable))?;
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &report).context("writing report")?;
    out.flush().context("flushing report")
}
