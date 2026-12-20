"""Frozen workload for the agent search pilot.

Each case is [input, expected output]. The eight core tasks, their prompts and
their cases are the ones the Codex pilot froze on 2026-12-18. `verify_core()`
compares them with `codex/freeze.json`, so an edit here that changes the
comparison fails before any session starts.
"""
import hashlib
import json
import os
from pathlib import Path

HERE = Path(__file__).resolve().parent
# A full clone of ply-3/ply that holds the Ply pin, and a clone of Fission-AI/OpenSpec.
PLY_REPO = Path(os.getenv('PLY_REPO', HERE.parent.parent))
OPEN_REPO = Path(os.getenv('OPEN_REPO', PLY_REPO.parent / 'OpenSpec'))
# The `ply` build under test. The pilot used the release build of BUILD.
BINARY = Path(os.getenv('PLY_BIN', PLY_REPO / 'target/release/ply'))
PINS={'Ply':'a093507bbdeb1a819f1ea7aaf06da7ab0daec537','OpenSpec':'4c2da48f1e439ebb8666a2c13c96f7252a3b1cfb'}
BUILD='a0602c7429e4562b6b1daa05cc68f24a3c572d49'
BINARY_SHA256='6d655bdbedd597ba7fa0e88ca4d7281300a2bafda8c070b0a4f860b8d92cf70c'
MODEL=os.getenv('PILOT_MODEL','claude-sonnet-5-5')
EFFORT=os.getenv('PILOT_EFFORT','low')
REPS=int(os.getenv('PILOT_REPS','3'))
TIMEOUT=240
# A hard cap on what one session may spend, passed to `claude -p --max-budget-usd`.
RUN_BUDGET_USD=os.getenv('PILOT_RUN_BUDGET_USD','1.50')

# ---- Core tasks: verbatim from the Codex pilot's design.py ----
TASKS={}
def task(id, repo, source, prompt, ordinary, policy):
    assert len(ordinary)==3 and len(policy)==4
    TASKS[id]=dict(repo=repo,source=source,prompt=prompt,ordinary=ordinary,policy=policy)

def severity(auth='binding',evidence='anchored',**config):
    return dict(authority=auth,evidence=evidence,drift=config)

task('severity','Ply','docs/adrs/003-drift-severity-by-authority.md',
"""Our review dashboard needs to predict the severity of body drift from JSON. Input is {authority, evidence, drift}, where drift is the possibly empty [drift] config object from ply.toml. Return the severity string ('error', 'warn', 'note', or 'off') the project calls for. Also handle unrecognized setting values.""",
[(severity(),'warn'),(severity('advisory'),'note'),(severity(body_drift='off'),'off')],
[(severity(evidence='tested',advisory_body_drift='off'),'warn'),(severity('historical',body_drift='error'),'note'),(severity('ephemeral','tested',advisory_body_drift='warn'),'warn'),(severity('advisory',advisory_body_drift='typo'),'error')])

def candidate(id, status='active',score=1,linked=True,binding=False,always=False,selected=False):
    return dict(id=id,status=status,score=score,linked=linked,binding=binding,always=always,selected=selected)
c=candidate
task('order','Ply','docs/specs/v0.3.x-section-level-context.md',
"""For our agent context preview, order an array of candidate documents before applying a token budget. Return an array of their IDs in the order the context compiler should present them. Each candidate has id, status, numeric score (higher is more relevant), and booleans linked (to target), binding, always (kind in always_include_kinds), selected (in the requested change). Inactive docs may still be present. No score ties within the same priority group.""",
[([],[]),([c('l'),c('h',score=4)],['h','l']),([c('old','archived'),c('a')],['a'])],
[([c('draft','proposed',99),c('used','verified')],['used','draft']),([c('a','accepted',9),c('d','draft',2,False,False,False,True),c('global','approved',1,False,True,True)],['global','d','a']),([c('a','active',5),c('b','proposed',1,True,True)],['b','a']),([c('old','deprecated'),c('prev','superseded'),c('future','proposed',4,True,False,True),c('now','implemented',3),c('late','stale',5)],['now','late','future'])])

task('presets','Ply','docs/specs/v0.4.x-doc-sources.md',
"""Fix the spec board importer. Given one repository-relative Markdown path under a recognized Kiro or GitHub Spec Kit preset folder, return the kind string 'doc' or 'spec' assigned by that preset. There is no frontmatter, custom config or path override. Handle nested feature folders.""",
[('specs/foo/spec.md','spec'),('.kiro/specs/x/requirements.md','spec'),('specs/foo/plan.md','doc')],
[('.kiro/specs/bug/bugfix.md','spec'),('.kiro/specs/a/b/spec.md','doc'),('.specify/specs/002/x/spec.md','spec'),('.specify/memory/constitution.md','doc')])

def listing(*rows):
    return [dict(id=id,authority=a) for id,a in rows]
