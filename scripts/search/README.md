# Section retrieval benchmark

The 20 queries in `queries.tsv` have one hand-picked answer each. The pins are
Ply at `a093507bbdeb1a819f1ea7aaf06da7ab0daec537` and
[Fission-AI/OpenSpec](https://github.com/Fission-AI/OpenSpec) at
`4c2da48f1e439ebb8666a2c13c96f7252a3b1cfb`. The questions cover phrases,
identifiers, flags, and words that occur apart. They were written after
reading the docs. This is a development set, with no independent relevance
judgments or usage data.

Count a hit if the exact path and heading line are among the first five
sections. A heading owns its own text up to the next heading of any level,
so a scenario and its parent requirement are different answers. Use the same
eligible Markdown bodies for every method, excluding inactive history and
YAML. Give ripgrep the section boundaries up front. Compare these methods:

- Literal `rg -iF` on the unmodified query, in path and line order.
- Intersect `rg -iF` hits for each whitespace-separated word within a section,
  in path and line order. Words may occur on different lines in any order.
- All Ply matches sorted by path and line alone as a negative control.
- The first five results of `ply search`.

Report both corpora separately. Keep misses in the denominator. This measures
retrieval for one query, excluding time, repeated searches, and human review.

## Run it

From a full Ply clone that contains the Ply pin, with Python 3.11+, git and
ripgrep on the path, run the following commands. The script creates fresh
local clones in a temporary directory and checks out the pinned commits.
Neither working tree is changed.

```sh
git clone https://github.com/Fission-AI/OpenSpec.git ../OpenSpec
cargo build --release --locked -p ply-cli
python3 scripts/search/measure.py ../OpenSpec
```

Use `--ply target/debug/ply` for a debug build or `--rg-only` for just the
baselines. The numbers beside a query are ranks starting at 1. A dash means
the answer was missing. The script checks answer lines, corpus sizes and
page counts, and fails if path order ties or beats Ply.

The script reads bodies from `ply graph --json` and maps ripgrep line hits
back to sections using the context measurement script's ATX outline. That
outline skips fenced code but approximates CommonMark. The pinned queries
name ordinary ATX headings. The original Markdown and code stay in the
upstream repositories.

## Initial results

The release build and the debug build produced identical ranks. The first
ten rows use Ply and the next ten use OpenSpec. The two ripgrep columns
use version 16.0.0. The path column uses all Ply matches, sorted by path
and line without term or lifecycle ranking.

| Query | Literal rg | All words with rg | Path | Ply |
| :--- | ---: | ---: | ---: | ---: |
| `symbolic links` | 2 | 2 | 11 | 1 |
| `index skipped directories` | - | 2 | 20 | 1 |
| `cache checksum` | - | 1 | 14 | 1 |
| `signature_drift note` | - | 7 | 87 | 7 |
| `client root URI` | - | 1 | 26 | 1 |
| `empty bundle` | 2 | 5 | 38 | 4 |
| `token budget headers` | - | 4 | 58 | 4 |
| `W_LINK_NO_SECTION` | 2 | 2 | 140 | 4 |
| `OpenSpec preset` | 1 | 5 | 123 | 1 |
| `generated region binding` | - | 8 | 99 | 2 |
| `DO_NOT_TRACK` | 7 | 7 | 909 | 8 |
| `archive skip-specs` | - | 4 | 457 | 1 |
| `task checkbox` | - | 10 | 42 | 2 |
| `CRLF line endings` | - | 1 | 42 | 2 |
| `schema precedence` | - | 10 | 321 | 3 |
| `context XML tags` | - | 2 | 453 | 1 |
| `shell detection` | 1 | 1 | 79 | 1 |
| `context size limit` | 2 | 3 | 451 | 1 |
| `non-interactive mode` | 11 | 17 | 260 | 3 |
| `change name kebab-case` | - | 4 | 545 | 2 |
| **Hits at five** | 6/20 | 14/20 | 0/20 | 18/20 |

## Short queries and full questions

Each answer in `queries.tsv` holds every word of its query. Someone who asks a
full question uses many words that the answer doesn't hold, and many that most
sections do. `questions.tsv` measures both forms. Each of its 80 rows has one
section, one short query of 2 to 6 words, and one question of 12 to 30 words.
The rows cover 20 sections from each of the following docs:

| Docs | Commit | Docs searched | Used for |
| :--- | :--- | ---: | :--- |
| Ply | `a093507` | 21 | Choosing the rule |
| [Fission-AI/OpenSpec](https://github.com/Fission-AI/OpenSpec) | `4c2da48` | 208 | Choosing the rule |
| [fastapi/fastapi](https://github.com/fastapi/fastapi), English docs | `a2041ab` | 159 | Scoring the chosen rule |
| [prometheus/prometheus](https://github.com/prometheus/prometheus) | `e358251` | 30 | Scoring the chosen rule |

The rows were made in the following way:

1. A script shuffled the files that hold a current doc, and took one random
   section from each until it had 20. A section needed a heading and at least
   40 words outside code blocks. Release notes and changelogs weren't picked,
   but the search still covers them.
2. A language model wrote the two queries for each section. It saw only the
   sections, was told to use its own words, and wasn't told what the queries
   were for.
3. The rows were committed before any of them was searched. None was changed
   or dropped after that.

Know the following limits before you use the numbers:

- One section counts as the answer, although another one can answer too.
- The writer saw the section, so its words are closer to the answer than a
  stranger's are. Four of the 160 queries share a run of four words with it.
- Sections were picked evenly, whatever their length. Don't use these rows to
  decide whether long sections should rank lower.
- FastAPI and Prometheus have been scored, so they aren't held out for the next
  change to the ranking. Add new docs for that.

### Run the comparison

To compare two binaries, clone the other docs and name each binary. The
default binary is `target/release/ply`. The script takes about 10 seconds.

```sh
git clone https://github.com/Fission-AI/OpenSpec.git ../OpenSpec
git clone https://github.com/fastapi/fastapi.git ../fastapi
git clone https://github.com/prometheus/prometheus.git ../prometheus
python3 scripts/search/questions.py --openspec ../OpenSpec --fastapi ../fastapi \
  --prometheus ../prometheus --binary path/to/old/ply --binary target/release/ply
```

To print the rank of each answer, add `--ranks`. If you leave out the option for
a docs set, the script skips that set.

### Results for word weights

The following table compares `489ff6e`, which ranks by the number of words that
match, with the ranking that weights each word by how few sections hold it. Each
cell has the number of answers in the first 1, 3, and 10 results:

| Queries | Docs | Rows | By count | By weight |
| :--- | :--- | ---: | ---: | ---: |
| Short | Ply | 20 | 6, 12, 16 | 7, 13, 16 |
| Short | OpenSpec | 20 | 4, 7, 10 | 4, 7, 10 |
| Short | FastAPI | 20 | 7, 10, 14 | 6, 9, 14 |
| Short | Prometheus | 20 | 6, 11, 16 | 8, 12, 19 |
| **Short** | **All** | 80 | 23, 40, 56 | 25, 41, 59 |
| Question | Ply | 20 | 2, 4, 7 | 5, 7, 13 |
| Question | OpenSpec | 20 | 0, 1, 5 | 2, 5, 8 |
| Question | FastAPI | 20 | 6, 10, 11 | 9, 11, 14 |
| Question | Prometheus | 20 | 1, 4, 10 | 3, 7, 14 |
| **Question** | **All** | 80 | 9, 19, 33 | 19, 30, 49 |

The 20 rows of `queries.tsv` have the same ranks with both rankings.
