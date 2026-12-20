"""Builds the result tables from `runs.csv`, without calling a model.

Usage:
  python3 report.py <results-dir>   writes <results-dir>/tables.md
  python3 report.py --codex         prints the Codex pilot's tables from codex/runs.csv
  python3 report.py --claude        prints the Claude run's tables from claude/runs.csv
"""
import csv
import random
import statistics as stats
import sys
from pathlib import Path

from design import ARMS, CORE, FIXTURES, HERE, TASKS

TEXT = {'task', 'repo', 'set', 'arm', 'failed_cases', 'key_source', 'model', 'cli'}
CLAUDE_TITLE = 'Claude run of the agent search pilot'
COSTS = [('Total tokens', 'gross'), ('Uncached input + output tokens', 'uncached'),
         ('Cost in USD', 'cost_usd'), ('Agent time', 'seconds')]


def read_rows(path):
    rows = []
    for row in csv.DictReader(path.open()):
        rows.append({k: v if k in TEXT else float(v or 0) for k, v in row.items()})
        rows[-1].setdefault('set', 'core')
    return rows


def total(rows, key):
    return sum(r.get(key, 0) for r in rows)


def pct(a, b):
    return f'{100 * (b / a - 1):+.1f}%' if a else 'n/a'


def number(value):
    if value >= 1_000_000:
        return f'{value / 1_000_000:.2f}M'
    if value >= 10_000:
        return f'{value / 1000:.0f}K'
    return f'{value:,.0f}' if value == int(value) else f'{value:,.2f}'


def table(header, body):
    lines = ['| ' + ' | '.join(header) + ' |', '| :--- |' + ' ---: |' * (len(header) - 1)]
    return '\n'.join(lines + ['| ' + ' | '.join(map(str, row)) + ' |' for row in body])


def paired(rows, base, other):
    """Sessions of two arms, matched on task and repetition."""
    index = {(r['task'], r['rep']): r for r in rows if r['arm'] == other}
    return [(r, index[r['task'], r['rep']]) for r in rows if r['arm'] == base and (r['task'], r['rep']) in index]


def interval(pairs, key, draws=10000):
    """A 95% interval for the change in the sum, resampling whole tasks."""
    tasks = sorted({a['task'] for a, _ in pairs})
    sums = {t: (sum(a[key] for a, _ in pairs if a['task'] == t), sum(b[key] for a, b in pairs if a['task'] == t))
            for t in tasks}
    rng = random.Random(1912)
    changes = []
    for _ in range(draws):
        pick = [sums[rng.choice(tasks)] for _ in tasks]
        changes.append(100 * (sum(b for _, b in pick) / sum(a for a, _ in pick) - 1))
    changes.sort()
    return f'{changes[int(0.025 * draws)]:+.0f}% to {changes[int(0.975 * draws)]:+.0f}%'


def compare(rows, base, other, has_cost):
    pairs = paired(rows, base, other)
    if not pairs:
        return None
    cells = [f"{ARMS[other]['label']} against {ARMS[base]['label']}"]
    for _, key in COSTS:
        if key == 'cost_usd' and not has_cost:
            cells.append('n/a')
            continue
        lower = sum(b[key] < a[key] for a, b in pairs)
        cells.append(f"{pct(total([a for a, _ in pairs], key), total([b for _, b in pairs], key))} ({lower}/{len(pairs)} lower)")
    return cells + [interval(pairs, 'gross')] + ([interval(pairs, 'cost_usd')] if has_cost else [])


def behavior(rows, arms):
    def cell(arm, key, cases=1):
        group = [r for r in rows if r['arm'] == arm]
        return f'{total(group, key):.0f}/{len(group) * cases}'
    lines = [('Fully correct implementations', 'correct', 1), ('Ordinary test cases', 'ordinary', 3),
             ('Documented decision adherence', 'policy', 4), ('Cited governing document', 'cited', 1)]
    if 'source_seen' in rows[0]:
        lines += [('Governing document shown or opened', 'source_seen', 1), ('Sessions that finished', 'completed', 1)]
    body = [[label, *[cell(arm, key, cases) for arm in arms]] for label, key, cases in lines]
    body.append(['Sessions that ran `ply search`',
                 *[f"{sum(r['search_commands'] > 0 for r in rows if r['arm'] == arm)}/{sum(r['arm'] == arm for r in rows)}" for arm in arms]])
    return table(['Metric', *[ARMS[a]['label'] for a in arms]], body)


