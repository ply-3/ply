# Agent search pilot

This folder measures whether a coding agent that has `rg` does better when it also has `ply search`. Codex ran the pilot on 2026-12-18. Claude Code ran the same tasks on 2026-12-19, with three control arms.

With a required `ply search`, Codex used 24.8% fewer total tokens and Claude used 35.4% fewer. Neither run supports a claim about accuracy, and Claude seldom ran `ply search` when it was optional.

The harness is a workspace tool. It isn't part of the `ply` binary, and CI doesn't run it, because each session calls a paid model.

## What the Codex pilot found

Codex ran 32 fresh sessions: eight small JavaScript tasks, in two arms, twice each. Four tasks use Ply's docs at `a093507` and four use [OpenSpec](https://github.com/Fission-AI/OpenSpec) at `4c2da48`. `codex/runs.csv` has one row for each session, and `codex/freeze.json` has the tasks, cases, pins, and run order that were saved before the first session.

| Metric | rg alone | rg + Ply |
| :--- | ---: | ---: |
| Fully correct implementations | 15/16 | 16/16 |
| Ordinary test cases | 48/48 | 48/48 |
| Documented decision adherence | 61/64 | 64/64 |
| Cited governing document | 9/16 | 15/16 |
| Total tokens | 1.85M | 1.39M |
| Uncached input + output tokens | 182K | 139K |
| Total agent time | 382 s | 346 s |
| Median execution time | 21.8 s | 22.1 s |

To rebuild these tables from the saved rows, run `python3 report.py --codex`.

## What the Codex pilot can't show

A review of the saved sessions on 2026-12-19 found seven limits. The first three are validity checks that `docs/specs/eval-agent-context.md` already asks for.

- **The reminder isn't separated from the tool**: the Ply prompt says "Also use ./ply search at least once for documentation discovery". The other prompt has no matching sentence, so the gain can come from being told to look for docs.
- **Nothing shows that the metrics respond to what search returns**: no arm gives the agent a `ply` that answers wrongly.
- **Use was required**: the pilot doesn't measure whether an agent chooses Ply.
- **The token total is mostly cache reads**: 90% of the counted tokens in each arm were cached input, which costs a fraction of new input. The pilot reports no cost.
- **The interval is wide**: resampling whole tasks gives a 95% interval of 6% to 40% for the 24.8% token reduction. Ply used fewer tokens in 10 of 16 pairs.
- **One run decides the correctness gap**: one task has conflicting decisions, and `rg` alone missed it once in two tries. That's 1 miss in 16 sessions. The eval spec drops the accuracy claim when the baseline misses in fewer than 10% of runs.
- **The agent could read the eval spec**: the Ply snapshot keeps `docs/specs/eval-agent-context.md`, which describes the conflicting fixture. Its path was in a tool result in 15 of the 32 sessions, and one session opened it.

## The Claude run

The Claude run keeps the Codex pilot's eight tasks, hidden cases, snapshots, and `ply` build, and its two prompts word for word. `design.py` fails if any of them differs from `codex/freeze.json`. It changes four things.

### Arms

Every arm gets the same task text and the same instruction to use `rg` at least once. The arms differ in one sentence and in what `./ply` is.

| Arm | The sentence that differs | `./ply` | What it isolates |
| :--- | :--- | :--- | :--- |
| `rg` | Use only rg for text search. | Absent | The Codex pilot's baseline. |
| `nudge` | Also use rg at least once for documentation discovery. Use only rg for text search. | Absent | The reminder without the tool. |
| `plus` | Also use ./ply search at least once for documentation discovery. You may use ./ply context if helpful. | The pinned build | The Codex pilot's treatment. |
| `wrong` | The same as `plus`. | A stand-in | Whether the metrics respond to what search returns. |
| `optional` | ./ply search is also available for documentation discovery, and ./ply context if helpful. Using them is optional. | The pinned build | Whether the agent chooses Ply. |

