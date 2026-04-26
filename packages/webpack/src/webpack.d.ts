/**
 * Minimal webpack 5 type declarations for the soll plugin.
 *
 * We declare only the types we use to avoid pulling webpack as a devDep
 * (which adds 100+ transitive packages to the lockfile). Consumers
 * provide webpack at runtime via peerDependencies.
 */

declare module "webpack" {
  export interface Asset {
    name: string;
    source: Source;
    info: Record<string, unknown>;
  }

  export interface Source {
    source(): string | Buffer;
    size(): number;
  }

  export class Module {
    type: string;
    context: string | null;
    identifier(): string;
  }

  export class NormalModule extends Module {
    resource: string;
    request: string;
  }

  export interface ChunkGraph {
    getChunkModules(chunk: Chunk): Iterable<Module>;
  }

  export class Chunk {
    id: number | string | null;
    name: string | null;
    files: Set<string>;
  }

  export interface StatsCompilation {
    chunks?: StatsChunk[];
  }

  export interface StatsChunk {
    id?: number | string;
    files?: string[];
    children?: (number | string)[];
    parents?: (number | string)[];
    siblings?: (number | string)[];
  }

  export class Stats {
    compilation: Compilation;
    hasErrors(): boolean;
    toJson(options?: Record<string, unknown>): StatsCompilation;
  }

  export class WebpackError extends Error {
    module?: Module;
  }

  export class Compilation {
    chunks: Set<Chunk>;
    chunkGraph: ChunkGraph;
    errors: WebpackError[];
    outputOptions: { path?: string };
    getAsset(name: string): Asset | undefined;
    getStats(): Stats;
  }

  export class Compiler {
    options: { output?: { path?: string } };
    hooks: {
      afterEmit: {
        tapAsync(name: string, fn: (compilation: Compilation, callback: () => void) => void): void;
      };
    };
  }
}
