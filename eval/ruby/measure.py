"""Measure Ruby stability after prepare.py OUT."""

import argparse
import json
import os
import subprocess
import sys
from collections import namedtuple
from pathlib import Path

VARIANTS = ("original", "formatting", "different", "default", "control")
TOKEN = VARIANTS[:3]
Index = namedtuple("Index", "files errors symbols")


def index(data):
    files, errors, rows = (data[k] for k in ("files", "errors", "symbols"))
    if not all(isinstance(items, list) for items in (files, errors, rows)):
        raise ValueError("expected lists")
    for paths in (files, errors):
        if len(paths) != len(set(paths)):
            raise ValueError("duplicate file")
    files, errors = set(files), set(errors)
    if not files or not rows or not errors <= files:
        raise ValueError("empty or invalid index")
    symbols = {}
    for row in rows:
        fields = [row[k] for k in ("file", "fqn", "sig_hash", "body_hash")]
        if not all(isinstance(s, str) and s for s in fields):
            raise ValueError("invalid symbol")
        path, name, sig, body = fields
        key = path, name
        if path not in files or key in symbols:
            raise ValueError(f"unindexed or duplicate symbol {key}")
        symbols[key] = sig, body
    return Index(files, errors, symbols)


def compare(base, run, edited):
    if base.files != run.files:
        raise ValueError("indexed paths differ")
    excluded = base.errors | run.errors
    changes = dict(signature=[], body_only=[], missing=[])
    unchanged = 0
    for key, hashes in sorted(base.symbols.items()):
        if key[0] in excluded:
            continue
        if key not in run.symbols:
            changes["missing"].append(key)
        elif hashes[0] != run.symbols[key][0]:
            changes["signature"].append(key)
        elif hashes != run.symbols[key]:
            changes["body_only"].append(key)
        else:
            unchanged += 1
    added = run.symbols.keys() - base.symbols.keys()
    changes["added"] = sorted(k for k in added if k[0] not in excluded)
    counts = dict(unchanged=unchanged, **{k: len(v) for k, v in changes.items()})
    removed = sum(k[0] in excluded for k in base.symbols)
    total = len(base.symbols) - removed
    if not total or sum(counts.values()) - counts["added"] != total:
        raise ValueError("empty or inconsistent denominator")
    drift = {p for p, _ in changes["signature"] + changes["body_only"]}
    indexed = edited & base.files
    return dict(
        original_symbols=len(base.symbols), variant_symbols=len(run.symbols),
        denominator=total, counts=counts,
        percent={k: round(n * 100 / total, 2) for k, n in counts.items() if k != "added"},
        syntax_errors=dict(original=sorted(base.errors), variant=sorted(run.errors)),
        excluded_files=sorted(excluded), excluded_original_symbols=removed,
        excluded_variant_symbols=sum(k[0] in excluded for k in run.symbols),
        changed_files=len(edited), edited_indexed=len(indexed),
        edited_comparable=len(indexed - excluded), edited_with_hash_drift=len(indexed & drift),
        keys=changes,
    )


def diagnostics(out):
    logs = (f"scratch/{v}.stderr" for v in VARIANTS[1:-1])
    return [p for p in logs if (out / p).is_file() and (out / p).stat().st_size]


def measure(out):
    def paths(name):
        root = out / name
        return {p.relative_to(root).as_posix() for p in root.rglob("*.rb") if p.is_file()}

    files = paths("original")
    if not files or any(paths(v) != files for v in VARIANTS[1:]):
        raise ValueError("expected matching Ruby trees from prepare.py")

    # Cargo can succeed with zero tests.
    names = list(VARIANTS) + [v + ".token" for v in TOKEN]
    for name in names + ["report"]:
        (out / (name + ".json")).unlink(missing_ok=True)
    subprocess.run(
        ["cargo", "test", "--locked", "--release", "-p", "ply-ast", "--lib",
         "lang::ruby::stability::measure", "--", "--ignored", "--exact"],
        env=dict(os.environ, PLY_RUBY_STABILITY=str(out)), check=True,
    )

    def load(name):
        path = out / (name + ".json")
        try:
            return index(json.loads(path.read_bytes()))
        except (KeyError, TypeError, ValueError) as e:
            raise ValueError(f"invalid {path}: {e}") from e

    def indexes(v):
        run = load(v)
        if v not in TOKEN:
            return run, None
        token = load(v + ".token")
        if (token.files != run.files or token.errors != run.errors
                or token.symbols.keys() != run.symbols.keys()):
            raise ValueError(f"token index coverage differs for {v}")
        return run, token

    rows = {}
    base, token_base = indexes("original")
    indexed = base.files
    if not indexed <= files:
        raise ValueError("indexed paths outside corpus")
    for v in VARIANTS[1:]:
        run, token = indexes(v)
        edited = set()
        for p in files:
            before = (out / "original" / p).read_bytes()
            after = (out / v / p).read_bytes()
            if v == "control" and before.replace(b" == ", b" != ", 1) != after:
                raise ValueError(f"invalid control edit in {p}")
            if before != after:
                edited.add(p)
        rows[v] = compare(base, run, edited)
        if token:
            rows[v + ".token"] = compare(token_base, token, edited)

    report = dict(files=len(files), indexed=len(indexed), rows=rows, skipped=sorted(files - indexed))
    logs = diagnostics(out)
    report["formatter_diagnostics"] = logs
    if logs:
        print("Warning: RuboCop corrections may be incomplete. See", *logs, file=sys.stderr)
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"{len(indexed)} of {len(files)} files indexed")
    for name, row in rows.items():
        c = row["counts"]
        print(f"{name}: {row['changed_files']} files changed, "
              f"excluded {len(row['excluded_files'])} files ({row['excluded_original_symbols']} symbols), "
              f"{row['denominator']} compared, {c['unchanged']} unchanged ({row['percent']['unchanged']}%), "
              f"{c['signature']} signature, {c['body_only']} body only, "
              f"{c['missing']} missing, {c['added']} added")
    control = rows["control"]
    print(f"Control: hashes changed in {control['edited_with_hash_drift']} "
          f"of {control['edited_indexed']} edited indexed files "
          f"({control['edited_comparable']} comparable)")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("OUT", type=Path)
    try:
        measure(parser.parse_args().OUT.resolve())
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