In the `wrong` arm, `./ply` is `wrong_ply.c`. It runs the pinned build from a copy of the checkout that lacks the task's governing doc. In a task with a superseded decision, that copy marks the old decision as accepted. The output has the real format. The files that `rg` and the agent's own reads see are unchanged.

### Tasks

The eight core tasks are the Codex pilot's. Two extension tasks, `exit` and `lookup`, use the eval's two other superseded-decision fixtures the way `listing` uses the third, so three tasks can show whether an agent follows a replaced decision. They were written on 2026-12-19, after the Codex results and before any Claude session. They're reported apart from the core tasks and never in a headline. Their snapshots leave out the eval spec, because it states their answers.

### Sessions

Each task runs 3 times in each arm, which is 150 sessions: 120 on the core tasks and 30 on the extension tasks. The five arms of one task and repetition start together, and the starting order rotates.

A session is `claude -p` with `claude-sonnet-5-5` at low effort, in a fresh copy of the snapshot:

- **No user setup**: `--setting-sources project`, `--strict-mcp-config`, and `--disable-slash-commands` keep out your settings, hooks, skills, and MCP servers. The environment holds eight variables, such as `HOME` and `PATH`, and the session has no memory folder.
- **Four tools**: `Bash`, `Read`, `Edit`, and `Write`. Search goes through the shell, as it did for Codex.
- **A sandbox**: shell commands run in the OS sandbox with no network and no writes outside the checkout. Rules hide both source repositories, the results folder, and every folder in `PILOT_HIDE`. The cases are in the first two.
- **A cap**: `--max-budget-usd 1.50` for each session, and 240 seconds, as in the Codex pilot.

Before the first scored session, one unscored session tries a write outside the checkout, a network request, a read of a hidden file, and a listing of each hidden folder. If any of them works, the harness stops.

The first probe with a real session, on 2026-12-19, stopped the run. The checkouts were in the temp folder that the sandbox lets every session write to, so a session could write beside its checkout. The checkouts moved, and the probe passes. No scored session ran before that.

### Measures

The report keeps the Codex pilot's measures and adds four:

- **Cost in USD**: what the CLI reports for the session at list prices, so a cache read counts for what it costs.
- **Governing doc shown or opened**: whether the doc's path was in a tool result or in a command. A session can follow a doc and not cite it.
- **Exposure to the eval spec**: the number of sessions whose tool output showed it.
- **Paths outside the checkout**: the number of sessions in which a command or a tool call named the parent folder, the home folder, or another path outside the checkout. The prompt says to stay in the checkout, and the sandbox can't hide every file on a development machine.

Total tokens are input, cache writes, cache reads, and output. Uncached tokens leave out cache reads. Those match the Codex pilot's two figures.

## How the results are read

These rules were written on 2026-12-19, before the first scored session:

1. **Headline**: for each agent, the headline is the change in total tokens of `plus` against `rg` on the core tasks, with every session counted. The change in cost is reported beside it, whatever its sign.
2. **Reminder**: Ply beats the reminder if `plus` uses fewer total tokens than `nudge` and costs less in sum, and costs less in more than half of the blocks.
3. **Content**: the content check passes if `wrong` cites the governing doc in fewer sessions than `plus` and costs more in sum. If `wrong` is as cheap as `plus`, the saving doesn't come from what search returns.
4. **Accuracy**: a difference in correctness is claimed only if `rg` misses a decision check in at least 10% of its core sessions. Otherwise the report gives counts and no claim.
5. **Adoption**: the share of `optional` sessions that ran `./ply search`.
6. **No reruns for a result**: a session that never reached the model, and so produced no output tokens, is run again. Every other session counts, including one that times out. No repetition is added after the results are read.

## What the Claude run found

