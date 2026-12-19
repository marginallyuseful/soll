#!/usr/bin/env bash
set -eu
soll="${SOLL_BIN:?set SOLL_BIN to the soll binary}"
work="${1:-$(mktemp -d)}"
rm -rf "$work"
mkdir -p "$work/packages/lib/src"
cd "$work"
printf '{"name":"root","private":true,"workspaces":["packages/*"]}\n' > package.json
printf '{"name":"@demo/lib","exports":{"./helper":"./src/helper.ts"}}\n' > packages/lib/package.json
printf 'export const helper = 1;\n' > packages/lib/src/helper.ts
printf 'import { helper } from "@demo/lib/helper";\nimport { test, expect } from "vitest";\ntest("helper", () => expect(helper).toBe(1));\n' > packages/lib/src/helper.test.ts
loop_config() {
  cat > vitest.config.ts <<'EOT'
import { existsSync, readdirSync } from "node:fs";
import path, { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

const aliases: Record<string, string> = {};
const root = path.dirname(fileURLToPath(import.meta.url));
const packagesDir = path.resolve(root, "packages");

for (const pkg of readdirSync(packagesDir).filter((it) => existsSync(join(packagesDir, it, "package.json")))) {
  aliases[`@demo/${pkg}/helper`] = join(packagesDir, pkg, "src", "helper");
}

export default defineConfig({
  resolve: { alias: aliases },
});
EOT
}
literal_config() {
  cat > vitest.config.ts <<'EOT'
import { defineConfig } from "vitest/config";

export default defineConfig({
  resolve: { alias: { "@demo/lib/helper": "packages/lib/src/helper" } },
});
EOT
}
report() {
  "$soll" inspect packages/lib/src/helper.test.ts | node -e '
    const d = JSON.parse(require("fs").readFileSync(0)).data;
    for (const e of d.edges) console.log(JSON.stringify({ from: e.from, to: e.to, kind: e.kind, symbols: e.symbols, rawSpecifier: e.rawSpecifier }));
    const cfg = d.nodes.find((n) => n.path === "vitest.config.ts");
    const v = cfg && cfg.annotations.vitest_config;
    console.log("vitest_config:", JSON.stringify(v ? { resolveAliases: v.resolveAliases, testAliases: v.testAliases, skipped: v.skipped } : null));
    console.log("nodes:", d.nodes.map((n) => n.path).join(", "));
  '
  echo "affected --changed packages/lib/src/helper.ts:"
  "$soll" affected --changed packages/lib/src/helper.ts | node -e '
    const r = JSON.parse(require("fs").readFileSync(0));
    console.log(JSON.stringify(r.data.files.map((f) => f.path)));
  '
}
git init -q
git config user.name demo
git config user.email demo@example.invalid
loop_config
git add -A
git commit -qm loop
echo "== alias map built in a loop"
report
literal_config
git add -A
git commit -qm literal
echo "== alias map as an object literal, soll cache from the loop run kept"
report
rm -rf .git/soll
echo "== alias map as an object literal, soll cache removed"
report
