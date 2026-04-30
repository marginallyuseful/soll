/**
 * soll-tools — exposes soll and `cargo xtask verify` as first-class pi tools.
 *
 * Why: agents that shell out via `bash` then parse JSON pay context for the
 * raw envelope and the surrounding shell ceremony. First-class tools let the
 * LLM call typed parameters and receive structured `details` it can branch
 * on directly. Subagents launched with `--tools soll_inspect,soll_affected`
 * get a tightly scoped tool set with no shell needed.
 *
 * Tools registered:
 *   soll_inspect(path)            → forward graph rooted at `path`.
 *   soll_affected(base|changed)   → blast radius (changed + transitively
 *                                   affected files, categorized).
 *   soll_verify(scope)            → cargo xtask verify --json wrapper that
 *                                   returns the parsed envelope.
 *
 * Each tool runs the existing soll/xtask CLI under the hood so behavior
 * stays in lockstep with `cargo xtask verify` and `bun scripts/affected.ts`.
 * No reimplementation of soll's logic.
 */

import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import type { ExtensionAPI } from "@mariozechner/pi-coding-agent";
import { Type } from "typebox";

// ── Shared exec helper ────────────────────────────────────────────────

interface ExecResult {
  ok: boolean;
  stdout: string;
  stderr: string;
  exitCode: number | null;
}

/**
 * Spawn a process with cwd from the extension context, capture stdout
 * and stderr, respect the agent's abort signal. Never throws — returns
 * a structured result so each tool can render its own error message.
 */
function exec(
  command: string,
  args: string[],
  cwd: string,
  signal: AbortSignal | undefined,
): Promise<ExecResult> {
  return new Promise((resolve) => {
    let proc: ReturnType<typeof spawn>;
    try {
      proc = spawn(command, args, {
        cwd,
        stdio: ["ignore", "pipe", "pipe"],
        signal,
      });
    } catch (e) {
      resolve({
        ok: false,
        stdout: "",
        stderr: `failed to spawn: ${(e as Error).message}`,
        exitCode: null,
      });
      return;
    }
    let stdout = "";
    let stderr = "";
    proc.stdout?.on("data", (d) => {
      stdout += d.toString();
    });
    proc.stderr?.on("data", (d) => {
      stderr += d.toString();
    });
    proc.on("error", (e) =>
      resolve({ ok: false, stdout, stderr: stderr || e.message, exitCode: null }),
    );
    proc.on("close", (code) =>
      resolve({
        ok: code === 0,
        stdout,
        stderr,
        exitCode: code,
      }),
    );
  });
}

// ── Categorization (kept in sync with scripts/affected.ts) ────────────

const TEST_PATTERN = /(?:^|\/)(?:tests?|specs?|e2e|__tests__)(?:\/|$)|\.(?:test|spec)\.[^/]+$/i;
const CONFIG_EXTS = /\.(?:toml|json|yaml|yml|lock)$/i;
const CONFIG_NAMES =
  /^(?:Cargo\.toml|package\.json|tsconfig.*\.json|soll\.toml|bun\.lock|Cargo\.lock)$/;
const DOC_EXTS = /\.(?:md|mdx)$/i;

type Category = "test" | "source" | "config" | "doc" | "other";

function categorize(path: string): Category {
  const basename = path.split("/").pop() ?? "";
  if (TEST_PATTERN.test(path)) return "test";
  if (DOC_EXTS.test(path)) return "doc";
  if (CONFIG_NAMES.test(basename) || CONFIG_EXTS.test(path)) return "config";
  if (/\.(?:rs|ts|tsx|mts|cts|js|jsx|mjs|cjs|kt|kts|php)$/i.test(path)) return "source";
  return "other";
}

// ── Entry point ───────────────────────────────────────────────────────

export default function (pi: ExtensionAPI) {
  registerInspect(pi);
  registerAffected(pi);
  registerVerify(pi);
}

