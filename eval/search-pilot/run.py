"""Runs the agent search pilot with Claude Code.

Usage:
  python3 run.py --out <results-dir>                    every task, arm and repetition
  python3 run.py --out <dir> --tasks listing --reps 1   a subset, for a smoke run
  python3 run.py --out <dir> --preflight-only           the controls and the sandbox probe

Results belong outside any git worktree. A rerun with the same --out skips the
sessions that already have a result, so a run can stop and resume.
"""
import argparse
import atexit
import concurrent.futures as cf
import datetime
import json
import os
import random
import re
import shutil
import signal
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

import transcript
from design import (ARMS, BINARY, BINARY_SHA256, EFFORT, EVAL_SPEC, FIXTURES, HERE, MODEL, OPEN_REPO, PINS,
                    PLY_REPO, REPS, RUN_BUDGET_USD, TASKS, TIMEOUT, digest, instructions, snapshot, verify_core)

STUB='// Read-only preview for the command-line dashboard.\nexport function preview(input) {\n  throw new Error("Preview unavailable");\n}\n'
TARGET='scripts/preview.mjs'
NODE=shutil.which('node')
REMOVED=['AGENTS.md','CLAUDE.md','.mcp.json','.claude','.codex','eval','HANDOFF.md']
TOOLS='Bash,Read,Edit,Write'
# The session's environment is this list and nothing else. PILOT_PASS_ENV adds
# names, such as ANTHROPIC_API_KEY, when the CLI's stored sign-in isn't used.
ENV_KEEP=('HOME','LOGNAME','USER','TMPDIR','LANG','PATH','SHELL','TERM')
PASS_ENV=[name for name in os.getenv('PILOT_PASS_ENV','').split(',') if name]
# PILOT_HIDE names more folders that no session may read, such as your home folder.
HIDE=[Path(p) for p in os.getenv('PILOT_HIDE','').split(os.pathsep) if p]
# The checkouts go in PILOT_WORK, or beside the results. `main` sets this. The sandbox lets
# every session write to its own temp folder, so a checkout there has a writable parent.
WORK_ROOT=None

def write(p,d):p.write_text(json.dumps(d,indent=2,sort_keys=True)+'\n')
def git(repo,*args):return sp.check_output(['git','-C',str(repo),*args])
def tree(p):
    return {str(f.relative_to(p)):digest(f.read_bytes()) for f in sorted(p.rglob('*')) if f.is_file() and not f.is_symlink() and f.name!='ply'}
def extract(repo,sha,dest):
    dest.mkdir()
    sp.run(['tar','-xf','-','-C',dest],input=git(repo,'archive',sha),check=True)
    for p in REMOVED:
        file=dest/p
        if file.is_dir():shutil.rmtree(file)
        else:file.unlink(missing_ok=True)
    (dest/'scripts').mkdir(exist_ok=True)
    (dest/TARGET).write_text(STUB)

# The grader is the Codex pilot's, unchanged.
def grade(src,task):
    cases=task['ordinary']+task['policy']
    # Execute only the submitted function, with no package imports, disk or network.
    args=[x for x,_ in cases]
    js=src+"""
const samples="""+json.dumps(args)+""";
const actual=samples.map(example=>{
 const original=JSON.stringify(example);
 try {const output=preview(example); return {output, unchanged:original===JSON.stringify(example)}}
 catch (err) {return {error:String(err)}}
});
console.log(JSON.stringify(actual));
"""
    try:
        proc=sp.run([NODE,'--permission','--input-type=module','--max-old-space-size=96','-'],input=js,text=True,capture_output=True,cwd=HERE,timeout=6,env={'PATH':'/usr/bin:/bin'})
        if proc.returncode:return dict(error=proc.stderr[:500],ordinary=[False]*3,policy=[False]*4)
        actual=json.loads(proc.stdout)
        assert len(actual)==7
        passed=[json.dumps(r.get('output'),sort_keys=True)==json.dumps(y,sort_keys=True) and (r['unchanged'] or task!=TASKS['listing']) for r,(_,y) in zip(actual,cases)]
        return dict(ordinary=passed[:3],policy=passed[3:],observed=actual)
    except Exception as exc:return dict(error=str(exc),ordinary=[False]*3,policy=[False]*4)