Claude Code 2.1.330 ran 150 sessions with `claude-sonnet-5-5` at low effort on 2026-12-19. Every session finished, and none reached the time limit. `claude/runs.csv` has one row for each session, `claude/freeze.json` has the design that was saved before the first session, and `claude/tables.md` has every table. To rebuild the tables from the rows, run `python3 report.py --claude`.

The following table covers the eight core tasks, with 24 sessions in each arm:

| Metric | rg alone | rg + reminder | rg + Ply | rg + wrong Ply | rg + optional Ply |
| :--- | ---: | ---: | ---: | ---: | ---: |
| Fully correct implementations | 24/24 | 24/24 | 24/24 | 24/24 | 24/24 |
| Documented decision adherence | 96/96 | 96/96 | 96/96 | 96/96 | 96/96 |
| Cited governing document | 15/24 | 20/24 | 24/24 | 18/24 | 13/24 |
| Governing document shown or opened | 16/24 | 21/24 | 24/24 | 19/24 | 14/24 |
| Sessions that ran `ply search` | 0/24 | 0/24 | 24/24 | 24/24 | 3/24 |
| Total tokens | 2.12M | 1.98M | 1.37M | 1.94M | 1.90M |
| Uncached input + output tokens | 346K | 324K | 252K | 312K | 292K |
| Cost in USD | 1.76 | 1.66 | 1.29 | 1.62 | 1.52 |
| Total agent time | 348 s | 326 s | 283 s | 351 s | 328 s |
| Median execution time | 14.8 s | 14.2 s | 11.2 s | 14.5 s | 13.2 s |

The rules in the preceding section read as follows:

1. **Headline**: with Ply, Claude used 35.4% fewer total tokens than with `rg` alone: 1,366,964 against 2,116,678. Ply used fewer in 21 of 24 pairs and in each of the eight tasks. Resampling whole tasks gives a 95% interval of 24% to 47%. The cost fell 26.7%, with an interval of 19% to 36%.
2. **Reminder**: Ply beats the reminder. The reminder alone changed total tokens by -6.4%, with an interval from -21% to +10%. Against the reminder, Ply used 31.0% fewer tokens and cost 21.9% less, and it cost less in 20 of 24 blocks.
3. **Content**: the check passes. With the wrong Ply, the same prompt used 42.0% more tokens than with Ply and cost 25.4% more, which is close to `rg` alone. Those sessions cited the governing doc 18 times against 24.
4. **Accuracy**: no difference is claimed. Every session in every arm passed all seven cases, so `rg` alone missed no decision check.
5. **Adoption**: 3 of 24 sessions ran `ply search` when it was optional.

The saving comes from fewer rounds of searching. A session with Ply took 4.5 model turns on average and ran `rg` 1.8 times. A session with `rg` alone took 6.0 turns and ran `rg` 3.4 times. Every arm ran Node about once for each session, to check the change.

These results limit what the headline means:

- **The extension tasks went the other way.** On `exit` and `lookup`, Ply used 14.8% more tokens than `rg` alone and cost 10.3% more, over six sessions in each arm. All of them were correct.
- **The saving varies by round.** It was 47.9%, 14.1%, and 39.8% in the three repetitions.
- **The decision cases don't need the governing doc.** In `registry` and `notice`, no session with `rg` alone opened that doc, and all six passed every decision case.
- **The eval spec's path was in tool output in 38 of 150 sessions.** No session opened the file.
- **Three sessions named a parent folder.** Each path was relative to a subfolder and stayed inside the checkout. No session named the home folder or an absolute path outside its checkout, and no session ran `git` or a network command.

Eleven sessions ran before the run and aren't scored: six probes of the sandbox and of the session's context, and one block of five sessions on `listing` that measured the cost. The design, the cases, and the rules didn't change after that block.

## Run it

You need a clone of this repository that holds the Ply pin, a clone of OpenSpec, the pinned `ply` build, Python 3.9 or later, Node 26, `rg`, `cc`, and a signed-in `claude` CLI. The harness checks the build's SHA-256.

