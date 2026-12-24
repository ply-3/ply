use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use ply_ast::{IndexOptions, SymbolIndex};
use serde::Serialize;

use super::corpus::Sources;

pub(super) struct Snapshot {
    files: Sources,
    errors: BTreeSet<PathBuf>,
    symbols: BTreeMap<(PathBuf, String), (String, String)>,
}

impl Snapshot {
    pub(super) fn symbols(&self) -> usize {
        self.symbols.len()
    }

    pub(super) fn syntax_errors(&self) -> usize {
        self.errors.len()
    }
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub(super) struct Row {
    pub(super) changed_files: usize,
    pub(super) unchanged: usize,
    pub(super) signature: usize,
    pub(super) body: usize,
    pub(super) missing: usize,
    pub(super) added: usize,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub(super) struct Control {
    pub(super) edited_files: usize,
    pub(super) signature_changed_files: usize,
}

pub(super) fn snapshot(root: &Path, sources: &Sources) -> Result<Snapshot> {
    let root = root.to_path_buf();
    let index = SymbolIndex::build_with(&root, &[".".into()], &IndexOptions::default())?;
    ensure!(
        index.unreadable_files().is_empty(),
        "unreadable files in Proto index"
    );

    let relative = |path: &Path| -> Result<PathBuf> {
        let path = if path.is_absolute() {
            path.strip_prefix(&root)
                .context("path outside staged root")?
        } else {
            path
        };
        ensure!(sources.contains_key(path), "unexpected indexed path");
        Ok(path.to_path_buf())
    };

    let files = index
        .files()
        .iter()
        .map(|path| relative(path))
        .collect::<Result<BTreeSet<_>>>()?;
    ensure!(
        files.iter().eq(sources.keys()),
        "Proto index omitted staged files"
    );

    let errors = index
        .files_with_syntax_errors()
        .iter()
        .map(|path| relative(path))
        .collect::<Result<_>>()?;

    let mut symbols = BTreeMap::new();
    for s in index.symbols() {
        let key = (relative(&s.file)?, s.fqn.to_string());
        let hashes = (s.sig_hash.to_string(), s.body_hash.to_string());
        ensure!(
            symbols.insert(key, hashes).is_none(),
            "duplicate Proto symbol identity: {}",
            s.fqn
        );
    }

    Ok(Snapshot {
        files: sources.clone(),
        errors,
        symbols,
    })
}

pub(super) fn validate_variant(before: &Snapshot, after: &Snapshot) -> Result<()> {
    ensure!(
        before.files.keys().eq(after.files.keys()),
        "variant changed the corpus file set"
    );
    ensure!(
        after.errors.is_subset(&before.errors),
        "variant introduced syntax errors"
    );
    Ok(())
}

fn differences(before: &Snapshot, after: &Snapshot) -> (Row, usize) {
    let mut row = Row {
        changed_files: before
            .files
            .iter()
            .filter(|(path, bytes)| after.files.get(*path) != Some(*bytes))
            .count(),
        ..Row::default()
    };
    let mut signature_files = BTreeSet::new();

    for (key, (sig, body)) in &before.symbols {
        let Some((new_sig, new_body)) = after.symbols.get(key) else {
            row.missing += 1;
            continue;
        };
        if sig != new_sig {
            row.signature += 1;
            signature_files.insert(&key.0);
        }
        if body != new_body {
            row.body += 1;
        }
        if sig == new_sig && body == new_body {
            row.unchanged += 1;
        }
    }

    row.added = after
        .symbols
        .keys()
        .filter(|key| !before.symbols.contains_key(*key))
        .count();
    (row, signature_files.len())
}

pub(super) fn compare(before: &Snapshot, after: &Snapshot) -> Row {
    differences(before, after).0
}

pub(super) fn control(before: &Snapshot, after: &Snapshot) -> Result<Control> {
    let (row, signature_changed_files) = differences(before, after);
    ensure!(
        row.missing == 0 && row.added == 0,
        "control changed symbol identities: {} missing, {} added",
        row.missing,
        row.added
    );
    Ok(Control {
        edited_files: row.changed_files,
        signature_changed_files,
    })
}
