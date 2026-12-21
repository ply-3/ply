//! Runs `ply ack` as an author runs it, and reads what it prints.

// Helpers sit in a `cfg(test)` module so that the workspace lint that bans
// `unwrap` in shipped code treats them as test code.
#[cfg(test)]
mod ack {
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    fn ply_ack(root: &Path, args: &[&str]) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_ply"))
            .arg("--root")
            .arg(root)
            .arg("ack")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// Each scoped ack must carry forward the other writer's acknowledged
    /// records while leaving an unrelated edit pending review.
    #[test]
    fn concurrent_scoped_acks_match_serial_execution() {
        let root = std::env::temp_dir().join(format!("ply-ack-writers-{}", std::process::id()));
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn run() {}\n").unwrap();
        let rule = |id: &str, prose: &str| {
            let text = format!("---\nid: {id}\nkind: invariant\nstatus: active\nauthority: binding\n---\n# Rule {id}\n\n[[sym:run]] {prose}\n");
            fs::write(root.join(format!("docs/{id}.md")), text).unwrap();
        };
        for n in 0..128 {
            rule(&format!("rule{n}"), "old");
        }
        ply_ack(&root, &["--dry-run"]);
        assert!(!root.join(".ply").exists());
        ply_ack(&root, &[]);
        let ledger = root.join(ply_core::LOCK_PATH);
        let before = fs::read(&ledger).unwrap();
        for id in ["rule0", "rule1", "rule2"] {
            rule(id, "edited");
        }
        ply_ack(&root, &["rule0"]);
        let first = fs::read(&ledger).unwrap();
        ply_ack(&root, &["rule1"]);
        let serial = fs::read(&ledger).unwrap();
        assert_ne!(before, first);
        assert_ne!(first, serial);
        assert!(ply_ack(&root, &["--dry-run"]).contains("rule2"));

        fs::write(&ledger, before).unwrap();
        let ready = std::sync::Barrier::new(2);
        let ack = |id| {
            ready.wait();
            ply_ack(&root, &[id]);
        };
        std::thread::scope(|scope| {
            scope.spawn(|| ack("rule0"));
            ack("rule1");
        });
        assert_eq!(fs::read(ledger).unwrap(), serial);
        fs::remove_dir_all(root).unwrap();
    }

