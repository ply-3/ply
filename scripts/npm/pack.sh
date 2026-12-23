#!/bin/sh
# Assemble one offline npm package from the release archives on Linux.
# Usage: scripts/npm/pack.sh <directory holding archives and checksums>
set -eu
dist=$(cd "$1" && pwd)
cd "$(dirname "$0")/../.."
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\(.*\)"$/\1/p' Cargo.toml)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp LICENSE NOTICE scripts/npm/README.md scripts/npm/ply.cjs "$work/"
cd "$work"
chmod 755 ply.cjs
cat > package.json <<JSON
{
  "name": "ply3-cli",
  "version": "$version",
  "description": "Find Markdown linked to code and check for drift in a Git repository.",
  "license": "Apache-2.0",
  "repository": "github:ply-3/ply",
  "homepage": "https://ply3.dev/",
  "bin": { "ply": "ply.cjs" },
  "files": ["ply.cjs", "native", "NOTICE"],
  "engines": { "node": ">=18" },
  "os": ["darwin", "linux", "win32"],
  "cpu": ["arm64", "x64"]
}
JSON

unpack() {
  dir="native/$1"
  archive="ply-$2"
  mkdir -p "$dir"
  (cd "$dist" && shasum -a 256 -c "$archive.sha256")
  case "$archive" in
    *.zip) unzip -p "$dist/$archive" ply.exe > "$dir/ply.exe" ;;
    *) tar -xOzf "$dist/$archive" ply > "$dir/ply"
       chmod 755 "$dir/ply" ;;
  esac
}

unpack darwin-arm64 aarch64-apple-darwin.tar.gz
unpack darwin-x64 x86_64-apple-darwin.tar.gz
unpack linux-arm64 aarch64-unknown-linux-musl.tar.gz
unpack linux-x64 x86_64-unknown-linux-musl.tar.gz
unpack win32-x64 x86_64-pc-windows-msvc.zip

npm pack --ignore-scripts --pack-destination "$dist"
cd "$dist"
archive="ply3-cli-$version.tgz"
shasum -a 256 "$archive" > "$archive.sha256"
