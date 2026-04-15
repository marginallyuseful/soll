import { createMDX } from "fumadocs-mdx/next";
import type { NextConfig } from "next";
import { resolve } from "path";

const nextConfig: NextConfig = {
  turbopack: {
    root: resolve(import.meta.dirname, "..", ".."),
  },
};

const withMDX = createMDX();

export default withMDX(nextConfig);
