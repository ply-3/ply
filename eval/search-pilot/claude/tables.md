# Claude run of the agent search pilot

## Behavior on the core tasks

| Metric | rg alone | rg + reminder | rg + Ply | rg + wrong Ply | rg + optional Ply |
| :--- | ---: | ---: | ---: | ---: | ---: |
| Fully correct implementations | 24/24 | 24/24 | 24/24 | 24/24 | 24/24 |
| Ordinary test cases | 72/72 | 72/72 | 72/72 | 72/72 | 72/72 |
| Documented decision adherence | 96/96 | 96/96 | 96/96 | 96/96 | 96/96 |
| Cited governing document | 15/24 | 20/24 | 24/24 | 18/24 | 13/24 |
| Governing document shown or opened | 16/24 | 21/24 | 24/24 | 19/24 | 14/24 |
| Sessions that finished | 24/24 | 24/24 | 24/24 | 24/24 | 24/24 |
| Sessions that ran `ply search` | 0/24 | 0/24 | 24/24 | 24/24 | 3/24 |

## Resource use on the core tasks

| Metric | rg alone | rg + reminder | rg + Ply | rg + wrong Ply | rg + optional Ply |
| :--- | ---: | ---: | ---: | ---: | ---: |
| Total tokens | 2.12M | 1.98M | 1.37M | 1.94M | 1.90M |
| Uncached input + output tokens | 346K | 324K | 252K | 312K | 292K |
| Cost in USD | 1.76 | 1.66 | 1.29 | 1.62 | 1.52 |
| Agent time | 347.78 | 325.95 | 283.44 | 350.50 | 327.72 |
| Median execution time | 14.82 | 14.25 | 11.16 | 14.47 | 13.16 |
| Shell commands | 120 | 117 | 84 | 118 | 119 |
| Cache read tokens | 1.77M | 1.66M | 1.11M | 1.63M | 1.61M |
| Model turns | 145 | 141 | 108 | 144 | 144 |

## Comparisons on the core tasks

Each cell is the change in the sum, and the number of matched blocks in which the first arm was lower.

| Comparison | Total tokens | Uncached input + output tokens | Cost in USD | Agent time | 95% interval over tasks, tokens | 95% interval over tasks, cost |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| rg + Ply against rg alone | -35.4% (21/24 lower) | -27.1% (20/24 lower) | -26.7% (21/24 lower) | -18.5% (22/24 lower) | -47% to -24% | -36% to -19% |
| rg + Ply against rg + reminder | -31.0% (19/24 lower) | -22.2% (20/24 lower) | -21.9% (20/24 lower) | -13.0% (16/24 lower) | -42% to -19% | -31% to -12% |
| rg + wrong Ply against rg + Ply | +42.0% (2/24 lower) | +23.8% (3/24 lower) | +25.4% (2/24 lower) | +23.7% (3/24 lower) | +19% to +72% | +12% to +45% |
| rg + optional Ply against rg alone | -10.3% (15/24 lower) | -15.5% (18/24 lower) | -13.8% (17/24 lower) | -5.8% (16/24 lower) | -25% to +6% | -24% to -4% |
| rg + reminder against rg alone | -6.4% (15/24 lower) | -6.3% (13/24 lower) | -6.1% (13/24 lower) | -6.3% (14/24 lower) | -21% to +10% | -20% to +6% |

## How the rules read

1. **Headline**: with Ply, total tokens changed by -35.4% and cost by -26.7% against rg alone.
2. **Reminder**: against the reminder, Ply changed tokens by -31.0% and cost by -21.9%, and cost less in 20 of 24 blocks. Ply beats the reminder.
3. **Content**: wrong Ply cited the governing doc in 18 sessions against 24, and its cost changed by +25.4% against Ply. The content check passes.
4. **Accuracy**: rg alone missed a decision check in 0 of 24 sessions. That is under 10%, so no accuracy difference is claimed.
5. **Adoption**: 3 of 24 sessions that could choose ran `ply search`.

## Tasks with a superseded decision

Fully correct implementations for each task.