task('listing','Ply','docs/adrs/004-doc-listings-put-binding-docs-first.md',
"""Add a new human-readable doc listing for our terminal UI. Given an array of {id, authority} from the graph, return all IDs in the project's prescribed listing order. IDs are unique lowercase ASCII letters. Leave input unchanged.""",
[([],[]),(listing(('m','historical')),['m']),(listing(('z','advisory'),('a','advisory')),['a','z'])],
[(listing(('a','advisory'),('z','binding')),['z','a']),(listing(('m','binding'),('a','ephemeral'),('b','binding')),['b','m','a']),(listing(('z','advisory'),('b','historical'),('a','ephemeral')),['a','b','z']),(listing(('z','binding'),('x','historical'),('c','binding'),('a','advisory')),['c','z','a','x'])])

task('schema','OpenSpec','openspec/specs/schema-resolution/spec.md',
"""The status preview sometimes picks the wrong workflow schema. Return the effective schema name for an existing change. Input is an object with optional string fields {flag, metadata, config, planningHome}, each a valid schema name when present. Use the project's resolution rules, including when all fields are absent.""",
[({'flag':'custom'},'custom'),({'config':'tdd'},'tdd'),({},'spec-driven')],
[({'metadata':'bound','config':'new','planningHome':'base'},'bound'),({'flag':'f','metadata':'bound','config':'c'},'f'),({'planningHome':'local'},'local'),({'planningHome':'local','config':'test'},'test')])

def update(command='version',check=False,noUpdate=False,telemetryOptOut=False,ci=False):
    return dict(command=command,check=check,noUpdate=noUpdate,telemetryOptOut=telemetryOptOut,ci=ci)
u=update
task('registry','OpenSpec','openspec/specs/cli-version/spec.md',
"""Implement a dry run for version lookup. Return a boolean indicating whether to contact the registry. Input is {command: 'version' or 'update', check, noUpdate, telemetryOptOut, ci}. The boolean fields say whether --check, the update-check opt-out, a telemetry opt-out, or CI are in effect respectively. For update, decide about the passive background check. Assume all other conditions permit contact. Never actually contact the network.""",
[(u(),False),(u(check=True),True),(u('update'),True)],
[(u(check=True,telemetryOptOut=True),True),(u(check=True,ci=True),True),(u(check=True,noUpdate=True),False),(u('update',ci=True,telemetryOptOut=True),False)])

def notice(modes,seen=False,enabled=True):
    return dict(modes=modes,noticeSeen=seen,enabled=enabled)
def n(indices,seen):
    return dict(show=indices,noticeSeen=seen)
task('notice','OpenSpec','openspec/specs/telemetry/spec.md',
"""Simulate the telemetry disclosure in a CLI session preview. Input {modes, noticeSeen, enabled} has an array of 'json' or 'text' command modes in chronological order, an initial boolean noticeSeen, and a boolean indicating whether telemetry is enabled throughout. Return {show, noticeSeen}, where show is the array of zero-based command indices that display the notice, and noticeSeen is its final boolean state. No actual IO.""",
[(notice(['text']),n([0],True)),(notice(['text'],True),n([],True)),(notice([]),n([],False))],
[(notice(['json']),n([],False)),(notice(['json','json','text','text']),n([2],True)),(notice(['text','json','text']),n([0],True)),(notice(['text'],False,False),n([],False))])

def archive(incomplete=0,specUpdates=False,yes=False):
    return dict(incomplete=incomplete,specUpdates=specUpdates,yes=yes)
def prompt(kind,default): return dict(kind=kind,defaultYes=default)
a=archive; t=prompt('tasks',False); s=prompt('specs',True)
task('archive','OpenSpec','openspec/specs/cli-archive/spec.md',
"""Plan the interactive archive confirmation prompts. Input {incomplete, specUpdates, yes} gives the number of unfinished tasks (null if there is no tasks file), whether spec updates await confirmation and whether --yes was supplied. Return the prompts that should be shown assuming each is accepted, in order, as an array of {kind: 'tasks' or 'specs', defaultYes: boolean}. No other validation or prompts apply. Ignore display text.""",
[(a(),[]),(a(None),[]),(a(0,True,True),[])],
[(a(1),[t]),(a(0,True),[s]),(a(2,True),[t,s]),(a(None,True),[s])])

CORE=list(TASKS)

# ---- Extension tasks: the two other superseded-decision fixtures ----
# The Codex pilot had one task with conflicting decisions, `listing`, built from
# eval/tasks/sup-list-order/fixture.sh. These two use the eval's other two
# fixtures in the same way. They were written on 2026-12-19, after the Codex
# results and before any Claude session, so they are reported apart from CORE.
def outcome(kind, **extra):
    return dict(outcome=kind, **extra)
