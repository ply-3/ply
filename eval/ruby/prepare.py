#!/usr/bin/env python3
"""Prepare the Ruby stability corpus: python3 eval/ruby/prepare.py OUT

Copies the .rb files of Ruby 3.4.7's standard library and the Rails 7.2.3 gems
to OUT/original, runs RuboCop 1.82.1 -a on copies in OUT/formatting,
OUT/different and OUT/default, and writes OUT/control, where each file's first
" == " becomes " != ". Configs and logs go to OUT/scratch.
See "Measured stability" in docs/specs/v0.2.x-languages.md.
"""
import json
import os
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

RUBY, RAILS, RUBOCOP = "3.4.7", "7.2.3", "1.82.1"
GEMS = ("actioncable actionmailbox actionmailer actionpack actiontext actionview"
        " activejob activemodel activerecord activestorage activesupport railties").split()
EXPECTED = {"stdlib": 981, "rails": 1447}
FORMAT_COPS = ["Lint/SymbolConversion"] + ["Style/" + c for c in (
    "StringLiterals HashSyntax TrailingCommaInArguments TrailingCommaInArrayLiteral"
    " TrailingCommaInHashLiteral WordArray SymbolArray NumericLiterals"
    " NumericLiteralPrefix ParenthesesAroundCondition RedundantParentheses"
    " DefWithParentheses MethodDefParentheses MethodCallWithoutArgsParentheses"
    " Semicolon IfUnlessModifier WhileUntilModifier WhileUntilDo MultilineIfThen"
    " BlockDelimiters RedundantPercentQ PercentLiteralDelimiters QuotedSymbols").split()]
DIFFERENT = {
    "Layout/IndentationWidth": {"Width": 4},
    "Layout/LineLength": {"Max": 60},
    "Style/StringLiterals": {"EnforcedStyle": "double_quotes"},
    "Style/HashSyntax": {"EnforcedStyle": "hash_rockets"},
    **{"Style/TrailingCommaIn" + k: {"EnforcedStyleForMultiline": "comma"}
       for k in ("Arguments", "ArrayLiteral", "HashLiteral")},
    "Style/WordArray": {"EnforcedStyle": "brackets"},
    "Style/SymbolArray": {"EnforcedStyle": "brackets"},
    "Style/BlockDelimiters": {"EnforcedStyle": "always_braces"},
    "Style/MethodDefParentheses": {"EnforcedStyle": "require_no_parentheses"},
}
# No ambient Bundler, load path or RuboCop options.
ENV = {k: v for k, v in os.environ.items()
       if not k.startswith("BUNDLE_") and k not in ("RUBYOPT", "RUBYLIB", "RUBOCOP_OPTS")}


def die(msg):
    sys.exit(f"prepare.py: {msg}")


def configs():
    # RuboCop 1.82.1 crashes on stdlib/rdoc/comment.rb with Prism.
    base = {"ParserEngine": "parser_whitequark",
            "TargetRubyVersion": 3.4, "NewCops": "disable",
            "SuggestExtensions": False, "UseCache": False}
    fmt = {"AllCops": {**base, "DisabledByDefault": True}, "Layout": {"Enabled": True},
           **{c: {"Enabled": True} for c in FORMAT_COPS}}
    diff = {k: dict(v) for k, v in fmt.items()}
    for cop, settings in DIFFERENT.items():
        diff.setdefault(cop, {"Enabled": True}).update(settings)
    return {"formatting": fmt, "different": diff, "default": {"AllCops": base}}


def rb_files(root):
    for d, dirs, files in os.walk(root):
        dirs.sort()
        for f in sorted(files):
            p = Path(d, f)
            if f.endswith(".rb") and p.is_file():
                yield p


