import { readdirSync, statSync } from "fs";
import { join } from "path";

const actionsDir = new URL(".", import.meta.url).pathname;
const actionNames = readdirSync(actionsDir).filter((name) => {
  const dir = join(actionsDir, name, "src");
  try {
    return statSync(dir).isDirectory();
  } catch {
    return false;
  }
});

for (const name of actionNames) {
  const result = await Bun.build({
    entrypoints: [join(actionsDir, name, "src", "index.ts")],
    target: "node",
    outdir: join(actionsDir, name, "dist"),
    sourcemap: "linked",
    minify: false,
  });

  if (!result.success) {
    console.error(`Failed to build ${name}:`, result.logs);
    process.exit(1);
  }
  console.log(`Built ${name}/dist/index.js`);
}