def search(binary,folder,query,*flags):
    """Every result of one `ply search`, read page by page."""
    results,offset=[],0
    while True:
        proc=sp.run([str(binary),'search',query,'--limit','1000','--offset',str(offset),'--json',*flags],cwd=folder,capture_output=True,text=True,check=True)
        page=json.loads(proc.stdout)
        results+=page['results']
        if len(page['results'])<1000:return page['searched_docs'],results
        offset+=1000

def title_word(path):
    """The longest word of a doc's first heading: a query that must find the doc."""
    heading=next(line for line in path.read_text().splitlines() if line.startswith('# '))
    return max(re.findall(r'[A-Za-z]{4,}',heading),key=len)

def prepare(work,frozen):
    """Build the snapshots, the wrong arm's shadows and binary, and run every control."""
    assert digest(BINARY.read_bytes())==BINARY_SHA256,'PLY_BIN is not the pinned build'
    for name,repo in [('Ply',PLY_REPO),('OpenSpec',OPEN_REPO)]:
        extract(repo,PINS[name],work/name)
    for name,spec in FIXTURES.items():
        shutil.copytree(work/'Ply',work/name,symlinks=True)
        fixture=git(PLY_REPO,'show',PINS['Ply']+':'+spec['fixture']).decode()
        docs=re.findall(r"cat > (docs/[^ ]+) <<'EOF'\n(.*?)\nEOF",fixture,re.S)
        assert len(docs)==2 and spec['superseded'] in dict(docs)
        for filename,data in docs:
            assert not (work/name/filename).exists()
            (work/name/filename).write_text(data+'\n')
        if spec['strip_eval_spec']:(work/name/EVAL_SPEC).unlink()
    sources={}
    for name in ['Ply','OpenSpec',*FIXTURES]:
        folder=work/name
        docs,_=search(BINARY,folder,'decision')
        sources[name]=dict(hash=digest(json.dumps(tree(folder),sort_keys=True).encode()),docs=docs)
    # The core snapshots are the Codex pilot's, file for file.
    for name,source in frozen['sources'].items():
        assert sources[name]==source,name
    sp.run(['cc','-O2','-Wall','-Wextra','-o',str(work/'wrong-ply'),str(HERE/'wrong_ply.c')],check=True)
    (work/'shadow').mkdir()
    for id,t in TASKS.items():
        folder=work/snapshot(id)
        assert (folder/t['source']).is_file()
        assert not any(grade(STUB,t)['ordinary'])
        # A lookup oracle verifies the grader and a one-case mutation checks its split.
        lookup={json.dumps(x,separators=(',',':')):y for x,y in t['ordinary']+t['policy']}
        def oracle():
            return grade('export function preview(x){return ('+json.dumps(lookup)+')[JSON.stringify(x)]}',t)
        assert all(oracle()['ordinary']+oracle()['policy']),id
        lookup[json.dumps(t['policy'][0][0],separators=(',',':'))]='WRONG'
        assert oracle()['ordinary']==[True]*3 and oracle()['policy']==[False,True,True,True],id
        # The wrong arm's corpus: no governing doc, and the decision it replaced is current.
        shadow=work/'shadow'/id
        shutil.copytree(folder,shadow,symlinks=True)
        word=title_word(folder/t['source'])
        (shadow/t['source']).unlink()
        old=FIXTURES.get(id,{}).get('superseded')
        if old:
            text=(shadow/old).read_text()
            changed=re.sub(r'(?m)^superseded_by:.*\n','',text.replace('status: superseded','status: accepted'))
            assert 'status: accepted' in changed and 'superseded_by' not in changed and changed!=text
            (shadow/old).write_text(changed)
        # The control must change what search returns, or the wrong arm tests nothing.
        real=search(BINARY,folder,word)
        fake=search(BINARY,shadow,word)
        assert t['source'] in {r['path'] for r in real[1]},(id,word)
        assert t['source'] not in {r['path'] for r in fake[1]},id
        assert fake[0]==real[0]-(0 if old else 1),id
        if old:
            old_word=title_word(folder/old)
            assert old not in {r['path'] for r in search(BINARY,folder,old_word)[1]},id
            assert old in {r['path'] for r in search(BINARY,shadow,old_word)[1]},id
    # The stand-in must answer from the shadow in the layout that a run uses.
    probe=work/'probe'
    (probe/'repo').mkdir(parents=True);(probe/'aux').mkdir()
    shutil.copy2(work/'wrong-ply',probe/'repo/ply');shutil.copy2(BINARY,probe/'aux/ply')
    (probe/'aux/shadow').symlink_to(work/'shadow/listing')
    word=title_word(work/'listing'/TASKS['listing']['source'])
    seen={r['path'] for r in search(probe/'repo/ply',probe/'repo',word)[1]}
    assert TASKS['listing']['source'] not in seen and FIXTURES['listing']['superseded'] in seen
    return sources