def main():
    if len(sys.argv) != 2:
        die("usage: python3 eval/ruby/prepare.py OUT")
    out = Path(sys.argv[1]).resolve()
    ruby = shutil.which("ruby", path=ENV.get("PATH"))
    if not ruby:
        die("ruby is not on PATH")
    try:
        out.mkdir(parents=True)
    except FileExistsError:
        die(f"{out} exists; give a new directory")
    scratch = out / "scratch"
    scratch.mkdir()

    def sh(args, **kw):
        return subprocess.run(args, cwd=scratch, env=ENV, text=True, **kw)

    probe = sh([ruby, "-e", 'puts RUBY_VERSION, RbConfig::CONFIG["rubylibdir"]; ARGV.each { |g| '
                f'puts Gem::Specification.find_by_name(g, "= {RAILS}").gem_dir }}', "--", *GEMS],
               stdout=subprocess.PIPE)
    lines = probe.stdout.splitlines()
    if probe.returncode or len(lines) != 2 + len(GEMS):
        die(f"{ruby} lacks the Rails {RAILS} gems")
    if lines[0] != RUBY:
        die(f"{ruby} is Ruby {lines[0]}, not {RUBY}")
    rubocop = [ruby, "-e", f'load Gem.bin_path("rubocop", "rubocop", "{RUBOCOP}")', "--"]
    version = sh(rubocop + ["--version"], stdout=subprocess.PIPE)
    if version.returncode or version.stdout.strip() != RUBOCOP:
        die(f"RuboCop {RUBOCOP} is not installed for {ruby}")

    roots = {"stdlib": [(Path(lines[1]), "stdlib")],
             "rails": [(Path(p), "rails/" + g) for g, p in zip(GEMS, lines[2:])]}
    sources = {}
    for group, pairs in roots.items():
        found = {f"{prefix}/{f.relative_to(root).as_posix()}": f
                 for root, prefix in pairs for f in rb_files(root)}
        if len(found) != EXPECTED[group]:
            die(f"{group} has {len(found)} .rb files, not {EXPECTED[group]}")
        sources.update(found)

    cmds = {}
    for v, cfg in configs().items():
        path = scratch / f"{v}.yml"
        path.write_text(json.dumps(cfg, indent=1) + "\n")
        cmds[v] = rubocop + ["--config", str(path), "--cache", "false", "--no-server",
                             "--no-parallel"]
        # Bad cops, settings or options fail here, before copying.
        check = sh(cmds[v] + ["--stdin", "check.rb"], input="x = 1\n", capture_output=True)
        if check.returncode not in (0, 1) or check.stderr.strip():
            die(f"RuboCop rejected {path} (exit {check.returncode}):\n{check.stderr}")

    # measure.py needs all five trees. Publish control only after every run succeeds.
    pending = scratch / "control"
    variants = [out / "original", *(out / v for v in cmds), pending]
    edited = 0
    for rel, src in sources.items():
        data = src.read_bytes()
        control = data.replace(b" == ", b" != ", 1)
        edited += control != data
        for root in variants:
            dst = root / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            dst.write_bytes(control if root == pending else data)
    print(f"copied {len(sources)} .rb files to each of {len(variants)} directories")
    print(f"control: edited {edited} files")

    def correct(v):
        # Keep the argument list short enough for a single invocation per variant.
        files = sorted(os.path.relpath(out / v / rel, scratch) for rel in sources)
        diagnostics = scratch / f"{v}.stderr"
        with open(scratch / f"{v}.log", "w") as log, diagnostics.open("w") as err:
            p = sh(cmds[v] + ["-a", "--format", "offenses", *files], stdout=log, stderr=err)
        # An autocorrection cycle can still return 1, the usual code for offenses.
        if diagnostics.stat().st_size:
            print(f"Warning: RuboCop wrote to stderr for {v} (exit {p.returncode}). "
                  f"Check {diagnostics} before interpreting stability.", file=sys.stderr)
        if p.returncode not in (0, 1):
            die(f"RuboCop exited {p.returncode} on {v}")
        changed = sum((out / v / r).read_bytes() != (out / "original" / r).read_bytes()
                      for r in sources)
        return f"{v}: RuboCop changed {changed} of {len(sources)} files"

    with ThreadPoolExecutor(max_workers=3) as pool:
        for summary in pool.map(correct, cmds):
            print(summary)
    pending.rename(out / "control")


if __name__ == "__main__":
    main()
