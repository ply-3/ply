use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

use anyhow::{ensure, Context, Result};

use super::corpus::Sources;

#[derive(Clone, Copy)]
pub(super) enum Style {
    Google,
    Llvm,
}

pub(super) fn check_version(executable: &Path) -> Result<()> {
    let output = Command::new(executable)
        .arg("--version")
        .output()
        .context("running clang-format --version")?;
    ensure!(
        output.status.success(),
        "clang-format --version failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let version = String::from_utf8_lossy(&output.stdout);
    let tokens: Vec<_> = version.split_whitespace().collect();
    ensure!(
        tokens
            .windows(3)
            .any(|w| w == ["clang-format", "version", "23.1.5"]),
        "expected clang-format version 23.1.5"
    );
    Ok(())
}

fn format_file(executable: &Path, style: Style, input: &[u8]) -> Result<Vec<u8>> {
    let argument = match style {
        Style::Google => "--style=Google",
        Style::Llvm => "--style={BasedOnStyle: LLVM, IndentWidth: 4, ColumnLimit: 60}",
    };
    let mut child = Command::new(executable)
        .args(["--assume-filename=x.proto", argument])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting clang-format")?;
    let stdin = child.stdin.take();
    thread::scope(|scope| {
        let writer = thread::Builder::new().spawn_scoped(scope, move || {
            stdin
                .context("opening clang-format stdin")?
                .write_all(input)
                .context("writing clang-format stdin")
        });
        let output = child.wait_with_output().context("waiting for clang-format");
        let written = writer
            .context("starting stdin writer")?
            .join()
            .map_err(|_| anyhow::anyhow!("stdin writer panicked"))?;
        let output = output?;
        ensure!(
            output.status.success(),
            "clang-format failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        written?;
        Ok(output.stdout)
    })
}

pub(super) fn formatted(executable: &Path, style: Style, sources: &Sources) -> Result<Sources> {
    sources
        .iter()
        .map(|(path, bytes)| {
            let output = format_file(executable, style, bytes)
                .with_context(|| format!("formatting {}", path.display()))?;
            Ok((path.clone(), output))
        })
        .collect()
}

pub(super) fn control(sources: &Sources) -> Sources {
    let mut edited = sources.clone();
    let needle = b" = 1;";
    for bytes in edited.values_mut() {
        if let Some(i) = bytes.windows(needle.len()).position(|w| w == needle) {
            bytes.splice(i..i + needle.len(), *b" = 101;");
        }
    }
    edited
}
