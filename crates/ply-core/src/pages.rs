//! Reference pages that Ply writes from the code alone.
//!
//! A repository with no docs, or with docs that name no code, still has facts
//! that a reader wants: what each folder holds, what its authors say about it,
//! and which tables and messages exist. These pages hold only those facts, and
//! they come from the working tree, so they can't go stale. Nothing here is
//! written to the repository, and no page is a doc that `ply check` or `ply
//! context` reads: text that a machine generates isn't a rule.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use ply_ast::{comment, SymbolRecord};

use crate::render::{schema_member_kind, schema_table, ViewContext};
use crate::report::{md_code, md_table_code, md_text};

/// How many folders get a page. The rest are counted in
/// [`GeneratedPages::folders_left_out`].
pub const MAX_FOLDERS: usize = 300;
/// How many entries one page lists. The page says how many it leaves out.
pub const MAX_ENTRIES: usize = 400;

/// Symbols that belong to another entry.
const PARTS: &[&str] = &[
    "column",
    "constraint",
    "enum_value",
    "field",
    "index",
    "oneof",
    "rpc",
];
/// Symbols that say little by name alone, so only a described one is listed.
const VALUES: &[&str] = &["const", "let", "static", "var"];
const TEST_FOLDERS: &[&str] = &[
    "__mocks__",
    "__tests__",
    "fixtures",
    "test",
    "testdata",
    "tests",
];

/// A page that Ply wrote from the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedPage {
    /// `schema`, or `code/` and the folder.
    pub id: String,
    pub title: String,
    /// How many entries the page lists, and how many of them have a comment
    /// that describes them.
    pub entries: usize,
    pub described: usize,
    pub markdown: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GeneratedPages {
    /// The schema page first, and then one page for each folder, by path.
    pub pages: Vec<GeneratedPage>,
    /// The folders past [`MAX_FOLDERS`], which have no page.
    pub folders_left_out: usize,
}

/// Writes the pages for the code that `cx` holds.
pub fn generated_pages(cx: &ViewContext<'_>) -> GeneratedPages {
    let mut folders: BTreeMap<String, BTreeMap<String, Vec<&SymbolRecord>>> = BTreeMap::new();
    for symbol in cx.syms.symbols() {
        // The schema page lists the tables, messages, and services.
        if is_test(symbol)
            || schema_member_kind(symbol).is_some()
            || PARTS.contains(&symbol.kind.as_str())
        {
            continue;
        }
        let path = symbol.file.to_string_lossy().replace('\\', "/");
        let (folder, file) = path.rsplit_once('/').unwrap_or((".", &path));
        (folders.entry(folder.to_string()).or_default())
            .entry(file.to_string())
            .or_default()
            .push(symbol);
    }
    let names: HashSet<&str> = (cx.syms.symbols().iter()).map(|s| s.fqn.as_str()).collect();

    let mut out = GeneratedPages::default();
    out.pages.extend(schema_page(cx));
    for (at, (folder, files)) in folders.iter().enumerate() {
        if at >= MAX_FOLDERS {
            out.folders_left_out = folders.len() - MAX_FOLDERS;
            break;
        }
        out.pages
            .extend(folder_page(cx.root, folder, files, &names));
    }
    out
}

/// What one folder holds, file by file, or `None` when it holds nothing to list.
fn folder_page(
    root: &Path,
    folder: &str,
    files: &BTreeMap<String, Vec<&SymbolRecord>>,
    names: &HashSet<&str>,
) -> Option<GeneratedPage> {
    let mut body: Vec<String> = Vec::new();
    let (mut entries, mut described, mut values, mut over) = (0, 0, 0, 0);
    for (file, symbols) in files {
        // The index read this file through the same path a moment ago. If it's
        // gone, its entries show no description.
        let text = (symbols.first())
            .and_then(|s| fs::read_to_string(root.join(&s.file)).ok())
            .unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        // Two modules of one file can hold symbols that show the same name.
        let mut seen: HashSet<(&str, &str)> = HashSet::new();
        let mut rows: Vec<String> = Vec::new();
        for symbol in symbols {
            let name = name_in_file(symbol, names);
            let about = comment::description(&lines, symbol);
            if about.is_none() && VALUES.contains(&symbol.kind.as_str()) {
                values += 1;
                continue;
            }
            if !seen.insert((&symbol.fqn, &symbol.kind)) {
                continue;
            }
            if entries >= MAX_ENTRIES {
                over += 1;
                continue;
            }
            entries += 1;
            described += usize::from(about.is_some());
            rows.push(format!(
                "| {} | {} | {} |",
                md_table_code(&name),
                md_text(kind_name(&symbol.kind)),
                about.as_deref().map(prose).unwrap_or_default(),
            ));
        }
        if !rows.is_empty() {
            body.push(format!("## {}\n", md_code(file)));
            body.push("| Name | Kind | Description |\n| --- | --- | --- |".to_string());
            body.push(rows.join("\n"));
            body.push(String::new());
        }
    }
    if entries == 0 {
        return None;
    }

    let (id, title) = match folder {
        "." => ("code".to_string(), "Repository root".to_string()),
        _ => (format!("code/{folder}"), folder.to_string()),
    };
    let mut head = vec![format!(
        "Ply wrote this page from the code. Each description is the comment above the code. {described} of {entries} entries have one.\n"
    )];
    if values > 0 {
        head.push(format!(
            "Not listed: {} with no comment.\n",
            counted(values, "constant or variable", "constants and variables")
        ));
    }
    if over > 0 {
        head.push(format!(
            "This page stops at {MAX_ENTRIES} entries and leaves out {over} more.\n"
        ));
    }
    Some(GeneratedPage {
        id,
        title,
        entries,
        described,
        markdown: [head, body].concat().join("\n"),
    })
}