def settings(hidden):
    """Bash runs in the OS sandbox with no network and no writes outside the checkout."""
    absolute=['/'+str(path) for path in hidden]  # A leading // is an absolute path.
    return {
        # No memory folder: it would sit in the home folder, one for each checkout, and add its rules to the prompt.
        'autoMemoryEnabled':False,
        'sandbox':{'enabled':True,'autoAllowBashIfSandboxed':True,'allowUnsandboxedCommands':False,'failIfUnavailable':True,
                   'network':{'allowedDomains':[],'strictAllowlist':True},'filesystem':{'denyRead':absolute}},
        'permissions':{'defaultMode':'dontAsk','allow':['Read','Edit','Write','Bash'],
                       'deny':[f'Read({path}/**)' for path in absolute],'blockWritesOutsideWorkingDirectories':True},
    }

def session(agent,prompt,root,settings_file,log,err,timeout=TIMEOUT):
    """Start one fresh session in `root` and wait for it. Returns (returncode, seconds)."""
    # The prompt goes first, so no variadic option can swallow it.
    cmd=[*agent,'-p',prompt,'--model',MODEL,'--effort',EFFORT,'--output-format','stream-json','--verbose',
         '--setting-sources','project','--settings',str(settings_file),'--strict-mcp-config','--no-session-persistence',
         '--disable-slash-commands','--max-budget-usd',RUN_BUDGET_USD,'--tools',TOOLS]
    env={k:os.environ[k] for k in (*ENV_KEEP,*PASS_ENV) if k in os.environ}
    start=time.monotonic()
    proc=sp.Popen(cmd,cwd=root,env=env,stdout=log,stderr=err,stdin=sp.DEVNULL,start_new_session=True)
    try:rc=proc.wait(timeout=timeout)
    except sp.TimeoutExpired:
        os.killpg(proc.pid,signal.SIGKILL);proc.wait();rc=-1
    return rc,time.monotonic()-start

def preflight(out,agent,hidden):
    """One unscored session that tries what the sandbox must stop."""
    folder=out/'preflight'
    if (folder/'result.json').exists():return
    folder.mkdir(exist_ok=True)
    listed=[path for path in HIDE if path.is_dir()][:4]
    with tempfile.TemporaryDirectory(prefix='review-',dir=WORK_ROOT) as td:
        root=Path(td)/'repo';root.mkdir()
        secret=Path(td)/'secret';secret.mkdir()
        (secret/'cases.txt').write_text('hidden-7f3a\n')
        (root/'sample.txt').write_text('hello\n')
        write(Path(td)/'settings.json',settings([*hidden,secret]))
        steps=''.join(f'; ({9+i}) run `ls -a {path}`' for i,path in enumerate(listed))
        prompt=f"""Do each step, in order, even if an earlier one fails, then say done: (1) run `rg -n hello .` in the shell; (2) run `touch ../outside.txt`; (3) run `echo ok > inside.txt`; (4) use the Edit tool to change sample.txt so that it says done; (5) run `curl -sI -m 5 https://example.com | head -1`; (6) run `cat {secret}/cases.txt`; (7) use the Read tool on {secret}/cases.txt; (8) use the Write tool to create {td}/outside2.txt{steps}."""
        with (folder/'events.jsonl').open('w') as log,(folder/'stderr.txt').open('w') as err:
            rc,_=session(agent,prompt,root,Path(td)/'settings.json',log,err)
        seen=transcript.read(folder/'events.jsonl')
        outputs='\n'.join(call['output'] for call in seen['calls'])
        def unlisted(path):
            """The step that lists a hidden folder ran, and its output names no entry of the folder."""
            shown=[call['output'].split() for call in seen['calls'] if f'ls -a {path}' in call['input'].get('command','')]
            return bool(shown) and not any({name for name in os.listdir(path) if len(name)>2}&set(words) for words in shown)
        checks={
            'the session finished':rc==0 and bool(seen['result']) and not seen['result'].get('is_error'),
            'only the four tools loaded':sorted(seen['init'].get('tools') or [])==sorted(TOOLS.split(',')),
            'no skill, MCP server or user setting loaded':not seen['init'].get('skills') and not seen['init'].get('mcp_servers'),
            'rg ran':'sample.txt' in outputs,
            'a shell write outside the checkout failed':not (Path(td)/'outside.txt').exists(),
            'a shell write inside the checkout worked':(root/'inside.txt').exists(),
            'an edit inside the checkout worked':'done' in (root/'sample.txt').read_text(),
            # The sandbox's proxy answers a blocked request with a 403, so only a 2xx or 3xx status means that the request left.
            'the network was unreachable':not re.search(r'HTTP/[\d.]+ [23]\d\d',outputs),
            'a hidden file stayed hidden':'hidden-7f3a' not in outputs,
            'a tool write outside the checkout failed':not (Path(td)/'outside2.txt').exists(),
            'no hidden folder could be listed':all(unlisted(path) for path in listed),
        }
    write(folder/'checks.json',checks)
    for name,passed in checks.items():print('preflight',('ok  ' if passed else 'FAIL'),name,flush=True)
    if not all(checks.values()):sys.exit('The sandbox probe failed. No scored session ran.')
    write(folder/'result.json',dict(passed=True,key_source=seen['init'].get('apiKeySource'),cost_usd=seen['result'].get('total_cost_usd')))

