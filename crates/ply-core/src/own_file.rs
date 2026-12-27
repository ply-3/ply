//! Reads the files that configure Ply: `ply.toml`, the links, and the lock.

use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};

/// The text of the file at `rel`, or `None` when the repository has no such
/// file.
///
/// A symbolic link may lead to another file of the repository. A commit can
/// hold a link to any path, and a parse error quotes the line that it can't
/// read, so a link that leaves would print a file of the machine. One to
/// `/dev/zero` would never end.
///
/// # Errors
///
/// A file that links to a place outside `repo_root`, that isn't a file, or
/// that can't be read is an error. Taking it for a missing one would drop the
/// repository's settings without a word.
pub(crate) fn read_own_file(repo_root: &Path, rel: &str) -> Result<Option<String>> {
    let path = repo_root.join(rel);
    if !path.exists() {
        return Ok(None);
    }
    let read = || -> Result<String> {
        let real = path.canonicalize()?;
        if !real.starts_with(repo_root.canonicalize()?) {
            bail!("it links to a file outside the repository, and Ply reads only files inside it");
        }
        if !real.is_file() {
            bail!("it isn't a file");
        }
        Ok(fs::read_to_string(real)?)
    };
    read()
        .map(Some)
        .with_context(|| format!("failed to read {rel}"))
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::{load_lock, Links, PlyConfig, LINKS_PATH, LOCK_PATH};

    /// Each loader has to go through this module. One that opened its file
    /// itself would print the line of a private file that it can't parse, or
    /// read a device until the memory is full.
    #[test]
    fn no_loader_follows_a_link_out_of_the_repository() {
        let dir = std::env::temp_dir().join(format!("ply-own-file-{}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        let root = dir.join("repo");
        fs::create_dir_all(root.join(".ply")).unwrap();
        let secret = dir.join("secret.txt");
        fs::write(&secret, "TOKEN: hunter2\n").unwrap();
        let load = |rel: &str| match rel {
            "ply.toml" => PlyConfig::load_or_default(&root).map(|_| ()),
            LINKS_PATH => Links::load(&root).map(|_| ()),
            _ => load_lock(&root).map(|_| ()),
        };
        for rel in ["ply.toml", LINKS_PATH, LOCK_PATH] {
            for target in [secret.as_path(), Path::new("/dev/zero")] {
                symlink(target, root.join(rel)).unwrap();
                let err = format!("{:#}", load(rel).unwrap_err());
                assert!(err.contains(rel), "{err}");
                assert!(err.contains("outside the repository"), "{err}");
                assert!(!err.contains("hunter2"), "{err}");
                fs::remove_file(root.join(rel)).unwrap();
            }
        }

        // A link that stays inside still works.
        fs::write(root.join("shared.toml"), "[project]\nname = \"shared\"\n").unwrap();
        symlink("shared.toml", root.join("ply.toml")).unwrap();
        let cfg = PlyConfig::load_or_default(&root).unwrap();
        assert_eq!(cfg.project.name, "shared");
        fs::remove_dir_all(&dir).unwrap();
    }
}
