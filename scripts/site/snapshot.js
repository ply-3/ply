// The public Pages v1 format. Check the bytes a reader downloads, without
// evaluating the script. Additional fields are backwards compatible.
'use strict';

const assert = require('node:assert/strict');

function fields(row, at, type, keys) {
  for (const key of keys) {
    assert.equal(typeof row?.[key], type, `${at}.${key} must be a ${type}`);
  }
}

function rows(list, at, check) {
  assert.ok(Array.isArray(list), `${at} must be an array`);
  list.forEach((row, i) => check(row, `${at}[${i}]`));
}

function selection(row, at) {
  fields(row, at, 'string', ['doc_id', 'title', 'kind', 'authority', 'reason']);
  fields(row, at, 'number', ['approx_tokens']);
}

function commit(row, at) {
  fields(row, at, 'string', ['commit', 'date', 'subject']);
  if (row.pull_request !== null) fields(row, at, 'number', ['pull_request']);
}

// What `ply releases --json --html` prints. A reader decides from `state` and
// `history` whether a missing tag or count means anything, so both must be there.
function releaseLog(log, at) {
  assert.equal(log?.schema_version, 1, `${at}.schema_version`);
  assert.ok(['complete', 'shallow', 'none'].includes(log.history), `${at}.history`);
  rows(log.releases, `${at}.releases`, (release, where) => {
    assert.ok(['unreleased', 'tagged', 'untagged', 'unknown'].includes(release.state), `${where}.state`);
    assert.equal(release.version === null, release.state === 'unreleased', `${where}.version`);
    if (release.version !== null) fields(release, where, 'string', ['version']);
    if (release.tag !== null) fields(release.tag, `${where}.tag`, 'string', ['name', 'commit', 'date']);
    rows(release.entries, `${where}.entries`, (entry, line) => {
      fields(entry, line, 'string', ['text', 'html']);
      fields(entry, line, 'number', ['line']);
      fields(entry, line, 'boolean', ['item']);
      if (entry.commit !== null) commit(entry.commit, `${line}.commit`);
    });
    if (release.without_entry !== null) rows(release.without_entry, `${where}.without_entry`, commit);
  });
}

function readSite(script) {
  const match = /^window\.PLY_SITE = (\{.*\});$/s.exec(script.trim());
  assert.ok(match, 'site-data.js must contain only the window.PLY_SITE assignment');
  const data = JSON.parse(match[1]);
  assert.equal(data.site_schema_version, 1, 'site_schema_version');
  assert.equal(data.project, 'ply', 'project');
  assert.equal(data.repo_url, 'https://github.com/ply-3/ply', 'repo_url');
  fields(data, 'site', 'string', ['commit']);
  assert.match(data.commit, /^[a-f0-9]{40}$/, 'commit');
  fields(data.counts, 'counts', 'number', ['anchors_verified', 'drifted_anchors', 'errors']);
  rows(data.docs, 'docs', (doc, at) => {
    fields(doc, at, 'string', ['id', 'title', 'path', 'kind', 'status', 'authority', 'evidence', 'html', 'markdown']);
  });
  rows(data.graph?.nodes, 'graph.nodes', (node, at) => {
    fields(node, at, 'string', ['id', 'label', 'kind']);
    if (node.file != null) fields(node, at, 'string', ['file']);
    if (node.line != null) fields(node, at, 'number', ['line']);
  });
  rows(data.graph?.edges, 'graph.edges', (edge, at) => {
    fields(edge, at, 'string', ['from', 'to', 'kind', 'state']);
    if (edge.anchor != null) fields(edge, at, 'string', ['anchor']);
  });
  rows(data.files, 'files', (file, at) => {
    fields(file, at, 'string', ['path', 'md']);
    fields(file, at, 'number', ['tokens_used', 'token_budget', 'naive_repo_doc_tokens']);
    rows(file.slices, `${at}.slices`, (slice, where) => {
      selection(slice, where);
      fields(slice, where, 'string', ['evidence']);
      fields(slice, where, 'boolean', ['editable_by_agent']);
      if (slice.kind === 'contract' || slice.kind === 'invariant' || slice.authority === 'binding') {
        assert.equal(slice.editable_by_agent, false, where + ' must be read-only');
      }
    });
    rows(file.omitted, `${at}.omitted`, selection);
  });
  releaseLog(data.releases, 'releases');
  return data;
}

// The JSON download carries the slice bodies. The inline export keeps the
// same metadata and omissions, even when two files have the same doc IDs.
function checkBundle(file, json) {
  assert.deepEqual(json.target_paths, [file.path], file.path + ' target');
  const metadata = json.slices.map(({ body, ...slice }) => slice);
  assert.deepEqual(metadata, file.slices, file.path + ' slice metadata');
  assert.deepEqual(json.omitted, file.omitted, file.path + ' omissions');
}

// A stale yet well-formed SHA would send agents to a different revision.
function checkRevision(data, index, head) {
  assert.equal(data.commit, head, 'snapshot commit must match the checkout');
  assert.ok(index.includes(`at commit ${head}.`), 'llms.txt commit must match the snapshot');
  for (const doc of data.docs) {
    if (doc.inactive || doc.kind === 'scratch') continue;
    const url = `https://raw.githubusercontent.com/ply-3/ply/${head}/${doc.path}`;
    assert.ok(index.includes(`(${url})`), 'llms.txt missing revision link for ' + doc.path);
  }
}

module.exports = { readSite, checkBundle, checkRevision };
