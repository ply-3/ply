//! Optional navigation over literal, top-level imports. A match is static
//! evidence of a reference, never evidence that a call ran.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use tree_sitter::Parser;

use crate::{is_within, lang, parse_in_budget, read_source, SymbolIndex};

/// Indexed targets and first source lines, keyed by importing file.
/// Never open an import target. Resolve names against the index only.
pub fn local_imports(
    root: &Path,
    index: &SymbolIndex,
) -> BTreeMap<String, BTreeMap<String, usize>> {
    let mut result = BTreeMap::new();
    let Ok(root) = root.canonicalize() else {
        return result;
    };
    let paths: BTreeSet<_> = index
        .files()
        .iter()
        .filter_map(|p| p.to_str())
        .map(|p| p.replace('\\', "/"))
        .collect();
    let mut aliases = BTreeMap::new();
    let mut configs = BTreeMap::new();
    for path in &paths {
        let file = Path::new(path);
        let ext = file.extension().and_then(|s| s.to_str()).unwrap_or("");
        if !matches!(
            ext,
            "py" | "js" | "jsx" | "ts" | "tsx" | "mjs" | "mts" | "cjs" | "cts"
        ) {
            continue;
        }
        let Some(language) = lang::for_extension(ext) else {
            continue;
        };
        let absolute = root.join(file);
        if !is_within(&root, &absolute) {
            continue;
        }
        let Ok(src) = read_source(&absolute) else {
            continue;
        };
        let mut parser = Parser::new();
        if parser.set_language(&language.grammar(ext)).is_err() {
            continue;
        }
        let Some(Ok(tree)) = parse_in_budget(&mut parser, src.as_bytes()) else {
            continue;
        };
        let mut cursor = tree.walk();
        for node in tree.root_node().named_children(&mut cursor) {
            if node.has_error() {
                continue;
            }
            let target = match (ext, node.kind()) {
                ("py", "import_from_statement") => node
                    .child_by_field_name("module_name")
                    .and_then(|n| n.utf8_text(src.as_bytes()).ok())
                    .and_then(|module| python(file.parent()?, module, &paths)),
                (_, "import_statement" | "export_statement") if ext != "py" => node
                    .child_by_field_name("source")
                    .and_then(|n| n.utf8_text(src.as_bytes()).ok())
                    .and_then(|quoted| quoted.get(1..quoted.len().checked_sub(1)?))
                    .and_then(|module| {
                        let base = file.parent()?;
                        if let Some(local) = module.strip_prefix("@/") {
                            let dir = aliases
                                .entry(base.to_owned())
                                .or_insert_with(|| alias_root(&root, base, &mut configs));
                            javascript(dir.as_deref()?, local, &paths)
                        } else if module.starts_with("./") || module.starts_with("../") {
                            javascript(base, module, &paths)
                        } else {
                            None
                        }
                    }),
                _ => None,
            };
            if let Some(target) = target.filter(|t| t != path) {
                result
                    .entry(path.clone())
                    .or_insert_with(BTreeMap::new)
                    .entry(target)
                    .or_insert(node.start_position().row + 1);
            }
        }
    }
    result
}

// Only recognize a direct @/* -> ./* mapping in a plain JSON tsconfig.
// Never evaluate extends, plugins or a repository's build tools.
fn alias_root(root: &Path, base: &Path, configs: &mut BTreeMap<PathBuf, bool>) -> Option<PathBuf> {
    for dir in base.ancestors() {
        let file = root.join(dir).join("tsconfig.json");
        if !file.exists() {
            continue;
        }
        let direct = configs
            .entry(file.clone())
            .or_insert_with(|| direct_mapping(root, &file).unwrap_or(false));
        return direct.then(|| dir.to_owned());
    }
    None
}

fn direct_mapping(root: &Path, file: &Path) -> Option<bool> {
    if !is_within(root, file) || !file.is_file() {
        return None;
    }
    let config: serde_json::Value = serde_json::from_str(&read_source(file).ok()?).ok()?;
    let opts = &config["compilerOptions"];
    let paths = opts.get("paths")?.as_object()?;
    let base_ok = opts.get("baseUrl").is_none_or(|b| b == "." || b == "./");
    Some(
        base_ok
            && paths.len() == 1
            && paths.get("@/*")? == &serde_json::json!(["./*"])
            && config.get("extends").is_none(),
    )
}

fn python(base: &Path, module: &str, paths: &BTreeSet<String>) -> Option<String> {
    let rest = module.trim_start_matches('.');
    let levels = module.len() - rest.len();
    if levels == 0 || rest.is_empty() {
        return None;
    }
    let mut target = base.ancestors().nth(levels - 1)?.to_owned();
    for name in rest.split('.') {
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return None;
        }
        target.push(name);
    }
    let name = target.to_str()?.replace('\\', "/");
    unique(paths, [format!("{name}.py"), format!("{name}/__init__.py")])
}

fn javascript(base: &Path, module: &str, paths: &BTreeSet<String>) -> Option<String> {
    let mut target = base.to_owned();
    for part in module.split('/') {
        match part {
            "." => {}
            ".." if target.pop() => {}
            ".." | "" => return None,
            _ if part.contains(['\\', ':']) => return None,
            _ => target.push(part),
        }
    }
    let name = target.to_str()?.replace('\\', "/");
    if paths.contains(&name)
        && matches!(
            target.extension()?.to_str()?,
            "js" | "jsx" | "ts" | "tsx" | "mjs" | "mts" | "cjs" | "cts"
        )
    {
        return Some(name);
    }
    unique(
        paths,
        ["ts", "tsx", "js", "jsx"]
            .into_iter()
            .flat_map(|ext| [format!("{name}.{ext}"), format!("{name}/index.{ext}")]),
    )
}

fn unique(
    paths: &BTreeSet<String>,
    candidates: impl IntoIterator<Item = String>,
) -> Option<String> {
    let mut matches = candidates.into_iter().filter(|p| paths.contains(p));
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}
