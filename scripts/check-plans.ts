#!/usr/bin/env bun
/**
 * check-plans.ts — validate every plan under docs/plans/{todo,done}
 * against docs/plans/tasks.schema.json.
 *
 * Why this check exists
 * ─────────────────────
 * The plan/task lifecycle (cargo xtask plan, scripts/plan-status.ts,
 * /dispatch-review, /plan-from) all depend on a stable plan shape.
 * Historically plans drifted: 2 stubs in legacy formats, 3 done plans
 * with too-strict array constraints. Those silently broke `cargo xtask
 * plan list` and made plan-status.ts skip plans rather than show them.
 *
 * After this check is in CI, any new plan that doesn't match the schema
 * fails the PR — preventing silent drift.
 *
 * What it does
 * ────────────
 * - Loads docs/plans/tasks.schema.json (JSON Schema 2020-12).
 * - Validates every *.json file under docs/plans/{todo,done}.
 * - On failure: prints the file path and the AJV error path + message.
 * - Exit 0 if all valid, 1 otherwise.
 *
 * Usage
 * ─────
 *   bun scripts/check-plans.ts            # check
 *   bun scripts/check-plans.ts --json     # machine-readable
 */

import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import Ajv2020 from "ajv/dist/2020";
import addFormats from "ajv-formats";

interface Result {
  ok: boolean;
  validCount: number;
  invalid: Array<{ path: string; errors: Array<{ where: string; message: string }> }>;
}

const PLANS_ROOT = "docs/plans";
const SCHEMA_PATH = "docs/plans/tasks.schema.json";

function loadSchema(): unknown {
  if (!existsSync(SCHEMA_PATH)) {
    console.error(`schema not found: ${SCHEMA_PATH}`);
    process.exit(2);
  }
  return JSON.parse(readFileSync(SCHEMA_PATH, "utf8"));
}

function* iterPlanFiles(): Generator<string> {
  for (const sub of ["todo", "done"]) {
    const dir = join(PLANS_ROOT, sub);
    if (!existsSync(dir)) continue;
    for (const name of readdirSync(dir)) {
      if (!name.endsWith(".json")) continue;
      const full = join(dir, name);
      if (!statSync(full).isFile()) continue;
      yield full;
    }
  }
}

function validateAll(): Result {
  const schema = loadSchema();
  const ajv = new Ajv2020({ strict: false, allErrors: true });
  addFormats(ajv);
  const validate = ajv.compile(schema);

  let validCount = 0;
  const invalid: Result["invalid"] = [];
  for (const file of iterPlanFiles()) {
    let data: unknown;
    try {
      data = JSON.parse(readFileSync(file, "utf8"));
    } catch (e) {
      invalid.push({
        path: file,
        errors: [{ where: "(parse)", message: (e as Error).message }],
      });
      continue;
    }
    if (validate(data)) {
      validCount++;
    } else {
      const errors = (validate.errors ?? []).slice(0, 5).map((e) => ({
        where: e.instancePath || "(root)",
        message:
          typeof e.message === "string"
            ? `${e.message}${e.params ? ` ${JSON.stringify(e.params)}` : ""}`
            : "(unknown error)",
      }));
      invalid.push({ path: file, errors });
    }
  }
  return { ok: invalid.length === 0, validCount, invalid };
}

function reportText(r: Result): void {
  if (r.ok) {
    console.log(`OK: ${r.validCount} plan(s) valid`);
    return;
  }
  console.error(`FAIL: ${r.invalid.length} plan(s) invalid (${r.validCount} valid)`);
  console.error("");
  for (const entry of r.invalid) {
    console.error(`  ${entry.path}`);
    for (const e of entry.errors) {
      console.error(`    ${e.where}: ${e.message}`);
    }
  }
  console.error("");
  console.error(`Schema: ${SCHEMA_PATH}`);
  console.error("Fix the plan to match the schema, or update the schema if it overspecifies.");
}

function main(): void {
  const json = process.argv.includes("--json");
  const r = validateAll();
  if (json) console.log(JSON.stringify(r, null, 2));
  else reportText(r);
  process.exit(r.ok ? 0 : 1);
}

main();
