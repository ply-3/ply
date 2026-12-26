"""Measure how high `ply search` ranks the section that answers a query, for
short queries and for full questions, on four pinned docs sets.

`questions.tsv` holds one section, one short query, and one full question in
each row. README.md says how the rows were made.
"""
import argparse
import csv
import json
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from context.measure import ply

DEPTHS = (1, 3, 10)
FORMS = ("short", "question")
# The commit, and the docs folder if the checkout has no `ply.toml` and the
# default roots would add translations.
PINS = {
    "ply": ("a093507bbdeb1a819f1ea7aaf06da7ab0daec537", None),
    "openspec": ("4c2da48f1e439ebb8666a2c13c96f7252a3b1cfb", None),
    "fastapi": ("a2041abbd9a840b67d3e0567852ac548303bbdde", "docs/en/docs"),
    "prometheus": ("e35825187246efe0da4728c9b1819c4392affcdc", "docs"),
}


def checkout(name, source, root):
    pin, docs = PINS[name]
    subprocess.run(["git", "clone", "-q", "--no-checkout", "--shared", source, root], check=True)
    subprocess.run(["git", "-C", root, "checkout", "-q", "--detach", pin], check=True)
    if docs:
        (root / "ply.toml").write_text(
            f'[project]\nname = "{name}"\ndocs = ["{docs}"]\ncode = []\n')


def rank(binary, root, query, path, line):
    page = json.loads(ply(binary, root, ["search", query, "--json",
                                         "--limit", str(max(DEPTHS))]))
    places = [(hit["path"], hit["start_line"]) for hit in page["results"]]
    return places.index((path, line)) + 1 if (path, line) in places else None


def summary(ranks):
    return "\t".join(str(sum(r is not None and r <= depth for r in ranks)) for depth in DEPTHS)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in PINS:
        parser.add_argument(f"--{name}", type=Path, metavar="CLONE",
                            default=HERE.parents[1] if name == "ply" else None,
                            help=f"local clone that contains the {name} pin")
    parser.add_argument("--binary", type=Path, action="append",
                        help="a ply binary to score; repeat it to compare two")
    parser.add_argument("--ranks", action="store_true", help="print the rank of each answer")
    args = parser.parse_args()
    binaries = [b.resolve() for b in args.binary or [HERE.parents[1] / "target/release/ply"]]
    with (HERE / "questions.tsv").open(encoding="utf-8") as f:
        rows = list(csv.DictReader(f, delimiter="\t", quoting=csv.QUOTE_NONE))
    corpora = [name for name in PINS if getattr(args, name)]
    found = {}
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(4) as pool:
        for name in corpora:
            root = Path(tmp) / name
            checkout(name, getattr(args, name).resolve(), root)
            for row in (r for r in rows if r["corpus"] == name):
                path, line = row["path"], int(row["line"])
                text = (root / path).read_text(encoding="utf-8").splitlines()
                if text[line - 1] != row["heading"]:
                    raise SystemExit(f"answer moved: {path}:{line}")
                for form in FORMS:
                    ranks = [pool.submit(rank, b, root, row[form], path, line) for b in binaries]
                    found.setdefault((name, form), []).append((row[form], ranks))
        for (name, form), group in found.items():
            for i, (query, ranks) in enumerate(group):
                group[i] = [r.result() for r in ranks]
                if args.ranks:
                    print(name, form, *(r or "-" for r in group[i]), query, sep="\t")
    print("corpus", "form", "queries", "binary", *(f"top {d}" for d in DEPTHS), sep="\t")
    for form in FORMS:
        groups = [(name, found[name, form]) for name in corpora]
        groups.append(("total", [ranks for _, group in groups for ranks in group]))
        for name, group in groups:
            for i in range(len(binaries)):
                print(name, form, len(group), i + 1, summary([r[i] for r in group]), sep="\t")


if __name__ == "__main__":
    main()
