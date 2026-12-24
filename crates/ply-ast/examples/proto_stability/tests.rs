use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::{corpus, format, measure};

fn write_file(root: &Path, rel: &str, body: &str) -> Result<()> {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, body)?;
    Ok(())
}

fn sources_from(entries: &[(&str, &str)]) -> corpus::Sources {
    entries
        .iter()
        .map(|(k, v)| (PathBuf::from(k), v.as_bytes().to_vec()))
        .collect::<BTreeMap<_, _>>()
}

#[test]
fn corpus_loads_exact_modules_and_rejects_invalid_inputs() -> Result<()> {
    let scratch = corpus::Scratch::new()?;
    let root = scratch.root();
    write_file(
        root,
        "example.com/mod@v1.0.0/a.proto",
        "syntax = \"proto3\";\n",
    )?;
    write_file(
        root,
        "example.com/mod@v1.0.0/testdata/b.proto",
        "syntax = \"proto3\";\n",
    )?;
    write_file(root, "example.com/mod@v1.0.0/readme.txt", "ignored")?;
    write_file(
        root,
        "example.com/mod@v2.0.0/c.proto",
        "syntax = \"proto3\";\n",
    )?;
    write_file(root, "example.com/empty@v1.0.0/notes.txt", "no protos")?;

    #[cfg(unix)]
    std::os::unix::fs::symlink(
        root.join("example.com/mod@v2.0.0/c.proto"),
        root.join("example.com/mod@v1.0.0/link.proto"),
    )?;

    let loaded = corpus::load(root, "example.com/mod@v1.0.0\n")?;
    let keys: Vec<PathBuf> = loaded.keys().cloned().collect();
    assert_eq!(
        keys,
        vec![
            PathBuf::from("example.com/mod@v1.0.0/a.proto"),
            PathBuf::from("example.com/mod@v1.0.0/testdata/b.proto"),
        ]
    );

    assert!(corpus::load(root, "example.com/missing@v1.0.0\n").is_err());
    assert!(corpus::load(root, "example.com/empty@v1.0.0\n").is_err());
    assert!(corpus::load(root, "../escape@v1.0.0\n").is_err());
    Ok(())
}

#[test]
fn control_edits_first_occurrence_and_counts_distinct_files() -> Result<()> {
    let orig = sources_from(&[
        (
            "m@v1/msg.proto",
            "syntax = \"proto3\";\npackage p;\nmessage M {\n  string a = 1;\n  string b = 1;\n}\n",
        ),
        (
            "m@v1/opt.proto",
            "syntax = \"proto3\";\npackage p;\noption (custom) = 1;\nmessage Opt { string x = 2; }\n",
        ),
        (
            "m@v1/none.proto",
            "syntax = \"proto3\";\npackage p;\nmessage Keep { string y = 2; }\n",
        ),
    ]);

    let ctrl = format::control(&orig);
    assert_eq!(
        ctrl.get(Path::new("m@v1/msg.proto")).map(Vec::as_slice),
        Some(
            b"syntax = \"proto3\";\npackage p;\nmessage M {\n  string a = 101;\n  string b = 1;\n}\n"
                .as_slice()
        )
    );
    assert_eq!(
        ctrl.get(Path::new("m@v1/opt.proto")).map(Vec::as_slice),
        Some(
            b"syntax = \"proto3\";\npackage p;\noption (custom) = 101;\nmessage Opt { string x = 2; }\n"
                .as_slice()
        )
    );
    assert_eq!(
        ctrl.get(Path::new("m@v1/none.proto")).map(Vec::as_slice),
        orig.get(Path::new("m@v1/none.proto")).map(Vec::as_slice)
    );

    let scratch = corpus::Scratch::new()?;
    let before = measure::snapshot(&scratch.stage("original", &orig)?, &orig)?;
    let after = measure::snapshot(&scratch.stage("control", &ctrl)?, &ctrl)?;
    measure::validate_variant(&before, &after)?;
    assert_eq!(
        measure::control(&before, &after)?,
        measure::Control {
            edited_files: 2,
            signature_changed_files: 1,
        }
    );
    Ok(())
}

#[test]
fn compare_qualifies_by_file_and_counts_changes_independently() -> Result<()> {
    let base = "syntax = \"proto3\";\npackage dup;\nmessage Item {\n  string id = 1;\n}\n";
    let orig = sources_from(&[("a@v1/a.proto", base), ("b@v1/b.proto", base)]);
    let next = sources_from(&[
        (
            "a@v1/a.proto",
            "syntax = \"proto3\";\npackage dup;\n// comment\nmessage Item { string id = 1; };\n",
        ),
        (
            "b@v1/b.proto",
            "syntax = \"proto3\";\npackage dup;\nmessage Item {\n  string key = 1;\n}\n",
        ),
    ]);

    let scratch = corpus::Scratch::new()?;
    let before = measure::snapshot(&scratch.stage("original", &orig)?, &orig)?;
    let after = measure::snapshot(&scratch.stage("google", &next)?, &next)?;
    measure::validate_variant(&before, &after)?;
    assert_eq!(
        measure::compare(&before, &after),
        measure::Row {
            changed_files: 2,
            unchanged: 2,
            signature: 1,
            body: 1,
            missing: 1,
            added: 1,
        }
    );
    Ok(())
}

#[test]
fn rejects_malformed_variant_and_omitted_staged_file() -> Result<()> {
    let orig = sources_from(&[(
        "m@v1/a.proto",
        "syntax = \"proto3\";\npackage p;\nmessage A { string x = 1; }\n",
    )]);
    let broken = sources_from(&[("m@v1/a.proto", "syntax = \"proto3\";\nmessage A {\n")]);

    let scratch = corpus::Scratch::new()?;
    let orig_dir = scratch.stage("original", &orig)?;
    let before = measure::snapshot(&orig_dir, &orig)?;
    let after = measure::snapshot(&scratch.stage("broken", &broken)?, &broken)?;
    assert!(measure::validate_variant(&before, &after).is_err());

    fs::remove_file(orig_dir.join("m@v1/a.proto"))?;
    assert!(measure::snapshot(&orig_dir, &orig).is_err());
    Ok(())
}