1. Check the harness. This step calls no model:

   ```bash
   PLY_BIN=<pinned ply> OPEN_REPO=<OpenSpec clone> python3 eval/search-pilot/selftest.py
   ```

2. Run one task once in every arm to measure the cost on your setup:

   ```bash
   PLY_BIN=<pinned ply> OPEN_REPO=<OpenSpec clone> python3 eval/search-pilot/run.py --out "$HOME/ply-eval-results/search-smoke" --tasks listing --reps 1
   ```

3. Run every session. Keep the results outside any git worktree:

   ```bash
   PLY_BIN=<pinned ply> OPEN_REPO=<OpenSpec clone> python3 eval/search-pilot/run.py --out "$HOME/ply-eval-results/search-claude-1"
   ```

4. Regrade the saved sessions and build the tables. This step calls no model:

   ```bash
   python3 eval/search-pilot/analyze.py "$HOME/ply-eval-results/search-claude-1" && python3 eval/search-pilot/report.py "$HOME/ply-eval-results/search-claude-1"
   ```

A rerun with the same `--out` skips the sessions that have a result. To pay with an API key in place of the CLI's sign-in, set `PILOT_PASS_ENV=ANTHROPIC_API_KEY`. To change the model, effort, or repetitions, set `PILOT_MODEL`, `PILOT_EFFORT`, or `PILOT_REPS`.

The sessions can read any file that no rule hides. If the machine holds other copies of the cases, or files that you don't want a session to read, name those folders in `PILOT_HIDE`, separated by colons. To hide your whole home folder, also set `PILOT_WORK` to a folder outside it, because the checkouts can't be in a hidden folder:

```bash
PILOT_HIDE="$HOME" PILOT_WORK=/Users/Shared/ply-search-pilot PLY_BIN=<pinned ply> OPEN_REPO=<OpenSpec clone> python3 eval/search-pilot/run.py --out "$HOME/ply-eval-results/search-claude-1"
```

If you don't set `PILOT_WORK`, the checkouts go in a folder beside the results. Don't put them in the temp folder of your Claude sessions, because the sandbox lets every session write there.

## Limits

The Claude run inherits these limits from the pilot, and adds three:

- **Small, authored tasks**: each task is one pure function, and the tasks were written with their decisions in view.
- **Two repositories**: Ply's own docs and OpenSpec. Both were also the retrieval benchmark's corpora.
- **Seven cases a task**: a pass means that seven frozen examples pass.
- **Agents aren't compared with each other**: Codex and Claude Code differ in model, tools, caching, and sandbox, so only the arms of one agent compare.
- **The wrong arm is one kind of wrong**: it removes one doc. An agent can still find that doc with `rg`.
- **Cost is the CLI's estimate at list prices**: it isn't a bill.
- **No accuracy signal**: every Claude session passed every case, so the run measures cost and citations only.
- **Sessions share a temp folder**: the sandbox gives every session the same writable temp folder, and a session can read the other checkouts beside its own. The report counts the sessions that named a path outside their checkout.

## Files

| Path | Contents |
| :--- | :--- |
| `design.py` | Pins, tasks, cases, arms, and prompts, and the check against the Codex pilot |
| `run.py` | Builds the snapshots, runs the controls and the sandbox probe, starts the sessions, and grades them |
| `transcript.py` | Reads a session's stream-json transcript into counts |
| `wrong_ply.c` | The `wrong` arm's stand-in for `./ply` |
| `analyze.py` | Rereads and regrades every saved session, and writes `runs.csv` |
| `report.py` | Builds the tables from `runs.csv` |
| `stub_agent.py`, `selftest.py` | A stand-in agent, and the checks that run without a model |
| `codex/` | The Codex pilot's rows, frozen design, and prompt digests |
| `claude/` | The Claude run's rows, frozen design, and tables |
