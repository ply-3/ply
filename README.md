# Ply³

<a name="founding-principle"></a>**Ply³ should be as easy to adopt as an individual tool, as trustworthy as critical infrastructure, and as valuable as the collective knowledge of an organization.**

[How we apply our founding principle](docs/adrs/008-founding-principle.md#five-principles-for-decisions)

Ply³ (Ply Cubed) ships the `ply` command.

> **When a pull request changes code that your docs describe, Ply shows the reviewer which docs.**
> Plain Markdown in git, linked to real symbols, files, and tests in your codebase. Ply reports drift in the pull request, in your editor, and in a local or static docs site. Agents that `AGENTS.md` tells to run `ply context` get the docs for the files they edit.

[**Interactive walkthrough**](https://ply3.dev/#demo)

**Docs site:** https://ply-3.github.io/ply/docs/ shows this repository's docs, the context that `ply context` gives an agent for each source file, the doc-to-code graph, and the roadmap. Ply builds it on every push to `main`. The [Pages snapshot contract](docs/contracts/pages.md) covers this site’s data and agent downloads.

---

## What Ply does

When people and coding agents change code fast, two things break quietly:

1. **Agents miss rules or drown in docs**: pasting every Markdown file into a prompt wastes tokens and feeds the agent obsolete decisions. Skipping the docs means the agent breaks an invariant that it never read.
2. **Docs go stale after refactors**: someone renames a function or changes retry logic, the tests pass, the pull request merges, and the doc that explains the system is wrong.

Ply works on both problems with plain Markdown and a CLI. It adds no runtime library to your application and no file format of its own:

- **Anchors**: a doc links to code with `[[sym:BillingService::charge]]`, `[[file:...]]`, and `[[test:...]]` inside ordinary Markdown.
- **Drift checks**: `ply check` compares formatter-stable Tree-sitter hashes of each anchored symbol's signature and body, and content hashes of anchored files, against `.ply/anchors.lock`. Symbol anchors work in Rust, TypeScript, JavaScript, Python, Go, Ruby, Proto, and SQL. File anchors work in any language.
- **Pull request report**: `ply diff` turns the same comparison into a report, and a [GitHub Action](#add-the-pr-report-to-your-repository) posts it on each pull request.
- **Search** finds the sections that match a query, including requirements in docs that nobody has linked to code. Try `ply search "session token"`.
- **Agent context**: `ply context --for <file>` returns the docs anchored to that file inside a token budget, with active invariants and contracts ranked first and proposals after the docs that are in force. It shows each doc's status and says how many docs have no link to code. It leaves out superseded, deprecated, and archived docs and scratch notes, and it lists any doc that didn't fit as omitted. No `[agent]` setting removes a binding doc that anchors the file.
- **Generated views**: `ply render` writes symbol, schema, coverage, and drift inventories into your docs, and `ply render --check` fails when one is stale.
- **Editor and browser**: `ply lsp` shows hover cards and drift diagnostics in an editor, `ply ui` serves a read-only graph, spec board, drift heatmap, and a page for each folder of your code, and `ply build` writes the same views as a static site.

Ply doesn't judge whether a doc is still true. It reports that the code a doc cites changed, shows the evidence, and records each acknowledgment in `.ply/anchors.lock`, where a reviewer sees it in the diff.

---

## Install

With Node.js 18 or later and npm, try Ply from the root of one repository. It reads your checkout without changing it. You don't need a Ply account, Rust or a configuration file.

```sh
npx ply3-cli
```

Run `npx ply3-cli graph` for a terminal summary or `npx ply3-cli ui` for an interactive graph at the local address it prints. If you keep several repositories in a parent folder, run the command inside one of them or pass `--root path/to/repo`.

The [npm package](https://www.npmjs.com/package/ply3-cli) is `ply3-cli`. It includes the native CLI for macOS and Linux on ARM64 and x64, and Windows on x64. To use the `ply` command in the examples below, install it once.

```sh
npm install -g ply3-cli
ply graph
```

Use `npm uninstall -g ply3-cli` to remove it. If you already installed a standalone copy, keep one installation on your PATH.

### Standalone binaries

**Windows x64** — Download [the Windows ZIP](https://github.com/ply-3/ply/releases/latest/download/ply-x86_64-pc-windows-msvc.zip) from the [latest release](https://github.com/ply-3/ply/releases/latest). Extract `ply.exe` into a folder on your PATH. Open a new terminal in your repository and run `ply graph`. You can also run `ply.exe` directly from PowerShell with its full path.

**macOS and Linux** — Run the installer without Node.js or Rust.

```bash
curl -fsSL https://raw.githubusercontent.com/ply-3/ply/main/scripts/install.sh | sh
```

[The script](./scripts/install.sh) checks the archive's SHA-256 checksum and writes `ply` to `~/.local/bin`. To pick a version or a folder, set `PLY_VERSION` or `PLY_INSTALL_DIR` for `sh`.

<details>
<summary>Verify who built a downloaded archive</summary>

For releases built under `ply-3/ply`, run `gh attestation verify ply-<target>.tar.gz --repo ply-3/ply`.

The first two releases predate the organization rename. Download the attestation from the current repository and verify the original signing identity and commit. For example, run these commands in the directory containing the v0.1.1 archive for your platform.

```bash
archive=ply-aarch64-apple-darwin.tar.gz
gh attestation download "$archive" --repo ply-3/ply
gh attestation verify "$archive" --repo innerply/ply \
  --bundle "sha256:$(shasum -a 256 "$archive" | cut -d ' ' -f 1).jsonl" \
  --source-ref refs/tags/v0.1.1 \
  --source-digest fb13c1b9a926828c384af0677f45513095eba781
```

For v0.1.0, use `refs/tags/v0.1.0` and `04d799c7023fa87f44eeaf8ebc1a7648a1bf5ac3`. The old name above identifies the signer. Use `ply-3/ply` for downloads and GitHub Actions.

</details>

To build the newest code on `main` instead, use Rust 1.90 or later. CI builds Ply with that version on every pull request:

```bash
cargo install --locked --git https://github.com/ply-3/ply ply-cli
```

---

## Get started in your repository

Run `ply` in a checkout to see what you can search before you configure anything. It reads the repository without changing it. For example, a repository with three docs might show the following.

```text
Discovered  3 docs · 3 searchable
  Doc roots · docs, rfcs, adrs
  Searchable by kind · adr 1 · spec 2

Connected   2 of 3 · 1 anchored · 1 by mapping only
  docs/specs/login.md → sym:login
  docs/specs/tokens.md → src/tokens/** (mapping)

Missing     1 doc without a code link
  docs/adrs/session.md

Try  ply search "Session lifetime" --limit 1
```

Try the suggested search. It uses a heading from your repository, preferring a doc without a code link. To bring a doc into `ply context` for a file, add a mapping in `.ply/links.toml`. To have Ply check a claim for drift, add an anchor. A general guide can stay unlinked.

A doc is a Markdown file under a doc root: `docs`, `rfcs`, or `adrs` by default. Frontmatter is optional. A doc without frontmatter is advisory, so a change to the body of a symbol that it cites is only a note, and `ply check --strict` passes. To make a rule that fails the build when its code changes, declare it binding:

```markdown
---
id: inv/config-length
kind: invariant
status: active
---

# Config parsing

[[sym:parse_config]] returns the length of the input.
```

To start checking docs, follow these steps:

1. In the repository root, run `ply init`. Ply writes `ply.toml` and prints the code roots it chose. Those are the default roots, `src`, `crates`, and `packages`, that hold source files that Ply indexes. If none of them does and the repository root holds a manifest, such as `go.mod`, `package.json`, `pyproject.toml`, `Cargo.toml`, or `Gemfile`, or a source file that Ply indexes, the code root is the repository root. If other folders at the root hold source files, such as `tests/`, `proto/`, or `migrations/`, `ply init` lists them as not indexed. To index one, or if the roots don't hold your code, edit `code` in `ply.toml`. The file is optional.
2. Add a doc with an anchor, such as the preceding example, under `docs/`. To find the anchor that names a symbol, run `ply symbols <path>`.
3. Run `ply ack`. Ply records the current docs and code in `.ply/anchors.lock`. Commit the lock.
4. In CI, run `ply check --strict`. It fails when an anchor breaks, a signature changes, an anchored file changes, a binding doc's code changes, or someone edits a binding doc's text, until you review the doc and run `ply ack` again.
5. Optional: [add the PR report](#add-the-pr-report-to-your-repository) to your pull requests.

After you confirm that a doc still holds, run `ply ack <doc-id>` to acknowledge only that doc.

If your repository already has docs, your coding agent can check them against the code and add the first anchors. See [Start Ply in a repository that already has docs](./docs/guides/existing-repository.md).

### Frontmatter and anchors

The following fields and anchors are supported:

- **`kind`**: `invariant`, `contract`, `spec`, `adr`, `runbook`, `view`, `scratch`, or `doc`. Without frontmatter, Ply infers the kind from folder names.
- **`authority`**: `binding`, `advisory`, `historical`, or `ephemeral`. Invariants and contracts default to binding, specs, runbooks, and docs to advisory, ADRs to historical, and views and scratch notes to ephemeral. Ply never infers binding authority from a path. For the reasons, see [ADR-002](./docs/adrs/002-lock-as-ledger-and-evidence-tiers.md).
- **`status`**: `draft`, `proposed`, `accepted`, `active`, `approved`, `implemented`, `verified`, `stale`, `superseded`, `deprecated`, `rejected`, or `archived`, in any case. The last four are inactive: they leave the lock and agent context. If the text says more and its meaning is clear, the first word decides: `superseded by ADR-0123` is superseded, and `accepted; supersedes ADR-0045` is accepted. Any other text, such as `on hold` or `accepted in part`, is `unknown`: Ply still reads the doc and doesn't treat it as in force, and `ply check` prints the note `N_STATUS_NOT_LISTED`. `ply search` and `ply context` show your words beside the status. A binding doc needs the name of a status alone, and anything else is an error.
- **Anchors**: `ply check` verifies `sym`, `file`, `test`, `proto`, and `table` anchors. A `proto` anchor names a protobuf definition with dots, such as `billing.v1.Invoice`, and a `table` anchor names a SQL table, view, column, or constraint, such as `billing.invoices.amount_cents`. If Ply indexes no definition of that kind, the anchor is the warning `W_UNCHECKED_ANCHOR`, because `code` might leave its folder out. Ply parses `route` and `ext` anchors and reports them as unverified notes. A `[[doc-id]]` link points to another doc, and a broken link is an error.

### Drift severity

By default, `ply check` reports the following:

| Change since the last `ply ack` | Binding doc | Other docs |
| :--- | :--- | :--- |
| An anchor no longer resolves | Error | Error |
| A symbol's signature changed | Error | Error |
| A symbol's body changed | Warning | Note |
| An anchored file's content changed | Warning | Warning |
| The doc's own text changed | Warning | Not tracked |

The `[drift]` table in `ply.toml` sets each severity. For the reasoning, see [ADR-003](./docs/adrs/003-drift-severity-by-authority.md).

When you upgrade Ply, a language's hash rules can change. The lock also holds a hash of each anchored symbol's source text, so `ply check` still passes code that didn't change, and adds one `N_OLDER_HASH_RULES` note. It reports each other anchor as `W_UNCLASSIFIED_DRIFT`: under other rules, it can't tell a code change from a formatting edit, or from new rules that read more or less of the source.

Upgrade Ply in its own pull request: if `ply check --strict` passes with the new version, run `ply ack`. The pull request report then gives the number of records that only moved to the new rules, on one line. If it reports `W_HASH_RULES_CHANGED`, the lock can't show whether something changed, as in a lock that an earlier version of Ply wrote without text hashes. In that case, run `ply check --strict` with the earlier version first. For the reasoning, see [ADR-005](./docs/adrs/005-lock-records-name-their-hash-rules.md).

Drift is per symbol. Ply hashes each anchored symbol's own text and doesn't follow the names in it. If an anchored function takes a limit from a constant or delegates its rule to a helper, a change to the constant or the helper isn't drift on that anchor. Anchor whatever holds the rule: for a rule such as "at most three attempts", anchor the constant that holds the 3 and the function that applies it.

---

## Commands

| Command | What it does |
| :--- | :--- |
| `ply` or `ply overview` | Shows which docs are searchable, which have working code links, and which lack links or have unresolved references. It also names the Markdown files that Ply doesn't read. `ply overview --json` lists every searchable doc. |
| `ply init` | Writes `ply.toml`, unless the file exists, with the code roots that hold source files, and prints them. It also lists the other folders that hold source files, which aren't indexed. Then it shows the overview. |
| `ply check` | Resolves every anchor and compares hashes with `.ply/anchors.lock`. `--strict` fails on warnings too. `--json` prints the report, with `schema_version` and `passed`. |
| `ply ack [DOC_ID...]` | Records the current docs and code in the lock, for the whole repository or for the named docs. `--dry-run` shows what it would record. |
| `ply diff <base>` | Shows unacknowledged drift and lock changes since a git ref, each doc that the change retires, and each setting in `ply.toml` that checks less than it did there. `--format` takes `text`, `markdown`, or `json`, and the JSON pairs each doc section with the code diff. `--summary-out <file>` writes the full job summary, and `--fail-on` exits with code 3 when findings reach a threshold. |
| `ply search <query>` | Finds sections by text, with file lines, excerpts, status, authority, and evidence. [Search options](#search-existing-docs). |
| `ply releases [version]` | Shows the running log of releases, from the changelog and the git tags. `--since <version>` shows what an upgrade brings, and `--notes` prints one version's notes. [Keep a log of releases](#keep-a-log-of-releases). |
| `ply context --for <file>...` | Prints the docs that govern the files, ranked by authority and status, inside the `--budget` token limit. `--change <path>` puts the docs of one change, such as `openspec/changes/add-mfa`, ahead of the other current docs. `--json` prints the bundle as JSON. |
| `ply graph` | Prints the doc-to-symbol graph. |
| `ply hover <symbol>` | Lists the docs bound to a symbol: the card that `ply lsp` shows on hover. |
| `ply symbols [path...]` | Lists the anchor that names each symbol in the code roots, or under the paths: the anchor, `file:line`, and the kind. `--json` prints the list. |
| `ply lsp` | Runs the editor server over standard input and output, with hover cards and drift diagnostics. |
| `ply ui` | Serves the graph, spec board, drift heatmap, and code pages at `http://127.0.0.1:4173`. It's read-only and listens on loopback only. It needs no setup: the code pages come from your code and its comments. |
| `ply build --out <dir>` | Writes the same views to a directory that opens from disk or publishes as a static site. The default directory is `ply-site`. The code pages are left out unless you pass `--code-pages`, because they hold names and comments from your code. |
| `ply render` | Writes the result of each `ply-graph` query into its doc. `--check` writes nothing and fails if any result is stale. |
| `ply manifest` | Prints `ply-manifest.json`, the contracts that this repository exports. |
| `ply mcp` | Runs the read-only MCP server over standard input and output, for a coding agent's client. It offers the tools `ply_context`, `ply_search`, `ply_check`, and `ply_diff`. `--manifest` prints the tools as JSON and exits. |

Every command takes `--root <dir>` to run on another repository.

---

## Configure Ply

`ply.toml` is optional, and an unknown key fails the load, so a typo can't silently uncheck docs. This repository's file shows the main tables:

```toml
[project]
name = "ply"
docs = ["docs"]     # doc roots; default: docs, rfcs, adrs
code = ["crates"]   # code roots; default: src, crates, packages

[drift]
broken_anchor = "error"
signature_drift = "error"
body_drift = "warn"

[agent]
default_token_budget = 6000
exclude_kinds = ["scratch"]
always_include_kinds = ["invariant", "contract"]
```

`default_token_budget` is the most that `ply context` prints for one call, in tokens of 4 bytes, with its headers and its list of omitted docs. A binding doc that anchors a target file is always whole, and every omitted doc is listed, so these can exceed the budget, and the bundle then says so. To set the budget for one call, use `--budget`.

`exclude_kinds` leaves docs of those kinds out of `ply context`, except binding docs. If you take `invariant` or `contract` out of `always_include_kinds`, a binding doc of that kind that doesn't anchor the target file is listed as omitted, without its text.

A doc with the status `draft`, `proposed`, or `stale`, or one that Ply doesn't list, isn't in force, so it comes after every current doc in `ply context`. The exception is a binding doc that anchors the target file, which is always included, with its status. To work on a proposal, select it with `--change`.

When `code` in `ply.toml` names a folder that doesn't exist, `ply check` reports an `N_MISSING_CODE_ROOT` note for it. A note doesn't fail `--strict`. Without `ply.toml`, or when it doesn't set `code`, Ply reads the default roots that exist and reports nothing about the others.

If Ply indexes no source file at all and the repository holds some in other folders, `ply check` reports `W_NO_CODE_READ` and names them, and `--strict` fails. To fix it, list the folders in `code`. If your docs cite no code, set `code = []`.

### Read docs from other tools

A `[sources]` table sets `kind`, `status`, and locking for docs by path, which suits tools that keep docs in folders without frontmatter. Ply tests a doc's path against your rules in order, then against the rules of each preset, and the first match wins. Frontmatter in a file overrides a rule field by field. A rule can't set `authority`, or the kind `invariant` or `contract`.

Rules are also how you tell Ply to ignore an area: `lock = false` stops drift checks for the docs in a folder, and `status = "archived"` also leaves them out of agent context. Neither applies to a binding doc. To retire a binding doc, set `status` in its own frontmatter.

```toml
[sources]
presets = ["openspec", "speckit"]   # optional; leave it out to turn on every preset

[[sources.rules]]
path = "notes/archive/**"
status = "archived"
lock = false                # leave these docs' anchors out of the lock
```

Ply has a preset for each of three spec-driven tools: [OpenSpec](https://github.com/Fission-AI/OpenSpec), [GitHub Spec Kit](https://github.com/github/spec-kit), and [Kiro](https://kiro.dev/docs/specs/). Each preset is on by default and does nothing in a repository that doesn't use its tool. The presets read the tools' files as follows:

| Preset | Path | Read as |
| :--- | :--- | :--- |
| `openspec` | `openspec/changes/archive/**` | Archived: not locked, left out of agent context, shown in the board's **Archived** column. |
| `openspec` | `openspec/changes/**` | Proposed and unlocked: in agent context, with anchors resolved but not locked. |
| `openspec` | `openspec/specs/**/spec.md` | An active, advisory spec. |
| `speckit` | `specs/**/spec.md` | An active, advisory spec. |
| `speckit` | Other files in `specs/`, and `.specify/memory/**` | An active, advisory doc. |
| `kiro` | `.kiro/specs/**/requirements.md` and `bugfix.md` | An active, advisory spec. |
| `kiro` | Other files in `.kiro/specs/`, and `.kiro/steering/**` | An active, advisory doc. |

Without a `ply.toml`, Ply reads these folders along with the default doc roots. It reads `specs/` only if the repository also has `.specify/` and a folder in `specs/` holds a `spec.md`, because other projects use that name too. If `ply.toml` lists `docs`, Ply reads only what you list: `ply init` adds the folders to the list, and `ply check` prints an `N_PRESET_ROOT_NOT_LISTED` note if the list leaves out a preset's folders.

Spec Kit and Kiro don't record that a spec is finished, so Ply reads every one as active. If you retire specs, add a rule with `status = "archived"` for their folder. The tools' files carry no anchors, so a preset alone gives you no drift checks. Drift checks start when you add anchors to a spec. If you make a Kiro file binding, each `#[[file:...]]` reference in it is also an anchor.

A `presets` list is exact, so a preset that a later version of Ply adds stays off until you list it. `ply init` leaves the key out. If your `ply.toml` has the line `presets = ["openspec"]` from an earlier build, delete it to turn on the other presets.

To use another tool with Ply, add its folder to `docs`, and describe its layout with rules. For details, see the [doc sources spec](./docs/specs/v0.4.x-doc-sources.md).

### Search existing docs

You can search the docs Ply reads before running `ply init` or linking anything.

```sh
ply search "session token"
ply search sessionToken --kind spec --limit 5 --json
ply search "session timeout" --change openspec/changes/add-mfa
ply search "session timeout" --for src/auth --authority binding
```

Search ignores case and splits identifiers into words. Current docs come first unless you select a change. Within each group, sections that match every word come first. For the others, a word counts for more if fewer sections hold it, and it counts twice in a heading, so you can search with a few words or a full question. Partial matches are included. The first page shows up to ten sections. Use `--limit` and `--offset` to read further.

Repeat `--kind` or `--authority` to include multiple values. Use `--for` only when you want docs linked to an existing file or folder. Search respects the agent's kind exclusions and skips inactive docs unless you pass `--include-inactive`. A hit creates no link and makes no claim about implementation progress.

The results hold only the docs that Ply reads. `ply search` also looks through the other Markdown files in the repository, and lists up to three of them before the results:

```text
Outside the doc roots · 1 of 24 Markdown files matches as many words as the best section of a doc. Ply can't say whether a file there is current.
To search a file there as a doc, add it to docs in ply.toml.

spec/limits.md:3-5  ## Retry limit
  outside the doc roots
  matches `limit retry`
  Three in a day.
```

The following rules apply to that list:

- **A file is listed only if it's a close match**: one of its sections matches at least as many of your words as the best section of a doc does. If no file does, one line counts the files and names their folders.
- **A listed file isn't a doc**: it has no authority, and it's in no count. To search it with your docs, add it or its folder to `docs` in `ply.toml`.
- **Retired files stay out**: a file is listed only with `--include-inactive` if its frontmatter retires it, or if a rule in `ply.toml` or the archive folder of a root `openspec/` does. The line `Not listed` counts these files, and the ones that Ply can't read: files over 1 MiB, in UTF-16, or that it can't open.
- **A filter turns the list off**: with `--kind`, `--authority`, or `--for`, Ply searches only docs, because it doesn't know the kind, the authority, or the links of another file.
- **Some files don't count**: Ply leaves out files that match your Git ignore rules, even if Git tracks them, hidden files and folders, nested repositories, and the folders that hold dependencies or build output by their usual names: `node_modules`, `vendor`, `venv`, `target`, `build`, `dist`, and `__pycache__`.

JSON and the MCP tool have the list in `outside_matches`, which is `null` if a filter turned it off, and the count and the folders in `unread_markdown`.

### Link docs to code without editing them

A tool that manages a doc can rewrite the file and drop an anchor that you added. To link such a doc to code, list it in `.ply/links.toml`, and commit the file:

```toml
[[links]]
doc = "openspec/**/specs/auth/spec.md"   # the living spec, and each change to it
code = ["src/auth/**", "src/middleware/session.ts"]

[[links]]
doc = "docs/adrs/0007-token-lifetime.md"
section = "## Decision"                   # optional; needs a `doc` without wildcards
code = ["src/auth/tokens.ts"]
```

`ply context --for src/auth/login.ts` then returns both specs, and each one says "mapped to `src/auth/**`". The following rules apply:

- **A link is relevance only.** It says which code a doc is about. It can't set a kind, a status, or an authority, and it can't bring back an archived doc. Ply detects no drift through a link, so the doc's evidence stays `prose` until it has an anchor.
- **A linked doc that doesn't fit the budget** is delivered as the section that the entry names. If the entry names none, the bundle lists the doc as omitted, with its headings and their lines, and doesn't guess a section.
- **A binding doc** that an entry links to a file is always in that file's bundle, as one that anchors the file is.
- **A stale entry is reported.** `ply check` prints `W_LINK_NO_DOC`, `W_LINK_NO_CODE`, or `W_LINK_NO_SECTION` for an entry that matches nothing, and the note `N_LINK_RETIRED_DOC` when every doc that it matches is archived. To link every file in a folder, end the glob with `/**`.
- **A lost link is reported.** `ply diff` prints `W_LINK_REMOVED` when a pull request stops linking a doc that is in force to a file. `ply ack` doesn't clear it.

A repository without the file works as before. For details, see the [links and search spec](./docs/specs/v0.3.x-doc-links-and-search.md).

---

## Generate views in your docs

A `ply-graph` block holds one query. `ply render` writes the query's result into the same doc, directly after the block, between two HTML comments that Markdown renderers hide:

````markdown
```ply-graph
symbols(path="crates/ply-cli/src", name="cmd_*", kind=fn)
```

<!-- ply:generated begin: edit the query above, then run ply render -->

| Symbol | Kind | File |
| :--- | :--- | :--- |
| `ply_cli::cmd_ack` | fn | `crates/ply-cli/src/main.rs` |

<!-- ply:generated end -->
````

Four views exist: `symbols`, `schema`, `coverage`, and `drift`. A generated region is plain Markdown in git, so it stays readable after Ply is removed. Ply leaves the region out of a binding doc's text hash, and the region produces no anchors. Edit the query, never the region. In a binding doc, `ply check` warns when a region differs from its query's result, and the fix is `ply render`. To keep regions in every doc current, run `ply render --check` in CI. Caller, callee, and dependency views aren't available, because Tree-sitter gives no name resolution. For the query grammar, see the [generated views spec](./docs/specs/v0.4.x-generated-views.md).

---

## Keep a log of releases

`ply releases` joins two records that you already have: the changelog, where people say what a change means, and git, which knows the rest. It needs no setup, no network, and no `ply.toml`:

```sh
ply releases                    # every version, with counts
ply releases unreleased         # what the branch gained after its newest tag
ply releases --since 0.2.0      # what changed after the version that you run
ply releases 0.3.0 --notes      # one version's notes, for a GitHub release
```

For each version, the log shows the following:

- **Its entries**, by the headings of [Keep a Changelog](https://keepachangelog.com): Added, Changed, Deprecated, Removed, Fixed, and Security. Ply also reads Upgrade, for what a person must do, and headings that release tools write, such as Bug Fixes. Under any other heading, an entry has no type and keeps the heading's words.
- **The commit and the pull request that wrote each entry.** They come from the changelog's history, also from before a rename of the file. If a later commit reworded the entry, the log names that one. If you write an entry after its change merged, end it with the pull request's number, as in `(#12)`, and the log names that one instead.
- **The commits that no entry names**, without the ones that changed the changelog. Before a release, read this list for a change that users should hear about.
- **Whether the version has a tag.** A tag without a section in the changelog is in the log too, so a repository that has only tags gets a log.

Ply reads `CHANGELOG.md`, `CHANGES.md`, `HISTORY.md`, or `RELEASES.md` at the root, or `docs/CHANGELOG.md`. For another file, use `--file <path>`. A version heading looks like `## 1.2.0`, `## v1.2.0 (2026-12-19)`, or `## [1.2.0] - 2026-12-19`, and its tag is `1.2.0` or `v1.2.0`. Tags for one package of several, such as `parser-v1.2.0`, aren't read. A heading that names no version, such as `## Older versions`, ends the version above it.

The log leaves out what it can't know. A shallow clone gives no counts, commits, or missing tags, and a partial clone gives no commit for an entry. In a partial clone, a git too old to know `GIT_NO_LAZY_FETCH` fetches what it lacks. A tag that isn't on the branch, such as one on a release branch, gets no count, and the next count starts from the newest tag on the branch. If two versions wait for a tag, neither gets a count. A tag that a project moves, such as `v1.2`, doesn't count as the tag of 1.2.0.

`ply releases --json` prints the log for your own page, and `--html` adds each entry as HTML that is safe to insert. The fields can change until a contract freezes them. This repository publishes its log that way, at [ply3.dev/releases](https://ply3.dev/releases), and [its release workflow](./.github/workflows/release.yml) uses `--notes`, so a tag without notes publishes nothing.

---

## Try it on this repository

This repository runs Ply on its own docs. From a clone, run any of the following commands:

```bash
# Verify every anchor and lock record
cargo run -p ply-cli -- check

# Compile a token-budgeted context bundle for an agent
cargo run -p ply-cli -- context --for crates/ply-core/src/graph.rs

# Print the PR report for changes since main
cargo run -p ply-cli -- diff main --format markdown

# List the docs bound to a symbol
cargo run -p ply-cli -- hover KnowledgeGraph::compile_context

# Check that every generated view is current
cargo run -p ply-cli -- render --check

# Browse the graph, spec board, and drift heatmap at http://127.0.0.1:4173
cargo run -p ply-cli -- ui

# Write the same views to ply-site/
cargo run -p ply-cli -- build --out ply-site
```

---

## Add the PR report to your repository

The PR report action runs `ply diff` on each pull request. It writes the full report to the job summary, with each drifted doc section next to the code diff, and it creates or updates one triage comment on the pull request. When the pull request edits, downgrades, or deletes a binding doc, the comment shows each changed passage with the removed words struck through and the added words in bold. It also names each doc that the pull request retires, and what retires it. By default, drift doesn't fail the job. To fail the job on drift, set the `fail-on` input, or run `ply check --strict` in CI. A pull request can weaken `ply.toml` and pass `ply check`, so set `fail-on` to `binding` or `strict` to fail on that too. No threshold fails on a rule that the author edited and acknowledged with `ply ack`: the comment shows the old and new wording for a reviewer to judge. To require a second person, list your binding docs and `.ply/anchors.lock` in `CODEOWNERS`, and require review from code owners on the branch.

The report compares `.ply/anchors.lock` at the base branch with the pull request, so it reports only docs with `[[...]]` anchors and a committed lock. To create the lock, run `ply ack` and commit `.ply/anchors.lock`. Each report says how many of the changed files Ply tracks. A file is tracked when the lock records something in it: the text of a binding doc, a symbol that a doc anchors, or a file that a doc anchors by its path. When Ply tracks none of them, as on a repository without anchors, the report says **No tracked files changed**. When a tracked file changed and nothing anchored in it did, the report says **No anchored code changed**. Ply doesn't compare the rest of that file, so the line isn't a statement that the change is safe.

To add the report, create `.github/workflows/ply-report.yml`:

```yaml
name: Ply PR report

on:
  pull_request:

permissions:
  contents: read
  pull-requests: write

jobs:
  ply-report:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          fetch-depth: 0
          persist-credentials: false
      - uses: ply-3/ply@v0.3.0
```

The action needs the full history to find the merge base, so `fetch-depth: 0` is required. If the checkout is shallow, the action fails and says so. The action doesn't push or fetch, so `persist-credentials: false` keeps the token out of `.git/config` and costs nothing.

The action runs with a token that can write pull request comments. A tag can be moved. To make sure that a later push to the action can't change what runs in your repository, replace `v0.3.0` with a commit SHA. The action then builds `ply` from source. The action pins its own dependencies to commit SHAs for the same reason.

The action gets `ply` in one of two ways:

- **Release tag**: if you pin the action to a release tag, such as `ply-3/ply@v0.3.0`, it downloads the prebuilt binary for that tag and checks its SHA-256 checksum. The release workflow builds binaries for Linux and macOS on x86_64 and ARM64.
- **Branch or commit**: if you pin the action to a branch or a commit SHA, it builds `ply` from that source with the pinned Rust toolchain. The runner caches the binary by a hash of the source, so the build runs once for each version. It also caches the compiled dependencies by `Cargo.lock` and the toolchain, so a new version recompiles only Ply's own crates.

GitHub scopes a cache to the branch that saved it, and a pull request can also restore caches from its base branch. A run on a pull request alone never fills the cache for the next pull request. To share it, also run the workflow on pushes to the default branch, with `base: ${{ github.event.before }}` and `comment: false` for that event. This repository's [`ply-report.yml`](.github/workflows/ply-report.yml) does that.

The PR report Action requires a Linux or macOS runner. The standalone CLI and npm package also run on Windows x64.

The action accepts the following inputs:

| Input | Default | Description |
| :--- | :--- | :--- |
| `base` | `origin/<base branch>` | Git ref to compare against. Set it for events other than `pull_request`. |
| `working-directory` | `.` | Directory to run `ply` in. Ply looks for `ply.toml` from there up to the repository root. |
| `comment` | `true` | Set to `false` to skip the comment. The full report always goes to the job summary. |
| `link-files` | `true` | Set to `false` to omit clickable GitHub file and line links in the report. |
| `quiet-when-clean` | `false` | Set to `true` to skip a new comment when the change touches nothing documented. The action still updates an existing Ply comment. |
| `fail-on` | `none` | Threshold of unacknowledged findings that fails the job. `errors` fails on broken links and signature changes. `binding` also fails on drift in, or edits to, binding docs. `strict` fails on any error or warning. `none` never fails. |
| `install` | `auto` | `auto` downloads the release binary when the action is pinned to a release tag and builds from source otherwise. `release` only downloads. `source` only builds. |
| `github-token` | `github.token` | Token that writes the comment. It needs the `pull-requests: write` permission. |
| `comment-author` | `github-actions[bot]` | Login that posts the comment. Change it only when `github-token` isn't the default token. |

For a pull request from a fork, GitHub gives the workflow a read-only token, so the report goes to the job summary only. The action doesn't use `pull_request_target`.

The action sets two outputs: `report-path`, the path to the comment's Markdown, and `summary-path`, the path to the job summary's Markdown.

---

## Use the editor server

`ply lsp` speaks the Language Server Protocol over standard input and output. To use it, configure your editor's generic language server client to start `ply lsp` in the repository root. Hover over an anchored symbol to see the docs bound to it, and save a change to see drift diagnostics.

Only protocol tests check the server. No editor has run it end to end. VS Code, Cursor, and Zed start a language server only from an extension, and Ply ships none.

---

## Use the MCP server

`ply mcp` speaks the Model Context Protocol (MCP) over standard input and output, so a coding agent can call Ply as tools. The server only reads: it doesn't edit files, acknowledge drift, or write generated views.

To use it, configure your MCP client to start `ply mcp` in the repository root. For a client that reads `.mcp.json`, add the following file to the repository root:

```json
{
  "mcpServers": {
    "ply": { "command": "ply", "args": ["mcp"] }
  }
}
```

The server offers four tools.

| Tool | What it returns |
| :--- | :--- |
| `ply_context` | The Markdown that `ply context --for <file>...` prints for `paths`, with `token_budget` and `change`. A second block lists a hash for each doc. To get a later bundle without the text of a doc that the agent holds, pass its hash in `exclude_doc_hashes`. |
| `ply_search` | The JSON from `ply search --json` for `query`, with close matches from outside the doc roots in `outside_matches`. Use `kinds`, `authorities`, `path` (the CLI’s `--for`), `change`, `include_inactive`, `limit`, and `offset` to narrow or page the results. |
| `ply_check` | What `ply check --json` prints, with one diagnostic for one cause and 100 diagnostics at most. `collapsed`, `min_severity`, `limit`, and `offset` change the view. |
| `ply_diff` | What `ply diff <base> --json` prints, without the evidence and with 100 unacknowledged items at most. `include_evidence`, `min_severity`, `limit`, and `offset` change the view. The evidence comes with the items that it's for. |

In check and diff answers, `passed` and the counts describe the whole report, and `view` says what the answer leaves out. The fields of the JSON can change until a contract freezes them. `schema_version` changes when a field goes away or changes its meaning.

Each tool takes an optional `root` to answer for another repository. The server accepts a `root` only inside a folder that the client lists as one of its roots.

The server answers MCP revision `2026-07-28` and the `initialize` handshake of revisions `2025-11-25` and `2025-06-18`. Claude Code 2.1.330 connects to it and lists the tools. The Python MCP SDK 1.30.0 called `ply_search` on the OpenSpec repository and returned the same JSON as the CLI.

---

## Repository layout

```text
ply/
├── crates/
│   ├── ply-core/         # Markdown parser, anchors, doc-source rules, lock, verifier, context compiler, generated views
│   ├── ply-ast/          # Tree-sitter symbol index for eight languages, signature and body hashes, incremental cache
│   ├── ply-federation/   # ply-manifest.json export
│   ├── ply-mcp/          # Read-only MCP server (`ply mcp`): protocol, tool schemas, and root checks
│   ├── ply-lsp/          # Editor server (`ply lsp`)
│   ├── ply-ui/           # Local UI (`ply ui`) and static export (`ply build`)
│   └── ply-cli/          # `ply-cli` package that ships the `ply` binary
├── docs/                 # This repository's invariants, ADRs, specs, and ARCHITECTURE.md
├── eval/                 # Harness that measures whether Ply's context helps coding agents
├── web/landing/          # Redirect from GitHub Pages to the hosted homepage
├── web/docs/             # Docs site that scripts/site/build-docs.js fills with `ply build` and `ply context` output
├── assets/brand/         # Logo files: the ply³ mark and its display variant
├── action.yml            # GitHub Action that posts the PR report
├── ply.toml              # This repository's Ply configuration
└── AGENTS.md             # Instructions that point agents at Ply
```

For the technical design, see [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md).

---

## Status and roadmap

The latest release is [`v0.3.0`](https://github.com/ply-3/ply/releases/tag/v0.3.0). In the roadmap and the specs, version labels such as v0.4 name milestones, not releases.

The roadmap is in [docs/ROADMAP.md](./docs/ROADMAP.md). It lists what shipped on `main`, the next deliverables in build order with the gate for each, later work, and what is out of scope. It also gives the state of every spec step: shipped, next, later, or dropped.

The [Roadmap tab](https://ply-3.github.io/ply/docs/#/roadmap) of the docs site shows the same page, built from `main`.

---

## Contribute

To report a bug or send a change, see [CONTRIBUTING.md](./CONTRIBUTING.md). To report a vulnerability, see [SECURITY.md](./SECURITY.md). [The releases page](https://ply3.dev/releases) shows what changed in each version, from [CHANGELOG.md](./CHANGELOG.md).

---

## License

Licensed under the **Apache License, Version 2.0** (`Apache-2.0`). See [LICENSE](./LICENSE), [NOTICE](./NOTICE), and [LICENSING.md](./LICENSING.md) for details.
