#!/usr/bin/env bash
set -u
here="$(cd "$(dirname "$0")" && pwd)"
soll="${SOLL_BIN:?set SOLL_BIN to the soll binary}"
work="${1:-$(mktemp -d)}"
rm -rf "$work"
cp -r "$here/fixtures/variants" "$work"
cd "$work"
git init -q
printf 'node_modules\n' > .gitignore
npm install --no-audit --no-fund --silent
"$soll" diagnose --write > /dev/null
git add -A
git -c user.name=demo -c user.email=demo@example.invalid commit -qm base
check() {
  local name="$1" test="$2" file="$3"
  git checkout -q -- .
  printf 'throw new Error("%s top-level failure");\n%s\n' "$file" "$(cat "$file")" > "$file"
  local sel
  sel="$("$soll" affected --changed "$file" | node -e 'const r=JSON.parse(require("fs").readFileSync(0));console.log(r.data.files.map(f=>f.path).filter(p=>p.startsWith("test/")).join(",")||"(none)")')"
  npx vitest run "$test" > vitest-out.txt 2>&1
  local code=$?
  echo "== $name: change $file"
  echo "soll affected selects tests: $sel"
  echo "vitest run $test exit: $code"
  sed 's/\x1b\[[0-9;]*m//g' vitest-out.txt | grep -m1 'Error:'
  git checkout -q -- .
}
check "import { a as renamed } from a barrel" test/alias.test.ts src/b.ts
check "barrel re-exporting from a file deeper in the graph" test/deep.test.ts src/deep/y.ts
check "file with local code and one re-export" test/mixed.test.ts src/z.ts
