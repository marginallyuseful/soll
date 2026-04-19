// Root-level preset entry point — Jest resolves presets by looking for
// jest-preset.{js,cjs} at the package root. Delegates to the compiled CJS source.
// This file is CJS because "type":"module" makes .js files ESM, but Jest's
// preset loader uses require().
module.exports = require("./dist/jest-preset.cjs");
