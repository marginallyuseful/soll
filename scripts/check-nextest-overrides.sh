#!/usr/bin/env bash
set -euo pipefail
status=0
while read -r filter; do
  package=$(printf '%s\n' "$filter" | sed -n 's/.*package(\([^)]*\)).*/\1/p')
  scope=(--workspace)
  if [ -n "$package" ]; then scope=(-p "$package"); fi
  count=$(cargo nextest list "${scope[@]}" -E "$filter" --message-format oneline | grep -c . || true)
  echo "$filter: $count tests"
  if [ "$count" -ne 1 ]; then
    echo "::error file=.config/nextest.toml::the override filter $filter matches $count tests, expected 1"
    status=1
  fi
done < <(sed -n 's/^filter = "\(.*\)"$/\1/p' .config/nextest.toml)
exit "$status"