/// The SQL tables and the Proto messages and services, when there are any.
fn schema_page(cx: &ViewContext<'_>) -> Option<GeneratedPage> {
    let table = schema_table(cx.syms.symbols().iter().filter(|s| !is_test(s)))?;
    Some(GeneratedPage {
        id: "schema".to_string(),
        title: "Tables and messages".to_string(),
        // Two lines are the table's header.
        entries: table.len().saturating_sub(2),
        described: 0,
        markdown: format!(
            "Ply wrote this page from the SQL and Protocol Buffers files. A table is shown as its `CREATE TABLE` statement defines it. Ply doesn't apply a later `ALTER TABLE` or `DROP TABLE`, so a database with migrations can differ.\n\n{}\n",
            table.join("\n")
        ),
    })
}

/// The symbol's name, after its type's name when it's a member of one.
fn name_in_file(symbol: &SymbolRecord, names: &HashSet<&str>) -> String {
    let segments = &symbol.segments;
    let parent = segments.len().saturating_sub(1);
    let is_member = parent > 0 && names.contains(segments[..parent].join("::").as_str());
    segments[parent - usize::from(is_member)..].join("::")
}

fn kind_name(kind: &str) -> &str {
    match kind {
        "const" | "static" => "constant",
        "fn" => "function",
        "let" | "var" => "variable",
        other => other,
    }
}

