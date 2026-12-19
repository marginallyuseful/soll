#!/usr/bin/env bash
set -u
here="$(cd "$(dirname "$0")" && pwd)"
soll="${SOLL_BIN:?set SOLL_BIN to the soll binary}"
work="${1:-$(mktemp -d)}"
rm -rf "$work"
cp -r "$here/fixtures/barrel" "$work"
cd "$work"
git init -q
printf 'node_modules\n.rattle-store\n' > .gitignore
npm install --no-audit --no-fund --silent
"$soll" diagnose --write > /dev/null
git add -A
git -c user.name=demo -c user.email=demo@example.invalid commit -qm base
echo 'npx vitest run test/a.test.ts' > commands.txt
echo "== baseline run under the tracer"
node "$here/runner.mjs" --root . --store .rattle-store --commands commands.txt | grep -E '"(action|exit)"'
printf 'throw new Error("b.ts top-level failure");\nexport const b = 2;\n' > src/b.ts
echo "== soll affected --changed src/b.ts"
"$soll" affected --changed src/b.ts | node -e 'const r=JSON.parse(require("fs").readFileSync(0));console.log(JSON.stringify(r.data.files.map(f=>f.path)))'
echo "== npx vitest run test/a.test.ts"
npx vitest run test/a.test.ts 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | grep -v '^$' | head -14
echo "== trace rule after the change"
node "$here/runner.mjs" --root . --store .rattle-store --commands commands.txt | grep -E '"(action|exit)"|src/b.ts'
echo "== audit"
node "$here/audit.mjs" --root . --store .rattle-store --soll "$soll" --commands commands.txt
