// Pages owns the docs and their data. The root only forwards to the hosted site.
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = file => fs.readFileSync(path.join(__dirname, '../..', file), 'utf8');
const html = read('web/landing/index.html');
const docs = read('web/docs/index.html');
const home = html.match(/<link rel="canonical" href="([^"]+)"/)?.[1];
assert.ok(home && home.startsWith('https://'));
assert.equal(new URL(home).origin + '/', home);
assert.ok(html.includes('content="0;url=' + home + '"'));
assert.ok(html.includes('<a href="' + home + '">'));
assert.ok(!html.includes('<section'), 'the homepage belongs on the hosted site');
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];

function destination(hash) {
  let target;
  vm.runInNewContext(script, {
    URL,
    document: { querySelector(selector) {
      assert.equal(selector, 'link[rel="canonical"]');
      return { href: home };
    } },
    location: { hash, search: '?private=value', replace(url) { target = url; } },
  });
  return target;
}

for (const [hash, section] of [
  ['', ''], ['#problem', '#problem'], ['#demo', '#demo'], ['#benchmark', '#benchmark'],
  ['#impact', '#ply'], ['#setup', '#install'], ['#roadmap', '#next'], ['#legal', '#legal'],
  ['#//example.org', ''], ['#access_token=private', ''],
]) {
  assert.equal(destination(hash), home + section);
}
for (const [, hash] of docs.matchAll(/href="\.\.\/(#[^"]+)"/g)) {
  assert.notEqual(destination(hash), home, 'missing section for ' + hash);
}
assert.match(docs, /<a href="\.\/" aria-current="page">Docs<\/a>/);
assert.match(docs, /href="\.\.\/#legal"/);
assert.match(docs, /src="site-data\.js"/);
// Ply writes the state of a reference as a class. The docs site must style the
// names that Ply writes, or a changed reference looks like a clean one.
const state = read('crates/ply-ui/src/snapshot.rs').match(/impl State \{[\s\S]*?\n\}/)[0];
const written = [...state.matchAll(/=> "([a-z]+)"/g)].map(match => match[1]);
const styled = [...read('web/docs/site.css').matchAll(/\.ref\.anchor-([a-z]+)/g)].map(match => match[1]);
for (const name of ['warning', 'error']) assert.ok(styled.includes(name), 'no style for anchor-' + name);
for (const name of styled) assert.ok(written.includes(name), 'Ply never writes anchor-' + name);
console.log('PASS: Pages forwards old links, keeps the docs snapshot and styles each changed reference');
