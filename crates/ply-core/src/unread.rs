//! The Markdown files that Ply doesn't read, so that "nothing matches" is
//! never mistaken for "no doc exists".

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use ply_ast::is_skipped_dir_name;
use serde::Serialize;

use crate::graph::KnowledgeGraph;

/// The most places that a report names. `more_places` counts the rest.
const MAX_PLACES: usize = 8;

/// The Markdown files in a repository that aren't docs, because they're
/// outside the doc roots.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct UnreadMarkdown {
    pub files: usize,
    /// Where they are, the place with the most files first.
    pub places: Vec<UnreadPlace>,
    pub more_places: usize,
}

/// A folder or a file that `docs` in `ply.toml` can name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnreadPlace {
    /// The deepest folder that holds all of the files below one folder at the
    /// repository root, or the file itself if there is one.
    pub path: String,
    pub files: usize,
}

/// Finds the `.md` files under `repo_root` that `graph` doesn't hold, and
/// returns their paths from `repo_root`, in order.
///
/// It leaves out hidden files and folders, nested repositories, linked files,
/// the files that match one of the user's Git ignore rules, and the folders
/// that Ply never indexes, such as `node_modules`. A folder that can't be read
/// counts as empty: the list is a hint, and must not stop a search.
pub(crate) fn unread_files(repo_root: &Path, graph: &KnowledgeGraph) -> Vec<PathBuf> {
    let Ok(root) = repo_root.canonicalize() else {
        return Vec::new();
    };
    // Canonical paths compare equal however a doc root spells or links to a
    // file, such as `./docs`, or `docs/index.md` that links to `README.md`.
    let read: HashSet<PathBuf> = (graph.docs.values())
        .filter_map(|doc| root.join(&doc.path).canonicalize().ok())
        .collect();

    // A rule such as `/notes/` in the user's own ignore file starts from here,
    // and not from the folder that Ply runs in.
    let top = (root.ancestors())
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(&root);
    let is_dir = |entry: &ignore::DirEntry| entry.file_type().is_some_and(|t| t.is_dir());
    let entries = WalkBuilder::new(&root)
        .current_dir(top)
        // `.ignore` files configure other search tools, and say nothing here.
        .ignore(false)
        // Git does the same where the file system usually ignores case.
        .ignore_case_insensitive(cfg!(any(target_os = "macos", windows)))
        .filter_entry(move |entry| {
            let name = entry.file_name().to_string_lossy();
            // A `!` rule turns off the walker's own check for hidden files.
            entry.depth() == 0
                || !(name.starts_with('.')
                    || is_dir(entry)
                        && (is_skipped_dir_name(&name) || entry.path().join(".git").exists()))
        })
        .build();
    let mut files: Vec<PathBuf> = (entries.flatten())
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .map(ignore::DirEntry::into_path)
        .filter(|path| path.extension().is_some_and(|ext| ext == "md") && !read.contains(path))
        .filter_map(|path| path.strip_prefix(&root).ok().map(Path::to_path_buf))
        .collect();
    files.sort_unstable();
    files
}

/// Counts the Markdown files under `repo_root` that `graph` doesn't hold, and
/// says where they are. It leaves out what Git ignores, hidden files and
/// folders, nested repositories, linked files, and the folders that Ply never
/// indexes.
pub fn unread_markdown(repo_root: &Path, graph: &KnowledgeGraph) -> UnreadMarkdown {
    group(&unread_files(repo_root, graph))
}

/// Groups `files` by the folder at the repository root.
pub(crate) fn group(files: &[PathBuf]) -> UnreadMarkdown {
    let mut groups: BTreeMap<PathBuf, (PathBuf, usize)> = BTreeMap::new();
    for path in files {
        let top = path.iter().take(1).collect();
        groups
            .entry(top)
            .and_modify(|(shared, files)| {
                *shared = common_folder(shared, path);
                *files += 1;
            })
            .or_insert_with(|| (path.clone(), 1));
    }

    let mut places: Vec<UnreadPlace> = (groups.into_values())
        .map(|(path, files)| UnreadPlace {
            path: path.to_string_lossy().replace('\\', "/"),
            files,
        })
        .collect();
    places.sort_by(|a, b| b.files.cmp(&a.files).then_with(|| a.path.cmp(&b.path)));
    let files = places.iter().map(|place| place.files).sum();
    let more_places = places.len().saturating_sub(MAX_PLACES);
    places.truncate(MAX_PLACES);
    UnreadMarkdown {
        files,
        places,
        more_places,
    }
}

