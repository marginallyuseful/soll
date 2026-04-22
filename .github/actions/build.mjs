import { readdirSync, statSync } from "fs";
import { join, relative } from "path";

const actionsDir = new URL(".", import.meta.url).pathname;
/** Actions with vendored dist that should not be rebuilt. */
const SKIP = new Set(["stickydisk", "stickydisk-mount", "stickydisk-commit"]);

const actionNames = readdirSync(actionsDir).filter((name) => {
  if (SKIP.has(name)) return false;
  const dir = join(actionsDir, name, "src");
  try {
    return statSync(dir).isDirectory();
  } catch {
    return false;
  }
});

// Dynamic import so the build script still works without the napi binary
// (falls through to build-only mode with a warning).
let soll = null;
try {
  const { Soll, getGitRoot } = await import("../../crates/napi/src/index.ts");
  const root = getGitRoot();
  soll = { instance: new Soll({ root, include: [] }), root };
} catch (e) {
  console.warn(`Warning: could not load soll napi bindings, skipping stamping: ${e.message}`);
}

for (const name of actionNames) {
  const entrypoint = join(actionsDir, name, "src", "index.ts");

  const result = await Bun.build({
    entrypoints: [entrypoint],
    target: "node",
    outdir: join(actionsDir, name, "dist"),
    sourcemap: "linked",
    minify: false,
  });

  if (!result.success) {
    console.error(`Failed to build ${name}:`, result.logs);
    process.exit(1);
  }

  for (const output of result.outputs) {
    if (output.kind !== "entry-point") continue;

    if (soll) {
      const distRel = relative(soll.root, output.path);
      const sourceRel = relative(soll.root, entrypoint);
      const content = await output.text();
      const hash = soll.instance.computeGeneratedHash(distRel, [sourceRel]);
      const stamped = soll.instance.stampGeneratedContent(content, [sourceRel], hash, "js");
      await Bun.write(output.path, stamped);
      console.log(`Built and stamped ${distRel}`);
    } else {
      console.log(`Built ${name}/dist/index.js (unstamped)`);
    }
  }
}
