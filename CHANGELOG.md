# Changelog

This file lists the changes that people who run Ply notice. A release's tag is `v` and the version. Until version 1.0, a minor version can change commands, settings, and file formats. `ply releases` reads this file, and so do the GitHub releases and [ply3.dev/releases](https://ply3.dev/releases).

## Unreleased

### Upgrade

- **Upgrade short `test` anchors in Rust**: a `test` anchor that matched one test can now match a second one with the same name, and `ply check` then reports `E_AMBIGUOUS_ANCHOR`. The message names both tests. Add leading path segments to the anchor, as in `[[test:billing::tests::charges_once]]`, and run `ply ack`. A `symbols(...)` query in a generated region leaves these functions out unless it sets `tests`, so run `ply render` if `ply render --check` fails.
- **Python debug strings**: the hash rules for Python are now `python-2`. Code that didn't change still passes with the lock that you have. After you upgrade, run `ply check --strict`, review what it reports, and then run `ply ack`. Until you do, any later change to Python code that a doc anchors is the warning `W_UNCLASSIFIED_DRIFT`, even if the signature changed, and `ply check` without `--strict` passes. (#129)

### Added

- **A running log of releases**: `ply releases` joins `CHANGELOG.md` to the git tags. It shows what each version changed, which pull request each entry comes from, and which commits since the last tag no entry names. `ply releases --since 0.2.0` shows what changed after the version that you run, and `ply releases 0.3.0 --notes` prints one version's notes for a GitHub release. It needs no setup and no network. A repository without a changelog gets its log from tags alone. `--json` prints the log, and `--html` adds each entry as HTML for a page.

### Changed

- **Search with a full question**: `ply search` and `ply_search` weight each word of a query by how few sections hold it, so words such as "the" and "how" no longer put long sections ahead of the one that answers the question. In a test with 80 questions about the docs of four projects, the expected section was in the first ten results for 49 questions, up from 33. For 80 short queries, it was there for 59, up from 56. A section that matches every word still comes first, and a word in a heading counts twice. The order of results can differ from 0.3.0, for short queries too.
- **Tests from Rust test macros**: a function whose only test attribute is `#[rstest]`, `#[test_case]`, `#[test_matrix]`, `#[quickcheck]`, `#[proptest]`, `#[property_test]`, `#[gtest]`, or `#[wasm_bindgen_test]` is a test, so a doc can cite it with a `test` anchor. In 0.3.0, it was a `sym`. A `sym` anchor to such a function still passes, no hash changes, and you don't need to run `ply ack`.

### Fixed

