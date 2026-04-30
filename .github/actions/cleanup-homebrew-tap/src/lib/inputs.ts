import * as core from "@actions/core";
import { z } from "zod";

const intWithDefault = (fallback: number) =>
  z
    .string()
    .transform((v) => (v === "" ? fallback : Number(v)))
    .pipe(z.number().int().positive());

const csvNumbers = z
  .string()
  .transform((v) =>
    v
      .split(",")
      .map((s) => s.trim())
      .filter((s) => s.length > 0),
  )
  .pipe(z.array(z.string().regex(/^\d+$/)))
  .transform((arr) => new Set(arr.map((s) => Number(s))));

const InputsSchema = z.object({
  tapRepo: z.string().regex(/^[^/]+\/[^/]+$/, "tap-repo must be 'owner/name'"),
  owner: z.string().min(1),
  repo: z.string().min(1),
  formulaPrefix: z.string().transform((v) => (v === "" ? "soll-pr-" : v)),
  releaseTagPrefix: z.string().transform((v) => (v === "" ? "pr-" : v)),
  keepRecentCommits: intWithDefault(3),
  prNumbers: csvNumbers,
  dryRun: z
    .enum(["true", "false", ""])
    .default("false")
    .transform((v) => v === "true"),
  concurrency: intWithDefault(5),
  token: z.string().min(1),
});

export type Inputs = z.output<typeof InputsSchema>;

export function readInputs(): Inputs {
  const raw = {
    tapRepo: core.getInput("tap-repo", { required: true }),
    owner: core.getInput("owner", { required: true }),
    repo: core.getInput("repo", { required: true }),
    formulaPrefix: core.getInput("formula-prefix"),
    releaseTagPrefix: core.getInput("release-tag-prefix"),
    keepRecentCommits: core.getInput("keep-recent-commits"),
    prNumbers: core.getInput("pr-numbers"),
    dryRun: core.getInput("dry-run"),
    concurrency: core.getInput("concurrency"),
    token: core.getInput("token", { required: true }),
  };
  return InputsSchema.parse(raw);
}
