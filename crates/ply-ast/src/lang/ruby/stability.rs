//! Index the corpus prepared by eval/ruby/prepare.py for the RuboCop comparison.
//!
//! Each variant gets a snapshot from the production index. `original`,
//! `formatting`, and `different` also get a token snapshot: the same files,
//! read by the Ruby adapter with [`Structure`](crate::lang::Structure) unset,
//! which hashes tokens as the Rust adapter does and keeps the Ruby rewrite.

use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use tree_sitter::Node;

use super::{Ruby, NORMALIZATION};
use crate::comment::Comments;
use crate::lang::{self, Collector, Language, Manifests, Normalization};
use crate::{read_source, IndexOptions, Parsers, SymbolIndex};

#[derive(Serialize)]
struct Snapshot<'a> {
    files: &'a [PathBuf],
    errors: &'a [PathBuf],
    symbols: Vec<Symbol<'a>>,
}

#[derive(Serialize)]
struct Symbol<'a> {
    file: &'a Path,
    fqn: &'a str,
    sig_hash: &'a str,
    body_hash: &'a str,
}

fn write_snapshot(path: &Path, index: &SymbolIndex) -> Result<()> {
    let snapshot = Snapshot {
        files: index.files(),
        errors: index.files_with_syntax_errors(),
        symbols: index
            .symbols()
            .iter()
            .map(|s| Symbol {
                file: &s.file,
                fqn: &s.fqn,
                sig_hash: &s.sig_hash,
                body_hash: &s.body_hash,
            })
            .collect(),
    };
    std::fs::write(path, serde_json::to_vec(&snapshot)?)
        .with_context(|| format!("writing {}", path.display()))
}

/// Ruby's normalization without the shape of the tree.
static TOKEN: Normalization = Normalization {
    structure: None,
    comment_kinds: NORMALIZATION.comment_kinds,
    tuple_kinds: NORMALIZATION.tuple_kinds,
    open_list_kinds: NORMALIZATION.open_list_kinds,
    function_kinds: NORMALIZATION.function_kinds,
    function_value_kinds: NORMALIZATION.function_value_kinds,
    binding_kinds: NORMALIZATION.binding_kinds,
    rewrite: NORMALIZATION.rewrite,
};

/// The Ruby adapter with [`TOKEN`] in place of its normalization.
struct TokenRuby;

impl Language for TokenRuby {
    fn name(&self) -> &'static str {
        Ruby.name()
    }
    fn comments(&self) -> Comments {
        Ruby.comments()
    }
    fn hash_rules(&self) -> u32 {
        Ruby.hash_rules()
    }
    fn extensions(&self) -> &'static [&'static str] {
        Ruby.extensions()
    }
    fn grammar(&self, ext: &str) -> tree_sitter::Language {
        Ruby.grammar(ext)
    }
    fn refuse(&self, src: &str) -> Option<&'static str> {
        Ruby.refuse(src)
    }
    fn normalization(&self) -> &'static Normalization {
        &TOKEN
    }
    fn module_scope(&self, rel: &Path, manifests: Option<&mut Manifests<'_>>) -> Vec<String> {
        Ruby.module_scope(rel, manifests)
    }
    fn collect(&self, root: Node<'_>, cx: &mut Collector<'_>, scope: &mut Vec<String>) {
        Ruby.collect(root, cx, scope);
    }
}

/// Indexes the files of `normal` again, with [`TokenRuby`] for Ruby files and
/// the production adapter for any other, through the production parser
/// checks. A file that the token pass can't read is an error.
fn token_index(root: &Path, normal: &SymbolIndex) -> Result<SymbolIndex> {
    let mut index = SymbolIndex::default();
    let mut parsers = Parsers::new();
    let mut manifests = Manifests::new(root);
    for rel in normal.files() {
        let ext = rel.extension().and_then(|e| e.to_str()).unwrap_or("");
        let language: &dyn Language = if TokenRuby.owns(rel) {
            &TokenRuby
        } else {
            lang::for_extension(ext).with_context(|| format!("no adapter for {}", rel.display()))?
        };
        let src = read_source(&root.join(rel))
            .with_context(|| format!("token pass reading {}", rel.display()))?;
        let scope = language.module_scope(rel, Some(&mut manifests));
        index
            .add_source(language, rel, scope, &src, &mut parsers)
            .with_context(|| format!("token pass indexing {}", rel.display()))?;
    }
    index.finish();
    Ok(index)
}

#[test]
#[ignore = "requires the Ruby corpus prepared by eval/ruby/prepare.py"]
fn measure() -> Result<()> {
    let out =
        PathBuf::from(std::env::var_os("PLY_RUBY_STABILITY").context("set PLY_RUBY_STABILITY")?);
    ensure!(out.is_absolute(), "PLY_RUBY_STABILITY must be absolute");
    for variant in ["original", "formatting", "different", "default", "control"] {
        let root = out.join(variant);
        let index = SymbolIndex::build_with(&root, &[".".into()], &IndexOptions::default())?;
        let unreadable = index.unreadable_files();
        ensure!(
            unreadable.is_empty(),
            "{variant} unreadable files: {unreadable:?}"
        );
        ensure!(
            !index.files().is_empty(),
            "no files indexed in {}",
            root.display()
        );
        write_snapshot(&out.join(format!("{variant}.json")), &index)?;
        if matches!(variant, "original" | "formatting" | "different") {
            let token = token_index(&root, &index)?;
            write_snapshot(&out.join(format!("{variant}.token.json")), &token)?;
        }
    }
    Ok(())
}

/// The token rows only mean something if the token pass really drops the
/// statement boundaries that the production hash keeps, and still keeps the
/// rewrite and every other token.
#[test]
fn token_mode_drops_statement_boundaries_only() -> Result<()> {
    let body = |language: &dyn Language, src: &str| -> Result<String> {
        let mut index = SymbolIndex::default();
        index.add_source(
            language,
            Path::new("a.rb"),
            Vec::new(),
            src,
            &mut Parsers::new(),
        )?;
        index.finish();
        Ok(index.symbols()[0].body_hash.clone())
    };
    let two_statements = "def m\n  foo\n  -1\nend\n";
    let call = "def m\n  foo -1\nend\n";
    assert_ne!(body(&Ruby, two_statements)?, body(&Ruby, call)?);
    assert_eq!(body(&TokenRuby, two_statements)?, body(&TokenRuby, call)?);
    assert_ne!(
        body(&TokenRuby, call)?,
        body(&TokenRuby, "def m\n  foo -2\nend\n")?
    );
    assert_eq!(
        body(&TokenRuby, "def m\n  'a'\nend\n")?,
        body(&TokenRuby, "def m\n  \"a\"\nend\n")?
    );
    Ok(())
}
