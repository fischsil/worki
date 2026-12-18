#!/usr/bin/env bash
# Fails when a Rust source file has more than 500 lines of code. Blank lines, comment lines and the
# trailing `#[cfg(test)] mod …` are not counted; test files are skipped. Files in
# scripts/file_length_baseline.txt may keep their listed count until they are split.
# The TypeScript side of the same rule is `max-lines` in .oxlintrc.json.
set -euo pipefail
cd "$(dirname "$0")/.."

max=500
baseline=scripts/file_length_baseline.txt

count() {
  awk '
    /^#\[cfg\(test\)\]/ { getline next_line; if (next_line ~ /^(pub(\([a-z]+\))? )?mod /) exit; $0 = next_line }
    /^[[:space:]]*$/ { next }
    /^[[:space:]]*\/\// { next }
    { n++ }
    END { print n + 0 }
  ' "$1"
}

status=0
while IFS= read -r file; do
  case "$file" in */tests/* | */tests.rs) continue ;; esac
  lines=$(count "$file")
  limit=$(awk -v f="$file" '$2 == f { print $1 }' "$baseline")
  limit=${limit:-$max}
  if [ "$lines" -gt "$limit" ]; then
    echo "$file: $lines lines of code, limit $limit. Split the file."
    status=1
  elif [ "$limit" -gt "$max" ] && [ "$lines" -lt "$limit" ]; then
    echo "$file: $lines lines of code. Lower its entry in $baseline to $lines (remove it at $max or fewer)."
    status=1
  fi
done < <(git ls-files '*.rs')
exit $status
