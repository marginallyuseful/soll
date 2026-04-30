/**
 * Soll project hooks — pi port of `.claude/hooks.json`.
 *
 * Mirrors the Claude Code hook contract using pi's extension events so
 * the same guardrails apply in pi sessions and to pi subagents (which
 * spawn child `pi` processes in the same cwd and auto-load this extension).
 *
 * Hook → pi event mapping
 *   PreToolUse  Write|Edit         → tool_call (write|edit)        — block on TODO/FIXME/HACK/XXX
 *   PreToolUse  Write|Edit|TodoWrite → tool_call (write|edit|todo_write) — tdd-guard if installed
 *   PostToolUse Write|Edit         → tool_result (write|edit)      — format with oxfmt/rustfmt
 *   PostToolUse Bash               → tool_result (bash)            — bun.lock drift advisory
 *   Stop                           → agent_end                     — scoped formatters: cargo fmt iff .rs touched, bun run format iff TS touched, check-generated iff soll-affecting file touched
 *   EnterWorktree                  → session_start (best-effort)   — symlink/install node_modules
 *
 * Claude hook parity manifest (referenced by scripts/check-hooks-parity.ts):
 *   tdd-guard                          → runTddGuard() in tool_call
 *   no-todo-comments.ts                → TODO_PATTERN regex in tool_call
 *   format-on-write.ts                 → formatFile() in tool_result
 *   check-lockfile.sh                  → checkLockfile() in tool_result
 *   check-generated.ts                 → spawned in runStopChecks() in agent_end
 *   setup-worktree-deps.sh             → maybeBootstrapWorktree() in session_start
 *   cargo fmt                          → spawned in runStopChecks() in agent_end
 *   bun run format                     → spawned in runStopChecks() in agent_end
 */

import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@mariozechner/pi-coding-agent";
import { isToolCallEventType } from "@mariozechner/pi-coding-agent";

// ── Constants ──────────────────────────────────────────────────────────