// ── soll_inspect ──────────────────────────────────────────────────────

interface InspectInput {
  path: string;
}

interface InspectEdge {
  from: string;
  to: string;
  kind: string;
  isTypeOnly: boolean;
}

interface InspectResult {
  root: string;
  nodeCount: number;
  edgeCount: number;
  /** Direct outgoing edges (file → its imports). */
  directImports: string[];
  /** Direct incoming edges (file → its importers). */
  directImporters: string[];
}

function registerInspect(pi: ExtensionAPI): void {
  pi.registerTool({
    name: "soll_inspect",
    label: "soll inspect",
    description:
      "Inspect a file's import graph: returns the resolved forward graph rooted at <path>, plus the file's direct imports and direct importers (1-hop). Use for questions like 'what does X import?' and 'who imports X?'.",
    promptSnippet:
      "Inspect a file's import graph (direct imports + direct importers, plus reachable node/edge counts).",
    promptGuidelines: [
      "Use soll_inspect when asked which files a specific file imports or is imported by, or to assess the size of a file's reachable dependency subgraph. Prefer it over grep for any structural import question.",
    ],
    parameters: Type.Object({
      path: Type.String({
        description:
          "Git-root-relative path to the file to inspect, e.g. 'crates/cli/src/main.rs'.",
      }),
    }),
    async execute(_id, params, signal, _onUpdate, ctx) {
      const input = params as InspectInput;
      if (!existsSync(`${ctx.cwd}/${input.path}`)) {
        return {
          content: [{ type: "text", text: `file not found: ${input.path}` }],
          details: { error: "file_not_found", path: input.path },
          isError: true,
        };
      }
      const result = await exec(
        "cargo",
        ["run", "--quiet", "--bin", "soll", "--", "inspect", input.path],
        ctx.cwd,
        signal,
      );
      if (!result.ok) {
        return {
          content: [
            {
              type: "text",
              text: `soll inspect failed (exit ${result.exitCode}):\n${result.stderr.slice(-2000)}`,
            },
          ],
          details: { error: "soll_failed", exitCode: result.exitCode },
          isError: true,
        };
      }
      let envelope: {
        ok: boolean;
        data: {
          root: string;
          nodes: Array<{ path: string }>;
          edges: InspectEdge[];
          nodeCount: number;
          edgeCount: number;
        };
      };
      try {
        envelope = JSON.parse(result.stdout);
      } catch (e) {
        return {
          content: [
            {
              type: "text",
              text: `soll inspect produced invalid JSON: ${(e as Error).message}`,
            },
          ],
          details: { error: "invalid_json" },
          isError: true,
        };
      }

      const root = envelope.data.root;
      const directImports = uniqueSorted(
        envelope.data.edges.filter((e) => e.from === root).map((e) => e.to),
      );
      const directImporters = uniqueSorted(
        envelope.data.edges.filter((e) => e.to === root).map((e) => e.from),
      );

      const summary: InspectResult = {
        root,
        nodeCount: envelope.data.nodeCount,
        edgeCount: envelope.data.edgeCount,
        directImports,
        directImporters,
      };

      const text = [
        `${root}`,
        `  reachable: ${summary.nodeCount} nodes, ${summary.edgeCount} edges`,
        `  imports (${directImports.length}):`,
        ...directImports.slice(0, 20).map((p) => `    ← ${p}`),
        ...(directImports.length > 20 ? [`    …and ${directImports.length - 20} more`] : []),
        `  imported by (${directImporters.length}):`,
        ...directImporters.slice(0, 20).map((p) => `    → ${p}`),
        ...(directImporters.length > 20 ? [`    …and ${directImporters.length - 20} more`] : []),
      ].join("\n");

      return {
        content: [{ type: "text", text }],
        details: summary,
      };
    },
  });
}

function uniqueSorted(xs: string[]): string[] {
  return Array.from(new Set(xs)).sort();
}

// ── soll_affected ─────────────────────────────────────────────────────