fn common_folder(a: &Path, b: &Path) -> PathBuf {
    (a.iter().zip(b.iter()))
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::PlyConfig;

    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str, files: &[&str]) -> Self {
            let root =
                std::env::temp_dir().join(format!("ply-unread-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            for file in files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "# T\n").unwrap();
            }
            Self(root)
        }

        fn unread(&self, config: &str) -> UnreadMarkdown {
            let cfg = PlyConfig::parse(config).unwrap();
            let graph = KnowledgeGraph::build_from_repo(&self.0, &cfg).unwrap();
            unread_markdown(&self.0, &graph)
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn places(unread: &UnreadMarkdown) -> Vec<(&str, usize)> {
        (unread.places.iter())
            .map(|p| (p.path.as_str(), p.files))
            .collect()
    }

    /// Each place must be something that a reader can open, search, or add to
    /// `docs`, so it's as deep as the files allow.
    #[test]
    fn unread_files_are_grouped_by_the_folder_to_look_in() {
        let repo = Repo::new(
            "places",
            &[
                "docs/a.md",
                "spec/core/one.md",
                "spec/core/two.md",
                "spec/light/three.md",
                "app/web/notes/x.md",
                "app/web/notes/deep/y.md",
                "STYLE.md",
            ],
        );
        let unread = repo.unread("");
        assert_eq!(unread.files, 6);
        assert_eq!(unread.more_places, 0);
        assert_eq!(
            places(&unread),
            [("spec", 3), ("app/web/notes", 2), ("STYLE.md", 1)]
        );
        // Each path that the report gives works in `docs`.
        let all = "[project]\ndocs = [\"docs\", \"spec\", \"app/web/notes\", \"STYLE.md\"]\n";
        assert_eq!(repo.unread(all), UnreadMarkdown::default());
    }

    /// Files that no team member wrote as docs would bury the ones to read.
    #[test]
    fn tool_folders_and_nested_repositories_do_not_count() {
        let repo = Repo::new(
            "skipped",
            &[
                "docs/a.md",
                "node_modules/dep/README.md",
                "vendor/lib/README.md",
                ".github/template.md",
                "third/.git/HEAD",
                "third/README.md",
                "src/notes.txt",
            ],
        );
        assert_eq!(repo.unread(""), UnreadMarkdown::default());
    }

    /// An ignored folder holds what a tool wrote, or what somebody keeps to
    /// themselves, and a search prints passages from the files listed here.
    #[test]
    fn files_that_git_ignores_do_not_count() {
        let files = [
            "docs/a.md",
            "Pods/Lib/README.md",
            "notes/mine.md",
            "spec/b.md",
        ];
        let repo = Repo::new("ignored", &files);
        fs::write(repo.0.join(".gitignore"), "/Pods/\n").unwrap();
        fs::write(repo.0.join("notes/.gitignore"), "*\n").unwrap();
        // Another tool's list says nothing about what the team keeps.
        fs::write(repo.0.join(".ignore"), "spec\n").unwrap();
        // Git's rules need a repository.
        assert_eq!(repo.unread("").files, 3);
        fs::create_dir(repo.0.join(".git")).unwrap();
        assert_eq!(places(&repo.unread("")), [("spec/b.md", 1)]);
        // A clone can have rules that the team doesn't share.
        fs::create_dir(repo.0.join(".git/info")).unwrap();
        fs::write(repo.0.join(".git/info/exclude"), "/spec/\n").unwrap();
        assert_eq!(repo.unread("").files, 0);
    }

    /// Tools keep their own files in hidden folders. An ignore file that lists
    /// what to keep says nothing about them.
    #[test]
    fn an_ignore_rule_does_not_bring_back_a_hidden_file() {
        let files = [
            ".github/a.md",
            ".tool/copies/b.md",
            "notes/.c.md",
            "notes/d.md",
        ];
        let repo = Repo::new("ignored-hidden", &files);
        fs::create_dir(repo.0.join(".git")).unwrap();
        for rules in ["", "*\n!*/\n!*.md\n", ".*\n!.github/\n!.c.md\n"] {
            fs::write(repo.0.join(".gitignore"), rules).unwrap();
            assert_eq!(places(&repo.unread("")), [("notes/d.md", 1)], "{rules}");
        }
    }

    #[test]
    fn the_rules_of_the_repository_apply_in_a_subfolder() {
        let repo = Repo::new("ignored-above", &["app/docs/a.md", "app/notes/mine.md"]);
        fs::create_dir(repo.0.join(".git")).unwrap();
        fs::write(repo.0.join(".gitignore"), "/app/notes/\n").unwrap();
        let app = repo.0.join("app");
        let graph = KnowledgeGraph::build_from_repo(&app, &PlyConfig::default()).unwrap();
        assert_eq!(unread_markdown(&app, &graph), UnreadMarkdown::default());
    }

    /// On these systems Git ignores `notes` for the rule `Notes`, and a search
    /// must not print from a folder that its owner believes is ignored.
    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn the_rules_ignore_case_where_git_does() {
        let repo = Repo::new("ignored-case", &["notes/mine.md"]);
        fs::create_dir(repo.0.join(".git")).unwrap();
        fs::write(repo.0.join(".gitignore"), "/Notes/\n").unwrap();
        assert_eq!(repo.unread("").files, 0);
    }

    #[test]
    fn a_long_list_says_how_many_places_it_leaves_out() {
        let files: Vec<String> = (0..MAX_PLACES + 3).map(|i| format!("F{i:02}.md")).collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let unread = Repo::new("long", &files).unread("");
        assert_eq!(unread.files, MAX_PLACES + 3);
        assert_eq!(unread.places.len(), MAX_PLACES);
        assert_eq!(unread.more_places, 3);
    }

    /// `docs/index.md` often links to the README. Ply reads the README through
    /// the link, so the report must not say that it doesn't.
    #[cfg(unix)]
    #[test]
    fn a_file_that_ply_reads_through_a_link_is_not_unread() {
        let repo = Repo::new("linked", &["README.md", "guide/b.md"]);
        fs::create_dir_all(repo.0.join("docs")).unwrap();
        std::os::unix::fs::symlink("../README.md", repo.0.join("docs/index.md")).unwrap();
        assert_eq!(places(&repo.unread("")), [("guide/b.md", 1)]);
        assert_eq!(
            repo.unread("[project]\ndocs = [\"./docs/\", \"guide/\"]\n"),
            UnreadMarkdown::default()
        );
    }
}
