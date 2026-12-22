//! First contact with a repository, before and after configuration.
#[cfg(test)]
mod overview {
    use serde_json::Value;
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Command, Output};

    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("ply-overview-{name}-{}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn write(&self, path: &str, body: &str) {
            let file = self.0.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, body).unwrap();
        }

        fn run(&self, args: &[&str]) -> Output {
            Command::new(env!("CARGO_BIN_EXE_ply"))
                .current_dir(&self.0)
                .args(args)
                .env("PLY_NO_CACHE", "1")
                .output()
                .unwrap()
        }

        fn text(&self, args: &[&str]) -> String {
            let out = self.run(args);
            assert!(out.status.success(), "{out:?}");
            String::from_utf8(out.stdout).unwrap()
        }

        fn inventory(&self) -> Value {
            let out = self.text(&["overview", "--json"]);
            let report: Value = serde_json::from_str(&out).unwrap();
            let search: Value =
                serde_json::from_str(&self.text(&["search", "topic", "--json"])).unwrap();
            assert_eq!(report["searchable_docs"], search["searched_docs"]);
            assert_eq!(report["unlinked_docs"], search["unlinked_docs"]);
            report
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn first_run_finds_unlinked_specs_without_writing_or_requiring_init() {
        let repo = Repo::new("first");
        repo.write("openspec/specs/auth/spec.md", "# Session tokens\n");
        repo.write(
            "openspec/changes/archive/login/proposal.md",
            "# Old login\n",
        );
        let first = repo.text(&[]);
        assert_eq!(first, repo.text(&["overview"]));
        assert!(first.contains("2 docs · 1 searchable"), "{first}");
        assert!(first.contains("0 of 1"));
        assert!(first.contains("1 doc without a code link"));
        assert!(first.contains("openspec/specs/auth/spec.md"));
        assert!(!first.contains("proposal.md"));
        assert!(first.contains("ply search \"Session tokens\""));
        let report = repo.inventory();
        assert_eq!(report["by_kind"]["spec"], 1);
        assert_eq!(report["inactive_docs"], 1);
        assert_eq!(fs::read_dir(&repo.0).unwrap().count(), 1);
        let init = repo.text(&["init"]);
        assert!(init.ends_with(&first), "{init}");
        assert!(!repo.0.join(".ply").exists());
        assert_eq!(repo.inventory(), report);
    }

    #[test]
    fn a_working_link_counts_once_and_does_not_hide_a_broken_reference() {
        let repo = Repo::new("links");
        repo.write("src/lib.rs", "pub fn login() {}");
        repo.write("docs/a.md", "# Login\n[[sym:login]] [[file:gone.rs]]");
        repo.write("docs/b.md", "[[file:src/lib.rs]]");
        repo.write("docs/c.md", "Mapped only");
        repo.write("docs/d.md", "[[sym:absent]]");
        repo.write("docs/e.md", "[[route:/login]]");
        repo.write(
            ".ply/links.toml",
            r#"
[[links]]
doc = "docs/a.md"
code = ["src/**"]
[[links]]
doc = "docs/c.md"
code = ["src/lib.rs"]
[[links]]
doc = "docs/e.md"
code = ["gone/**"]
"#,
        );
        let report = repo.inventory();
        assert_eq!(report["connected_docs"], 3);
        assert_eq!(report["anchored_docs"], 2);
        assert_eq!(report["mapped_only_docs"], 1);
        assert_eq!(report["unlinked_docs"], 2);
        assert_eq!(report["unresolved_docs"], 3);
        assert_eq!(report["docs"][0]["anchor"], "sym:login");
        assert_eq!(report["docs"][0]["mapping"], "src/**");
        assert_eq!(report["docs"][0]["unresolved"], "file:gone.rs");
        assert_eq!(report["docs"][2]["mapping"], "src/lib.rs");
        assert_eq!(report["docs"][4]["unresolved"], "mapping gone/**");
        let summary = repo.text(&[]);
        assert!(summary.contains("docs/a.md → sym:login"));
        assert!(summary.contains("docs/a.md → file:gone.rs"));
        assert!(summary.contains("ply check"));
    }

    #[test]
    fn summary_respects_retirement_binding_authority_and_explicit_roots() {
        let repo = Repo::new("scope");
        let config =
            "[project]\ndocs = ['docs']\n[agent]\nexclude_kinds = ['scratch', 'invariant']\n";
        repo.write("ply.toml", config);
        repo.write("docs/a.md", "---\nid: old\n---\n# Gone");
        repo.write(
            "docs/b.md",
            "---\nkind: invariant\nsupersedes: [old]\n---\n# Current",
        );
        repo.write("docs/c.md", "---\nkind: scratch\n---\n# Private");
        repo.write("openspec/specs/auth/spec.md", "# Unlisted");
        let report = repo.inventory();
        assert_eq!(report["discovered_docs"], 3);
        assert_eq!(report["inactive_docs"], 1);
        assert_eq!(report["excluded_docs"], 1);
        assert_eq!(report["searchable_docs"], 1);
        assert_eq!(report["docs"][0]["path"], "docs/b.md");
        assert_eq!(report["unlisted_preset_roots"][0], "openspec");
        let out = repo.text(&["init"]);
        assert!(out.contains("already exists") && out.contains("openspec"));
        assert_eq!(fs::read_to_string(repo.0.join("ply.toml")).unwrap(), config);
    }

    #[test]
    fn an_empty_repo_gets_a_next_step_and_an_invalid_repo_does_not_look_empty() {
        let repo = Repo::new("empty");
        assert!(repo.text(&[]).contains("Add a Markdown file"));
        assert_eq!(repo.inventory()["searchable_docs"], 0);
        repo.write("docs/a.md", "---\nkind: invalid\n---\n");
        let out = repo.run(&["overview", "--json"]);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        let init = repo.run(&["init"]);
        assert!(init.status.success());
        assert!(String::from_utf8_lossy(&init.stderr).contains("overview unavailable"));
        assert!(repo.0.join("ply.toml").exists());
    }

    #[test]
    fn suggested_search_is_copyable_and_examples_stay_bounded() {
        let repo = Repo::new("query");
        for i in 0..8 {
            repo.write(
                &format!("docs/{i}.md"),
                "# Reference\n## Purpose\n## Session \"$(date)\" & café\n",
            );
        }
        let report = repo.inventory();
        let query = report["suggested_query"].as_str().unwrap();
        assert_eq!(query, "Session date café");
        let hits: Value = serde_json::from_str(&repo.text(&["search", query, "--json"])).unwrap();
        assert_eq!(hits["view"]["matched"], 8);
        let summary = repo.text(&[]);
        assert!(summary.contains("… and 5 more"));
        assert!(!summary.contains("$(date)"));
        assert_eq!(report["docs"].as_array().unwrap().len(), 8);
    }

    /// The first command that a person runs is the time to learn that Ply
    /// leaves out the folder that holds their docs. A name from the repository
    /// can't write to the terminal.
    #[cfg(unix)]
    #[test]
    fn the_overview_and_init_name_the_markdown_that_ply_does_not_read() {
        let repo = Repo::new("unread");
        repo.write("docs/a.md", "# Billing rules\n");
        repo.write("spec/one.md", "# One\n");
        repo.write("spec/two.md", "# Two\n");
        repo.write("bad\u{1b}[31m.md", "# Bad\n");
        let notice = "Not read · 3 Markdown files outside the doc roots: spec (2), bad�[31m.md";
        assert!(repo.text(&[]).contains(notice), "{}", repo.text(&[]));
        assert_eq!(repo.inventory()["unread_markdown"]["files"], 3);
        assert!(repo.text(&["init"]).contains(notice));
    }
}
