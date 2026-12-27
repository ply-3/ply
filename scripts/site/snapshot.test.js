// Run against an actual build. The links are public entry points even when
// the site itself can render entirely from the inlined data.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { readSite, checkBundle, checkRevision } = require('./snapshot.js');
const read = name => fs.readFileSync(path.join(process.argv[2], name), 'utf8');
const data = readSite(read('site-data.js'));
const index = read('llms.txt');
assert.ok(data.docs.length && data.files.length, 'empty Pages export');
const head = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: __dirname, encoding: 'utf8' }).trim();
checkRevision(data, index, head);
const stale = '0'.repeat(40);
assert.throws(() => checkRevision({ ...data, commit: stale }, index, head), /snapshot commit/);
assert.throws(() => checkRevision(data, index.replace(head, stale), head), /llms.txt commit/);
const wrongLink = index.replace(`/${head}/`, `/${stale}/`);
assert.throws(() => checkRevision(data, wrongLink, head), /revision link/);

for (const file of data.files) {
  const bundle = 'context/' + file.path;
  assert.ok(index.includes(`(${bundle}.md)`), 'llms.txt omits ' + file.path);
  assert.equal(read(bundle + '.md'), file.md, file.path);
  const json = JSON.parse(read(bundle + '.json'));
  checkBundle(file, json);
}

// The serializer must be linked directly so agents know why this rule applies.
const source = data.files.find(file => file.path === 'crates/ply-ui/src/snapshot.rs');
const rule = source.slices.find(slice => slice.doc_id === 'contract/pages');
assert.equal(rule?.authority, 'binding');
assert.equal(rule.editable_by_agent, false);
assert.equal(rule.partial, false);
assert.ok(rule.relevance.some(link => link.origin === 'mapping'));

// A download can keep every doc ID in order and still give an agent
// different permissions or hide the fact that a rule was omitted.
const download = JSON.parse(read('context/' + source.path + '.json'));
const grant = download.slices.find(slice => slice.doc_id === rule.doc_id);
grant.editable_by_agent = true;
assert.throws(() => checkBundle(source, download), /slice metadata/);
grant.editable_by_agent = false;
const other = { ...download, target_paths: ['other.rs'] };
assert.throws(() => checkBundle(source, other), /target/);
const extra = { ...download, omitted: [...download.omitted, { doc_id: 'missing' }] };
assert.throws(() => checkBundle(source, extra), /omissions/);

// The version in Cargo.toml has a section in the changelog, and Pages shows it.
const manifest = fs.readFileSync(path.join(__dirname, '../../Cargo.toml'), 'utf8');
const version = manifest.match(/^version = "([^"]+)"$/m)[1];
const release = data.releases.releases.find(r => r.version === version);
assert.ok(release?.entries.length, 'CHANGELOG.md has no entries for ' + version);

const encode = value => `window.PLY_SITE = ${JSON.stringify(value)};`;
assert.throws(() => readSite('window.OTHER = {};'), /PLY_SITE/);
assert.throws(() => readSite(encode({ ...data, site_schema_version: 2 })), /site_schema_version/);
assert.throws(() => readSite(encode({ ...data, repo_url: 'https://example.org' })), /repo_url/);
// A missing state can make a drifted edge look clean. A missing permission
// can make a binding slice look editable. Fail before either reaches Pages.
const unlocked = readSite(read('site-data.js'));
// Kind and authority can independently block an agent from editing.
const slice = unlocked.files.find(file => file.slices.length).slices[0];
for (const [kind, authority] of [['invariant', 'advisory'], ['contract', 'advisory'], ['doc', 'binding']]) {
  Object.assign(slice, { kind, authority, editable_by_agent: true });
  assert.throws(() => readSite(encode(unlocked)), /must be read-only/);
}
delete data.graph.edges[0].state;
assert.throws(() => readSite(encode(data)), /edges\[0\]\.state/);
const fresh = readSite(read('site-data.js'));
delete fresh.files.find(f => f.slices.length).slices[0].editable_by_agent;
assert.throws(() => readSite(encode(fresh)), /editable_by_agent/);
// An unknown history must not read as "nothing is missing".
const unsure = readSite(read('site-data.js'));
delete unsure.releases.history;
assert.throws(() => readSite(encode(unsure)), /releases\.history/);
const unsafe = readSite(read('site-data.js'));
delete unsafe.releases.releases.find(r => r.entries.length).entries[0].html;
assert.throws(() => readSite(encode(unsafe)), /entries\[0\]\.html/);
console.log('PASS: Pages v1 snapshot and linked context files');
