import { Octokit } from "@octokit/rest";
import { retry } from "@octokit/plugin-retry";
import { throttling } from "@octokit/plugin-throttling";

/**
 * Octokit composed with retry + throttling plugins. The retry plugin
 * handles 5xx and network errors with exponential backoff; the
 * throttling plugin honours the GitHub API's primary and secondary
 * rate limits via the `onRateLimit` / `onSecondaryRateLimit` callbacks
 * configured by the caller.
 */
export const ResilientOctokit = Octokit.plugin(retry, throttling);

export type Client = InstanceType<typeof ResilientOctokit>;

/**
 * Recognise the GitHub API's "not found" response regardless of which
 * method threw. Octokit raises an Error with a numeric `status` field;
 * use a runtime `'status' in error` guard so a future change to the
 * error shape doesn't silently break this branch.
 */
export function isNotFound(error: unknown): boolean {
  if (typeof error !== "object" || error === null) return false;
  const status = "status" in error ? (error as { status?: unknown }).status : null;
  return status === 404;
}
