//! What `ply` does when the program that reads its output goes away, as
//! `head` does after its last line, and when the output can't be written.

#[cfg(test)]
mod closed_output {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    const PLY: &str = env!("CARGO_BIN_EXE_ply");

    fn git(root: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    fn ply(root: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(PLY);
        command
            .arg("--root")
            .arg(root)
            .args(args)
            .env("PLY_NO_CACHE", "1");
        command
    }

    /// A repository with an acknowledged invariant whose anchor is broken in
    /// the working tree, so `ply check` and `ply diff --fail-on` both fail.
    fn repo(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("ply-closed-output-{name}-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("docs")).unwrap();
        let config = "[project]\nname = \"fixture\"\ndocs = [\"docs\"]\ncode = [\"src\"]\n";
        fs::write(root.join("ply.toml"), config).unwrap();
        let code = "pub fn charge() {}\npub fn refund() {}\n";
        fs::write(root.join("src/lib.rs"), code).unwrap();
        fs::write(
            root.join("docs/a.md"),
            "---\nid: inv/a\nkind: invariant\n---\n# Charges\n\n[[sym:charge]] [[sym:refund]]\n",
        )
        .unwrap();
        assert!(ply(&root, &["ack"]).output().unwrap().status.success());
        git(&root, &["init", "-b", "main"]);
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-m", "base"]);
        fs::write(root.join("src/lib.rs"), "pub fn charge() {}\n").unwrap();
        root
    }

    /// A pipe that nothing reads. The reader is gone before `ply` starts, so
    /// the first write fails however little the command prints.
    fn closed_pipe() -> io::PipeWriter {
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        writer
    }

    /// A reader that stops early hasn't changed what the command found. The
    /// exit code stays the verdict: a script with `pipefail` must not see
    /// `ply symbols | head` fail, or `ply check | head` pass on an error.
    #[test]
    fn a_closed_pipe_leaves_each_command_its_own_exit_code() {
        let root = repo("codes");
        let site = root.join("site");
        let site = site.to_str().unwrap();
        // Every subcommand that prints and then exits. `ply ui` prints one
        // line and serves until it's stopped.
        let commands: &[(&[&str], i32)] = &[
            (&[], 0),
            (&["overview", "--json"], 0),
            (&["init"], 0),
            (&["check"], 1),
            (&["check", "--json"], 1),
            (&["diff", "HEAD"], 0),
            (&["diff", "HEAD", "--fail-on", "errors"], 3),
            (&["diff", "HEAD", "--json", "--fail-on", "errors"], 3),
            (&["context", "--for", "src/lib.rs"], 0),
            (&["context", "--for", "src/lib.rs", "--json"], 0),
            (&["search", "charges"], 0),
            (&["search", "charges", "--json"], 0),
            (&["graph"], 0),
            (&["graph", "--json"], 0),
            (&["manifest"], 0),
            (&["hover", "charge"], 0),
            (&["symbols"], 0),
            (&["symbols", "--json"], 0),
            (&["render", "--check"], 0),
            (&["render"], 0),
            (&["mcp", "--manifest"], 0),
            (&["build", "--out", site], 0),
            (&["ack", "--dry-run"], 0),
            (&["ack"], 0),
            // The error itself has nowhere to go when both streams are closed.
            (&["context", "--for", "missing.rs"], 1),
        ];
        let mut wrong = Vec::new();
        for (args, expected) in commands {
            let out = ply(&root, args).stdout(closed_pipe()).output().unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            if out.status.code() != Some(*expected) || stderr.contains("panicked") {
                wrong.push(format!("{args:?}: {}: {stderr}", out.status));
            }
            // `ply check 2>&1 | head` closes both streams.
            let both = ply(&root, args)
                .stdout(closed_pipe())
                .stderr(closed_pipe())
                .status()
                .unwrap();
            if both.code() != Some(*expected) {
                wrong.push(format!("{args:?} with stderr closed too: {both}"));
            }
        }
        fs::remove_dir_all(&root).unwrap();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Only a reader that left is harmless. Output that is cut short for
    /// another reason, such as a full disk, must not look complete. A file
    /// size limit of zero stands in for the disk.
    #[cfg(unix)]
    #[test]
    fn output_that_cannot_be_written_still_fails() {
        let root = repo("full");
        for args in [&["symbols"][..], &["context", "--for", "src/lib.rs"]] {
            let out = Command::new("sh")
                .args([
                    "-c",
                    "trap '' XFSZ; ulimit -f 0; exec \"$@\" >out.txt",
                    "sh",
                ])
                .arg(PLY)
                .args(args)
                .current_dir(&root)
                .env("PLY_NO_CACHE", "1")
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(!out.status.success(), "{args:?}: {stderr}");
            assert!(stderr.contains("failed printing to stdout"), "{stderr}");
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