interface AffectedInput {
  base?: string;
  changed?: string[];
}

interface AffectedResult {
  changedCount: number;
  affectedCount: number;
  packages: string[];
  buckets: Record<Category, string[]>;
  verifyCommand: string;
}

function registerAffected(pi: ExtensionAPI): void {
  pi.registerTool({
    name: "soll_affected",
    label: "soll affected",
    description:
      "Compute the blast radius of a change. Pass `base` (a git ref like 'main') OR `changed` (explicit file list). Returns categorized affected files (tests/sources/configs/docs/other) and the suggested scoped verify command.",
    promptSnippet:
      "Compute blast radius (changed + transitively affected files, categorized) for a base ref or explicit file list.",
    promptGuidelines: [
      "Use soll_affected before running tests or verify, to scope the run to only what's needed. Pass `base` for branch-vs-base comparisons; pass `changed` when you have an explicit file list.",
    ],
    parameters: Type.Object({
      base: Type.Optional(
        Type.String({
          description: "Git ref to diff against (e.g. 'main'). Mutually exclusive with `changed`.",
        }),
      ),
      changed: Type.Optional(
        Type.Array(Type.String(), {
          description: "Explicit list of changed file paths (git-root-relative). Overrides `base`.",
        }),
      ),
    }),
    async execute(_id, params, signal, _onUpdate, ctx) {
      const input = params as AffectedInput;
      const args = ["run", "--quiet", "--bin", "soll", "--", "affected"];
      if (input.changed && input.changed.length > 0) {
        args.push("--changed", ...input.changed);
      } else {
        args.push("--base", input.base ?? "main");
      }
      const result = await exec("cargo", args, ctx.cwd, signal);
      if (!result.ok) {
        return {
          content: [
            {
              type: "text",
              text: `soll affected failed (exit ${result.exitCode}):\n${result.stderr.slice(-2000)}`,
            },
          ],
          details: { error: "soll_failed", exitCode: result.exitCode },
          isError: true,
        };
      }
      let envelope: {
        ok: boolean;
        data: {
          files: Array<{ path: string }>;
          changedFiles: Array<{ path: string }>;
          changedPackages: string[];
        };
      };
      try {
        envelope = JSON.parse(result.stdout);
      } catch (e) {
        return {
          content: [
            {
              type: "text",
              text: `soll affected produced invalid JSON: ${(e as Error).message}`,
            },
          ],
          details: { error: "invalid_json" },
          isError: true,
        };
      }

      const buckets: Record<Category, string[]> = {
        test: [],
        source: [],
        config: [],
        doc: [],
        other: [],
      };
      for (const f of envelope.data.files) buckets[categorize(f.path)].push(f.path);
      for (const k of Object.keys(buckets) as Category[]) buckets[k].sort();

      const summary: AffectedResult = {
        changedCount: envelope.data.changedFiles.length,
        affectedCount: envelope.data.files.length,
        packages: [...envelope.data.changedPackages].sort(),
        buckets,
        verifyCommand: "cargo xtask verify --affected --json",
      };

      const lines = [
        `Changed:   ${summary.changedCount} file${summary.changedCount === 1 ? "" : "s"}`,
        `Affected:  ${summary.affectedCount} file${summary.affectedCount === 1 ? "" : "s"} (incl. transitive)`,
        `  tests:   ${buckets.test.length}`,
        `  sources: ${buckets.source.length}`,
        `  configs: ${buckets.config.length}`,
        `  docs:    ${buckets.doc.length}`,
      ];
      if (buckets.other.length > 0) lines.push(`  other:   ${buckets.other.length}`);
      if (summary.packages.length > 0) {
        lines.push(`Packages:  ${summary.packages.length} (${summary.packages.join(", ")})`);
      }
      lines.push(`Verify:    ${summary.verifyCommand}`);

      return {
        content: [{ type: "text", text: lines.join("\n") }],
        details: summary,
      };
    },
  });
}