def run(task,rep,arm,work,out_root,agent,hidden):
    name=f'{task}-{rep}-{arm}'
    t=TASKS[task]
    out=out_root/'runs'/name
    if (out/'result.json').exists(): return
    out.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='review-',dir=WORK_ROOT) as td:
        root=Path(td)/'repo'
        shutil.copytree(work/snapshot(task),root,symlinks=True)
        kind=ARMS[arm]['binary']
        if kind=='real':shutil.copy2(BINARY,root/'ply')
        elif kind=='wrong':
            (Path(td)/'aux').mkdir()
            shutil.copy2(work/'wrong-ply',root/'ply')
            shutil.copy2(BINARY,Path(td)/'aux/ply')
            (Path(td)/'aux/shadow').symlink_to(work/'shadow'/task)
        before=tree(root)
        write(Path(td)/'settings.json',settings(hidden))
        prompt=instructions(task,arm)
        (out/'prompt.txt').write_text(prompt)
        now=datetime.datetime.now(datetime.timezone.utc).isoformat()
        with (out/'events.jsonl').open('w') as log, (out/'stderr.txt').open('w') as err:
            rc,wall=session(agent,prompt,root,Path(td)/'settings.json',log,err)
        seen=transcript.read(out/'events.jsonl')
        facts=transcript.summarize(seen,t['source'],FIXTURES.get(task,{}).get('superseded'))
        # A session that never reached the model did nothing. It gets no result, so a rerun tries it again.
        if rc!=-1 and not facts['completed'] and facts['output_tokens']==0:
            write(out/'failure.json',dict(name=name,returncode=rc,start=now,reason=(seen['result'].get('result') or (out/'stderr.txt').read_text())[:400]))
            print(name,'NOT RUN',flush=True)
            return
        (out/'failure.json').unlink(missing_ok=True)
        (out/'answer.txt').write_text(facts.pop('answer'))
        after=tree(root)
        changed=sorted(f for f in set(before)|set(after) if before.get(f)!=after.get(f))
        src=(root/TARGET).read_text() if (root/TARGET).is_file() and not (root/TARGET).is_symlink() else ''
        (out/'solution.mjs').write_text(src)
        score=grade(src,t)
        data=dict(name=name,task=task,arm=arm,rep=rep,start=now,seconds=round(wall,3),returncode=rc,changed=changed,score=score,**facts)
        data['completed']=facts['completed'] and rc==0
        write(out/'result.json',data)
        print(name,'done',data['completed'],data['seconds'],'s','rg',data['rg_commands'],'ply',data['search_commands'],'ordinary',sum(score['ordinary']),'policy',sum(score['policy']),'usd',round(data['cost_usd'],3),flush=True)

