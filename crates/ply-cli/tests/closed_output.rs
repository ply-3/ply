//! Runs `ply` with an output that stops accepting text.

#[cfg(test)]
mod closed_output {
    use std::fs;
    use std::io::Read;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    const PLY: &str = env!("CARGO_BIN_EXE_ply");

    /// A repository whose symbols and findings each print more than a pipe
    /// holds, which is 64 KiB on Linux and macOS.
    fn fixture(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ply-{name}-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("docs")).unwrap();
        let (mut code, mut doc) = (String::new(), String::from("# A\n\n"));
        for i in 0..4000 {
            code.push_str(&format!("pub fn a_symbol_with_a_long_name_{i}() {{}}\n"));
            doc.push_str(&format!("[[sym:a_missing_symbol_{i}]]\n"));
        }
        fs::write(root.join("src/lib.rs"), code).unwrap();
        fs::write(root.join("docs/a.md"), doc).unwrap();
        root
    }

    fn ply(root: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(PLY);
        command
            .arg("--root")
            .arg(root)
            .args(args)
            .env("PLY_NO_CACHE", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Reads a little of standard output and closes it, as `head` does. The
    /// rest doesn't fit in the pipe, so a later write fails.
    fn read_a_little_of_stdout(mut command: Command) -> Output {
        let mut child = command.spawn().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        stdout.read_exact(&mut [0; 16]).unwrap();
        drop(stdout);
        child.wait_with_output().unwrap()
    }

    /// Agents and people pipe long output to `head`. A panic there looks like
    /// a crash in Ply.
    #[test]
    fn a_reader_that_stops_early_ends_no_command_with_a_panic() {
        let root = fixture("closed-symbols");
        let out = read_a_little_of_stdout(ply(&root, &["symbols", "src"]));
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(String::from_utf8(out.stderr).unwrap(), "");
        assert_eq!(out.status.code(), Some(0));
    }

    /// A check that found errors must not pass because its output was cut.
    #[test]
    fn a_check_whose_output_is_cut_still_fails() {
        let root = fixture("closed-check");
        let json = read_a_little_of_stdout(ply(&root, &["check", "--json"]));
        // Findings for people go to standard error.
        let mut child = ply(&root, &["check"]).spawn().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        stderr.read_exact(&mut [0; 16]).unwrap();
        drop(stderr);
        let text = child.wait_with_output().unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(String::from_utf8(json.stderr).unwrap(), "");
        assert_eq!(json.status.code(), Some(1));
        assert_eq!(text.status.code(), Some(1));
    }

    /// Only a reader that closed the pipe asked for less. When a file can't
    /// hold the output, the command reports it and fails.
    #[cfg(unix)]
    #[test]
    fn output_that_a_file_cannot_hold_is_an_error() {
        let root = fixture("full-output");
        let out = Command::new("sh")
            .args([
                "-c",
                "trap '' XFSZ; ulimit -f 1; exec \"$0\" --root \"$1\" symbols src > \"$1/out.txt\"",
            ])
            .arg(PLY)
            .arg(&root)
            .env("PLY_NO_CACHE", "1")
            .output()
            .unwrap();
        fs::remove_dir_all(&root).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            stderr.starts_with("error: can't write the output: "),
            "{stderr}"
        );
        assert_eq!(out.status.code(), Some(1));
    }
}
