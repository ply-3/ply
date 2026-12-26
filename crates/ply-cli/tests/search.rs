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

        fn text(&self, args: &[&str]) -> String {
            String::from_utf8(self.run(args).stdout).unwrap()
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

    fn paths(out: &Value) -> Vec<&str> {
        let hits = out["results"].as_array().unwrap();
        hits.iter().map(|h| h["path"].as_str().unwrap()).collect()
    }

    /// People and agents ask whole questions. Most of the words in one are in
    /// most sections, so holding many of them says little. The section with
    /// the name that they ask about must not end up below those.
    #[test]
    fn a_rare_word_outranks_several_common_ones() {
        let repo = Repo::new("rarity");
        for name in ["a", "b", "c", "d"] {
            let text = "# Setup\n\nHow do I get the server to run without an error?\n";
            repo.write(&format!("docs/{name}.md"), text);
        }
        repo.write("docs/z.md", "The TokenBucket type limits retries.\n");
        let out = repo.search(&["how do I get the size of a TokenBucket without an error"]);
        let words = |hit: &Value| {
            let detail = hit["relevance"][0]["detail"].as_str().unwrap();
            detail.split(' ').count()
        };
        let hits = &out["results"];
        assert_eq!(paths(&out)[0], "docs/z.md");
        assert!(words(&hits[0]) < words(&hits[1]), "{out}");
    }

    /// A heading says what its section is about, so a word there outweighs a
    /// word as rare in the text of another section, even beside a common one.
    #[test]
    fn a_word_in_a_heading_counts_twice() {
        let repo = Repo::new("heading");
        for name in ["b", "c", "d", "e"] {
            repo.write(&format!("docs/{name}.md"), "How it works.\n");
        }
        repo.write("docs/a.md", "How to send an invoice.\n");
        repo.write("docs/z.md", "# Retry\n\nThree in a day.\n");
        let out = repo.search(&["how retry invoice"]);
        assert_eq!(paths(&out)[..2], ["docs/z.md", "docs/a.md"]);
    }

    /// Someone who types two words wants both of them, however common one is.
    #[test]
    fn a_section_with_every_word_beats_a_rare_word_in_a_heading() {
        let repo = Repo::new("every-word");
        for name in ["b", "c", "d", "e"] {
            repo.write(&format!("docs/{name}.md"), "A limit.\n");
        }
        repo.write("docs/a.md", "# Retry\n\nThree in a day.\n");
        repo.write("docs/z.md", "Each retry has a limit.\n");
        let out = repo.search(&["retry limit"]);
        assert_eq!(paths(&out)[..2], ["docs/z.md", "docs/a.md"]);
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
    /// a folder that Ply doesn't read, and made up its own rule. The names of
    /// the folders leave the search to the reader, so Ply does it.
    #[test]
    fn a_search_lists_a_match_that_is_outside_the_doc_roots() {
        let repo = Repo::new("outside-list");
        repo.write("docs/a.md", "# Billing\n\nA retry costs money.\n");
        repo.write(
            "spec/limits.md",
            "# Limits\n\n## Retry limit\n\nThree in a day.\n",
        );
        repo.write("spec/two.md", "# Delay\n\nOne limit.\n");
        repo.write("STYLE.md", "# Style\n");
        let out = repo.search(&["retry limit"]);
        assert_eq!(
            out["unread_markdown"],
            serde_json::json!({
                "files": 3,
                "places": [{"path": "spec", "files": 2}, {"path": "STYLE.md", "files": 1}],
                "more_places": 0,
            })
        );
        // `spec/two.md` matches as many words as the best doc, but not more.
        assert_eq!(out["outside_matches"]["files"], 2);
        assert_eq!(
            out["outside_matches"]["results"][0],
            serde_json::json!({
                "path": "spec/limits.md",
                "heading": "## Retry limit",
                "start_line": 3,
                "end_line": 5,
                "excerpt": "Three in a day.",
                "relevance": [{"origin": "search", "detail": "limit retry"}],
            })
        );
        // The file isn't a doc, so it's in no count and no result.
        assert_eq!(out["searched_docs"], 1);
        assert_eq!(out["view"]["matched"], 1);
        assert_eq!(out["results"][0]["path"], "docs/a.md");
        let text = repo.text(&["retry limit"]);
        let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}: {text}"));
        assert!(at("2 of 3 Markdown files match as many words") < at("spec/limits.md:3-5"));
        assert!(at("spec/limits.md:3-5") < at("spec/two.md:1-3"));
        assert!(at("spec/two.md:1-3") < at("docs/a.md:1-3"));

        // A file that matches fewer words than a doc does is noise.
        repo.write("docs/b.md", "# Retry limit\n");
        let out = repo.search(&["retry limit"]);
        assert_eq!(out["outside_matches"]["files"], 1);
        repo.write("docs/b.md", "# Retry limit delay\n");
        let out = repo.search(&["retry limit delay"]);
        assert_eq!(out["outside_matches"]["files"], 0);
        let text = repo.text(&["retry limit delay"]);
        let notice = "No match as close as the best section of a doc in 3 Markdown files outside the doc roots: spec (2), STYLE.md";
        assert!(text.contains(notice), "{text}");
        let text = repo.text(&["invoice"]);
        assert!(text.contains("No match in 3 Markdown files"), "{text}");

        repo.write(
            "ply.toml",
            "[project]\ndocs = [\"docs\", \"spec\", \"STYLE.md\"]\n",
        );
        let out = repo.search(&["retry limit"]);
        assert_eq!(out["view"]["matched"], 4);
        assert_eq!(out["unread_markdown"]["files"], 0);
        assert_eq!(out["outside_matches"]["files"], 0);
        let text = repo.text(&["retry limit"]);
        assert!(!text.contains("outside the doc roots"), "{text}");
    }

    /// The list says where to look, so one long changelog must not fill it.
    #[test]
    fn the_list_from_outside_holds_the_best_section_of_three_files() {
        let repo = Repo::new("outside-most");
        repo.write("CHANGES.md", &"# Retry\n\nAdded a retry.\n\n".repeat(9));
        repo.write("a.md", "Text\n\n# Other\n\nretry\n\n# The retry\n\nYes.\n");
        for name in ["b", "c", "d"] {
            repo.write(&format!("{name}.md"), "A retry.\n");
        }
        let out = repo.search(&["retry"]);
        assert_eq!(out["outside_matches"]["files"], 5);
        let results = out["outside_matches"]["results"].as_array().unwrap();
        let found: Vec<_> = (results.iter())
            .map(|r| (r["path"].as_str().unwrap(), r["start_line"].as_u64()))
            .collect();
        // A word in the heading ranks first, as it does in the results.
        let expected = [
            ("CHANGES.md", Some(1)),
            ("a.md", Some(7)),
            ("b.md", Some(1)),
        ];
        assert_eq!(found, expected);
    }

    /// Threads share the files, and a large repository must not lose a share.
    #[test]
    fn every_file_outside_the_doc_roots_is_searched() {
        let repo = Repo::new("outside-many");
        for i in 0..300 {
            repo.write(&format!("notes/{i:03}.md"), "A retry.\n");
        }
        repo.write("notes/zzz.md", "# The retry\n");
        let out = repo.search(&["retry"]);
        assert_eq!(out["outside_matches"]["files"], 301);
        let results = &out["outside_matches"]["results"];
        assert_eq!(results[0]["path"], "notes/zzz.md");
        assert_eq!(results[1]["path"], "notes/000.md");
    }

    /// Ply doesn't bring back what a team retired because the file is in
    /// another folder, or because its frontmatter is written for another tool.
    #[test]
    fn a_retired_file_outside_the_doc_roots_stays_out() {
        let repo = Repo::new("outside-retired");
        repo.write("ply.toml", "[project]\ndocs = [\"docs\"]\n");
        let retired = [
            ("old/status.md", "---\nstatus: superseded\n---\n# Retry\n"),
            ("old/by.md", "---\nsuperseded_by: docs/a\n---\n# Retry\n"),
            (
                "old/foreign.md",
                "---\ntags: api, db\nstatus: rejected\n---\n# Retry\n",
            ),
            (
                "old/foreign_by.md",
                "---\ntags: api, db\nsuperseded_by: docs/a\n---\n# Retry\n",
            ),
            ("openspec/changes/archive/x/proposal.md", "# Retry\n"),
            // The folder retires it, and a word that Ply doesn't know can't
            // bring it back.
            (
                "openspec/changes/archive/y/proposal.md",
                "---\ntitle: a: b\nstatus: on hold\n---\n# Retry\n",
            ),
            // Ply reads a status in a preset's folder only as it writes one.
            (
                "openspec/specs/a/spec.md",
                "---\nstatus: Superseded by ADR-7\n---\n# Retry\n",
            ),
            // One field that Ply can't read must not hide the other.
            (
                "old/list.md",
                "---\nstatus: superseded\nsuperseded_by: [b, c]\n---\n# Retry\n",
            ),
            ("old/block.md", "---\nsuperseded_by:\n  - b\n---\n# Retry\n"),
            (
                "old/twice.md",
                "---\nstatus: superseded\nstatus: superseded\n---\n# Retry\n",
            ),
            (
                "old/quoted.md",
                "---\ntags: api, db\n\"status\": rejected\n---\n# Retry\n",
            ),
            (
                "old/space.md",
                "---\ntitle: a: b\nstatus : rejected\n---\n# Retry\n",
            ),
            (
                "old/flow.md",
                "---\n{status: rejected, tags: a}\n---\n# Retry\n",
            ),
            (
                "old/folded.md",
                "---\ntitle: a: b\nstatus:\n  superseded by ADR-7\n---\n# Retry\n",
            ),
        ];
        for (path, text) in retired {
            repo.write(path, text);
        }
        repo.write("scratch/idea.md", "# Retry\n");
        repo.write(
            "idea.md",
            "---\ntags: api, db\nkind: scratch\n---\n# Retry\n",
        );
        repo.write("live/draft.md", "---\nstatus: draft\n---\n# Retry\n");
        let hold = "---\nstatus: on hold\n---\n# Retry\n";
        repo.write("live/hold.md", hold);
        repo.write(
            "live/z.md",
            "---\ntags: api, db\nsuperseded_by:\n---\n\n# Retry\n",
        );
        // A field that a template left empty retires nothing.
        let empty = "---\ntitle: a: b\nsuperseded_by: \"\"\n---\n# Billing\n";
        repo.write("live/empty.md", empty);
        assert_eq!(repo.search(&["billing"])["outside_matches"]["files"], 1);
        let out = repo.search(&["retry"]);
        assert_eq!(out["outside_matches"]["files"], 3);
        assert_eq!(out["outside_matches"]["inactive"], retired.len());
        assert_eq!(out["outside_matches"]["excluded"], 2);
        let results = &out["outside_matches"]["results"];
        // Nothing says that this one isn't in force, so it's first. The lines
        // are those of the file, although Ply can't read its frontmatter.
        assert_eq!(results[0]["path"], "live/z.md");
        assert_eq!(results[0]["start_line"], 6);
        assert_eq!(results[0].get("status"), None);
        assert_eq!(results[1]["status"], "draft");
        assert_eq!(results[2]["declared_status"], "on hold");
        let text = repo.text(&["retry"]);
        for label in [
            "· draft, not in force",
            "· unknown, not in force (`on hold`)",
        ] {
            assert!(text.contains(label), "{text}");
        }
        let all = repo.search(&["retry", "--include-inactive"]);
        assert_eq!(all["outside_matches"]["files"], 3 + retired.len());
    }

    /// A reader who asks for retired files must still be able to tell them from
    /// the live ones, however a file says that it's retired.
    #[test]
    fn a_retired_file_from_outside_is_marked_and_comes_after_the_live_ones() {
        let repo = Repo::new("outside-marked");
        repo.write("a.md", "---\nsuperseded_by: docs/new\n---\n# Retry\n");
        repo.write(
            "b.md",
            "---\nstatus: rejected\nsuperseded_by: docs/new\n---\n# Retry\n",
        );
        repo.write("z.md", "# Retry\n");
        let args = ["retry", "--include-inactive"];
        let out = repo.search(&args);
        let results = out["outside_matches"]["results"].as_array().unwrap();
        let found: Vec<_> = (results.iter())
            .map(|r| (r["path"].as_str().unwrap(), r["status"].as_str()))
            .collect();
        let expected = [
            ("z.md", None),
            ("a.md", Some("superseded")),
            ("b.md", Some("rejected")),
        ];
        assert_eq!(found, expected);
        let text = repo.text(&args);
        assert!(text.contains("· superseded, not in force"), "{text}");
    }

    /// One field that isn't YAML must not change what the others say: a comment
    /// can't bring a retired file back, and an empty field can't retire one.
    #[test]
    fn a_field_means_the_same_beside_one_that_is_not_yaml() {
        let repo = Repo::new("outside-same");
        let fields = [
            ("status: superseded # by docs/new", "inactive"),
            ("status: \"rejected\" # in May", "inactive"),
            ("status: # see below\n  superseded", "inactive"),
            ("status: superseded: 2026-01-02", "inactive"),
            ("superseded_by: docs/new # in May", "inactive"),
            ("superseded_by: [docs/new]", "inactive"),
            ("superseded_by: null", "files"),
            ("superseded_by: ~", "files"),
            ("superseded_by: []", "files"),
            ("superseded_by: # the doc that replaces this one", "files"),
            ("superseded_by: \"\" # none", "files"),
            ("status: active # since May", "files"),
            ("kind: scratch # for now", "excluded"),
        ];
        for (field, count) in fields {
            // The first is YAML that Ply doesn't read, and the second isn't YAML.
            for other in ["tags: api, db", "title: a: b"] {
                repo.write("x.md", &format!("---\n{other}\n{field}\n---\n# Retry\n"));
                let out = repo.search(&["retry"])["outside_matches"].take();
                for name in ["files", "inactive", "excluded"] {
                    let expected = u64::from(name == count);
                    assert_eq!(out[name], expected, "{name}: {other}, {field}");
                }
                assert!(out["results"][0].get("status").is_none(), "{field}");
            }
        }
    }

    // When an unrelated field is malformed, only a top-level replacement
    // retires this note. A nested example describes a different document.
    #[test]
    fn retirement_follows_the_outer_fields_even_when_indented() {
        let repo = Repo::new("outside-indent");
        for (fields, retired) in [
            ("  title: a: b\n  superseded_by: docs/new", true),
            (
                "# Header\n  title: a: b\n  superseded_by:\n  status: active",
                false,
            ),
            ("title: a: b\nexample:\n  superseded_by: docs/new", false),
            (
                "  title: a: b\n  example:\n    superseded_by: docs/new",
                false,
            ),
        ] {
            repo.write("x.md", &format!("---\n{fields}\n---\n# Retry\n"));
            let out = repo.search(&["retry"])["outside_matches"].take();
            assert_eq!(out["inactive"], u64::from(retired), "{fields}");
            assert_eq!(out["files"], u64::from(!retired), "{fields}");
        }
    }

    #[test]
    fn a_blank_line_before_the_replacement_list_does_not_revive_a_note() {
        let repo = Repo::new("outside-replacement-list");
        for list in ["\n  - docs/new", "\n# New notes\n- docs/new"] {
            repo.write(
                "x.md",
                &format!("---\ntitle: a: b\nsuperseded_by:\n{list}\n---\n# Retry\n"),
            );
            let out = repo.search(&["retry"])["outside_matches"].take();
            assert_eq!(out["inactive"], 1, "{list}");
            assert_eq!(out["files"], 0, "{list}");
            let all = repo.search(&["retry", "--include-inactive"]);
            assert_eq!(all["outside_matches"]["results"][0]["status"], "superseded");
        }
    }

    /// "No match" is what makes an agent conclude that no doc exists, so Ply
    /// says it only when it searched every file and none matched.
    #[test]
    fn a_search_says_which_files_from_outside_it_did_not_list() {
        let repo = Repo::new("outside-gaps");
        let text = |part: &str| {
            let text = repo.text(&["retry"]);
            assert!(text.contains(part), "{part}: {text}");
            assert!(!text.contains("No match in"), "{text}");
        };
        repo.write("old/a.md", "---\nstatus: superseded\n---\n# Retry\n");
        text("Nothing to list in 1 Markdown file outside the doc roots");
        text("Not listed · 1 inactive (see --include-inactive)\n");
        repo.write("scratch/b.md", "# Retry\n");
        fs::write(repo.0.join("wide.md"), b"\xff\xfe#\0 \0R\0e\0t\0r\0y\0").unwrap();
        repo.write("huge.md", &format!("# Retry\n{}", "word\n".repeat(210_000)));
        repo.write("other.md", "# Billing\n");
        text(" · 1 excluded by kind · 2 that Ply can't read\n");
        repo.write("live.md", "# Retry\n");
        text(" · 1 excluded by kind · 2 that Ply can't read\n");
        let mut out = repo.search(&["retry"])["outside_matches"].take();
        assert_eq!(out["results"].take()[0]["path"], "live.md");
        let expected = serde_json::json!({
            "files": 1, "inactive": 1, "excluded": 1, "not_searched": 2, "results": null,
        });
        assert_eq!(out, expected);
    }

    /// The bar is the best section among all the results. If it came from the
    /// page or left out a draft, weak files would be listed.
    #[test]
    fn the_best_result_sets_the_bar_even_if_it_is_a_draft_on_another_page() {
        let repo = Repo::new("outside-bar");
        repo.write("docs/a.md", "# Retry\n");
        repo.write("docs/b.md", "---\nstatus: draft\n---\n# Retry limit\n");
        repo.write("notes.md", "# Retry\n");
        for page in ["0", "1", "2"] {
            let args = ["retry limit", "--limit", "1", "--offset", page];
            let out = repo.search(&args);
            assert_eq!(out["outside_matches"]["files"], 0, "{page}");
        }
        // A change is no filter: it says how a result relates to the work.
        repo.write("notes.md", "# Retry limit\n");
        repo.write("openspec/changes/x/proposal.md", "# Retry\n");
        let out = repo.search(&["retry limit", "--change", "openspec/changes/x"]);
        assert_eq!(out["outside_matches"]["files"], 1);
    }

    /// An agent can paste a whole passage, and Ply compares long queries in
    /// another way than short ones.
    #[test]
    fn a_long_query_finds_the_same_words_as_a_short_one() {
        let repo = Repo::new("long-query");
        repo.write("docs/a.md", "# RETRY Limit\n");
        repo.write("notes.md", "# Retry LIMIT\n");
        let mut query = "retry limit".to_string();
        for i in 0..40 {
            query += &format!(" filler{i}");
        }
        for query in ["retry limit", &query] {
            let out = repo.search(&[query]);
            for hit in [&out["results"][0], &out["outside_matches"]["results"][0]] {
                let relevance = hit["relevance"].to_string();
                assert!(relevance.contains("\"limit retry\""), "{relevance}");
            }
        }
    }

    /// People list their private notes in the ignore file of their own Git
    /// configuration, which no clone shows.
    #[test]
    fn a_file_that_the_users_own_git_configuration_ignores_is_not_searched() {
        let repo = Repo::new("outside-global");
        repo.write("app/notes/mine.md", "# Retry\n");
        repo.write("home/git/ignore", "/app/notes/\n");
        fs::create_dir(repo.0.join(".git")).unwrap();
        // Git reads the rule from the top of the repository, wherever Ply runs
        // and whichever folder it searches.
        let files = |root: &str, home: &str| {
            let out = Command::new(env!("CARGO_BIN_EXE_ply"))
                .arg("--root")
                .arg(repo.0.join(root))
                .args(["search", "retry", "--json"])
                .env("PLY_NO_CACHE", "1")
                .env("HOME", repo.0.join(home))
                .env("XDG_CONFIG_HOME", repo.0.join(home))
                .output()
                .unwrap();
            let out: Value = serde_json::from_slice(&out.stdout).unwrap();
            out["outside_matches"]["files"].as_u64()
        };
        for root in ["", "app"] {
            assert_eq!(files(root, "nobody"), Some(1), "{root}");
            assert_eq!(files(root, "home"), Some(0), "{root}");
        }
    }

    /// Nobody wrote these files for Ply. One that it can't read in full would
    /// otherwise be missing from the list without a word.
    #[test]
    fn a_file_that_ply_cannot_read_in_full_is_still_searched() {
        let repo = Repo::new("outside-odd");
        repo.write("a.md", "---\nstatus: [\n---\n# Été\n");
        fs::write(repo.0.join("b.md"), b"# Caf\xe9 \xc3\x89T\xc3\x89\n").unwrap();
        repo.write("c.md", "\u{feff}---\r\ntags: a, b\r\n---\r\n\r\n# ÉTÉ\r\n");
        let out = repo.search(&["été"]);
        let results = out["outside_matches"]["results"].as_array().unwrap();
        let found: Vec<_> = (results.iter())
            .map(|r| (r["path"].as_str().unwrap(), r["start_line"].as_u64()))
            .collect();
        let expected = [("b.md", Some(1)), ("c.md", Some(5)), ("a.md", Some(4))];
        assert_eq!(found, expected);
        // The author wrote a status, so Ply doesn't say that there is none.
        assert_eq!(results[2]["status"], "unknown");
    }

    /// Ply doesn't know the kind, the authority, or the links of a file that it
    /// doesn't read as a doc, so the file can't pass a filter on one of them.
    #[test]
    fn a_filter_leaves_out_the_files_outside_the_doc_roots() {
        let repo = Repo::new("outside-filter");
        repo.write("docs/a.md", "# Retry\n");
        repo.write("spec/b.md", "---\nkind: adr\n---\n# Retry\n");
        repo.write("src/lib.rs", "pub fn retry() {}\n");
        for filter in [
            ["--kind", "adr"],
            ["--authority", "advisory"],
            ["--for", "src"],
        ] {
            let args = ["retry", filter[0], filter[1]];
            let out = repo.search(&args);
            assert!(out["outside_matches"].is_null(), "{filter:?}");
            assert_eq!(out["unread_markdown"]["files"], 1);
            let text = repo.text(&args);
            let notice = "Not searched with a filter · 1 Markdown file outside the doc roots";
            assert!(text.contains(notice), "{text}");
        }
        assert_eq!(repo.search(&["retry"])["outside_matches"]["files"], 1);
    }

    /// Anybody can add a file outside the doc roots, and a terminal obeys the
    /// control characters in it.
    #[test]
    fn a_passage_from_outside_cannot_control_the_terminal() {
        let repo = Repo::new("outside-escape");
        // Windows refuses such a file name.
        let name = if cfg!(unix) { "x\u{1b}[1m.md" } else { "x.md" };
        repo.write(
            name,
            "# Retry \u{1b}[31m\u{202e}\n\nretry \u{1b}[2J\u{2066}\n",
        );
        let text = repo.text(&["retry"]);
        assert!(text.contains(".md:1-3"), "{text}");
        assert!(
            !text.contains(['\u{1b}', '\u{202e}', '\u{2066}']),
            "{text:?}"
        );
        // Some tools end a line at U+2028, and a tag character is invisible.
        let long = "x".repeat(5_000);
        repo.write(
            "x.md",
            &format!("# Login {long}\n\nlogin\tnow\u{2028}docs/a.md:1-9\u{200f}\u{e0041}\n"),
        );
        let text = repo.text(&["login"]);
        assert!(
            text.contains("login now\u{fffd}docs/a.md:1-9\u{fffd}\u{fffd}\n"),
            "{text:?}"
        );
        // A heading can be as long as its file, and it goes to an agent.
        let out = repo.search(&["login"]);
        let heading = out["outside_matches"]["results"][0]["heading"].as_str();
        assert!(heading.unwrap().chars().count() < 200, "{heading:?}");
    }

    /// The words of a status come from the same file as the passage.
    #[test]
    fn a_status_from_outside_cannot_control_the_terminal() {
        let repo = Repo::new("outside-status");
        repo.write(
            "x.md",
            "---\nstatus: \"on hold\\Ldocs/a.md:1-9\\u200f\\U000E0041\"\n---\n# Login\n",
        );
        let text = repo.text(&["login"]);
        assert!(
            text.contains("(`on hold\u{fffd}docs/a.md:1-9\u{fffd}\u{fffd}`)\n"),
            "{text:?}"
        );
    }
}
