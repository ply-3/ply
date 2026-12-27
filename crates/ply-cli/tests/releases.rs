//! End-to-end tests for `ply releases`: a real changelog, real tags, and the
//! commits behind them.
#[cfg(test)]
mod releases {
    use std::env;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{self, Command, Output};

    use serde_json::Value;

    struct Repo(PathBuf);

    impl Repo {
        fn empty(name: &str) -> Self {
            let root = env::temp_dir().join(format!("ply-releases-{name}-{}", process::id()));
            if root.exists() {
                fs::remove_dir_all(&root).unwrap();
            }
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn new(name: &str) -> Self {
            let repo = Self::empty(name);
            repo.git(&["init", "-q", "-b", "main"]);
            repo.git(&["config", "user.email", "test@example.com"]);
            repo.git(&["config", "user.name", "Test"]);
            repo.git(&["config", "commit.gpgsign", "false"]);
            repo.git(&["config", "tag.gpgsign", "false"]);
            repo
        }

        fn git(&self, args: &[&str]) {
            let out = (Command::new("git").arg("-C").arg(&self.0).args(args))
                .output()
                .unwrap();
            let error = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "git {args:?}: {error}");
        }

        fn write(&self, path: &str, text: &str) {
            let file = self.0.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        fn commit(&self, path: &str, text: &str, message: &str) {
            self.write(path, text);
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "-m", message]);
        }

        fn ply(&self, args: &[&str]) -> Output {
            ply(&self.0, args)
        }

        fn text(&self, args: &[&str]) -> String {
            let out = self.ply(args);
            let error = String::from_utf8_lossy(&out.stderr).to_string();
            assert!(out.status.success(), "{error}");
            String::from_utf8(out.stdout).unwrap()
        }

        fn json(&self, args: &[&str]) -> Value {
            serde_json::from_str(&self.text(&[args, &["--json"]].concat())).unwrap()
        }

