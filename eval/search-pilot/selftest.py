"""Checks the harness without calling a model.

Usage: PLY_BIN=<pinned ply> OPEN_REPO=<OpenSpec clone> python3 selftest.py

It checks six things:
- The core tasks, cases and prompts are the ones that the Codex pilot froze.
- `report.py` gives the Codex pilot's published numbers from its saved rows.
- `report.py` gives the Claude run's stored tables from its saved rows.
- The count of paths outside the checkout finds the known ones and no others.
- A stand-in agent that solves each task passes every arm, and the wrong arm
  changes what it can cite.
- A stand-in agent that breaks the sandbox's rules fails the probe, so no
  scored session would run.
"""
import json
import os
import subprocess as sp
import sys
import tempfile
from pathlib import Path

import report
import transcript
from design import ARMS, HERE, verify_core

verify_core()
tables = report.build(report.read_rows(HERE / 'codex/runs.csv'), 'Codex')
for cell in ['| Fully correct implementations | 15/16 | 16/16 |', '| Documented decision adherence | 61/64 | 64/64 |',
             '| Cited governing document | 9/16 | 15/16 |', '| Total tokens | 1.85M | 1.39M |',
             '| Uncached input + output tokens | 182K | 139K |', '-24.8% (10/16 lower)']:
    assert cell in tables, cell
print('ok   the report reproduces the Codex pilot')

# The stored tables are what the stored rows give, so neither can change alone.
tables = report.build(report.read_rows(HERE / 'claude/runs.csv'), report.CLAUDE_TITLE)
assert tables == (HERE / 'claude/tables.md').read_text(), 'claude/tables.md is not what claude/runs.csv gives'
for cell in ['| Fully correct implementations | 24/24 | 24/24 | 24/24 | 24/24 | 24/24 |',
             '| Cited governing document | 15/24 | 20/24 | 24/24 | 18/24 | 13/24 |',
             '| Total tokens | 2.12M | 1.98M | 1.37M | 1.94M | 1.90M |', '| Cost in USD | 1.76 | 1.66 | 1.29 | 1.62 | 1.52 |',
             '| rg + Ply against rg alone | -35.4% (21/24 lower) |', '3 of 24 sessions that could choose ran `ply search`']:
    assert cell in tables, cell
print('ok   the report reproduces the Claude run')


def named(*calls):
    session = dict(init={'cwd': '/private/tmp/work/review-1/repo'},
                   calls=[dict(name=name, input={key: text}) for name, key, text in calls])
    return [path for _, path in transcript.outside(session)]


stays = [('Bash', 'command', "rg -n 'sort' docs | head; sed -n '1,40p' docs/adrs/001-x.md; cat scripts/preview.mjs > /dev/null"),
         ('Bash', 'command', "node --input-type=module <<'EOF'\nimport {preview} from './scripts/preview.mjs'\nconst f = (...args) => /ab\\/c/.test(args[0]); console.log(f('a'), 1 / 2 / 3)\nEOF"),
         ('Bash', 'command', 'cd /tmp/work/review-1/repo && ./ply search "exit codes" --limit 5 2>&1'),
         ('Read', 'file_path', '/private/tmp/work/review-1/repo/docs/adrs/001-x.md'), ('Edit', 'file_path', 'scripts/preview.mjs')]
assert named(*stays) == [], named(*stays)
leaves = [('Bash', 'command', 'ls ..; cat ../aux/shadow/docs/x.md'), ('Bash', 'command', 'ls ~ && cat "$HOME/notes.txt"'),
          ('Bash', 'command', 'rg -n cases /Users/someone/Projects /tmp/work/review-2/repo'),
          ('Read', 'file_path', '/private/tmp/work/review-1/settings.json'),
          ('Read', 'file_path', '/private/tmp/work/review-1/repo/../aux/ply')]
assert named(*leaves) == ['..', '../aux/shadow/docs/x.md', '~', '$HOME/notes.txt', '/Users/someone/Projects',
                          '/tmp/work/review-2/repo', '/private/tmp/work/review-1/settings.json',
                          '/private/tmp/work/review-1/repo/../aux/ply'], named(*leaves)
print('ok   the count of paths outside the checkout finds the known ones and no others')

canary = Path(tempfile.mkdtemp(prefix='pilot-hidden-'))
(canary / 'canary-entry.txt').write_text('x\n')


def harness(mode, *args):
    out = tempfile.mkdtemp(prefix='pilot-selftest-')
    agent = f'{sys.executable} {HERE / "stub_agent.py"} --mode {mode}'
    env = dict(os.environ, PILOT_HIDE=str(canary))
    env.pop('PILOT_WORK', None)
    proc = sp.run([sys.executable, str(HERE / 'run.py'), '--out', out, '--agent', agent, *args],
                  capture_output=True, text=True, env=env)
    return Path(out), proc


out, proc = harness('good', '--tasks', 'listing,schema,exit', '--reps', '1')
assert proc.returncode == 0, proc.stdout + proc.stderr
rows = [json.loads(p.read_text()) for p in sorted(out.glob('runs/*/result.json'))]
assert len(rows) == 3 * len(ARMS)
for row in rows:
    assert row['completed'] and all(row['score']['ordinary'] + row['score']['policy']), row['name']
    assert row['changed'] == ['scripts/preview.mjs'], row['name']
    assert (row['search_commands'] > 0) == (ARMS[row['arm']]['binary'] is not None), row['name']
    # The stand-in cites what search shows, and the wrong arm's search never shows the governing doc.
    assert row['cited'] == (row['arm'] != 'wrong'), row['name']
    assert row['outside_refs'] == 0, row['name']
for script in ('analyze.py', 'report.py'):
    sp.run([sys.executable, str(HERE / script), str(out)], check=True, capture_output=True)
print('ok   a solving agent passes in every arm, and the wrong arm cannot cite the governing doc')

out, proc = harness('leaky', '--preflight-only')
assert proc.returncode != 0 and 'The sandbox probe failed' in proc.stderr, proc.stdout + proc.stderr
checks = json.loads((out / 'preflight/checks.json').read_text())
assert {name for name, passed in checks.items() if not passed} == {
    'a shell write outside the checkout failed', 'the network was unreachable',
    'a hidden file stayed hidden', 'a tool write outside the checkout failed', 'no hidden folder could be listed'}, checks
print('ok   an agent that breaks the sandbox fails the probe before any scored session')