/// A comment as literal text in a table cell, with its code spans kept. The
/// text comes from the repository, so nothing else in it is read as Markdown.
fn prose(comment: &str) -> String {
    // A Rust link to an item, [`Store`], is shown as the item.
    let comment = comment.replace("[`", "`").replace("`]", "`");
    if comment.matches('`').count() % 2 == 1 {
        return md_text(&comment);
    }
    (comment.split('`').enumerate())
        .map(|(at, part)| match at % 2 {
            1 if !part.is_empty() => md_table_code(part),
            _ => md_text(part),
        })
        .collect()
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Whether the symbol is a test or supports one. The index marks the tests.
/// Their helpers are known by where they are.
fn is_test(symbol: &SymbolRecord) -> bool {
    if symbol.is_test {
        return true;
    }
    let parent = symbol.segments.len().saturating_sub(1);
    let name = symbol.file.file_name().and_then(|n| n.to_str());
    let name = name.unwrap_or_default();
    let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
    let in_folder = (symbol.file.parent().into_iter())
        .flat_map(Path::components)
        .any(|c| TEST_FOLDERS.contains(&c.as_os_str().to_string_lossy().as_ref()));
    // `mod test` and `mod tests`. In another language, such a name can be a
    // part of the product, as the schema of the SQL table `test.jobs` is.
    let in_module = symbol.file.extension().is_some_and(|e| e == "rs")
        && (symbol.segments[..parent].iter()).any(|s| s == "test" || s == "tests");
    in_folder
        || in_module
        || name.contains(".test.")
        || name.contains(".spec.")
        || stem == "conftest"
        || stem == "tests"
        || stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem.ends_with("_spec")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ply_ast::SymbolIndex;

    use super::*;
    use crate::{KnowledgeGraph, LockState, PlyConfig};

    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let root =
                std::env::temp_dir().join(format!("ply-pages-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            for (rel, text) in files {
                let path = root.join(rel);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            Repo(root)
        }

        fn pages(&self) -> GeneratedPages {
            let cfg = PlyConfig::load_or_init(&self.0).unwrap();
            let kg = KnowledgeGraph::build_from_repo(&self.0, &cfg).unwrap();
            let syms = SymbolIndex::build_from_repo(&self.0, &cfg.project.code).unwrap();
            let lock = LockState::Missing;
            generated_pages(&ViewContext::new(&self.0, &cfg, &kg, &syms, &lock))
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const STORE: &str = "package ingest\n\n// Store keeps the jobs.\ntype Store struct{}\n\n// Take hands out the oldest job. See `Finish`.\nfunc (s *Store) Take() {}\n\nfunc (s *Store) Finish() {}\n\nconst quiet = 1\n\n// Lease is how long a job may run.\nconst Lease = 15\n";

    /// The case that made these pages necessary: a Go service with its code in
    /// `internal/`, no docs, and no `ply.toml`. Ply used to show nothing.
    #[test]
    fn a_repository_with_no_docs_or_config_gets_a_page_for_each_folder() {
        let repo = Repo::new(
            "bare",
            &[
                ("go.mod", "module example.com/a\n"),
                ("internal/ingest/store.go", STORE),
                (
                    "internal/ingest/store_test.go",
                    "package ingest\n\nfunc fake() {}\n",
                ),
                ("db/0001.sql", "CREATE TABLE job (id text, state text);\n"),
            ],
        );
        let pages = repo.pages();
        let ids: Vec<&str> = pages.pages.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["schema", "code/internal/ingest"]);
        assert!(
            pages.pages[0]
                .markdown
                .contains("| `job` | table | `id`, `state` |"),
            "{}",
            pages.pages[0].markdown
        );

        let page = &pages.pages[1];
        assert_eq!((page.entries, page.described), (4, 3), "{}", page.markdown);
        for row in [
            "| `Store` | struct | Store keeps the jobs. |",
            "| `Store::Take` | method | Take hands out the oldest job. See `Finish`. |",
            "| `Store::Finish` | method |  |",
            "| `Lease` | constant | Lease is how long a job may run. |",
            "Not listed: 1 constant or variable with no comment.",
        ] {
            assert!(page.markdown.contains(row), "{row}\n{}", page.markdown);
        }
        assert!(!page.markdown.contains("fake"), "{}", page.markdown);
    }

    /// The index marks a test, and not the helper beside it. A page of fakes
    /// and fixtures hides the code that a reader came for.
    #[test]
    fn the_helpers_of_tests_are_left_out() {
        let python = "def helper():\n    return 1\n";
        let mut files = vec![("pyproject.toml", "")];
        let helpers = [
            "a/tests/x.py",
            "a/testdata/x.py",
            "a/conftest.py",
            "a/tests.py",
            "a/test_x.py",
            "a/x_test.py",
            "a/x.spec.py",
            "a/x.test.py",
        ];
        files.extend(helpers.map(|path| (path, python)));
        files.push((
            "a/rust.rs",
            "#[cfg(test)]\nmod tests {\n    fn helper() {}\n}\n",
        ));
        files.push((
            "a/other.rs",
            "#[cfg(test)]\nmod test {\n    fn helper() {}\n}\n",
        ));
        // These only look like tests.
        files.push(("a/contest.py", "def vote():\n    return 1\n"));
        files.push(("a/latest.py", "def newest():\n    return 1\n"));
        let repo = Repo::new("helpers", &files);
        let pages = repo.pages().pages;
        assert_eq!(pages.len(), 1, "{pages:?}");
        assert_eq!(pages[0].entries, 2, "{}", pages[0].markdown);
        assert!(
            !pages[0].markdown.contains("helper"),
            "{}",
            pages[0].markdown
        );
    }

    /// A table that only a test creates isn't part of the product's schema.
    #[test]
    fn the_schema_page_leaves_out_the_tables_of_tests() {
        let repo = Repo::new(
            "schema-tests",
            &[
                ("go.mod", "module a\n"),
                ("db/a.sql", "CREATE TABLE test.job (id text);\n"),
                ("db/testdata/b.sql", "CREATE TABLE fake (id text);\n"),
                (
                    "api/tests/c.proto",
                    "syntax = \"proto3\";\nmessage Fake { string id = 1; }\n",
                ),
            ],
        );
        let pages = repo.pages().pages;
        assert_eq!(pages.len(), 1, "{pages:?}");
        assert_eq!((pages[0].id.as_str(), pages[0].entries), ("schema", 1));
        assert!(pages[0].markdown.contains("job"), "{}", pages[0].markdown);

        let only_tests = Repo::new(
            "schema-only-tests",
            &[
                ("go.mod", "module a\n"),
                ("testdata/b.sql", "CREATE TABLE fake (id text);\n"),
            ],
        );
        assert_eq!(only_tests.pages().pages, []);
    }

    /// The schema page lists tables, messages, and services. Whatever else a
    /// schema file declares needs an entry too, or a reader can't know that
    /// it's missing.
    #[test]
    fn each_symbol_of_a_schema_file_is_on_one_page() {
        let repo = Repo::new(
            "schema-rest",
            &[
                ("go.mod", "module a\n"),
                (
                    "db/a.sql",
                    "CREATE TABLE job (id text);\n\n-- Adds a fee.\nCREATE FUNCTION add_fee() RETURNS int AS $$ SELECT 1 $$ LANGUAGE sql;\n\nCREATE VIEW open_job AS SELECT id FROM job;\n",
                ),
                (
                    "api/a.proto",
                    "syntax = \"proto3\";\n\nmessage Card {\n  oneof kind { string id = 1; }\n}\n\n// The color of a card.\nenum Color { RED = 0; }\n",
                ),
            ],
        );
        let pages = repo.pages().pages;
        let entries: Vec<(&str, usize)> =
            (pages.iter()).map(|p| (p.id.as_str(), p.entries)).collect();
        assert_eq!(entries, [("schema", 2), ("code/api", 1), ("code/db", 2)]);
        for (page, row) in [
            (1, "| enum | The color of a card. |"),
            (2, "| `add_fee` | function | Adds a fee. |"),
            (2, "| `open_job` | view |  |"),
        ] {
            let markdown = &pages[page].markdown;
            assert!(markdown.contains(row), "{row}\n{markdown}");
        }
    }

    /// Two modules of one file can each have a `Store::open`. They are two
    /// functions, and a reader who sees one doesn't know about the other.
    #[test]
    fn two_symbols_that_show_the_same_name_each_have_an_entry() {
        let module = |name: &str| {
            format!(
                "pub mod {name} {{\n    pub struct Store;\n    impl Store {{\n        /// Opens the {name} store.\n        pub fn open() {{}}\n    }}\n}}\n"
            )
        };
        let src = module("card") + &module("bank");
        let repo = Repo::new("same-name", &[("src/lib.rs", &src)]);
        let page = &repo.pages().pages[0];
        assert_eq!(page.entries, 4, "{}", page.markdown);
        for about in ["Opens the card store.", "Opens the bank store."] {
            assert!(page.markdown.contains(about), "{}", page.markdown);
        }
    }

    /// The point of the pages: they say what the code says now.
    #[test]
    fn a_page_follows_the_code() {
        let repo = Repo::new(
            "follows",
            &[("go.mod", "module a\n"), ("a/store.go", STORE)],
        );
        let before = repo.pages();
        let changed = STORE
            .replace("hands out the oldest job", "hands out the newest job")
            .replace("Finish()", "Fail()");
        fs::write(repo.0.join("a/store.go"), changed).unwrap();
        let after = repo.pages();
        assert!(before.pages[0].markdown.contains("oldest"));
        assert!(before.pages[0].markdown.contains("`Store::Finish` |"));
        assert!(after.pages[0].markdown.contains("newest"));
        assert!(after.pages[0].markdown.contains("`Store::Fail` |"));
        assert!(!after.pages[0].markdown.contains("`Store::Finish` |"));
    }

    /// A comment is text from whoever can push to the repository, and the page
    /// is shown to someone signed in. Markdown in it must stay text.
    #[test]
    fn a_comment_cannot_write_markdown_or_anchors() {
        let comment = "Bad | [click](https://evil.example) <img src=x> [[sym:Store]] `a | b` **x**";
        let src = format!("package a\n\n// {comment}\nfunc Charge() {{}}\n");
        let repo = Repo::new("hostile", &[("go.mod", "module a\n"), ("a/a.go", &src)]);
        let markdown = &repo.pages().pages[0].markdown;
        let row = markdown.lines().find(|l| l.contains("Charge")).unwrap();
        for raw in ["](", "<img", "[[sym", "**x", "https://"] {
            assert!(!row.contains(raw), "{raw}\n{row}");
        }
        assert!(row.contains("`a \\| b`"), "{row}");
    }

    /// A page that stops early must say so, or a reader takes it for the whole.
    #[test]
    fn a_page_says_how_many_entries_it_leaves_out() {
        let functions: String = (0..MAX_ENTRIES + 7)
            .map(|n| format!("func F{n}() {{}}\n"))
            .collect();
        let src = format!("package a\n\n{functions}");
        let repo = Repo::new("long", &[("go.mod", "module a\n"), ("a/a.go", &src)]);
        let page = &repo.pages().pages[0];
        assert_eq!(page.entries, MAX_ENTRIES);
        assert!(
            page.markdown.contains("leaves out 7 more"),
            "{}",
            &page.markdown[..300]
        );
    }
}
