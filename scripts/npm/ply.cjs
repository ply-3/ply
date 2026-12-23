#!/usr/bin/env node
'use strict';

// Only run a binary from this package. Never search PATH (which may point
// back to this launcher) or run a shell with the user's command line.
const { spawnSync } = require('node:child_process');
const { join } = require('node:path');
const { platform, arch } = process;
const binary = platform === 'win32' ? 'ply.exe' : 'ply';
const file = join(__dirname, 'native', platform + '-' + arch, binary);
const child = spawnSync(file, process.argv.slice(2), { stdio: 'inherit' });
if (child.error) {
  console.error('ply: cannot launch ' + platform + '-' + arch + ': ' + child.error.message);
  console.error('See https://github.com/ply-3/ply#install for supported builds.');
  process.exitCode = 1;
} else if (child.signal) {
  process.kill(process.pid, child.signal);
} else {
  process.exitCode = child.status;
}
