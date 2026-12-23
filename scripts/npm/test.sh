#!/usr/bin/env bash
# Exercise npm's actual shim and the CLI from a checkout with spaces. A
# working global installation on a developer's machine must not mask a bug.
set -euo pipefail
archive=$1
version=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export npm_config_cache="$work/cache"
export npm_config_offline=true
export npm_config_ignore_scripts=true
export npm_config_audit=false
export npm_config_fund=false
# Try the exact tarball before the global installation can provide a shim.
[[ "$(npx --yes --package="$archive" ply --version)" == "ply $version" ]]
npm install --global --prefix "$work/prefix" "$archive"
case "$(node -p process.platform)" in
  win32) ply="$work/prefix/ply.cmd" ;;
  *) ply="$work/prefix/bin/ply" ;;
esac
[[ "$("$ply" --version)" == "ply $version" ]]
repo="$work/first checkout"
mkdir -p "$repo/docs"
printf '# Session tokens\r\n\r\nRenew the session token.\r\n' > "$repo/docs/login.md"
(
  cd "$repo"
  "$ply" > "$work/overview"
  grep -F '1 searchable' "$work/overview"
  "$ply" graph > "$work/graph"
  grep -F 'docs/login ' "$work/graph"
  "$ply" search "Session tokens" > "$work/search"
  grep -F 'docs/login.md' "$work/search"
  [[ ! -e ply.toml && ! -e .ply ]]
  if "$ply" --invalid-flag; then
    echo "npm launcher swallowed a CLI error" >&2
    exit 1
  else
    [[ $? == 2 ]]
  fi
)
bash scripts/action/check-release-binary.sh "$ply" "v$version"
