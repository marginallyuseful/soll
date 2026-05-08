// Intentionally points at a non-existent module so soll classifies it as unresolved.
import { thing } from "./does-not-exist.ts";
export const x = thing;
