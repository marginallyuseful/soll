import { Octokit } from "@octokit/rest";
import { retry } from "@octokit/plugin-retry";
import { throttling } from "@octokit/plugin-throttling";

export const ResilientOctokit = Octokit.plugin(retry, throttling);
export type Client = InstanceType<typeof ResilientOctokit>;

/** Recognise GitHub API 404 regardless of which method threw. */
export function isNotFound(error: unknown): boolean {
  if (typeof error !== "object" || error === null) return false;
  const status = "status" in error ? (error as { status?: unknown }).status : null;
  return status === 404;
}
