#!/usr/bin/env bash
# Verifies that relative Markdown links point at existing files. Anchors are not checked.
set -euo pipefail
cd "$(dirname "$0")/.."
fail=0
while IFS= read -r -d '' f; do
  dir=$(dirname "$f")
  while IFS= read -r link; do
    target="${link%%#*}"
    [ -z "$target" ] && continue
    case "$target" in http://*|https://*|mailto:*) continue ;; esac
    if [ ! -e "$dir/$target" ]; then
      echo "BROKEN: $f -> $link"
      fail=1
    fi
  done < <(grep -oE '\]\([^)]+\)' "$f" | sed -E 's/^\]\(//; s/\)$//' | grep -v '^<' || true)
done < <(find . -name '*.md' -not -path './target/*' -not -path './.git/*' -print0)
[ "$fail" -eq 0 ] && echo "doc links ok"
exit "$fail"
