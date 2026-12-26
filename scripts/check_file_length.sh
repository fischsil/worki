#!/bin/sh
# Fails when a Rust source file has more than 500 lines of code. Blank lines, comment lines and the
# trailing `#[cfg(test)] mod …` are not counted; test files are skipped.
# The TypeScript side of the same rule is `max-lines` in .oxlintrc.json.
set -eu
cd "$(dirname "$0")/.."

max=500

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
for file in $(git ls-files '*.rs'); do
  case "$file" in */tests/* | */tests.rs) continue ;; esac
  lines=$(count "$file")
  if [ "$lines" -gt "$max" ]; then
    echo "$file: $lines lines of code, limit $max. Split the file."
    status=1
  fi
done
exit $status