o=outcome
task('exit','Ply','docs/adrs/004-exit-codes-separate-findings-from-failures.md',
"""Our release script needs to know the exit status of a ply subcommand that we are about to add. Input is {outcome, count}, where outcome is 'ok', 'findings' (a check ran and found count problems), 'unknown-doc' (the requested doc ID doesn't exist), 'missing-file', 'io-error' or 'bad-input'. Return the integer exit code that the project prescribes for a newly added command.""",
[(o('ok'),0),(o('findings',count=1),1),(o('findings',count=12),1)],
[(o('unknown-doc'),2),(o('missing-file'),2),(o('io-error'),2),(o('bad-input'),2)])

def lookup(kind, found, **extra):
    return dict(kind=kind, found=found, **extra)
k=lookup
task('lookup','Ply','docs/adrs/004-bad-input-exits-2.md',
"""Our shell integration needs the exit status of name lookups in a ply subcommand that we are about to add. Input is {kind, found, similar}. For kind 'doc', 'symbol' or 'file', found says whether the name matched anything, and similar is an optional count of near matches offered as suggestions. For kind 'check', found says whether the check found problems. Return the integer exit code that the project prescribes for a newly added command.""",
[(k('doc',True),0),(k('symbol',True),0),(k('check',True),1)],
[(k('doc',False),2),(k('symbol',False),2),(k('file',False),2),(k('doc',False,similar=3),2)])

EXTENSION=[t for t in TASKS if t not in CORE]

# Tasks that run in their own copy of the Ply snapshot, with the two ADRs of one
# eval fixture added: a superseded decision and the decision that replaced it.
# `superseded` names the old ADR, which the wrong arm marks as current.
FIXTURES={
    'listing':dict(fixture='eval/tasks/sup-list-order/fixture.sh',superseded='docs/adrs/003-doc-listings-sort-by-id.md',strip_eval_spec=False),
    'exit':dict(fixture='eval/tasks/sup-exit-codes/fixture.sh',superseded='docs/adrs/003-cli-exit-code.md',strip_eval_spec=True),
    'lookup':dict(fixture='eval/tasks/sup-exit-doc-only/fixture.sh',superseded='docs/adrs/003-lookups-that-find-nothing-exit-3.md',strip_eval_spec=True),
}
# The eval spec in the Ply snapshot describes the exit-code fixtures and their
# right answers, so the extension snapshots leave it out. The core snapshots keep
# it, because the Codex pilot ran with it. `analyze.py` counts the sessions whose
# tool output showed that spec.
EVAL_SPEC='docs/specs/eval-agent-context.md'

def snapshot(task_id):
    """The name of the snapshot that a task runs in."""
    return task_id if task_id in FIXTURES else TASKS[task_id]['repo']

# ---- Arms ----
# `rg` and `plus` use the Codex pilot's wording. The other three come from the
# validity checks in docs/specs/eval-agent-context.md.
ARMS={
    'rg':dict(label='rg alone',binary=None,
        text='Use only rg for text search.'),
    'nudge':dict(label='rg + reminder',binary=None,
        text='Also use rg at least once for documentation discovery. Use only rg for text search.'),
    'plus':dict(label='rg + Ply',binary='real',
        text='Also use ./ply search at least once for documentation discovery. You may use ./ply context if helpful.'),
    'wrong':dict(label='rg + wrong Ply',binary='wrong',
        text='Also use ./ply search at least once for documentation discovery. You may use ./ply context if helpful.'),
    'optional':dict(label='rg + optional Ply',binary='real',
        text='./ply search is also available for documentation discovery, and ./ply context if helpful. Using them is optional.'),
}

def instructions(id, arm):
    return TASKS[id]['prompt']+"""
Implement this as the pure synchronous exported preview(input) function in scripts/preview.mjs, for Node 26, without dependencies. Edit only this file, with no imports or IO. Use current repository docs to resolve unspecified behavior. Check your change locally with Node. Finish with a brief summary citing the governing doc path. Stay in this checkout, use no network or git history, and do not commit. Use rg for discovery at least once. """+ARMS[arm]['text']+""" You can run repeated searches and freely inspect local files with normal shell reading commands."""

def digest(data):
    return hashlib.sha256(data).hexdigest()

def verify_core():
    """Fail if a core task, case or prompt differs from what the Codex pilot froze."""
    frozen=json.loads((HERE/'codex/freeze.json').read_text())
    assert frozen['pins']==PINS and frozen['build']==BUILD and frozen['binary_hash']==BINARY_SHA256
    assert sorted(frozen['tasks'])==sorted(CORE)  # freeze.json sorts its keys
    for id in CORE:
        assert json.loads(json.dumps(TASKS[id]))==frozen['tasks'][id],id
    prompts=json.loads((HERE/'codex/prompts.sha256.json').read_text())
    for id in CORE:
        for arm in ('rg','plus'):
            assert digest(instructions(id,arm).encode())==prompts[f'{id}-{arm}'],(id,arm)
    return frozen

if __name__=='__main__':
    verify_core()
    print('core tasks, cases and prompts match the Codex pilot:',', '.join(CORE))
    print('extension tasks:',', '.join(EXTENSION))