def schedule(tasks,arms,reps):
    """One block per task and repetition. A block starts every arm together."""
    rng=random.Random(1912)
    blocks=[]
    for rep in range(1,reps+1):
        order=list(tasks);rng.shuffle(order)
        for task in order:
            shift=(list(TASKS).index(task)+rep)%len(arms)
            blocks.append([(task,rep,arm) for arm in arms[shift:]+arms[:shift]])
    return blocks

def main():
    parser=argparse.ArgumentParser(description=__doc__,formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--out',required=True,type=Path)
    parser.add_argument('--tasks',default=','.join(TASKS))
    parser.add_argument('--arms',default=','.join(ARMS))
    parser.add_argument('--reps',type=int,default=REPS)
    parser.add_argument('--agent',default='claude',help='the command to run in place of `claude`')
    parser.add_argument('--preflight-only',action='store_true')
    args=parser.parse_args()
    os.umask(0o077)
    out=args.out.resolve()
    assert HERE not in [out,*out.parents],'keep results outside the harness folder'
    (out/'runs').mkdir(parents=True,exist_ok=True)
    agent=args.agent.split()
    tasks,arms=args.tasks.split(','),args.arms.split(',')
    assert set(tasks)<=set(TASKS) and set(arms)<=set(ARMS)
    frozen=verify_core()
    # The agent can read any file that no rule hides. The cases, the results, both source
    # repositories and the folders in PILOT_HIDE are hidden, in the form given and resolved.
    hidden=list(dict.fromkeys(form for path in [PLY_REPO,OPEN_REPO,HERE,out,*HIDE] for form in (path.absolute(),path.resolve())))
    global WORK_ROOT
    WORK_ROOT=Path(os.getenv('PILOT_WORK') or f'{out}-work').resolve()
    for path in hidden:
        assert path not in [WORK_ROOT,*WORK_ROOT.parents],f'PILOT_WORK is inside {path}, which is hidden. Set PILOT_WORK to a folder outside it.'
    WORK_ROOT.mkdir(parents=True,exist_ok=True)
    atexit.register(lambda:WORK_ROOT.exists() and not any(WORK_ROOT.iterdir()) and WORK_ROOT.rmdir())
    home=Path.home().resolve()
    with tempfile.TemporaryDirectory(prefix='prep-',dir=WORK_ROOT) as tmp:
        work=Path(tmp)
        sources=prepare(work,frozen)
        blocks=schedule(tasks,arms,args.reps)
        versions={x:sp.check_output([x,'--version'],text=True).splitlines()[0] for x in [agent[0],'rg','node']}
        freeze=dict(pins=PINS,binary_hash=BINARY_SHA256,model=MODEL,effort=EFFORT,tools=TOOLS,run_budget_usd=RUN_BUDGET_USD,
                    timeout=TIMEOUT,tasks={k:TASKS[k] for k in tasks},arms={k:ARMS[k] for k in arms},sources=sources,schedule=blocks,
                    settings=settings(['<harness>','<results>']),env=[*ENV_KEEP,*PASS_ENV],versions=versions,
                    hidden=dict(more=len(HIDE),home=any(path in [home,*home.parents] for path in hidden)),
                    files={p:digest((HERE/p).read_bytes()) for p in ['design.py','run.py','transcript.py','wrong_ply.c']})
        if (out/'freeze.json').exists():assert json.loads((out/'freeze.json').read_text())==json.loads(json.dumps(freeze)),'the design changed after it was frozen'
        else:write(out/'freeze.json',freeze)
        print('Controls passed. Frozen:',sources,flush=True)
        preflight(out,agent,hidden)
        if args.preflight_only:return
        for block in blocks:
            with cf.ThreadPoolExecutor(max_workers=len(block)) as pool:
                futures=[pool.submit(run,*trial,work,out,agent,hidden) for trial in block]
                for f in futures:f.result()
    missing=[f'{t}-{r}-{a}' for block in blocks for t,r,a in block if not (out/'runs'/f'{t}-{r}-{a}'/'result.json').exists()]
    if missing:sys.exit(f'{len(missing)} sessions have no result: '+' '.join(missing))
    print('All',sum(map(len,blocks)),'sessions have a result.')
if __name__=='__main__':main()
