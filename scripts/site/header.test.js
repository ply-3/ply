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
// Ply names the state of each reference, in the text and in the list beside it.
// The docs site must style those names, or a changed reference looks clean.
const state = read('crates/ply-ui/src/snapshot.rs').match(/impl State \{[\s\S]*?\n\}/)[0];
const changed = [...state.matchAll(/=> "([a-z]+)"/g)].map(match => match[1]).filter(name => name !== 'clean').sort();
const css = read('web/docs/site.css');
for (const rule of [/\.ref\.anchor-([a-z]+)/g, /\[data-state="([a-z]+)"\] > \.state-dot/g]) {
  assert.deepEqual([...css.matchAll(rule)].map(match => match[1]).sort(), changed, 'styles for ' + rule);
}
console.log('PASS: Pages forwards old links, keeps the docs snapshot and styles each changed reference');
