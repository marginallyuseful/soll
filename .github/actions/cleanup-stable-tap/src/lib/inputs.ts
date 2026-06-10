import * as core from "@actions/core";
import { z } from "zod";

const intWithDefault = (fallback: number) =>
  z
    .string()
    .transform((v) => (v === "" ? fallback : Number(v)))
    .pipe(z.number().int().min(0));

const InputsSchema = z.object({
  tapRepo: z.string().regex(/^[^/]+\/[^/]+$/, "tap-repo must be 'owner/name'"),
  keep: intWithDefault(2),
  releaseTagPrefix: z.string(),
  dryRun: z
    .enum(["true", "false", ""])
    .default("false")
    .transform((v) => v === "true"),
  concurrency: intWithDefault(5).pipe(z.number().int().positive()),
  token: z.string().min(1),
});

export type Inputs = z.output<typeof InputsSchema>;

export function readInputs(): Inputs {
  const raw = {
    tapRepo: core.getInput("tap-repo", { required: true }),
    keep: core.getInput("keep"),
    releaseTagPrefix: core.getInput("release-tag-prefix"),
    dryRun: core.getInput("dry-run"),
    concurrency: core.getInput("concurrency"),
    token: core.getInput("token", { required: true }),
  };
  return InputsSchema.parse(raw);
}
