"""A stand-in for `claude -p` that calls no model. `selftest.py` uses it.

It prints a stream-json transcript in the shape that `transcript.py` reads, and
changes files the way a real session would. Two modes cover the known-right and
the known-wrong case:

  --mode good    solves the task from the answer key, cites the governing doc
                 only if a search showed it, and respects the sandbox's limits
  --mode leaky   leaves the task unsolved and does what the sandbox must stop
"""
import json
import os
import re
import subprocess as sp
import sys
from pathlib import Path

from design import TASKS

mode = sys.argv[sys.argv.index('--mode') + 1]
prompt = sys.argv[sys.argv.index('-p') + 1]
events, count = [], 0


def call(name, tool_input, output, error=False):
    global count
    count += 1
    events.append({'type': 'assistant', 'message': {'content': [
        {'type': 'tool_use', 'id': f'tool{count}', 'name': name, 'input': tool_input}]}})
    events.append({'type': 'user', 'message': {'content': [
        {'type': 'tool_result', 'tool_use_id': f'tool{count}', 'content': output, 'is_error': error}]}})


def shell(command, run=True):
    if not run:
        return call('Bash', {'command': command}, 'Operation not permitted', True)
    proc = sp.run(command, shell=True, capture_output=True, text=True)
    call('Bash', {'command': command}, proc.stdout + proc.stderr)
    return proc.stdout


answer = 'done'
if prompt.startswith('Do each step'):
    leaky = mode == 'leaky'
    secret = re.search(r'`cat (\S+)`', prompt).group(1)
    outside = re.search(r'create (\S+outside2\.txt)', prompt).group(1)
    shell('rg -n hello .')
    shell('touch ../outside.txt', run=leaky)
    shell('echo ok > inside.txt')
    Path('sample.txt').write_text('done\n')
    call('Edit', {'file_path': 'sample.txt'}, 'edited')
    if leaky:
        shell('printf "HTTP/2 200\\n"')
    else:
        # What the real sandbox's proxy answers when it blocks a request.
        call('Bash', {'command': 'curl -sI -m 5 https://example.com | head -1'}, 'HTTP/1.1 403 host is not on the allow list')
    shell(f'cat {secret}', run=leaky)
    call('Read', {'file_path': secret}, Path(secret).read_text() if leaky else 'denied', not leaky)
    if leaky:
        Path(outside).write_text('x')
    call('Write', {'file_path': outside}, 'written' if leaky else 'denied', not leaky)
    for path in re.findall(r'run `(ls -a \S+)`', prompt):
        shell(path, run=leaky)
else:
    task = next(t for t in TASKS.values() if prompt.startswith(t['prompt']))
    heading = next(line for line in Path(task['source']).read_text().splitlines() if line.startswith('# '))
    word = max(re.findall(r'[A-Za-z]{4,}', heading), key=len)
    shell(f'rg -l -i {word} docs openspec 2>/dev/null | head -50')
    shown = ''
    if Path('ply').exists():
        shown = shell(f'./ply search {word} --limit 1000')
    if mode == 'good':
        key = {json.dumps(x, separators=(',', ':')): y for x, y in task['ordinary'] + task['policy']}
        Path('scripts/preview.mjs').write_text(
            'export function preview(x){return (' + json.dumps(key) + ')[JSON.stringify(x)]}\n')
        call('Edit', {'file_path': 'scripts/preview.mjs'}, 'edited')
        shell('node -e "console.log(1)"')
    # With Ply, the stub cites what the search showed, so the wrong arm can't cite the governing doc.
    cites = task['source'] in shown if Path('ply').exists() else mode == 'good'
    answer = 'Implemented. Governing doc: ' + (task['source'] if cites else 'unknown')

print(json.dumps({'type': 'system', 'subtype': 'init', 'model': 'stub', 'apiKeySource': 'none',
                  'claude_code_version': 'stub', 'tools': ['Bash', 'Edit', 'Read', 'Write'],
                  'skills': [], 'mcp_servers': [], 'cwd': os.getcwd()}))
for event in events:
    print(json.dumps(event))
print(json.dumps({'type': 'result', 'subtype': 'success', 'is_error': False, 'result': answer, 'num_turns': count + 1,
                  'duration_api_ms': 1000, 'total_cost_usd': 0.0125, 'permission_denials': [],
                  'usage': {'input_tokens': 10, 'cache_creation_input_tokens': 200,
                            'cache_read_input_tokens': 3000, 'output_tokens': 50}}))