        fn error(&self, args: &[&str]) -> String {
            let out = self.ply(args);
            assert_eq!(out.status.code(), Some(1));
            String::from_utf8(out.stderr).unwrap()
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn ply(root: &Path, args: &[&str]) -> Output {
        (Command::new(env!("CARGO_BIN_EXE_ply")).arg("--root"))
            .arg(root)
            .arg("releases")
            .args(args)
            .output()
            .unwrap()
    }

    const FIRST: &str = "# Changelog\n\n## Unreleased\n\n- **Charge once**: a retry keeps its key.\n- **Refunds**: a second entry.\n";
    const SECOND: &str = "# Changelog\n\n## Unreleased\n\n### Added\n\n- **Exports**: a <script>x</script> file, see [the rule](docs/rule.md).\n\n## 0.2.0 (2026-12-20)\n\n### Fixed\n\n- **Refunds**: a second entry.\n- **Charge once**: a retry keeps its key.\n\n## 0.1.0\n\n- First.\n";

    /// Two releases, one commit in each range that no entry mentions, and a
    /// changelog whose entries moved when 0.2.0 got its headings.
    fn history(name: &str) -> Repo {
        let repo = Repo::new(name);
        repo.commit("docs/rule.md", "# Rule\n", "Start");
        repo.git(&["tag", "v0.1.0"]);
        repo.commit("CHANGELOG.md", FIRST, "Keep the key on a retry (#7)");
        repo.commit("a.txt", "a\n", "Rename a helper (#8)");
        repo.commit("CHANGELOG.md", SECOND, "Prepare 0.2.0 (#9)");
        // An annotated tag is an object of its own, and not the commit.
        repo.git(&["tag", "-a", "v0.2.0", "-m", "two"]);
        repo.commit("a.txt", "b\n", "Fix a crash that nobody wrote down (#10)");
        repo
    }

    #[test]
    fn an_entry_keeps_the_pull_request_that_wrote_it() {
        let repo = history("source");
        let log = repo.json(&["0.2.0"]);
        assert_eq!(log["schema_version"], 1);
        let release = &log["releases"][0];
        assert_eq!(release["state"], "tagged");
        assert_eq!(release["date"], "2026-12-20");
        assert_eq!(release["previous_tag"], "v0.1.0");
        let entry = &release["entries"][1];
        assert_eq!(entry["title"], "Charge once");
        assert_eq!(entry["kind"], "fixed");
        // Pull request 9 moved the line. 7 wrote it.
        assert_eq!(entry["commit"]["pull_request"], 7);
        assert_eq!(entry["commit"]["subject"], "Keep the key on a retry");
    }

    #[test]
    fn merged_work_that_nobody_wrote_down_is_in_the_log() {
        let repo = history("quiet");
        let text = repo.text(&["unreleased"]);
        assert!(text.contains("1 commit since v0.2.0"), "{text}");
        assert!(
            text.contains("Fix a crash that nobody wrote down (#10, "),
            "{text}"
        );
        let quiet = &repo.json(&["0.2.0"])["releases"][0]["without_entry"];
        assert_eq!(quiet.as_array().unwrap().len(), 1);
        assert_eq!(quiet[0]["pull_request"], 8);
    }

    #[test]
    fn since_shows_what_an_upgrade_brings() {
        let repo = history("since");
        let shown = |since: &str| -> Vec<String> {
            let log = repo.json(&["--since", since]);
            let releases = log["releases"].as_array().unwrap();
            (releases.iter())
                .map(|r| r["version"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(shown("0.1.0"), ["0.2.0"]);
        assert_eq!(shown("v0.0.9"), ["0.2.0", "0.1.0"]);
        assert!(shown("0.2.0").is_empty());
        assert!(repo
            .text(&["--since", "0.2.0"])
            .contains("No release after 0.2.0"));
        assert!(repo
            .error(&["--since", "latest"])
            .contains("isn't a version"));
    }

    // The release workflow publishes this text, so a release that nobody
    // described must stop there.
    #[test]
    fn notes_are_the_authors_markdown_or_an_error() {
        let repo = history("notes");
        assert_eq!(
            repo.text(&["v0.2.0", "--notes"]),
            "### Fixed\n\n- **Refunds**: a second entry.\n- **Charge once**: a retry keeps its key.\n"
        );
        assert!(repo
            .error(&["0.3.0", "--notes"])
            .contains("The newest one is 0.2.0"));
        repo.git(&["tag", "v0.3.0"]);
        assert!(repo
            .error(&["0.3.0", "--notes"])
            .contains("0.3.0 has no entry"));
    }

    #[test]
    fn html_in_an_entry_is_text() {
        let repo = history("html");
        let log = repo.json(&["unreleased", "--html"]);
        let html = log["releases"][0]["entries"][0]["html"].as_str().unwrap();
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("href=\"#doc="), "{html}");
        let plain = repo.json(&["unreleased"]);
        assert!(plain["releases"][0]["entries"][0].get("html").is_none());
    }

    #[test]
    fn tags_alone_are_a_log() {
        let repo = Repo::new("tags");
        repo.commit("a.txt", "a\n", "One");
        repo.git(&["tag", "1.0.0"]);
        repo.commit("a.txt", "b\n", "Two");
        repo.git(&["tag", "1.1.0"]);
        repo.git(&["tag", "nightly"]);
        let log = repo.json(&[]);
        assert_eq!(log["changelog"], Value::Null);
        let versions: Vec<_> = (log["releases"].as_array().unwrap().iter())
            .map(|r| r["version"].as_str())
            .collect();
        assert_eq!(versions, [Some("1.1.0"), Some("1.0.0")]);
        assert_eq!(log["releases"][0]["without_entry"][0]["subject"], "Two");
    }

    #[test]
    fn a_folder_without_git_shows_its_changelog() {
        let repo = Repo::empty("no-git");
        repo.write("HISTORY.md", "## 1.0.0\n\n- One.\n");
        let log = repo.json(&[]);
        assert_eq!(log["history"], "none");
        assert_eq!(log["changelog"], "HISTORY.md");
        assert_eq!(log["releases"][0]["state"], "unknown");
        fs::remove_file(repo.0.join("HISTORY.md")).unwrap();
        assert!(repo.text(&[]).contains("no changelog"));
    }

    // A shallow clone credits its oldest commit with every line. A log that
    // repeated that would name the wrong pull request.
    #[test]
    fn a_shallow_clone_credits_nobody() {
        let repo = history("shallow");
        let clone = Repo::empty("shallow-clone");
        let from = format!("file://{}", repo.0.display());
        clone.git(&["clone", "-q", "--depth", "1", &from, "."]);
        let log = clone.json(&[]);
        assert_eq!(log["history"], "shallow");
        for release in log["releases"].as_array().unwrap() {
            assert_eq!(release["commits"], Value::Null);
            assert_ne!(release["state"], "untagged");
            for entry in release["entries"].as_array().unwrap() {
                assert_eq!(entry["commit"], Value::Null);
            }
        }
        assert!(clone.text(&[]).contains("shallow"));
    }

    #[test]
    fn an_entry_that_nobody_committed_has_no_commit() {
        let repo = history("draft");
        let draft = SECOND.replace("### Added\n\n", "### Added\n\n- **Draft**: new.\n");
        repo.write("CHANGELOG.md", &draft);
        let entries = &repo.json(&["unreleased"])["releases"][0]["entries"];
        assert_eq!(entries[0]["commit"], Value::Null);
        assert_eq!(entries[1]["commit"]["pull_request"], 9);
    }

    // A merge commit's own subject names a branch. The pull request's title is
    // in its body.
    #[test]
    fn an_entry_from_a_merged_branch_names_the_pull_request() {
        let repo = history("merge");
        repo.git(&["checkout", "-q", "-b", "topic"]);
        let text = SECOND.replace(
            "### Added\n\n",
            "### Added\n\n- **Imports**: read a file.\n",
        );
        repo.commit("CHANGELOG.md", &text, "wip");
        repo.git(&["checkout", "-q", "main"]);
        let subject = "Merge pull request #11 from o/topic";
        repo.git(&[
            "merge",
            "-q",
            "--no-ff",
            "topic",
            "-m",
            subject,
            "-m",
            "Read imports",
        ]);
        let release = &repo.json(&["unreleased"])["releases"][0];
        let commit = &release["entries"][0]["commit"];
        assert_eq!(commit["pull_request"], 11);
        assert_eq!(commit["subject"], "Read imports");
        assert_eq!(release["commits"], 2);
        assert_eq!(release["without_entry"].as_array().unwrap().len(), 1);
    }

    // The patch of such a changelog has lines that look like patch headers.
    #[test]
    fn a_changelog_that_quotes_a_patch_keeps_its_authors() {
        let repo = Repo::new("patch");
        let quoted = "## 1.0.0\n\n```diff\n-- a/file\n++ b/file\n@@ -1,9 +1,9 @@\ncommit abc\n```\n\n- **Last**: after the patch.\n";
        repo.commit("CHANGELOG.md", quoted, "Quote a patch (#1)");
        repo.commit(
            "CHANGELOG.md",
            &quoted.replace("-- a/file\n", ""),
            "Trim it (#2)",
        );
        let entries = &repo.json(&[])["releases"][0]["entries"];
        assert_eq!(entries[1]["title"], "Last");
        assert_eq!(entries[1]["commit"]["pull_request"], 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_changelog_outside_the_repository_is_not_read() {
        let outside = Repo::empty("outside");
        outside.write("secret.md", "## 1.0.0\n\n- Secret.\n");
        let repo = Repo::new("link");
        let secret = outside.0.join("secret.md");
        std::os::unix::fs::symlink(&secret, repo.0.join("CHANGELOG.md")).unwrap();
        assert!(repo.error(&[]).contains("outside the repository"));
        assert!(repo
            .error(&["--file", secret.to_str().unwrap()])
            .contains("outside"));
    }

    #[test]
    fn a_heading_with_nothing_under_it_is_no_notes() {
        let repo = Repo::new("bare");
        let text = "## 1.0.0\n\n### Added\n\n## 0.9.0\n\n[12]: https://example.org\n";
        repo.commit("CHANGELOG.md", text, "Start");
        assert!(repo.error(&["1.0.0", "--notes"]).contains("no entry"));
        assert!(repo.error(&["0.9.0", "--notes"]).contains("no entry"));
        for bullet in ["- ", "- <!-- write me -->", "- **\n\n---"] {
            repo.write(
                "CHANGELOG.md",
                &format!("## 1.0.0\n\n### Added\n\n{bullet}\n"),
            );
            let error = repo.error(&["1.0.0", "--notes"]);
            assert!(error.contains("no entry"), "{bullet}: {error}");
        }
        let both = repo.ply(&["--since", "0.1.0", "--notes"]);
        assert_eq!(both.status.code(), Some(2));
    }

    #[test]
    fn an_entry_keeps_its_author_when_the_changelog_moves() {
        let repo = Repo::new("rename");
        let body = "# History\n\nWhat changed in each version of this project.\n\n## 1.0.0\n\n";
        repo.commit("HISTORY.md", &format!("{body}- One.\n"), "One (#1)");
        let two = format!("{body}- Two.\n- One.\n");
        repo.commit("HISTORY.md", &two, "Two (#2)");
        repo.git(&["mv", "HISTORY.md", "CHANGELOG.md"]);
        let three = format!("{body}- Three.\n- Two.\n- One.\n");
        repo.commit("CHANGELOG.md", &three, "Rename it (#3)");
        repo.git(&["mv", "CHANGELOG.md", "CHANGES.md"]);
        repo.git(&["commit", "-q", "-m", "Again (#4)"]);
        assert_eq!(credits(&repo.json(&[])), [Some(3), Some(2), Some(1)]);
    }

    // The name's first owner isn't where this file's history starts.
    #[test]
    fn a_changelog_that_gets_its_old_name_back_keeps_its_authors() {
        let repo = Repo::new("back");
        let body = "# History\n\nWhat changed in each version of this project.\n\n## 1.0.0\n\n";
        repo.commit("CHANGELOG.md", &format!("{body}- One.\n"), "One (#1)");
        repo.git(&["mv", "CHANGELOG.md", "HISTORY.md"]);
        repo.git(&["commit", "-q", "-m", "Move it (#2)"]);
        let three = format!("{body}- Three.\n- One.\n");
        repo.commit("HISTORY.md", &three, "Three (#3)");
        repo.git(&["mv", "HISTORY.md", "CHANGELOG.md"]);
        repo.git(&["commit", "-q", "-m", "Move it back (#4)"]);
        assert_eq!(credits(&repo.json(&[])), [Some(3), Some(1)]);
    }

    #[test]
    fn a_tag_opens_its_release_also_when_the_heading_is_shorter() {
        let repo = Repo::new("short");
        repo.commit("CHANGELOG.md", "## 1.2\n\n- One.\n", "One (#1)");
        repo.git(&["tag", "v1.2.0"]);
        assert_eq!(repo.text(&["v1.2.0", "--notes"]), "- One.\n");
        assert!(repo.error(&["latest"]).contains("no release `latest`"));
    }

    fn credits(log: &Value) -> Vec<Option<u64>> {
        (log["releases"][0]["entries"].as_array().unwrap().iter())
            .map(|entry| entry["commit"]["pull_request"].as_u64())
            .collect()
    }

    // Each of these made git print another patch, or none.
    #[test]
    fn a_persons_git_settings_do_not_change_the_log() {
        let repo = history("settings");
        repo.git(&["checkout", "-q", "-b", "topic"]);
        let text = SECOND.replace("### Added\n\n", "### Added\n\n- Read a file.\n");
        repo.commit("CHANGELOG.md", &text, "wip");
        repo.git(&["checkout", "-q", "main"]);
        repo.commit("b.txt", "b\n", "Another (#11)");
        repo.git(&["merge", "-q", "topic", "-m", "Read a file (#12)"]);
        let plain = repo.json(&[]);
        assert_eq!(credits(&plain), [Some(12), Some(9)]);
        repo.write(".git/info/attributes", "CHANGELOG.md -diff\n");
        for (name, value) in [
            ("log.diffMerges", "off"),
            ("log.diffMerges", "combined"),
            ("diff.orderFile", "missing"),
            ("diff.noprefix", "true"),
            ("diff.external", "false"),
            ("color.ui", "always"),
            ("log.showSignature", "true"),
        ] {
            repo.git(&["config", name, value]);
            assert_eq!(repo.json(&[]), plain, "{name} {value}");
            repo.git(&["config", "--unset", name]);
        }
    }

    // Git joins hunks that are this close, and prints the lines between them.
    #[test]
    fn joined_hunks_do_not_change_the_authors() {
        let repo = Repo::new("hunks");
        let one = "## 1.0.0\n\n- A.\n- B.\n- C.\n- D.\n- E.\n";
        repo.commit("CHANGELOG.md", one, "One (#1)");
        let two = one.replace("A.", "A two.").replace("C.", "C two.");
        repo.commit("CHANGELOG.md", &two, "Two (#2)");
        let three = two
            .replace("- D.", "- D three.")
            .replace("- B.", "- B three.");
        repo.commit("CHANGELOG.md", &three, "Three (#3)");
        repo.git(&["config", "diff.interHunkContext", "5"]);
        let expected = [Some(2), Some(3), Some(2), Some(3), Some(1)];
        assert_eq!(credits(&repo.json(&[])), expected);
    }

    #[test]
    fn a_partial_clone_stays_offline() {
        let repo = history("partial");
        repo.git(&["config", "uploadpack.allowFilter", "true"]);
        let clone = Repo::empty("partial-clone");
        let from = format!("file://{}", repo.0.display());
        clone.git(&["clone", "-q", "--filter=blob:none", &from, "."]);
        clone.git(&["remote", "set-url", "origin", "file:///nowhere"]);
        let log = clone.json(&["0.2.0"]);
        let release = &log["releases"][0];
        assert_eq!(release["commits"], 3);
        assert_eq!(release["without_entry"], Value::Null);
        assert_eq!(credits(&log), [None, None]);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_changelog_has_the_history_of_its_file() {
        let repo = Repo::new("symlink");
        repo.commit("docs/CHANGELOG.md", "## 1.0.0\n\n- One.\n", "One (#1)");
        std::os::unix::fs::symlink("docs/CHANGELOG.md", repo.0.join("CHANGELOG.md")).unwrap();
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-q", "-m", "Link it (#2)"]);
        let log = repo.json(&[]);
        assert_eq!(log["changelog"], "docs/CHANGELOG.md");
        assert_eq!(credits(&log), [Some(1)]);
    }
}
