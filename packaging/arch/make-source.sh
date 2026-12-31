#!/bin/sh
# Make the Arch source archive for stremio-rune's Linux port: this checkout plus the patched
# Rune checkout beside it (../rune, prodBirdy/rune's stremio-win-import branch with
# WindowHandle::set_fullscreen added), arranged as siblings so Cargo.toml's ../rune path
# resolves after extraction. Then build the package with:  makepkg -f
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
base=$(basename "$repo")
if [ ! -d "$repo/../rune/crates/rune" ]; then
  echo "missing ../rune (the patched Rune checkout); see packaging/arch/README.md" >&2
  exit 1
fi
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -1)
out="$here/stremio-rune-$ver-linux.tar.gz"
tar -C "$repo/.." -czf "$out" \
  --exclude="$base/target" --exclude="$base/.git" --exclude="rune/.git" --exclude="rune/target" \
  --exclude="$base/packaging/arch/pkg" --exclude="$base/packaging/arch/src" \
  --exclude="$base/packaging/arch/*-linux.tar.gz" \
  --transform "s|^$base|stremio-rune-$ver|" \
  "$base" rune
echo "$out"
