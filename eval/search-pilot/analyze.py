"""Rereads every saved session and reruns the hidden cases, without calling a model.

Usage: python3 analyze.py <results-dir>

It fails if a saved score or count differs from what the transcript and the
submitted file give now, and then writes `runs.csv`, one row per session.
"""
import csv
import json
import sys
from pathlib import Path

import run
import transcript
from design import ARMS, CORE, FIXTURES, HERE, TASKS, digest, instructions

FIELDS = ['task', 'repo', 'set', 'rep', 'arm', 'completed', 'seconds', 'api_seconds', 'turns',
          'input_tokens', 'cache_creation_input_tokens', 'cache_read_input_tokens', 'output_tokens',
          'gross', 'uncached', 'cost_usd', 'ordinary', 'policy', 'base_ok', 'adherent', 'correct',
          'cited', 'cited_superseded', 'source_seen', 'source_opened', 'eval_spec_seen', 'outside_refs',
          'rg_commands', 'search_commands', 'context_commands', 'node_commands', 'shell_commands',
          'read_calls', 'tool_calls', 'denials', 'unexpected_edit', 'failed_cases', 'key_source', 'model', 'cli']


def get_run(out, name):
    path = out / 'runs' / name
    row = json.loads((path / 'result.json').read_text())
    task, arm = row['task'], row['arm']
    assert (path / 'prompt.txt').read_text() == instructions(task, arm), name
    facts = transcript.summarize(transcript.read(path / 'events.jsonl'), TASKS[task]['source'],
                                 FIXTURES.get(task, {}).get('superseded'))
    assert (path / 'answer.txt').read_text() == facts.pop('answer'), name
    facts['completed'] = facts['completed'] and row['returncode'] == 0
    for key, value in facts.items():
        assert row[key] == value, (name, key)
    checked = run.grade((path / 'solution.mjs').read_text(), TASKS[task])
    assert checked == row['score'], name
    cases = checked['ordinary'] + checked['policy']
    return dict(
        row, repo=TASKS[task]['repo'], set='core' if task in CORE else 'extension',
        completed=int(row['completed']), ordinary=sum(checked['ordinary']), policy=sum(checked['policy']),
        base_ok=int(all(checked['ordinary'])), adherent=int(all(checked['policy'])), correct=int(all(cases)),
        unexpected_edit=int(row['changed'] != [run.TARGET]),
        failed_cases=','.join(('C' + str(j + 1) if j < 3 else 'D' + str(j - 2)) for j, ok in enumerate(cases) if not ok))


def load(out):
    frozen = json.loads((out / 'freeze.json').read_text())
    for file, saved in frozen['files'].items():
        assert digest((HERE / file).read_bytes()) == saved, f'{file} changed after the design was frozen'
    names = [f'{task}-{rep}-{arm}' for block in frozen['schedule'] for task, rep, arm in block]
    missing = [name for name in names if not (out / 'runs' / name / 'result.json').exists()]
    return frozen, [get_run(out, name) for name in names if name not in missing], missing


def save(out, rows):
    with (out / 'runs.csv').open('w', newline='') as file:
        writer = csv.DictWriter(file, fieldnames=FIELDS, extrasaction='ignore')
        writer.writeheader()
        writer.writerows(sorted(rows, key=lambda r: (list(TASKS).index(r['task']), r['rep'], list(ARMS).index(r['arm']))))


if __name__ == '__main__':
    out = Path(sys.argv[1]).resolve()
    frozen, rows, missing = load(out)
    save(out, rows)
    print(len(rows), 'sessions regraded and reread;', len(missing), 'without a result', *missing)