const TS_EXTS = new Set([".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".mdx"]);

const TODO_PATTERN = /(?:\/\/|#)\s*(?:TODO|FIXME|HACK|XXX)\b/;

// Tool names that mutate code or session state and should run pre-checks.
const MUTATING_TOOLS = new Set(["write", "edit", "todo_write"]);

// ── Per-turn touched-file tracking ────────────────────────────────────────────

/**
 * Set of file extensions / special filenames written or edited during
 * the current agent turn. Used at `agent_end` to scope the Stop hook so
 * prose-only turns don't pay for `cargo fmt` + `bun run format` +
 * `check-generated.ts`.
 *
 * Module-scoped because pi loads each extension into one closure per
 * session; reset on `session_start` and after each `agent_end`.
 */
const touchedExtensions = new Set<string>();

/**
 * Record that the agent wrote or edited a file. Stores the lowercased
 * extension when present (e.g. `.rs`), otherwise the lowercased basename
 * so callers can match special files like `Cargo.toml` / `soll.toml`.
 */
function recordTouched(path: string): void {
  const ext = extname(path).toLowerCase();
  if (ext) {
    touchedExtensions.add(ext);
    return;
  }
  const basename = path.split("/").pop()?.toLowerCase();
  if (basename) touchedExtensions.add(basename);
}

/**
 * Also record special configuration filenames by basename so we can
 * gate `check-generated.ts` on changes to `Cargo.toml` / `soll.toml`
 * even though they have an extension. Called from `recordTouched` for
 * paths whose basename matters beyond their extension.
 */
function recordSpecialBasename(path: string): void {
  const basename = path.split("/").pop()?.toLowerCase();
  if (basename === "cargo.toml" || basename === "soll.toml") {
    touchedExtensions.add(basename);
  }
}

// ── Entry point ────────────────────────────────────────────────────────

export default function (pi: ExtensionAPI) {
  registerTestCommand(pi);

  // PreToolUse — guardrails that can block the tool call.
  pi.on("tool_call", async (event, _ctx) => {
    if (!MUTATING_TOOLS.has(event.toolName)) return;

    // 1. Block writes that introduce TODO/FIXME/HACK/XXX comments.
    if (isToolCallEventType("write", event) || isToolCallEventType("edit", event)) {
      const newTexts = collectNewTexts(event.toolName, event.input);
      for (const text of newTexts) {
        if (TODO_PATTERN.test(text)) {
          return {
            block: true,
            reason:
              "BLOCKED: content contains a TODO/FIXME/HACK/XXX comment. " +
              "Remove or resolve it before writing.",
          };
        }
      }
    }

    // 2. tdd-guard (best effort — only if the binary is installed).
    const tdd = await runTddGuard(event, ctx);
    if (tdd?.block) {
      return { block: true, reason: tdd.reason };
    }

    // 3. Format-on-write (pre-effect): format the new content in memory
    //    before pi commits the write. Eliminates the 'briefly broken on
    //    disk' window the post-effect formatter leaves behind. Mutates
    //    event.input.content; pi sees the formatted bytes.
    //
    //    Only applies to `write` (full-file replacement). `edit` ships
    //    fragments which a formatter can't safely reformat in isolation,
    //    so edit keeps the post-effect formatFile() in tool_result below.
    if (isToolCallEventType("write", event)) {
      const input = event.input as { path?: string; content?: string };
      if (input.path && typeof input.content === "string") {
        const formatted = await formatContent(input.path, input.content);
        if (formatted !== undefined && formatted !== input.content) {
          input.content = formatted;
        }
      }
    }
  });

  // PostToolUse — fire-and-forget side effects after a successful tool run.
  // For `write`, formatting was already handled pre-effect (see tool_call
  // above), so we only run formatFile() on `edit` here.
  pi.on("tool_result", async (event, ctx) => {
    if (event.isError) return;

    if (event.toolName === "write" || event.toolName === "edit") {
      const filePath = (event.input as { path?: string })?.path;
      if (filePath) {
        recordTouched(filePath);
        recordSpecialBasename(filePath);
        if (event.toolName === "edit") {
          formatFile(filePath, ctx);
        }
      }
    }

    if (event.toolName === "bash") {
      checkLockfile(ctx);
    }
  });

  // Stop — at the end of every agent turn, run formatters and the
  // generated-file freshness check, scoped to languages actually
  // touched in this turn (so prose-only turns are effectively free).
  pi.on("agent_end", async (_event, ctx) => {
    runStopChecks(ctx);
    touchedExtensions.clear();
  });

  // EnterWorktree analogue — pi has no native worktree event, but we can
  // bootstrap node_modules on session_start when the cwd looks like a
  // freshly-checked-out worktree.
  pi.on("session_start", async (event, ctx) => {
    touchedExtensions.clear();
    if (event.reason !== "startup" && event.reason !== "new") return;
    maybeBootstrapWorktree(ctx);
  });
}

// ── /test-hooks command ────────────────────────────────────────────────

/**
 * Register `/test-hooks` — an in-process smoke test that exercises every
 * gate the extension installs and reports a per-check pass/fail summary.
 * Designed to be safe to run any time: only side effect is writing and
 * deleting a temporary `.ts` file in the OS tmpdir.
 */
function registerTestCommand(pi: ExtensionAPI): void {
  pi.registerCommand("test-hooks", {
    description:
      "Run an in-process smoke test of soll's pi hooks (TODO block, payload translate, formatter, tdd-guard, Stop deps).",
    handler: async (_args, ctx) => {
      const lines: string[] = [];
      let pass = 0;
      let fail = 0;
      const check = (name: string, ok: boolean, detail?: string) => {
        if (ok) {
          pass++;
          lines.push(`  ✓ ${name}`);
        } else {
          fail++;
          lines.push(`  ✗ ${name}${detail ? ` — ${detail}` : ""}`);
        }
      };

      // Markers built at runtime so this file itself doesn't trip the no-TODO hook.
      const M_TODO = "// " + "TODO" + " fix";
      const M_FIX = "// " + "FIXME" + " later";
      const M_HACK = "# " + "HACK" + ": ugly";
      const M_XXX = "// " + "XXX" + ": revisit";

      lines.push("── PreToolUse: TODO/FIXME/HACK/XXX blocking ──");
      check(
        "blocks write with marker",
        collectNewTexts("write", { content: M_TODO }).some((t) => TODO_PATTERN.test(t)),
      );
      check(
        "allows clean write",
        !collectNewTexts("write", { content: "fn();" }).some((t) => TODO_PATTERN.test(t)),
      );
      check(
        "blocks edit with FIXME",
        collectNewTexts("edit", { edits: [{ newText: M_FIX }] }).some((t) => TODO_PATTERN.test(t)),
      );
      check("allows bare word in prose", !TODO_PATTERN.test("things to do"));
      check("blocks python HACK", TODO_PATTERN.test(M_HACK));
      check("blocks XXX comment", TODO_PATTERN.test(M_XXX));

      lines.push("── tdd-guard payload translation ──");
      const w = translateToClaudeHook({
        toolName: "write",
        input: { path: "a.ts", content: "x" },
      }) as Record<string, unknown> | undefined;
      check(
        "write → Write { file_path, content }",
        !!w &&
          (w.tool_name as string) === "Write" &&
          ((w.tool_input as Record<string, unknown>)?.file_path as string) === "a.ts",
      );
      const e = translateToClaudeHook({
        toolName: "edit",
        input: { path: "a.rs", edits: [{ oldText: "o", newText: "n" }] },
      }) as Record<string, unknown> | undefined;
      const eEdits = (e?.tool_input as Record<string, unknown>)?.edits as
        | Array<Record<string, string>>
        | undefined;
      check(
        "edit → MultiEdit w/ old_string+new_string",
        (e?.tool_name as string) === "MultiEdit" &&
          eEdits?.[0]?.old_string === "o" &&
          eEdits?.[0]?.new_string === "n",
      );
      check(
        "todo_write → TodoWrite passthrough",
        ((
          translateToClaudeHook({ toolName: "todo_write", input: { todos: [] } }) as
            | Record<string, unknown>
            | undefined
        )?.tool_name as string) === "TodoWrite",
      );
      check(
        "read → undefined (no pre-check)",
        translateToClaudeHook({ toolName: "read", input: {} }) === undefined,
      );

      lines.push("── PostToolUse: format-on-write ──");
      const dir = mkdtempSync(join(tmpdir(), "hooks-test-"));
      try {
        const f = join(dir, "sample.ts");
        const ugly = "const   x=1;export   {x};\n";
        writeFileSync(f, ugly);
        const r = spawnSync("npx", ["oxfmt", f], {
          stdio: ["ignore", "pipe", "pipe"],
          timeout: 30_000,
        });
        const after = readFileSync(f, "utf8");
        check("oxfmt rewrites a file", r.status === 0 && after !== ugly, `exit=${r.status}`);
      } finally {
        rmSync(dir, { recursive: true, force: true });
      }

      lines.push("── Stop hook: required binaries ──");
      check(
        "cargo fmt available",
        spawnSync("cargo", ["fmt", "--version"], { stdio: "ignore" }).status === 0,
      );
      check("bun available", spawnSync("bun", ["--version"], { stdio: "ignore" }).status === 0);
      check(
        "check-generated.ts present",
        existsSync(join(ctx.cwd, ".claude/scripts/check-generated.ts")),
      );
      check("soll.toml present (gates check-generated)", existsSync(join(ctx.cwd, "soll.toml")));

      lines.push("── tdd-guard ──");
      const probe = spawnSync("which", ["tdd-guard"], {
        stdio: ["ignore", "pipe", "ignore"],
      });
      const tddPath = probe.status === 0 ? probe.stdout.toString().trim() : "";
      check("tdd-guard binary on PATH", probe.status === 0, tddPath || "not found");
      if (tddPath) {
        // Pipe a benign payload and confirm the binary at least accepts it.
        const payload = JSON.stringify(
          translateToClaudeHook({
            toolName: "write",
            input: { path: join(ctx.cwd, "docs/.tdd-probe.md"), content: "probe" },
          }),
        );
        const guard = spawnSync("tdd-guard", [], {
          input: payload,
          stdio: ["pipe", "pipe", "pipe"],
          timeout: 10_000,
        });
        // Any well-formed exit (0 = allow, 2 = block) means the contract holds.
        check(
          "tdd-guard accepts Claude-shaped payload",
          guard.status === 0 || guard.status === 2,
          `exit=${guard.status}`,
        );
      }

      lines.push("── Skills loaded ──");
      const localSkills = join(ctx.cwd, ".claude/skills");
      check("local skills dir exists", existsSync(localSkills));
      const vendoredSuperpowers = join(ctx.cwd, ".pi/skills/superpowers");
      check("vendored superpowers dir exists", existsSync(vendoredSuperpowers));

      lines.push("── Stop hook: scoped formatter dispatch ──");
      // Snapshot and clear so this probe doesn't leak into a real turn.
      const snapshot = new Set(touchedExtensions);
      touchedExtensions.clear();
      try {
        // 1. empty set → nothing should run
        check("empty turn: cargo fmt would skip", !touchedExtensions.has(".rs"));
        check(
          "empty turn: bun run format would skip",
          !Array.from(TS_EXTS).some((e) => touchedExtensions.has(e)),
        );

        // 2. .rs touch → cargo fmt + check-generated
        recordTouched("crates/cli/src/main.rs");
        check("after .rs touch: cargo fmt would run", touchedExtensions.has(".rs"));
        check("after .rs touch: check-generated would run", touchedExtensions.has(".rs"));
        touchedExtensions.clear();

        // 3. TS touch → bun run format only
        recordTouched("packages/foo/src/index.ts");
        check(
          "after .ts touch: bun run format would run",
          Array.from(TS_EXTS).some((e) => touchedExtensions.has(e)),
        );
        check("after .ts touch: cargo fmt would skip", !touchedExtensions.has(".rs"));
        touchedExtensions.clear();

        // 4. Cargo.toml touch → check-generated only
        recordTouched("Cargo.toml");
        recordSpecialBasename("Cargo.toml");
        check(
          "after Cargo.toml touch: check-generated would run",
          touchedExtensions.has("cargo.toml"),
        );
        check("after Cargo.toml touch: cargo fmt would skip", !touchedExtensions.has(".rs"));
        touchedExtensions.clear();

        // 5. .md touch → nothing
        recordTouched("docs/codebase-context.md");
        check("after .md touch: cargo fmt would skip", !touchedExtensions.has(".rs"));
        check(
          "after .md touch: bun run format would skip",
          !Array.from(TS_EXTS).some((e) => touchedExtensions.has(e)),
        );
      } finally {
        // Restore the real per-turn state so the rest of the session is unaffected.
        touchedExtensions.clear();
        for (const ext of snapshot) touchedExtensions.add(ext);
      }

      const summary = `\nsoll /test-hooks: ${pass} passed, ${fail} failed\n` + lines.join("\n");
      // Stream to stdout so the full report is visible in the TUI scrollback.
      console.log(summary);
      ctx.ui?.notify(
        `test-hooks: ${pass} passed, ${fail} failed`,
        fail === 0 ? "success" : "error",
      );
    },
  });
}

// ── Pre-checks ─────────────────────────────────────────────────────────

/**
 * Extract every "new" text fragment from a write/edit input, so we can scan
 * it for forbidden marker comments before the tool runs.
 */
function collectNewTexts(toolName: string, input: unknown): string[] {
  const texts: string[] = [];
  const i = input as {
    content?: string;
    edits?: Array<{ newText?: string }>;
  };
  if (toolName === "write" && typeof i?.content === "string") {
    texts.push(i.content);
  }
  if (toolName === "edit" && Array.isArray(i?.edits)) {
    for (const edit of i.edits) {
      if (typeof edit.newText === "string") texts.push(edit.newText);
    }
  }
  return texts;
}

/**
 * Translate a pi tool_call event into the Claude Code hook payload shape
 * (`{ session_id, transcript_path, hook_event_name, tool_name, tool_input }`)
 * and pipe it to `tdd-guard` on stdin. Exit code 2 is treated as a hard block,
 * matching Claude's PreToolUse contract. Missing binary or any other failure
 * is a no-op so tdd-guard remains optional.
 *
 * `session_id` and `transcript_path` are required by tdd-guard's zod schema
 * (`HookContextSchema`). Without them, `safeParse` fails silently and the
 * tool short-circuits before any validation runs — i.e. tdd-guard is inert.
 * We synthesize stable values from pi's session state so the schema passes
 * and tdd-guard's runtime logic actually fires.
 */
async function runTddGuard(
  event: { toolName: string; input: unknown },
  ctx: ExtensionContext,
): Promise<{ block: boolean; reason: string } | undefined> {
  const payload = translateToClaudeHook(event, ctx);
  if (!payload) return undefined;

  return new Promise((resolve) => {
    let proc: ReturnType<typeof spawn>;
    try {
      proc = spawn("tdd-guard", [], { stdio: ["pipe", "pipe", "pipe"] });
    } catch {
      resolve(undefined);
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
    proc.on("error", () => resolve(undefined));
    proc.on("close", (code) => {
      // tdd-guard signals decisions in two ways:
      //   - Exit code 2 (Claude Code's hook contract for hard block).
      //   - JSON object on stdout: `{ decision: "block", reason: "..." }`
      //     (the canonical interface; what the latest tdd-guard emits).
      // We accept either. If both are absent, the call is allowed.
      if (code === 2) {
        resolve({
          block: true,
          reason: stderr.trim() || "Blocked by tdd-guard",
        });
        return;
      }
      try {
        const decision = JSON.parse(stdout || "{}") as {
          decision?: string;
          reason?: string;
        };
        if (decision.decision === "block") {
          resolve({
            block: true,
            reason: decision.reason?.trim() || "Blocked by tdd-guard",
          });
          return;
        }
      } catch {
        /* not JSON — treat as allow */
      }
      resolve(undefined);
    });
    proc.stdin?.end(JSON.stringify(payload));
  });
}

/**
 * Build a Claude-Code-compatible PreToolUse payload from a pi event so
 * existing Claude-flavoured tools (tdd-guard, etc.) accept it unchanged.
 *
 * Includes the schema-required `session_id` and `transcript_path` fields
 * synthesized from `ctx`. The optional `ctx` parameter keeps the function
 * usable from `/test-hooks` smoke tests where no real ExtensionContext is
 * available — in that case we fall back to placeholder strings.
 */
function translateToClaudeHook(
  event: { toolName: string; input: unknown },
  ctx?: ExtensionContext,
): unknown | undefined {
  const input = event.input as {
    path?: string;
    content?: string;
    edits?: Array<{ oldText?: string; newText?: string }>;
    todos?: unknown;
  };
  const context = sessionContext(ctx);
  if (event.toolName === "write") {
    return {
      ...context,
      hook_event_name: "PreToolUse",
      tool_name: "Write",
      tool_input: { file_path: input.path, content: input.content },
    };
  }
  if (event.toolName === "edit") {
    return {
      ...context,
      hook_event_name: "PreToolUse",
      tool_name: "MultiEdit",
      tool_input: {
        file_path: input.path,
        edits: (input.edits ?? []).map((e) => ({
          old_string: e.oldText,
          new_string: e.newText,
        })),
      },
    };
  }
  if (event.toolName === "todo_write") {
    return {
      ...context,
      hook_event_name: "PreToolUse",
      tool_name: "TodoWrite",
      tool_input: input,
    };
  }
  return undefined;
}

/**
 * Synthesize the schema-required HookContext fields (`session_id`,
 * `transcript_path`) from the pi session.
 *
 * `session_id` is the basename of pi's session file (stable across all
 * tool calls in the same session). For ephemeral pi runs without a
 * session file, falls back to a hash of cwd + process pid so the same
 * process gets the same id throughout its lifetime.
 *
 * `transcript_path` is the session file path itself when known. tdd-guard
 * doesn't actually read it at runtime — the field exists in the schema
 * for Claude-Code parity — but it must be a non-empty string for
 * `HookDataSchema.safeParse` to succeed.
 */
function sessionContext(ctx: ExtensionContext | undefined): {
  session_id: string;
  transcript_path: string;
} {
  const sessionFile = ctx?.sessionManager?.getSessionFile?.();
  if (sessionFile) {
    const basename = sessionFile.split("/").pop() ?? sessionFile;
    return { session_id: basename, transcript_path: sessionFile };
  }
  // Ephemeral fallback: synthesize a stable id for this process lifetime.
  return {
    session_id: ephemeralSessionId(ctx),
    transcript_path: ctx?.cwd ?? process.cwd(),
  };
}

let cachedEphemeralId: string | undefined;

function ephemeralSessionId(ctx: ExtensionContext | undefined): string {
  if (cachedEphemeralId) return cachedEphemeralId;
  const cwd = ctx?.cwd ?? process.cwd();
  cachedEphemeralId = `pi-ephemeral-${process.pid}-${Buffer.from(cwd).toString("base64url").slice(-12)}`;
  return cachedEphemeralId;
}

// ── Post-effects ───────────────────────────────────────────────────────

/**
 * Format a single file in place using the same toolchain the Claude
 * format-on-write hook uses: oxfmt for TS/JS/MDX, rustfmt for Rust.
 * Failures are surfaced via UI notify but do not block — the file is
 * already on disk by the time tool_result fires.
 */
/**
 * Format file content in memory by piping through oxfmt or rustfmt via
 * stdin. Returns the formatted string, or `undefined` if no formatter
 * applies, the formatter exits non-zero (e.g. syntax error), or the
 * spawn fails. Callers should fall back to leaving the content unchanged
 * and let the Stop hook catch it.
 *
 * Used by the pre-effect format-on-write path in `tool_call` for `write`.
 * Edit calls keep using the post-effect file-based formatFile() because
 * formatting fragments in isolation isn't safe.
 */
async function formatContent(filePath: string, content: string): Promise<string | undefined> {
  const ext = extname(filePath).toLowerCase();
  let cmd: string | undefined;
  let args: string[] = [];
  if (TS_EXTS.has(ext)) {
    cmd = "npx";
    args = ["oxfmt", "--stdin-filepath", filePath];
  } else if (ext === ".rs") {
    cmd = "rustfmt";
    args = [];
  } else {
    return undefined;
  }
  return new Promise<string | undefined>((resolve) => {
    let proc: ReturnType<typeof spawn>;
    try {
      proc = spawn(cmd, args, { stdio: ["pipe", "pipe", "pipe"] });
    } catch {
      resolve(undefined);
      return;
    }
    let stdout = "";
    let stderr = "";
    let settled = false;
    const settle = (v: string | undefined) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(v);
    };
    const timer = setTimeout(() => {
      proc.kill("SIGKILL");
      settle(undefined);
    }, 10_000);
    proc.stdout?.on("data", (d) => {
      stdout += d.toString();
    });
    proc.stderr?.on("data", (d) => {
      stderr += d.toString();
    });
    proc.on("error", () => settle(undefined));
    proc.on("close", (code) => {
      if (code === 0 && stdout.length > 0) {
        settle(stdout);
      } else {
        // Formatter rejected the input (likely a syntax error in the
        // new content). Surface a soft warning but don't block the write.
        if (stderr.trim()) {
          console.error(`format-on-write skipped for ${filePath}: ${stderr.trim().slice(0, 200)}`);
        }
        settle(undefined);
      }
    });
    proc.stdin?.end(content);
  });
}

function formatFile(filePath: string, ctx: ExtensionContext): void {
  const ext = extname(filePath).toLowerCase();
  const cwd = ctx.cwd;
  let cmd: string | undefined;
  let args: string[] = [];
  if (TS_EXTS.has(ext)) {
    cmd = "npx";
    args = ["oxfmt", filePath];
  } else if (ext === ".rs") {
    cmd = "rustfmt";
    args = [filePath];
  }
  if (!cmd) return;
  const result = spawnSync(cmd, args, {
    cwd,
    stdio: ["ignore", "pipe", "pipe"],
    timeout: 30_000,
  });
  if (result.status !== 0) {
    const msg = result.stderr?.toString().trim() || `exit ${result.status}`;
    ctx.ui?.notify(`format-on-write failed for ${filePath}: ${msg}`, "warning");
  }
}

/**
 * Advisory check that bun.lock matches package.json. Runs asynchronously so
 * it never blocks tool execution. Notifies on drift, mirroring the Claude
 * PostToolUse Bash hook.
 */
function checkLockfile(ctx: ExtensionContext): void {
  if (!existsSync(join(ctx.cwd, "bun.lock"))) return;
  const proc = spawn("bun", ["install", "--frozen-lockfile"], {
    cwd: ctx.cwd,
    stdio: "ignore",
  });
  proc.on("error", () => {
    /* bun missing — silently skip */
  });
  proc.on("close", (code) => {
    if (code !== 0) {
      ctx.ui?.notify(
        "WARNING: bun.lock is out of sync. Run `bun install` to update it.",
        "warning",
      );
    }
  });
}

// ── Stop hook ──────────────────────────────────────────────────────────

/**
 * Run end-of-turn checks scoped to what was actually touched in this turn.
 *
 * Decision rules (each step independent):
 *   `cargo fmt`           runs iff `.rs` was written/edited.
 *   `bun run format`      runs iff any TS-family extension was touched
 *                         (.ts/.tsx/.mts/.cts/.js/.jsx/.mjs/.cjs/.mdx).
 *   `check-generated.ts`  runs iff a soll-affecting file was touched
 *                         (.rs, Cargo.toml, soll.toml) AND `soll.toml`
 *                         exists in cwd.
 *
 * If `touchedExtensions` is empty (prose-only turns, planning turns,
 * debugging conversations), the entire hook is a no-op — no spawns,
 * no UI noise.
 *
 * Each step still has its own timeout and surfaces failures through
 * `ctx.ui` so formatting issues are visible without disrupting the TUI.
 */
function runStopChecks(ctx: ExtensionContext): void {
  if (touchedExtensions.size === 0) return;

  const cwd = ctx.cwd;
  const touchedRust = touchedExtensions.has(".rs");
  const touchedTs = Array.from(TS_EXTS).some((ext) => touchedExtensions.has(ext));
  const touchedSollAffecting =
    touchedRust || touchedExtensions.has("cargo.toml") || touchedExtensions.has("soll.toml");

  if (touchedRust) {
    const fmt = spawnSync("cargo", ["fmt"], {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
      timeout: 30_000,
    });
    if (fmt.status !== 0 && fmt.status !== null) {
      ctx.ui?.notify(
        `cargo fmt failed: ${fmt.stderr?.toString().trim() || "non-zero exit"}`,
        "warning",
      );
    }
  }

  if (touchedTs) {
    const bunFmt = spawnSync("bun", ["run", "format"], {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
      timeout: 30_000,
    });
    if (bunFmt.status !== 0 && bunFmt.status !== null) {
      ctx.ui?.notify(
        `bun run format failed: ${bunFmt.stderr?.toString().trim() || "non-zero exit"}`,
        "warning",
      );
    }
  }

  const checkScript = join(cwd, ".claude/scripts/check-generated.ts");
  if (touchedSollAffecting && existsSync(join(cwd, "soll.toml")) && existsSync(checkScript)) {
    const gen = spawnSync("bun", [checkScript], {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
      timeout: 120_000,
    });
    if (gen.status !== 0 && gen.status !== null) {
      const msg =
        gen.stderr?.toString().trim() || gen.stdout?.toString().trim() || "stale generated files";
      ctx.ui?.notify(`check-generated: ${msg}`, "error");
    }
  }
}

// ── Worktree bootstrap ─────────────────────────────────────────────────

/**
 * Best-effort port of `.claude/scripts/setup-worktree-deps.sh` for pi:
 * if the cwd has a package.json but no node_modules, run the setup script
 * detached so the session can start immediately. The script itself decides
 * whether to symlink from the main worktree or run a full bun install.
 */
function maybeBootstrapWorktree(ctx: ExtensionContext): void {
  const cwd = ctx.cwd;
  const setup = join(cwd, ".claude/scripts/setup-worktree-deps.sh");
  if (!existsSync(join(cwd, "package.json"))) return;
  if (existsSync(join(cwd, "node_modules"))) return;
  if (!existsSync(setup)) return;
  try {
    const proc = spawn("bash", [setup], {
      cwd,
      stdio: "ignore",
      detached: true,
    });
    proc.on("error", () => {
      /* ignore */
    });
    proc.unref();
    ctx.ui?.notify("Bootstrapping worktree node_modules in background…", "info");
  } catch {
    /* ignore */
  }
}
