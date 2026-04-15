import { docs } from "@/.source";
import { loader } from "fumadocs-core/source";

/** Fumadocs source loader — generates page tree from MDX content in content/docs/. */
export const source = loader({
  baseUrl: "/docs",
  source: docs.toFumadocsSource(),
});
