// Run against an actual build. The links are public entry points even when
// the site itself can render entirely from the inlined data.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { readSite } = require('./snapshot.js');
const read = name => fs.readFileSync(path.join(process.argv[2], name), 'utf8');
const data = readSite(read('site-data.js'));
const index = read('llms.txt');
assert.ok(data.docs.length && data.files.length, 'empty Pages export');
for (const file of data.files) {
  const bundle = 'context/' + file.path;
  assert.ok(index.includes(`(${bundle}.md)`), 'llms.txt omits ' + file.path);
  assert.equal(read(bundle + '.md'), file.md, file.path);
  const json = JSON.parse(read(bundle + '.json'));
  assert.deepEqual(json.slices.map(s => s.doc_id), file.slices.map(s => s.doc_id), file.path);
}

// The serializer must be linked directly so agents know why this rule applies.
const source = data.files.find(file => file.path === 'crates/ply-ui/src/snapshot.rs');
const rule = source.slices.find(slice => slice.doc_id === 'contract/pages');
assert.equal(rule?.authority, 'binding');
assert.equal(rule.editable_by_agent, false);
assert.equal(rule.partial, false);
assert.ok(rule.relevance.some(link => link.origin === 'mapping'));

const encode = value => `window.PLY_SITE = ${JSON.stringify(value)};`;
assert.throws(() => readSite('window.OTHER = {};'), /PLY_SITE/);
assert.throws(() => readSite(encode({ ...data, site_schema_version: 2 })), /site_schema_version/);
assert.throws(() => readSite(encode({ ...data, repo_url: 'https://example.org' })), /repo_url/);
// A missing state can make a drifted edge look clean. A missing permission
// can make a binding slice look editable. Fail before either reaches Pages.
delete data.graph.edges[0].state;
assert.throws(() => readSite(encode(data)), /edges\[0\]\.state/);
const fresh = readSite(read('site-data.js'));
delete fresh.files.find(f => f.slices.length).slices[0].editable_by_agent;
assert.throws(() => readSite(encode(fresh)), /editable_by_agent/);
console.log('PASS: Pages v1 snapshot and linked context files');
