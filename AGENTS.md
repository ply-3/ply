# Agent Instructions (Ply Dogfooding)

This is **ply-3/ply**, the public Apache-2.0 repository for Ply³. The command stays `ply`.
Check `git remote get-url origin` and `git status -sb` before editing. Directory names can be stale.

- Apply [ADR-008 and its five principles](docs/adrs/008-founding-principle.md) to every product, design and engineering decision. Start in the user's existing workflow. Show the first useful result, what work disappears and what the next reader can verify and reuse. Keep the work usable after removing Ply. Explain material tradeoffs and how you checked them in the PR.
- Follow [the documentation principle](docs/adrs/008-founding-principle.md#how-we-document-decisions). If a change would weaken or reverse a documented requirement, stop before editing unless the owner has already approved that change. Cite the requirement, explain who would be affected and ask for explicit approval. A request for an outcome alone does not authorize changing the requirement or rewriting its tests. If you can meet the request while preserving the requirement, proceed.
- Follow [ADR-006](docs/adrs/006-open-core-scope.md) for scope. Local capabilities, public formats, the PR Action, static docs and their snapshot belong here. Hosted services and the homepage live elsewhere. `web/landing/` only redirects.
- For Pages, read [the snapshot contract](docs/contracts/pages.md) before changing the publisher or any serialized fields. Map contract inputs and readers in [.ply/links.toml](.ply/links.toml). Run `node scripts/site/snapshot.test.js target/site-contract` after rebuilding the site there.
- Read [the roadmap](docs/ROADMAP.md) and the relevant spec for current work. Record durable decisions in ADRs and progress in specs. Keep session history in the PR.
- Treat active invariants and contracts as binding. Surface conflicts with implementation or proposals before changing intent.

- Before modifying code in `crates/`, run:
  ```bash
  cargo run -q -p ply-cli -- context --for <target-files>
  ```
  If your client starts the `ply` server from the root `.mcp.json`, you can call its `ply_context` tool with the same files in `paths` in place of that command.
- Do **not** weaken or edit `kind: invariant` or `kind: contract` docs under `docs/invariants/` without explicit human approval.
- Before finishing any change, run the single check entry point. It runs rustfmt, clippy, crate layering, tests, rustdoc, `ply check --strict`, and `ply render --check`, and CI runs the same script:
  ```bash
  scripts/check.sh
  ```
- Never edit the text between `<!-- ply:generated begin` and `<!-- ply:generated end -->` markers by hand. If `ply render --check` fails, edit the `ply-graph` query above the region if needed, then run `cargo run -q -p ply-cli -- render`.
- Do not silence a failing lint with `#[allow(...)]`; `allow_attributes` denies it. Fix the code. Where an exception is intended, use `#[expect(..., reason = "...")]`.
- When someone who runs Ply will notice a change, add its entry to `CHANGELOG.md` under `## Unreleased` in the same change, below `### Upgrade`, `### Added`, `### Changed`, or `### Fixed`. Leave out this pull request's number, because `ply releases` finds it. If the entry describes an earlier pull request, end it with that number, as in `(#129)`.
- A new crate needs an entry in `scripts/check-layering.sh` that states which sibling crates it may depend on.
- Every `## Step <label>: <title>` heading in a spec ends with its state: `(shipped)`, `(next)`, `(later)`, or `(dropped)`. When a step lands or its state changes, change the heading and the spec's row in the "Steps by spec" table of `docs/ROADMAP.md` in the same change. `scripts/check.sh` fails when they differ.
- If you intentionally changed an anchored symbol and confirmed the doc still holds, update `.ply/anchors.lock` with `cargo run -q -p ply-cli -- ack`.
