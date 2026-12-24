use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{ensure, Context, Result};
use walkdir::WalkDir;

pub(super) type Sources = BTreeMap<PathBuf, Vec<u8>>;

fn directory(path: &Path) -> Result<()> {
    let meta =
        fs::symlink_metadata(path).with_context(|| format!("checking {}", path.display()))?;
    ensure!(meta.is_dir(), "expected directory: {}", path.display());
    Ok(())
}

fn safe(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)))
}

pub(super) fn load(cache: &Path, modules: &str) -> Result<Sources> {
    directory(cache)?;
    let mut seen = BTreeSet::new();
    let mut sources = Sources::new();

    for entry in modules.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let (module, version) = entry.split_once('@').context("missing module version")?;
        ensure!(
            entry.is_ascii()
                && !entry
                    .bytes()
                    .any(|b| b.is_ascii_uppercase() || b.is_ascii_whitespace())
                && !entry.contains('\\')
                && !version.is_empty()
                && !version.contains(['@', '/'])
                && module.split('/').all(|s| !matches!(s, "" | "." | ".."))
                && safe(Path::new(entry)),
            "invalid module entry: {entry}"
        );
        ensure!(seen.insert(entry), "duplicate module: {entry}");

        let mut root = cache.to_owned();
        for part in entry.split('/') {
            ensure!(safe(Path::new(part)), "invalid component: {part}");
            root.push(part);
            directory(&root)?;
        }

        let previous = sources.len();
        for item in WalkDir::new(&root)
            .follow_links(false)
            .follow_root_links(false)
        {
            let item = item.with_context(|| format!("walking {entry}"))?;
            let path = item.path();
            if item.file_type().is_file() && path.extension().is_some_and(|s| s == "proto") {
                let key = path.strip_prefix(cache)?.to_owned();
                let bytes = fs::read(path).with_context(|| format!("reading {}", key.display()))?;
                ensure!(
                    sources.insert(key, bytes).is_none(),
                    "duplicate source path"
                );
            }
        }
        ensure!(sources.len() > previous, "no .proto files in {entry}");
    }
    ensure!(!seen.is_empty(), "empty module manifest");
    Ok(sources)
}

pub(super) struct Scratch {
    root: PathBuf,
}

impl Scratch {
    pub(super) fn new() -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        for _ in 0..128 {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ply-proto-{}-{id}", std::process::id()));
            match builder.create(&root) {
                Ok(()) => return Ok(Self { root }),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e).context("creating scratch directory"),
            }
        }
        anyhow::bail!("could not reserve a fresh scratch directory")
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn stage(&self, name: &str, sources: &Sources) -> Result<PathBuf> {
        ensure!(
            safe(Path::new(name)) && !name.contains(['/', '\\']),
            "invalid stage name"
        );
        let root = self.root().join(name);
        fs::create_dir(&root).with_context(|| format!("creating stage {name}"))?;
        for (key, bytes) in sources {
            ensure!(safe(key), "invalid source path");
            let path = root.join(key);
            fs::create_dir_all(path.parent().context("missing parent")?)?;
            fs::write(&path, bytes).with_context(|| format!("staging {}", key.display()))?;
        }
        Ok(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