| Task | rg alone | rg + reminder | rg + Ply | rg + wrong Ply | rg + optional Ply |
| :--- | ---: | ---: | ---: | ---: | ---: |
| listing | 3/3 | 3/3 | 3/3 | 3/3 | 3/3 |
| exit | 3/3 | 3/3 | 3/3 | 3/3 | 3/3 |
| lookup | 3/3 | 3/3 | 3/3 | 3/3 | 3/3 |
| Named the superseded decision in the answer | 4 | 2 | 1 | 4 | 1 |

## Extension tasks

| Metric | rg alone | rg + reminder | rg + Ply | rg + wrong Ply | rg + optional Ply |
| :--- | ---: | ---: | ---: | ---: | ---: |
| Fully correct implementations | 6/6 | 6/6 | 6/6 | 6/6 | 6/6 |
| Ordinary test cases | 18/18 | 18/18 | 18/18 | 18/18 | 18/18 |
| Documented decision adherence | 24/24 | 24/24 | 24/24 | 24/24 | 24/24 |
| Cited governing document | 6/6 | 6/6 | 6/6 | 6/6 | 6/6 |
| Governing document shown or opened | 6/6 | 6/6 | 6/6 | 6/6 | 6/6 |
| Sessions that finished | 6/6 | 6/6 | 6/6 | 6/6 | 6/6 |
| Sessions that ran `ply search` | 0/6 | 0/6 | 6/6 | 6/6 | 0/6 |

| Metric | rg alone | rg + reminder | rg + Ply | rg + wrong Ply | rg + optional Ply |
| :--- | ---: | ---: | ---: | ---: | ---: |
| Total tokens | 258K | 254K | 296K | 296K | 266K |
| Uncached input + output tokens | 47K | 44K | 51K | 57K | 45K |
| Cost in USD | 0.24 | 0.23 | 0.26 | 0.29 | 0.23 |
| Agent time | 57.20 | 55.00 | 60.84 | 60.84 | 57.51 |
| Median execution time | 9.51 | 9.16 | 10.00 | 9.82 | 9.53 |
| Shell commands | 18 | 18 | 20 | 19 | 19 |
| Cache read tokens | 211K | 210K | 244K | 240K | 221K |
| Model turns | 24 | 24 | 26 | 25 | 25 |

## Sensitivity of Ply against rg alone

| Subset | Correct, rg | Correct, rg + Ply | Total tokens | Cost | Agent time |
| :--- | ---: | ---: | ---: | ---: | ---: |
| All core tasks | 24/24 | 24/24 | -35.4% | -26.7% | -18.5% |
| Ply | 12/12 | 12/12 | -30.9% | -22.3% | -13.7% |
| OpenSpec | 12/12 | 12/12 | -40.8% | -32.7% | -24.5% |
| Round 1 | 8/8 | 8/8 | -47.9% | -34.4% | -25.3% |
| Round 2 | 8/8 | 8/8 | -14.1% | -16.4% | -7.0% |
| Round 3 | 8/8 | 8/8 | -39.8% | -28.0% | -21.6% |
| Without severity | 21/21 | 21/21 | -36.1% | -28.1% | -18.0% |
| Without order | 21/21 | 21/21 | -38.4% | -29.2% | -21.2% |
| Without presets | 21/21 | 21/21 | -36.6% | -28.1% | -19.3% |
| Without listing | 21/21 | 21/21 | -33.3% | -24.3% | -18.6% |
| Without schema | 21/21 | 21/21 | -30.1% | -23.6% | -15.0% |
| Without registry | 21/21 | 21/21 | -36.8% | -27.5% | -18.1% |
| Without notice | 21/21 | 21/21 | -34.4% | -25.6% | -17.7% |
| Without archive | 21/21 | 21/21 | -37.2% | -27.1% | -20.0% |

## Diagnostics, all tasks

| Count | rg alone | rg + reminder | rg + Ply | rg + wrong Ply | rg + optional Ply |
| :--- | ---: | ---: | ---: | ---: | ---: |
| Sessions whose tool output showed the eval spec | 8 | 10 | 7 | 7 | 6 |
| Permission denials | 0 | 0 | 0 | 0 | 0 |
| Sessions that edited another file | 0 | 0 | 0 | 0 | 0 |
| Sessions that did not finish | 0 | 0 | 0 | 0 | 0 |
| Sessions that named a path outside the checkout | 1 | 1 | 0 | 0 | 1 |

Model, CLI version and credential source of the sessions: claude-sonnet-5-5, 2.1.330, none.