- **Security: a commit could make `ply diff` run a program.** Git takes a folder with files named `HEAD`, `objects`, and `refs` for a repository, and obeys the `config` next to them. A repository can hold such a folder as ordinary files. `ply diff` in that folder, or with `--root` set to it, then ran a program that the `config` named. Ply now starts git so that it uses only a repository with a `.git`. If you run Ply on repositories or pull requests that you don't trust, upgrade.
- **Security: links that leave the repository.** Ply followed a symbolic link at `ply.toml`, `.ply/links.toml`, `.ply/anchors.lock`, or `Cargo.toml` to any file on the machine. The error for an unreadable `ply.toml` or `.ply/links.toml` then printed a line of that file, and a link to `/dev/zero` filled the memory. `ply init` could create a file outside the repository in the same way. Ply now reports an error for the first three and ignores the `Cargo.toml`. A link to a file inside the repository works as before.
- **Security: file names in the log of a GitHub job.** A file name can hold a line break and a GitHub workflow command, such as `::error::`, and GitHub ran the command when Ply printed the name. The action now turns commands off while text from the pull request prints. Errors and warnings from `ply` on the command line print such text, and terminal control codes, in a form that does nothing.
- **Output piped to `head`**: when the program that reads the output of `ply` stops early, as in `ply symbols | head`, `ply` no longer panics with exit code 101. The command finishes with the exit code that it has without the pipe, so `ply check` still exits with 1 when it finds an error. A failed write to a full disk is still a failure.
- **Labels in Python debug strings**: `f"{x=}"` prints the text `x=`, so an edit to `f"{x =}"` changes the output. `ply check` now reports it as drift. In 0.3.0, it passed. (#129)
- **Retired notes in search**: a Markdown file outside the doc roots whose frontmatter isn't valid YAML could be listed as current after another doc replaced it. `ply search` now reads the replacement when the frontmatter is indented or has blank lines in a list. (#127)

## 0.3.0 (2026-12-23)

### Upgrade

- **Review code examples in binding docs on upgrade.** The new `doc-3` rule preserves whitespace in Markdown code blocks. Older locks cannot tell whether indentation changed. Compare code examples with the last acknowledged revision before running `ply ack`, even if `W_HASH_RULES_CHANGED` is absent. An indented block converted to prose can still match an older hash. Upgrade the CLI and CI together. Prose reflow still passes.

### Added

- Try Ply with `npx ply3-cli`, or use `npm install -g ply3-cli` to install the `ply` command. The npm package includes the native binaries and runs without install scripts.
- Windows x64 users can also download `ply.exe` in a ZIP. Repository paths use forward slashes in search, links, reports and the symbol cache across platforms.
- **Markdown outside the doc roots**: `ply search` also looks through the Markdown files that no doc root covers. Before the results, it lists up to three files that match at least as many of your words as the best section of a doc does. A listed file isn't a doc: it has no authority, and it isn't in the results. If no file matches as well, one line counts the files and names their folders. Another line counts the matches that are retired and the files that Ply can't read, so "nothing matches" no longer looks like "no doc exists". `ply` and `ply init` print the count too. Hidden files and files that match your Git ignore rules don't count. `ply search --json` and the `ply_search` MCP tool have the list in `outside_matches`, and with `ply overview --json` they have the count in `unread_markdown`. No field was removed.
- **Values in JSON**: `status` can be `rejected` or `unknown`. A doc in `ply search --json` and `ply context --json` gains `declared_status` when its author wrote more than the name of a status.

### Changed

- **Decision records in your team's own words**: a doc with a `status` that Ply doesn't list no longer stops every command. Ply reads `Accepted` as accepted and MADR's `superseded by ADR-0123` as superseded. `rejected` is a status, and it's inactive. If the text leaves a doubt, such as `on hold` or `accepted in part`, the doc stays in `ply search` and `ply context`, isn't treated as in force, and shows your words. In the folders of OpenSpec, Spec Kit, and Kiro, a status still counts only as Ply writes it. `ply check` prints the note `N_STATUS_NOT_LISTED`, which doesn't fail `--strict`. In a binding doc, a status that isn't the name of one is still an error.
- **Ply skips files that a tool wrote**: Ply doesn't parse a source file larger than 4 MiB, a JavaScript file whose name ends in `.min.js`, `.min.mjs`, or `.min.cjs`, or a JavaScript file with a line longer than 10,000 bytes. `ply check` lists each one with the reason in `N_UNREADABLE_SOURCES`, as it does for a file that took too long to parse. In 0.2.0, Ply parsed minified bundles of any size. If a doc anchors a symbol in such a file, the anchor is broken: anchor the source that the file was built from. A `file` anchor still tracks it.

### Fixed

- **Concurrent edits.** `ply render` now stops if a destination changed since Ply read it and reports any files already written. Concurrent `ply ack` commands serialize their ledger updates.
- **File coverage.** `ply context` and `ply search --for` find a file anchor through either spelling of an in-repository symlink. Snapshots reuse file evidence and glob checks and avoid full symbol scans for files without declarations.

## 0.2.0 (2026-12-19)

### Upgrade

- **The repository is `ply-3/ply`**: if a workflow has `uses: innerply/ply@v0.1.1`, change it to `uses: ply-3/ply@v0.2.0`. GitHub Actions doesn't follow a renamed owner. Releases from this one on are signed under `ply-3/ply`. To verify an earlier archive, see "Install" in the README.
- **Upgrade SQL anchors**: the three SQL changes under "Fixed" raise the hash rules for SQL to `sql-4`. After you upgrade, `ply check` reports `W_UNCLASSIFIED_DRIFT` on an anchor to a table that 0.1.1 read only in part, and on an anchor to a column that a constraint names. The warning fails `--strict`, although the code didn't change. Review the table, because 0.1.1 might have missed a change to it, and then run `ply ack`. If one of the strings, numbers, or names that 0.1.1 didn't read changed after your last `ply ack`, the anchor to that code gets `W_UNCLASSIFIED_DRIFT` too, and this time the code did change. An anchor to a false column, such as `[[table:room_bookings.EXCLUDE]]`, is broken, so delete it. Other SQL anchors pass. (#106)

The lock format is the same as in 0.1.1, and the hash rules changed only for SQL. If no doc anchors SQL, you don't need to run `ply ack` after you upgrade. If one does, run `ply check --strict`, review what it reports, and then run `ply ack`. Until you do, a later change to that SQL is the warning `W_UNCLASSIFIED_DRIFT`, even if the signature changed.

### Added

- **`ply` shows an overview**: without a command, `ply` shows which docs you can search, which have working code links, and which lack one, and it suggests a search. It writes nothing and needs no setup. In 0.1.1, it printed the usage text and exited with code 2. `ply init` shows the same overview after it writes `ply.toml`, and `ply overview --json` lists every searchable doc. (#92)
- **Code pages in `ply ui`**: the **Code** view has a page for each folder that holds code, and one for your SQL tables and Protocol Buffers messages. Ply writes them from the code and the comments above it, with no model and no setup. `ply build` leaves them out unless you pass `--code-pages`, because they hold names and comments from your code.
- **Search existing docs** with `ply search "session token"`. It finds matching sections without anchors or mappings. Use `--json` or the `ply_search` MCP tool for the same paginated results.
- **`ply mcp` is a server**: `ply mcp` runs a read-only Model Context Protocol (MCP) server over standard input and output. A coding agent's client starts it and calls four tools, `ply_context`, `ply_search`, `ply_check`, and `ply_diff`. The server answers MCP revision `2026-07-28` and the `initialize` handshake of revisions `2025-11-25` and `2025-06-18`. In 0.1.1, `ply mcp` without `--manifest` failed. To set it up, see "Use the MCP server" in the README.
- **Links outside the docs**: `.ply/links.toml` links a doc to code with no edit to the doc, which suits a doc that another tool rewrites. Each `[[links]]` entry has a `doc` path or glob, a `code` list of paths or globs, and an optional `section` heading. `ply context` returns a linked doc for the files that the entry names, and says "mapped to" and the glob. A link can't set a kind, a status, or an authority, and the doc's evidence stays `prose`. `ply check` reports an entry that matches nothing as `W_LINK_NO_DOC`, `W_LINK_NO_CODE`, or `W_LINK_NO_SECTION`, and `ply diff` reports `W_LINK_REMOVED` when a change stops linking a doc that is in force to a file. A repository without the file works as before. For details, see "Link docs to code without editing them" in the README.
- **More in the snapshot**: `snapshot.js`, which `ply build` writes, gains each doc's Markdown source and the bundle that `ply context` gives for each source file, with the file's path. If you publish that directory, check that the paths can be public.
- **`ply check --json` and `ply diff --json`**: each report gains `schema_version`, `passed`, and the gate that `passed` was judged by, which is `strict` for a check and `fail_on` for a diff. They're at the top level, beside the fields that were there, and no field was removed. The fields can change until a contract freezes them.
- **`ply context --json`**: a doc's `relevance` list can hold the origin `mapping`, and an omitted doc can hold an `outline` of its sections. No field was removed.

### Changed

- **`ply ui` and `ply build` without `ply.toml`**: they read the code roots that `ply init` would write, and the `README.md` at the repository root if Ply can read it as a doc. Before, a Go service with its code in `internal/` showed none of it. `ply check` works as before.
- **`ply mcp --manifest`**: the manifest lists the four tools the server can answer. It omits `ply_status` until progress tracking ships. `ply_context` gains the `change` and `format` arguments.
- **The `ply context` budget**: the budget now limits everything that `ply context` prints. Before, it counted only the docs' text, and a bundle could print 26% more than its budget. Headers are shorter: each one names the doc by its path, gives three anchors and a count of the rest, and puts the status on the same line. The "Partial" list at the end is gone, because each partial doc's header says what is missing. With the same budget, a bundle can hold less of your docs than before. To get more, raise `default_token_budget` or pass `--budget`.
- **`tokens_used` in `ply context --json`**: the value is the size of the printed bundle, and it was the size of the docs' text. No field was removed, and `reason` and `relevance` still list every anchor.
- **Two records for one anchor**: every command that reads `.ply/anchors.lock`, `ply ack` included, refuses a lock that holds more than one record for the same binding doc or anchor, and the error names the lines. In 0.1.1, Ply read the last of them. A hand edit, or a merge that kept both sides of a conflict in the lock, could put a record with the current hashes after the acknowledged one, and `ply check` then reported no drift. To fix the file, delete the lines that the error names, review the doc, and run `ply ack <doc>`. `ply ack` doesn't rewrite such a lock, because two records for an anchor don't say what was acknowledged before. When the lock at the base commit holds such records, `ply diff` prints a note and lists the change's record for that anchor as acknowledged, so the change that fixes the lock can pass. It lists a binding doc with two such records as edited, or as removed if the change removes it.
- **Faster pull request reports**. When `ply diff` builds drift evidence for `--format json` or `--summary-out`, it shares a Git process for ordinary file reads and parses each base source path at most once across all anchors. In a generated Rust repository with 1,000 edits and 200 function moves (1,400 changed files in total), the JSON report used 9 Git processes, down from 1,423 in 0.1.1.

### Fixed

- **PostgreSQL `EXCLUDE` constraints**: the elements of a constraint such as `EXCLUDE USING gist (room WITH =, during WITH &&)` aren't columns. In 0.1.1, Ply listed a column named `EXCLUDE`, and it hashed the element `during WITH` as part of the column `during`.
- **SQL tables that Ply read only in part**: a table's signature covers the whole `CREATE TABLE` statement. In 0.1.1, if the grammar couldn't parse an item in the table, such as an `EXCLUDE` constraint or the type `geometry(Point, 4326)`, Ply could stop reading at that item. A change to a later column was then no drift at all. Now it's drift on the table. Most of those later columns still aren't symbols, so anchor the table.
- **SQL strings and numbers that Ply didn't read**: a change to the string in `interval '1 day'`, `DATE '2020-01-01'`, or a table option such as `ENGINE='InnoDB'` is drift. So is a change to the number in `COST 100`, `ROWS 10`, or `DEFAULT -5`, and to the name in `@param`. In 0.1.1, none of these changes was drift, and `ply check --strict` passed on them.

## 0.1.1 (2026-12-16)

### Upgrade

The lock format and the hash rules are the same as in 0.1.0, so you don't need to run `ply ack` after you upgrade.

### Changed

- **Clean reports**: `ply diff` and the pull request report no longer say "All clear". When a changed file holds anchored code and that code is the same, the first line is "No anchored code changed", and it says that Ply didn't compare the rest of the file. In 0.1.0, the report said "All clear" for a change to a constant that an anchored function reads. If a script matches "All clear" in the output, change it to match the new line.
- **Anchoring constants**: the README says to anchor the constant that holds a limit as well as the function that applies it, because Ply doesn't follow names from one symbol to another.

## 0.1.0 (2026-12-16)

This is the first release. It has prebuilt binaries for Linux and macOS on x86_64 and ARM64. "Shipped on `main`" in [docs/ROADMAP.md](./docs/ROADMAP.md) describes what Ply does.

### Upgrade

If you built Ply from `main` before 2026-12-16, the following changes affect you:

- **Package name**: the package is `ply-cli`, and it was `ply-docs`. The command is still `ply`. If you installed it before, run `cargo uninstall ply-docs`, and then install `ply-cli`. In a `sym` anchor that starts with the crate name, `ply_docs::` is `ply_cli::`.
- **No code read**: if Ply indexes no source file and the repository holds some outside the code roots, `ply check` reports `W_NO_CODE_READ`, and `--strict` fails. To fix it, set `code` in `ply.toml`. If your docs cite no code, set `code = []`.
- **Unchecked anchors**: a `proto` or `table` anchor that Ply can't check, because it indexes no definition of that kind, is the warning `W_UNCHECKED_ANCHOR` and not a note, and `--strict` fails. Add the folder that holds the definitions to `code`. If another repository holds them, write the name in backticks.
- **Sections in `ply context`**: when a doc doesn't fit the token budget, the bundle holds the doc's rule sections and the sections that cite your files, instead of leaving the doc out. Binding docs are always whole.