    /// An ack that waits for another writer must record the text and the code
    /// that it finds afterwards. Hashes from before the wait would replace the
    /// acknowledgment that the other writer made.
    #[test]
    fn an_ack_that_waits_keeps_the_acknowledgment_it_waited_for() {
        let root = std::env::temp_dir().join(format!("ply-ack-waits-{}", std::process::id()));
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        let doc = |prose: &str| {
            let text =
                format!("---\nid: rule\nkind: invariant\n---\n# Rule\n\n[[sym:run]] {prose}\n");
            fs::write(root.join("docs/rule.md"), text).unwrap();
        };
        let code = |body: &str| {
            fs::write(
                root.join("src/lib.rs"),
                format!("pub fn run() {{ {body} }}\n"),
            )
            .unwrap();
        };
        let ledger = root.join(ply_core::LOCK_PATH);
        doc("new");
        code("new()");
        ply_ack(&root, &[]);
        let newer = fs::read(&ledger).unwrap();
        // The other writer changes the doc, then the code.
        for (args, prose, body) in [
            (&[][..], "old", "new()"),
            (&["rule"], "old", "new()"),
            (&[], "new", "old()"),
            (&["rule"], "new", "old()"),
        ] {
            doc(prose);
            code(body);
            ply_ack(&root, &[]);
            assert_ne!(fs::read(&ledger).unwrap(), newer);

            let other = ply_core::lock_checkout(&root).unwrap();
            let mut waiting = Command::new(env!("CARGO_BIN_EXE_ply"))
                .arg("--root")
                .arg(&root)
                .arg("ack")
                .args(args)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            // Long enough for an ack that reads before it waits to do so.
            std::thread::sleep(std::time::Duration::from_secs(1));
            assert!(waiting.try_wait().unwrap().is_none(), "ack didn't wait");
            doc("new");
            code("new()");
            fs::write(&ledger, &newer).unwrap();
            drop(other);
            assert!(waiting.wait().unwrap().success());
            assert_eq!(fs::read(&ledger).unwrap(), newer, "{args:?}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    /// The next writer copies the ledger that it finds when it gets the lock,
    /// so an ack must replace the ledger before it lets go.
    #[cfg(unix)]
    #[test]
    fn an_ack_writes_the_ledger_before_it_releases_the_lock() {
        let root = std::env::temp_dir().join(format!("ply-ack-releases-{}", std::process::id()));
        fs::create_dir_all(root.join("docs")).unwrap();
        let edit = |prose: &str| {
            for n in 0..128 {
                let text = format!("---\nid: rule{n}\nkind: invariant\n---\n# Rule\n\n{prose}\n");
                fs::write(root.join(format!("docs/rule{n}.md")), text).unwrap();
            }
        };
        let ledger = root.join(ply_core::LOCK_PATH);
        edit("new");
        ply_ack(&root, &[]);
        let newer = fs::read(&ledger).unwrap();
        edit("old");
        ply_ack(&root, &[]);
        assert_ne!(fs::read(&ledger).unwrap(), newer);
        edit("new");

        let mut ack = Command::new(env!("CARGO_BIN_EXE_ply"))
            .arg("--root")
            .arg(&root)
            .arg("ack")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let probe = fs::File::open(&root).unwrap();
        while probe.try_lock().is_ok() {
            probe.unlock().unwrap();
            if ack.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        let next = ply_core::lock_checkout(&root).unwrap();
        let found = fs::read(&ledger).unwrap();
        drop(next);
        assert!(ack.wait().unwrap().success());
        assert_eq!(found, newer);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn ack_keeps_the_lock_private_and_inside_the_repository() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let dir = std::env::temp_dir().join(format!("ply-ack-private-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let root = dir.join("repo");
        fs::create_dir(&root).unwrap();
        ply_ack(&root, &[]);
        let path = root.join(ply_core::LOCK_PATH);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        ply_ack(&root, &[]);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // A checkout can contain a linked .ply directory. Even the first
        // acknowledgment must leave the directory it points at untouched.
        fs::remove_dir_all(root.join(".ply")).unwrap();
        symlink(&dir, root.join(".ply")).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_ply"))
            .arg("--root")
            .arg(&root)
            .arg("ack")
            .output()
            .unwrap();
        assert!(!out.status.success(), "{out:?}");
        assert!(!dir.join("anchors.lock").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    /// After an upgrade, `ply ack` rewrites the lock and accepts nothing. If it
    /// said only "nothing changed", the author would commit a diff of the whole
    /// lock without an explanation. If it listed the records, they would look
    /// like decisions that the author made.
    #[test]
    fn an_ack_that_only_moves_records_to_new_rules_says_so() {
        let root = std::env::temp_dir().join(format!("ply-ack-output-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        for dir in ["src", "docs"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let config = "[project]\nname = \"fixture\"\ndocs = [\"docs\"]\ncode = [\"src\"]\n";
        fs::write(root.join("ply.toml"), config).unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn charge() {}\n").unwrap();
        fs::write(root.join("docs/a.md"), "# A\n\n[[sym:charge]] adds.\n").unwrap();
        ply_ack(&root, &[]);

        let path = root.join(".ply/anchors.lock");
        let current = fs::read_to_string(&path).unwrap();
        let older = current.replace("\"rules\":\"rust-1\"", "\"rules\":\"rust-0\"");
        assert_ne!(older, current);
        fs::write(&path, &older).unwrap();
        let line =
            "The source text behind 1 lock record is unchanged, although its hash rules changed.";
        let dry_run = ply_ack(&root, &["--dry-run"]);
        assert_eq!(fs::read_to_string(&path).unwrap(), older);
        let first = ply_ack(&root, &[]);
        assert_eq!(fs::read_to_string(&path).unwrap(), current);
        let second = ply_ack(&root, &[]);
        fs::remove_dir_all(&root).unwrap();

        assert!(dry_run.contains("nothing would change"), "{dry_run}");
        assert!(dry_run.contains(line), "{dry_run}");
        assert!(first.contains("nothing changed since"), "{first}");
        assert!(first.contains(line), "{first}");
        for text in [dry_run, first] {
            assert!(!text.contains("accept"), "{text}");
        }
        assert!(!second.contains("hash rules"), "{second}");
    }
}
