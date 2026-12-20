---
id: contract/pages
kind: contract
status: active
version: "1.0.0"
---

# Pages snapshot v1

[[file:scripts/site/build-docs.js]] publishes each file's context. Keep `docs/site-data.js` (one `window.PLY_SITE` assignment), `llms.txt` and `context/*.{md,json}` in sync. Preserve fields in [[file:scripts/site/snapshot.js]]. Add fields freely. Give breaking changes a new URL while v1 stays available. Verify with [[file:scripts/site/snapshot.test.js]].
