#!/usr/bin/env bash
# Prepares a release's version bump (RELEASING.md): sets [workspace.package] version in Cargo.toml,
# updates the workspace crates in Cargo.lock, and prints the merge commits since the last release
# tag as material for the "Since X.Y.Z" list in the commit message.
#
#   .github/scripts/release-bump.sh 1.0.9
#
# It does not commit, tag or push. Merging the bump into main tags and releases it
# (.github/workflows/tag-release.yml).
set -euo pipefail

new="${1:-}"
if ! printf '%s' "$new" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'; then
  echo "usage: $0 X.Y.Z" >&2
  exit 2
fi
cd "$(git rev-parse --show-toplevel)"

old="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)"
if [ -z "$old" ]; then
  echo "no [workspace.package] version in Cargo.toml" >&2
  exit 1
fi
if [ "$old" = "$new" ]; then
  echo "Cargo.toml already says $new" >&2
  exit 1
fi
git fetch --quiet --tags origin 2> /dev/null || echo "warning: could not fetch tags; using local tags" >&2
if git rev-parse -q --verify "refs/tags/v$new" > /dev/null; then
  echo "tag v$new already exists" >&2
  exit 1
fi

# only the version line inside [workspace.package]
sed -i.bak "/^\[workspace.package\]/,/^\[/s/^version = \"$old\"$/version = \"$new\"/" Cargo.toml
rm -f Cargo.toml.bak
cargo update --workspace --quiet

got="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)"
if [ "$got" != "$new" ]; then
  echo "Cargo.toml says '$got' after the edit, not $new" >&2
  exit 1
fi

echo "Cargo.toml and Cargo.lock: $old -> $new"
git --no-pager diff --stat -- Cargo.toml Cargo.lock
prev="v$old"
if git rev-parse -q --verify "refs/tags/$prev" > /dev/null; then
  echo
  echo "Merged since $prev (for the commit message's \"Since $old:\" list):"
  git --no-pager log --merges --first-parent --format='  %s%n    %b' "$prev..HEAD" | sed '/^    $/d'
  echo
  echo "Other commits on main since $prev:"
  git --no-pager log --no-merges --first-parent --format='  %h %s' "$prev..HEAD"
fi