def resources(rows, arms, has_cost):
    def cells(key, how=total):
        return [number(how([r for r in rows if r['arm'] == arm], key)) for arm in arms]

    def median(group, key):
        return stats.median(r[key] for r in group)
    body = [[label, *cells(key)] for label, key in COSTS if key != 'cost_usd' or has_cost]
    body += [['Median execution time', *cells('seconds', median)], ['Shell commands', *cells('shell_commands')]]
    if has_cost:
        body += [['Cache read tokens', *cells('cache_read_input_tokens')], ['Model turns', *cells('turns')]]
    return table(['Metric', *[ARMS[a]['label'] for a in arms]], body)


def rules(core, arms):
    """The readings that the README fixed before the first scored session."""
    out = []
    by = {arm: [r for r in core if r['arm'] == arm] for arm in arms}

    def change(base, other, key):
        pairs = paired(core, base, other)
        a, b = total([x for x, _ in pairs], key), total([y for _, y in pairs], key)
        return 100 * (b / a - 1), sum(y[key] < x[key] for x, y in pairs), len(pairs)
    if {'rg', 'plus'} <= set(arms):
        tokens, cost = change('rg', 'plus', 'gross'), change('rg', 'plus', 'cost_usd')
        out.append(f"1. **Headline**: with Ply, total tokens changed by {tokens[0]:+.1f}% and cost by {cost[0]:+.1f}% against rg alone.")
        misses = sum(1 - r['adherent'] for r in by['rg'])
        share = misses / len(by['rg'])
        verdict = 'An accuracy difference can be claimed.' if share >= 0.10 else 'That is under 10%, so no accuracy difference is claimed.'
        out.append(f"4. **Accuracy**: rg alone missed a decision check in {misses:.0f} of {len(by['rg'])} sessions. {verdict}")
    if {'nudge', 'plus'} <= set(arms):
        tokens, cost = change('nudge', 'plus', 'gross'), change('nudge', 'plus', 'cost_usd')
        won = tokens[0] < 0 and cost[0] < 0 and cost[1] * 2 > cost[2]
        out.append(f"2. **Reminder**: against the reminder, Ply changed tokens by {tokens[0]:+.1f}% and cost by {cost[0]:+.1f}%, and cost less in {cost[1]} of {cost[2]} blocks. Ply {'beats' if won else 'does not beat'} the reminder.")
    if {'wrong', 'plus'} <= set(arms):
        cost = change('plus', 'wrong', 'cost_usd')
        cites = total(by['plus'], 'cited'), total(by['wrong'], 'cited')
        passed = cites[1] < cites[0] and cost[0] > 0
        out.append(f"3. **Content**: wrong Ply cited the governing doc in {cites[1]:.0f} sessions against {cites[0]:.0f}, and its cost changed by {cost[0]:+.1f}% against Ply. The content check {'passes' if passed else 'fails'}.")
    if 'optional' in arms:
        used = sum(r['search_commands'] > 0 for r in by['optional'])
        out.append(f"5. **Adoption**: {used} of {len(by['optional'])} sessions that could choose ran `ply search`.")
    return '\n'.join(sorted(out))