// ── soll_verify ───────────────────────────────────────────────────────

interface VerifyInput {
  scope?: "full" | "affected";
  filter?: string;
}

interface VerifyStep {
  label: string;
  ok: boolean;
  exit_code: number | null;
  duration_ms: number;
  stderr?: string;
}

interface VerifyEnvelope {
  ok: boolean;
  duration_ms: number;
  steps: VerifyStep[];
  skipped: Array<{ label: string; reason: string }>;
}

function registerVerify(pi: ExtensionAPI): void {
  pi.registerTool({
    name: "soll_verify",
    label: "cargo xtask verify",
    description:
      "Run the soll verification pipeline (cargo fmt + clippy + nextest + bun build/typecheck/test/format) and return the structured JSON envelope. Pass scope='affected' to scope to changed files; pass `filter` for a specific test expression.",
    promptSnippet:
      "Run cargo xtask verify --json (optionally scoped to affected files or a test filter) and return the structured envelope.",
    promptGuidelines: [
      "Use soll_verify after writing code to check format/lint/tests across both Rust and JS lanes. Prefer scope='affected' for branch work to scope to actual changes.",
      "Don't run cargo nextest run directly — soll_verify is the canonical entry point.",
    ],
    parameters: Type.Object({
      scope: Type.Optional(
        Type.Union([Type.Literal("full"), Type.Literal("affected")], {
          description:
            "'full' (default) runs the entire suite; 'affected' scopes to the current branch's changes via `--affected`.",
        }),
      ),
      filter: Type.Optional(
        Type.String({
          description:
            "Cargo nextest filter expression (e.g. 'parser::tests'). Mutually exclusive with scope='affected'.",
        }),
      ),
    }),
    async execute(_id, params, signal, onUpdate, ctx) {
      const input = params as VerifyInput;
      const args = ["xtask", "verify", "--json"];
      if (input.scope === "affected") args.push("--affected");
      if (input.filter) args.push("--filter", input.filter);

      onUpdate?.({
        content: [{ type: "text", text: `running: cargo ${args.join(" ")}` }],
      });

      const result = await exec("cargo", args, ctx.cwd, signal);
      // Note: verify exits non-zero when steps fail, but the envelope is
      // still on stdout. So we parse first, then decide success based on
      // the envelope's `ok` field.
      let envelope: VerifyEnvelope | undefined;
      try {
        envelope = JSON.parse(result.stdout);
      } catch {
        return {
          content: [
            {
              type: "text",
              text: `cargo xtask verify produced no JSON envelope (exit ${result.exitCode}). stderr:\n${result.stderr.slice(-2000)}`,
            },
          ],
          details: { error: "invalid_json", exitCode: result.exitCode },
          isError: true,
        };
      }

      const failed = envelope.steps.filter((s) => !s.ok);
      const lines = [
        envelope.ok
          ? `verify ok in ${formatDuration(envelope.duration_ms)} (${envelope.steps.length} steps)`
          : `verify FAILED in ${formatDuration(envelope.duration_ms)}`,
      ];
      for (const step of envelope.steps) {
        lines.push(`  ${step.ok ? "✓" : "✗"} ${step.label} (${formatDuration(step.duration_ms)})`);
      }
      for (const skipped of envelope.skipped) {
        lines.push(`  · skipped: ${skipped.label} — ${skipped.reason}`);
      }
      if (failed.length > 0) {
        lines.push("");
        lines.push("Failures:");
        for (const f of failed) {
          lines.push(`--- ${f.label} ---`);
          lines.push((f.stderr ?? "").slice(0, 4000));
        }
      }

      return {
        content: [{ type: "text", text: lines.join("\n") }],
        details: envelope,
        isError: !envelope.ok,
      };
    },
  });
}

function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms}ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;
  return `${Math.floor(ms / 60_000)}m${Math.floor((ms % 60_000) / 1000)}s`;
}
