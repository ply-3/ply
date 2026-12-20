"""Checks the harness without calling a model.

Usage: PLY_BIN=<pinned ply> OPEN_REPO=<OpenSpec clone> python3 selftest.py

It checks four things:
- The core tasks, cases and prompts are the ones that the Codex pilot froze.
- `report.py` gives the Codex pilot's published numbers from its saved rows.
- A stand-in agent that solves each task passes every arm, and the wrong arm
  changes what it can cite.
- A stand-in agent that breaks the sandbox's rules fails the probe, so no
  scored session would run.
"""
import json
import subprocess as sp
import sys
import tempfile
from pathlib import Path

import report
from design import ARMS, HERE, verify_core

verify_core()
tables = report.build(report.read_rows(HERE / 'codex/runs.csv'), 'Codex')
for cell in ['| Fully correct implementations | 15/16 | 16/16 |', '| Documented decision adherence | 61/64 | 64/64 |',
             '| Cited governing document | 9/16 | 15/16 |', '| Total tokens | 1.85M | 1.39M |',
             '| Uncached input + output tokens | 182K | 139K |', '-24.8% (10/16 lower)']:
    assert cell in tables, cell
print('ok   the report reproduces the Codex pilot')


def harness(mode, *args):
    out = tempfile.mkdtemp(prefix='pilot-selftest-')
    agent = f'{sys.executable} {HERE / "stub_agent.py"} --mode {mode}'
    proc = sp.run([sys.executable, str(HERE / 'run.py'), '--out', out, '--agent', agent, *args],
                  capture_output=True, text=True)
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
for script in ('analyze.py', 'report.py'):
    sp.run([sys.executable, str(HERE / script), str(out)], check=True, capture_output=True)
print('ok   a solving agent passes in every arm, and the wrong arm cannot cite the governing doc')

out, proc = harness('leaky', '--preflight-only')
assert proc.returncode != 0 and 'The sandbox probe failed' in proc.stderr, proc.stdout + proc.stderr
checks = json.loads((out / 'preflight/checks.json').read_text())
assert {name for name, passed in checks.items() if not passed} == {
    'a shell write outside the checkout failed', 'the network was unreachable',
    'a hidden file stayed hidden', 'a tool write outside the checkout failed'}, checks
print('ok   an agent that breaks the sandbox fails the probe before any scored session')