def build(rows, title):
    arms = [arm for arm in ARMS if any(r['arm'] == arm for r in rows)]
    has_cost = any(r.get('cost_usd') for r in rows)
    core = [r for r in rows if r['set'] == 'core']
    extension = [r for r in rows if r['set'] != 'core']
    wanted = [('rg', 'plus'), ('nudge', 'plus'), ('plus', 'wrong'), ('rg', 'optional'), ('rg', 'nudge')]
    header = ['Comparison', *[label for label, _ in COSTS], '95% interval over tasks, tokens',
              *(['95% interval over tasks, cost'] if has_cost else [])]
    parts = [f'# {title}', '## Behavior on the core tasks', behavior(core, arms),
             '## Resource use on the core tasks', resources(core, arms, has_cost),
             '## Comparisons on the core tasks',
             'Each cell is the change in the sum, and the number of matched blocks in which the first arm was lower.',
             table(header, [c for c in (compare(core, a, b, has_cost) for a, b in wanted) if c])]
    if has_cost:
        parts += ['## How the rules read', rules(core, arms)]
    conflict = [r for r in rows if r['task'] in FIXTURES]
    if len(arms) > 2 and conflict:
        body = []
        for task in FIXTURES:
            group = [r for r in conflict if r['task'] == task]
            if group:
                body.append([task, *[f"{total([r for r in group if r['arm'] == a], 'correct'):.0f}/{sum(r['arm'] == a for r in group)}" for a in arms]])
        body.append(['Named the superseded decision in the answer', *[f"{total([r for r in conflict if r['arm'] == a], 'cited_superseded'):.0f}" for a in arms]])
        parts += ['## Tasks with a superseded decision', 'Fully correct implementations for each task.',
                  table(['Task', *[ARMS[a]['label'] for a in arms]], body)]
    if extension:
        parts += ['## Extension tasks', behavior(extension, arms), resources(extension, arms, has_cost)]
    key = 'cost_usd' if has_cost else 'gross'
    if {'rg', 'plus'} <= set(arms):
        def subset(label, group):
            pairs = paired(group, 'rg', 'plus')
            a, b = [x for x, _ in pairs], [y for _, y in pairs]
            cells = [label, f"{total(a, 'correct'):.0f}/{len(a)}", f"{total(b, 'correct'):.0f}/{len(b)}", pct(total(a, 'gross'), total(b, 'gross'))]
            return cells + ([pct(total(a, key), total(b, key))] if has_cost else []) + [pct(total(a, 'seconds'), total(b, 'seconds'))]
        body = [subset('All core tasks', core)]
        body += [subset(repo, [r for r in core if r['repo'] == repo]) for repo in ('Ply', 'OpenSpec')]
        body += [subset(f'Round {rep:.0f}', [r for r in core if r['rep'] == rep]) for rep in sorted({r['rep'] for r in core})]
        body += [subset(f'Without {task}', [r for r in core if r['task'] != task]) for task in CORE]
        parts += ['## Sensitivity of Ply against rg alone',
                  table(['Subset', 'Correct, rg', 'Correct, rg + Ply', 'Total tokens', *(['Cost'] if has_cost else []), 'Agent time'], body)]
    if has_cost:
        flags = [('Sessions whose tool output showed the eval spec', 'eval_spec_seen'), ('Permission denials', 'denials'),
                 ('Sessions that edited another file', 'unexpected_edit')]
        body = [[label, *[f"{total([r for r in rows if r['arm'] == a], k):.0f}" for a in arms]] for label, k in flags]
        body.append(['Sessions that did not finish', *[f"{sum(not r['completed'] for r in rows if r['arm'] == a)}" for a in arms]])
        body.append(['Sessions that named a path outside the checkout',
                     *[f"{sum(r.get('outside_refs', 0) > 0 for r in rows if r['arm'] == a)}" for a in arms]])
        seen = sorted({(r['model'], r['cli'], r['key_source']) for r in rows})
        parts += ['## Diagnostics, all tasks', table(['Count', *[ARMS[a]['label'] for a in arms]], body),
                  'Model, CLI version and credential source of the sessions: ' + '; '.join(', '.join(s) for s in seen) + '.']
    return '\n\n'.join(parts) + '\n'


if __name__ == '__main__':
    if sys.argv[1] == '--codex':
        print(build(read_rows(HERE / 'codex/runs.csv'), 'Codex pilot, 2026-12-18'), end='')
    elif sys.argv[1] == '--claude':
        print(build(read_rows(HERE / 'claude/runs.csv'), CLAUDE_TITLE), end='')
    else:
        out = Path(sys.argv[1]).resolve()
        (out / 'tables.md').write_text(build(read_rows(out / 'runs.csv'), CLAUDE_TITLE))
        print('wrote', out / 'tables.md')
