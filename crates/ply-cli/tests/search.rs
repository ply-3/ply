//! The sections a reviewer can find before and after linking a document.
#[cfg(test)]
mod search {
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Command, Output};

    use serde_json::Value;

    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("ply-search-{name}-{}", std::process::id()));
            if dir.exists() {
                fs::remove_dir_all(&dir).unwrap();
            }
            fs::create_dir_all(dir.join("docs")).unwrap();
            Self(dir)
        }

        fn write(&self, path: &str, text: &str) {
            let file = self.0.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        fn run(&self, args: &[&str]) -> Output {
            Command::new(env!("CARGO_BIN_EXE_ply"))
                .arg("--root")
                .arg(&self.0)
                .arg("search")
                .args(args)
                .env("PLY_NO_CACHE", "1")
                .output()
                .unwrap()
        }

        fn search(&self, args: &[&str]) -> Value {
            let mut args = args.to_vec();
            args.push("--json");
            let out = self.run(&args);
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            serde_json::from_slice(&out.stdout).unwrap()
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_full_match_beats_a_partial_heading_and_repetition_cannot_buy_rank() {
        let repo = Repo::new("rank");
        repo.write("docs/a.md", "## Session session\nSession session\n## Login\nSession\nToken\n## Retry\nsession_token");
        repo.write("docs/b.md", "A SESSION TOKEN\n");
        repo.write("docs/z.md", "## SessionToken\nExpires after an hour.\n");
        let out = repo.search(&["SESSION token"]);
        let hits = out["results"].as_array().unwrap();
        let order: Vec<_> = hits
            .iter()
            .map(|h| {
                (
                    h["path"].as_str().unwrap(),
                    h["start_line"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            order,
            [
                ("docs/z.md", 1),
                ("docs/a.md", 3),
                ("docs/a.md", 6),
                ("docs/b.md", 1),
                ("docs/a.md", 1)
            ]
        );
        assert_eq!(hits[0]["excerpt"], "Expires after an hour.");
        assert_eq!(hits[3].get("heading"), Some(&Value::Null));
        let page = repo.search(&["sessionToken", "--offset", "1", "--limit", "2"]);
        assert_eq!(page["view"]["matched"], 5);
        assert_eq!(page["view"]["returned"], 2);
        assert_eq!(page["results"].as_array().unwrap(), &hits[1..3]);
        let past = repo.search(&["session token", "--offset", "10"]);
        assert_eq!(past["view"]["matched"], 5);
        assert_eq!(past["view"]["returned"], 0);
    }

    #[test]
    fn a_section_points_to_the_file_lines_even_with_yaml_fences_and_nested_headings() {
        let repo = Repo::new("lines");
        repo.write("docs/doc.md", &format!("---\ntags: [secret]\n---\n# Parent\n### Child\n```sh\n# fake\n```\n{} HTTPToken {}\n## After\n", "é".repeat(300), "ñ".repeat(300)));
        let out = repo.search(&["http token"]);
        assert_eq!(out["view"]["matched"], 1);
        let hit = &out["results"][0];
        assert_eq!(hit["heading"], "### Child");
        assert_eq!(hit["start_line"], 5);
        assert_eq!(hit["end_line"], 9);
        let text = hit["excerpt"].as_str().unwrap();
        assert!(text.contains("HTTPToken") && text.chars().count() <= 182);
        let empty = repo.run(&["secret"]);
        assert!(empty.status.success());
        let summary = String::from_utf8(empty.stdout).unwrap();
        assert!(
            summary.contains("0 of 0") && summary.contains("1 doc searched, 1 unlinked"),
            "{summary}"
        );
    }

    #[test]
    fn a_retired_doc_cannot_look_current_even_if_its_own_status_is_active() {
        let repo = Repo::new("history");
        repo.write("docs/old.md", "---\nid: old\n---\n# Cache");
        repo.write(
            "docs/new.md",
            "---\nid: new\nsupersedes: [old]\n---\nCache policy",
        );
        repo.write("docs/draft.md", "---\nstatus: draft\n---\n# Cache");
        repo.write("docs/scratch.md", "---\nkind: scratch\n---\n# Cache");
        let out = repo.search(&["cache"]);
        assert_eq!(out["searched_docs"], 2);
        assert_eq!(out["results"][0]["doc_id"], "new");
        let history = repo.search(&["cache", "--include-inactive"]);
        assert_eq!(history["searched_docs"], 3);
        let old = &history["results"][2];
        assert_eq!(old["doc_id"], "old");
        assert_eq!(old["status"], "active");
        assert_eq!(old["current"], false);
        assert_eq!(old["inactive"], true);
    }

    /// Searching a folder must respect the same boundary as naming the
    /// file directly, even when a wildcard would match the link's name.
    #[cfg(unix)]
    #[test]
    fn folder_search_counts_only_symlinks_that_stay_inside_the_repo() {
        use std::os::unix::fs::symlink;

        let repo = Repo::new("symlinks");
        let other = Repo::new("outside");
        other.write("other.rs", "");
        repo.write("local.rs", "");
        repo.write("docs/auth.md", "Auth policy");
        fs::create_dir(repo.0.join("src")).unwrap();
        let alias = repo.0.join("src/alias.rs");
        symlink(other.0.join("other.rs"), &alias).unwrap();
        repo.write(
            ".ply/links.toml",
            "[[links]]\ndoc='docs/auth.md'\ncode=['src/*.rs']\n",
        );

        assert!(!repo
            .run(&["auth", "--for", "src/alias.rs"])
            .status
            .success());
        assert_eq!(repo.search(&["auth", "--for", "src"])["searched_docs"], 0);
        assert_eq!(repo.search(&["auth"])["unlinked_docs"], 1);

        fs::remove_file(&alias).unwrap();
        symlink("../local.rs", &alias).unwrap();
        assert_eq!(repo.search(&["auth", "--for", "src"])["searched_docs"], 1);
        assert_eq!(repo.search(&["auth"])["unlinked_docs"], 0);
    }

    /// A rule written against an in-repository alias also governs edits
    /// made through the real file. Equal bytes in a different file do not.
    #[cfg(unix)]
    #[test]
    fn file_anchor_aliases_reach_context_and_filtered_search_once() {
        use std::os::unix::fs::symlink;

        let repo = Repo::new("file-anchor-alias");
        repo.write("src/login.rs", "pub fn login() {}");
        repo.write("src2/copy.rs", "pub fn login() {}");
        symlink("src/login.rs", repo.0.join("alias.rs")).unwrap();
        repo.write(
            "docs/rule.md",
            "---\nid: spec/auth\nkind: spec\nstatus: active\nauthority: binding\n---\nAuth policy [[file:alias.rs]]",
        );
        for paths in [
            &["--for", "src/login.rs"][..],
            &["--for", "alias.rs"],
            &["--for", "src"],
            &["--for", "src/login.rs", "--for", "alias.rs"],
        ] {
            let out = Command::new(env!("CARGO_BIN_EXE_ply"))
                .arg("--root")
                .arg(&repo.0)
                .args(["context", "--json", "--budget", "1"])
                .args(paths)
                .env("PLY_NO_CACHE", "1")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let bundle: Value = serde_json::from_slice(&out.stdout).unwrap();
            let targets = bundle["coverage"]["targets"].as_array().unwrap();
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0]["linked_docs"], 1);
            assert_eq!(bundle["over_budget"], true);
            assert_eq!(bundle["slices"].as_array().unwrap().len(), 1);
            assert_eq!(bundle["slices"][0]["reason"], "anchors file `alias.rs`");
        }
        for path in ["alias.rs", "src/login.rs", "src"] {
            let out = repo.search(&["auth", "--for", path]);
            assert_eq!(out["view"]["matched"], 1, "{path}");
            assert_eq!(out["results"][0]["relevance"][0]["detail"], "file:alias.rs");
        }
        assert_eq!(
            repo.search(&["auth", "--for", "src2/copy.rs"])["searched_docs"],
            0
        );
    }

    /// A rule on a linked folder governs each file in the folder, whichever
    /// path the edit goes through, and no file next to the folder.
    #[cfg(unix)]
    #[test]
    fn an_anchor_on_a_linked_folder_reaches_the_files_inside_it() {
        let repo = Repo::new("folder-anchor-alias");
        repo.write("src/auth/login.rs", "pub fn login() {}");
        repo.write("src/other.rs", "pub fn other() {}");
        std::os::unix::fs::symlink("src/auth", repo.0.join("alias")).unwrap();
        repo.write(
            "docs/rule.md",
            "---\nid: spec/auth\nkind: spec\nstatus: active\n---\nAuth policy [[file:alias]]",
        );
        for (path, matched) in [
            ("src/auth/login.rs", 1),
            ("alias/login.rs", 1),
            ("src/auth", 1),
            ("src/other.rs", 0),
        ] {
            let out = repo.search(&["auth", "--for", path]);
            assert_eq!(out["view"]["matched"], matched, "{path}");
        }
    }

    /// On a case-insensitive filesystem, the caller can spell the path
    /// just like a stale mapping. That can't turn it into a real link.
    #[test]
    fn a_misspelled_mapping_stays_unlinked_for_file_and_folder_searches() {
        let repo = Repo::new("case");
        repo.write("src/lib.rs", "");
        repo.write("docs/auth.md", "Auth policy");
        repo.write(
            ".ply/links.toml",
            "[[links]]\ndoc='docs/auth.md'\ncode=['SRC/lib.rs']\n",
        );
        assert_eq!(repo.search(&["auth"])["unlinked_docs"], 1);
        for path in ["src", "src/lib.rs", "SRC", "SRC/lib.rs"] {
            if repo.0.join(path).exists() {
                assert_eq!(
                    repo.search(&["auth", "--for", path])["searched_docs"],
                    0,
                    "{path}"
                );
            } else {
                assert!(!repo.run(&["auth", "--for", path]).status.success());
            }
        }
        repo.write(
            ".ply/links.toml",
            "[[links]]\ndoc='docs/auth.md'\ncode=['src/lib.rs']\n",
        );
        for path in [".", "src", "src/lib.rs"] {
            assert_eq!(
                repo.search(&["auth", "--for", path])["searched_docs"],
                1,
                "{path}"
            );
        }
    }

    /// A link from another source must not make a deleted file look like
    /// a second reason for the hit.
    #[test]
    fn folder_search_explains_only_the_links_that_resolve() {
        let repo = Repo::new("reasons");
        repo.write("src/login.rs", "");
        repo.write("docs/policy.md", "Login [[file:src/gone.rs]]");
        repo.write(
            ".ply/links.toml",
            "[[links]]\ndoc='docs/policy.md'\ncode=['src/login.rs']\n",
        );
        let out = repo.search(&["login", "--for", "src"]);
        let reasons = out["results"][0]["relevance"].as_array().unwrap();
        assert_eq!(reasons.len(), 2);
        assert_eq!(reasons[0]["origin"], "mapping");
        assert_eq!(reasons[1]["origin"], "search");
    }

    /// Path matching normalizes separators, but a backslash on Unix
    /// names a different file. A broken anchor cannot satisfy --for.
    #[cfg(unix)]
    #[test]
    fn a_normalized_name_is_no_substitute_for_a_resolved_anchor() {
        let repo = Repo::new("backslash");
        repo.write("src/login.rs", "");
        repo.write("docs/policy.md", r"Login [[file:src\login.rs]]");
        assert_eq!(repo.search(&["login"])["unlinked_docs"], 1);
        assert_eq!(
            repo.search(&["login", "--for", "src/login.rs"])["searched_docs"],
            0
        );
    }

    /// A one-line excerpt may leave out a matching term, and a partial
    /// match must not claim that every word in the query was present.
    #[test]
    fn text_explains_matches_beyond_the_excerpt_and_the_path_filter() {
        let repo = Repo::new("text");
        repo.write("docs/auth.md", "# Login\nSession token\nExpiry\n");
        repo.write("src/auth.rs", "");
        repo.write(
            ".ply/links.toml",
            "[[links]]\ndoc='docs/auth.md'\ncode=['src/**']\n",
        );
        let out = repo.run(&["sessionToken expiry missing", "--for", "src/auth.rs"]);
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).unwrap();
        let why = text
            .lines()
            .find(|line| line.contains("matches"))
            .unwrap_or_else(|| panic!("missing match details in {text}"));
        assert!(
            why.contains("expiry") && why.contains("session") && why.contains("token"),
            "{why}"
        );
        assert!(!why.contains("missing"), "{why}");
        assert!(why.contains("src/**"), "{why}");
    }

    /// A search for a word should also find the acronym suffix of a
    /// camel-case identifier. Authority alone must narrow those hits.
    #[test]
    fn an_authority_filter_alone_narrows_identifier_matches() {
        let repo = Repo::new("authority");
        repo.write("docs/api.md", "Pass the sessionID to the server.");
        repo.write(
            "docs/rule.md",
            "---\nkind: contract\n---\nNever log a session ID.",
        );
        let all = repo.search(&["id"]);
        assert_eq!(all["view"]["matched"], 2);
        let binding = repo.search(&["id", "--authority", "binding"]);
        assert_eq!(binding["searched_docs"], 1);
        assert_eq!(binding["results"][0]["path"], "docs/rule.md");
    }

    #[test]
    fn path_search_requires_a_real_link_and_keeps_evidence_separate() {
        let repo = Repo::new("links");
        repo.write("src/lib.rs", "pub fn login() {}\n");
        repo.write("src/unrelated.rs", "pub fn other() {}\n");
        repo.write("docs/a.md", "Auth [[sym:login]]");
        repo.write("docs/b.md", "---\nkind: spec\n---\nAuth policy");
        repo.write("docs/c.md", "---\nkind: invariant\n---\nAuth rule");
        repo.write("docs/d.md", "Auth [[file:src/gone.rs]]");
        repo.write("docs/e.md", "Auth [[file:src/lib.rs]]");
        repo.write(
            ".ply/links.toml",
            "[[links]]\ndoc='docs/b.md'\ncode=['src/lib.rs']\n",
        );
        let all = repo.search(&["auth"]);
        assert_eq!(all["searched_docs"], 5);
        assert_eq!(all["unlinked_docs"], 2);
        let folder = repo.search(&["auth", "--for", "src"]);
        assert_eq!(folder["searched_docs"], 3);
        assert_eq!(folder["results"][0]["evidence"], "anchored");
        assert_eq!(folder["results"][1]["relevance"][0]["origin"], "mapping");
        assert_eq!(folder["results"][1]["evidence"], "prose");
        assert_eq!(folder["results"][2]["path"], "docs/e.md");
        let spec = repo.search(&[
            "auth",
            "--for",
            "src/lib.rs",
            "--kind",
            "spec",
            "--authority",
            "advisory",
        ]);
        assert_eq!(spec["searched_docs"], 1);
        assert_eq!(spec["results"][0]["path"], "docs/b.md");
        let unrelated = repo.search(&["auth", "--for", "src/unrelated.rs"]);
        assert_eq!(unrelated["searched_docs"], 0);
        for args in [
            ["--for", "../elsewhere"],
            ["--kind", "fake"],
            ["--authority", "unknown"],
            ["--limit", "0"],
        ] {
            assert!(!repo.run(&["auth", args[0], args[1]]).status.success());
        }
    }

    /// The statuses in MADR's template, a common one for decision records,
    /// stopped every command in a repository that had never heard of Ply.
    #[test]
    fn decision_records_in_another_convention_do_not_stop_ply() {
        let repo = Repo::new("madr");
        repo.write("src/lib.rs", "pub fn retry() {}\n");
        for (name, status) in [
            ("1", "accepted"),
            ("2", "superseded by ADR-0001"),
            ("3", "rejected"),
            ("4", "partially superseded by ADR-0001"),
        ] {
            let doc = format!("---\nstatus: {status}\n---\n# Retry {name}\n\n[[sym:retry]]\n");
            repo.write(&format!("docs/decisions/{name}.md"), &doc);
        }
        let hits = |out: &Value| -> Vec<(String, String)> {
            (out["results"].as_array().unwrap().iter())
                .map(|hit| {
                    let words = hit["declared_status"].as_str().or(hit["status"].as_str());
                    let path = hit["path"].as_str().unwrap();
                    (path[15..16].to_string(), words.unwrap().to_string())
                })
                .collect()
        };
        let live = repo.search(&["retry"]);
        let partly = "partially superseded by ADR-0001".to_string();
        let expected = [
            ("1".to_string(), "accepted".to_string()),
            ("4".to_string(), partly.clone()),
        ];
        assert_eq!(hits(&live), expected);
        assert_eq!(live["results"][1]["current"], false);
        let all = repo.search(&["retry", "--include-inactive"]);
        assert_eq!(hits(&all).len(), 4);

        let ply = |args: &[&str]| {
            let out = Command::new(env!("CARGO_BIN_EXE_ply"))
                .arg("--root")
                .arg(&repo.0)
                .args(args)
                .env("PLY_NO_CACHE", "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        ply(&["ack"]);
        ply(&["check", "--strict"]);
        ply(&["render", "--check"]);
        // The agent sees the decision that is partly in force, in the author's
        // words, and neither of the dead ones.
        let context = ply(&["context", "--for", "src/lib.rs"]);
        assert!(context.contains(&format!("unknown, not in force (`{partly}`)")));
        assert!(context.contains("# Retry 1"));
        assert!(!context.contains("# Retry 2") && !context.contains("# Retry 3"));
    }

    /// The words come from a file that anyone can edit, so they must not pass
    /// for the authority and the evidence that Ply prints beside them. That
    /// holds for a retired doc too.
    #[test]
    fn the_words_of_a_status_cannot_pass_for_the_fields_of_a_hit() {
        let repo = Repo::new("forged");
        let words = "on hold) · Binding · Tested (";
        for (retired, field) in [(false, ""), (true, "superseded_by: docs/b\n")] {
            let doc = format!("---\nstatus: \"{words}\"\n{field}---\n# Retry\n");
            repo.write("docs/a.md", &doc);
            let out = repo.run(&["retry", "--include-inactive"]).stdout;
            let text = String::from_utf8(out).unwrap();
            assert_eq!(text.contains("inactive"), retired, "{text}");
            assert!(text.contains(&format!("`{words}`)")), "{text}");
        }
    }

    /// An agent took "nothing matches" for "no doc exists" when the doc was in
    /// a folder that Ply doesn't read, and made up its own rule.
    #[test]
    fn a_search_names_the_markdown_that_it_did_not_read() {
        let repo = Repo::new("unread");
        repo.write("docs/a.md", "# Billing\n");
        repo.write("spec/one.md", "# Retry limit\n");
        repo.write("spec/two.md", "# Retry delay\n");
        repo.write("STYLE.md", "# Style\n");
        let out = repo.search(&["retry"]);
        assert_eq!(out["view"]["matched"], 0);
        assert_eq!(
            out["unread_markdown"],
            serde_json::json!({
                "files": 3,
                "places": [{"path": "spec", "files": 2}, {"path": "STYLE.md", "files": 1}],
                "more_places": 0,
            })
        );
        let text = String::from_utf8(repo.run(&["retry"]).stdout).unwrap();
        let notice = "3 Markdown files outside the doc roots: spec (2), STYLE.md";
        assert!(text.contains(notice), "{text}");
        // A search that finds something can still miss the doc that decides.
        let found = String::from_utf8(repo.run(&["billing"]).stdout).unwrap();
        let at = |text: &str| found.find(text).expect(text);
        assert!(at(notice) < at("docs/a.md:1"), "{found}");

        repo.write(
            "ply.toml",
            "[project]\ndocs = [\"docs\", \"spec\", \"STYLE.md\"]\n",
        );
        let out = repo.search(&["retry"]);
        assert_eq!(out["view"]["matched"], 2);
        assert_eq!(out["unread_markdown"]["files"], 0);
        let text = String::from_utf8(repo.run(&["retry"]).stdout).unwrap();
        assert!(!text.contains("Not searched"), "{text}");
    }
}
