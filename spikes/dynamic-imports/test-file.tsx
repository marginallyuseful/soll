// Static import
import { staticFn } from "./static-dep";

// Dynamic import()
const dynamicMod = await import("./dynamic-dep");

// Next.js dynamic()
import dynamic from "next/dynamic";
const DynamicComp = dynamic(() => import("./nextjs-dynamic-dep"));

// React.lazy
import { lazy } from "react";
const LazyComp = lazy(() => import("./lazy-dep"));

export function main() {
  staticFn();
  return { dynamicMod, DynamicComp, LazyComp };
}
