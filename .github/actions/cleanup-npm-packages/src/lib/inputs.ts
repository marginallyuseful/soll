import * as core from "@actions/core";
import { z } from "zod";

/**
 * Schema for the action's inputs. Each field is read from the
 * `INPUT_<NAME>` env var that GitHub Actions populates for each
 * `with:` key, with the same defaults the action.yml advertises.
 *
 * Validating in one go (vs ad-hoc parsing per call site) means a
 * misconfigured workflow fails with a single grouped error message
 * before we touch the API.
 */
/**
 * `core.getInput()` returns `""` for an unset input, never undefined,
 * so a zod `.default(...)` clause won't fire on its own. This helper
 * substitutes the default before coercion.
 */
const intWithDefault = (fallback: number) =>
  z
    .string()
    .transform((v) => (v === "" ? fallback : Number(v)))
    .pipe(z.number().int().positive());

const InputsSchema = z.object({
  dryRun: z
    .enum(["true", "false", ""])
    .default("false")
    .transform((v) => v === "true"),
  owner: z.string().min(1),
  repo: z.string().min(1),
  packagePrefix: z.string().default(""),
  keepRecentCommits: intWithDefault(3),
  concurrency: intWithDefault(5),
  token: z.string().min(1),
});

export type Inputs = z.output<typeof InputsSchema>;

/**
 * Read every action input through `@actions/core` and validate them
 * with zod. `getInput` already returns "" for an unset input, so the
 * schema's `.default(...)` clauses kick in there rather than failing.
 */
export function readInputs(): Inputs {
  const raw = {
    dryRun: core.getInput("dry-run"),
    owner: core.getInput("owner", { required: true }),
    repo: core.getInput("repo", { required: true }),
    packagePrefix: core.getInput("package-prefix"),
    keepRecentCommits: core.getInput("keep-recent-commits"),
    concurrency: core.getInput("concurrency"),
    token: core.getInput("token", { required: true }),
  };
  return InputsSchema.parse(raw);
}
