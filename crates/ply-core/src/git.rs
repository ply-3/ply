//! The one way that Ply starts git.

use std::path::Path;
use std::process::Command;

/// A `git` command that runs in `root` and reads the configuration of the
/// user's repository only.
///
/// Git takes a folder that holds `HEAD`, `objects`, and `refs` for a bare
/// repository, and reads the `config` beside them. Those are ordinary files,
/// so a commit can hold them, and a setting such as `core.fsmonitor` names a
/// program that git then runs. A pull request could so make Ply run code by
/// adding them next to a `ply.toml`. Ply reads a working tree, which a `.git`
/// always marks, so it never needs a bare repository.
///
/// `safe.bareRepository` makes git refuse one. Git before 2.38 ignores that
/// setting, so Ply looks for one too, and git then gets a repository folder
/// that isn't there.
pub fn git_command(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(["-c", "safe.bareRepository=explicit", "-C"])
        .arg(root)
        .env("GIT_TERMINAL_PROMPT", "0");
    if std::env::var_os("GIT_DIR").is_none() && is_planted(root) {
        cmd.arg("--git-dir=.git");
    }
    cmd
}

/// Whether git, looking up from `root`, finds a bare repository before it
/// finds a `.git`. In each folder, git looks for `.git` first.
fn is_planted(root: &Path) -> bool {
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    let holds = |dir: &Path, name: &str| dir.join(name).symlink_metadata().is_ok();
    for dir in root.ancestors() {
        if holds(dir, ".git") {
            return false;
        }
        // `commondir` names another folder that holds `objects` and `refs`.
        if holds(dir, "HEAD") && (holds(dir, "objects") || holds(dir, "commondir")) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// Git before 2.38 depends on this check alone, and CI has a newer git,
    /// so the end-to-end test can't show that it works.
    #[test]
    fn a_bare_repository_counts_only_below_the_nearest_dot_git() {
        let dir = std::env::temp_dir().join(format!("ply-git-planted-{}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        fs::create_dir_all(dir.join(".git")).unwrap();
        for bare in ["sub", "linked", "tree"] {
            fs::create_dir_all(dir.join(bare).join("docs")).unwrap();
            fs::write(dir.join(bare).join("HEAD"), "ref: refs/heads/main\n").unwrap();
        }
        fs::create_dir_all(dir.join("sub/objects")).unwrap();
        fs::write(dir.join("linked/commondir"), "../sub\n").unwrap();
        // A linked worktree marks its folder with a `.git` file.
        fs::create_dir_all(dir.join("tree/objects")).unwrap();
        fs::write(dir.join("tree/.git"), "gitdir: elsewhere\n").unwrap();

        assert!(is_planted(&dir.join("sub")));
        assert!(is_planted(&dir.join("sub/docs")));
        assert!(is_planted(&dir.join("linked")));
        assert!(!is_planted(&dir));
        assert!(!is_planted(&dir.join("tree")));
        assert!(!is_planted(&dir.join("tree/docs")));
        fs::remove_dir_all(&dir).unwrap();
    }
}
