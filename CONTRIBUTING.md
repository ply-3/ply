# Contribute to Ply

Bug reports, false drift reports, and pull requests are welcome. For a large change, open an issue first, because [docs/ROADMAP.md](./docs/ROADMAP.md) lists what is planned and what is out of scope.

## Report a bug

In the issue, include the output of `ply --version`, the command that you ran, and the smallest doc and source file that show the problem. For false drift, include the code before and after the edit.

To report a vulnerability, see [SECURITY.md](./SECURITY.md).

## Set up

To build Ply and run its checks, install the following tools:

- Rust, through `rustup`. The repository pins the toolchain in `rust-toolchain.toml`.
- Node.js and Python 3, which run the tests of the GitHub Action and of the measurement scripts.

## Make a change

Use the [five principles in ADR-008](docs/adrs/008-founding-principle.md#five-principles-for-decisions) when proposing or reviewing a change. Show how someone gets a useful result in their existing workflow. What can they verify, what manual work goes away and what can a teammate reuse? If they remove Ply, can they still use their work? Explain any tradeoff and how you tested it in the pull request.

1. Before you edit a file in `crates/`, read the docs that govern it:

   ```bash
   cargo run -q -p ply-cli -- context --for <file>
   ```

2. Make the change, with a test that fails without it.
3. If you change an anchored symbol, check that each doc that cites it is still true, and then run `cargo run -q -p ply-cli -- ack`. Commit `.ply/anchors.lock` with the change.
4. Run every check. CI runs the same script:

   ```bash
   scripts/check.sh
   ```

5. If someone who runs Ply will notice the change, add an entry to `CHANGELOG.md` under `## Unreleased`, below `### Upgrade`, `### Added`, `### Changed`, or `### Fixed`. Start it with a few bold words that name the subject. Leave out your pull request's number, because `ply releases` finds it.
6. Open a pull request against `main`. Ply comments on it with the docs that the change affects.

A change to a doc in `docs/invariants/` needs a maintainer's approval, so ask in an issue first. [AGENTS.md](./AGENTS.md) lists the other rules of this repository. They apply to people and to coding agents.

## Release a version

For maintainers. Publishing starts when you push the tag, so review everything before that.

1. Run `cargo run -q -p ply-cli -- releases unreleased`. Read the commits that no entry names, and write an entry for each one that users will notice. End it with the number of the pull request that made the change, as in `(#129)`, or the log names yours.
2. In one pull request, rename `## Unreleased` to the version and the date, such as `## 0.4.0 (2026-12-30)`. Set the version in `Cargo.toml` and in the examples that `scripts/check-workflow-examples.sh` checks.
3. After it merges, push the tag `v<version>`. The release workflow builds the archives, takes the notes from the changelog, and publishes the release. If the version has no entry, it stops before it publishes. Then the site at [ply3.dev/releases](https://ply3.dev/releases) updates without another step.

## License

Contributions are licensed under `Apache-2.0`, as section 5 of the [license](./LICENSE) says. There is no contributor license agreement.
