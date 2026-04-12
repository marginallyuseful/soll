import { build } from "esbuild";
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
  await build({
    entryPoints: [join(actionsDir, name, "src", "index.ts")],
    bundle: true,
    platform: "node",
    target: "node24",
    outfile: join(actionsDir, name, "dist", "index.js"),
    sourcemap: true,
    minify: false,
  });
  console.log(`Built ${name}/dist/index.js`);
}
