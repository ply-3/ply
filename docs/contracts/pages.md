---
id: contract/pages
kind: contract
status: active
version: "1.0.0"
---

# Pages snapshot v1

[[file:scripts/site/build-docs.js]] publishes `docs/site-data.js` as a single `window.PLY_SITE` assignment. Readers depend on the repository identity, commit, counts, docs, graph and per-file context. Preserve the v1 fields checked by [[file:scripts/site/snapshot.js]]. Add fields freely. Publish incompatible changes at a new path and keep v1 available during migration.

Keep `docs/llms.txt` and `docs/context/<source path>.{md,json}` in sync with that snapshot. [[file:scripts/site/snapshot.test.js]] checks the built files before publication. This contract covers this repository's Pages output only.
