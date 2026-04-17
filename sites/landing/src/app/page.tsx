import { Heading } from "@/components/ui/heading";
import { Footer } from "@/components/ui/footer";
import { CodeBlock } from "@/components/ui/code-block";
import { BlueprintGrid } from "@/components/drawing/blueprint-grid";
import { CenterMark } from "@/components/drawing/center-mark";
import { ScrollNarrative } from "@/components/scroll-narrative";

const primaryLink =
  "inline-flex items-center justify-center font-display font-bold uppercase tracking-button rounded-sharp border-2 transition-colors bg-teal-primary text-white border-teal-primary hover:bg-teal-dark hover:border-teal-dark px-8 py-3.5 text-[16px] no-underline hover:no-underline";

const secondaryLink =
  "inline-flex items-center justify-center font-display font-bold uppercase tracking-button rounded-sharp border-2 transition-colors bg-transparent text-teal-primary border-teal-primary hover:bg-teal-surface hover:text-teal-dark px-8 py-3.5 text-[16px] no-underline hover:no-underline";

const features = [
  {
    title: "No False Negatives",
    description:
      "When soll can't prove it's safe to skip, it includes everything. Conservative by design — your CI never misses a broken test.",
  },
  {
    title: "Millisecond Analysis",
    description:
      "Rust-powered parsing and resolution. Sub-second graph builds for repositories with 50,000+ files.",
  },
  {
    title: "Explainable Decisions",
    description:
      "Every scoping decision has a traceable rationale. Know exactly why each test runs or gets skipped.",
  },
];

const footerColumns = [
  {
    title: "Documentation",
    links: [
      { label: "Getting Started", href: "/docs/getting-started" },
      { label: "CLI Reference", href: "/docs/cli" },
      { label: "GitHub Actions", href: "/docs/github-actions" },
    ],
  },
  {
    title: "Languages",
    links: [
      { label: "TypeScript", href: "/docs/typescript" },
      { label: "Rust", href: "/docs/rust" },
      { label: "Kotlin", href: "/docs/kotlin" },
      { label: "PHP", href: "/docs/php" },
    ],
  },
  {
    title: "Community",
    links: [
      { label: "GitHub", href: "https://github.com/marginallyuseful/soll" },
    ],
  },
];

const affectedExample = `$ soll affected --changed src/resolver.ts

{
  "data": {
    "changedFiles": ["src/resolver.ts"],
    "files": [
      "src/resolver.ts",
      "src/graph/builder.ts",
      "tests/resolver.test.ts"
    ],
    "nodeCount": 847,
    "edgeCount": 2341
  }
}`;

const installExample = `# Install soll
cargo install soll

# Analyze a file's imports
soll inspect src/app.ts

# Find affected files after a change
soll affected --changed src/resolver.ts`;

export default function Home() {
  return (
    <main className="bg-white">
      {/* Hero */}
      <BlueprintGrid className="bg-teal-surface">
        <div className="mx-auto max-w-default px-6 py-24 md:py-32 lg:py-40">
          <div
            className="text-teal-primary text-[72px] md:text-[96px] leading-none select-none mb-2"
            aria-hidden="true"
          >
            ◺
          </div>
          <h1 className="font-display text-[48px] md:text-[64px] uppercase tracking-display text-neutral-950 leading-[1.1]">
            SOLL
          </h1>
          <p className="mt-3 font-display text-h3 uppercase tracking-h3 text-teal-dark">
            Static Import Graph Analyzer
          </p>
          <p className="mt-6 max-w-narrow text-neutral-800 text-body leading-relaxed">
            Build a file-level import graph for your codebase. Detect what
            changed. Run only the tests, lints, and builds that are actually
            affected.
          </p>
          <p className="mt-2 font-display text-small uppercase tracking-h4 text-neutral-600">
            TypeScript &middot; Rust &middot; Kotlin &middot; PHP
          </p>
          <div className="flex flex-wrap gap-4 mt-10">
            <a href="/docs/getting-started" className={primaryLink}>
              Get Started
            </a>
            <a
              href="https://github.com/marginallyuseful/soll"
              className={secondaryLink}
            >
              GitHub
            </a>
          </div>
        </div>
      </BlueprintGrid>

      {/* Scroll-driven narrative */}
      <ScrollNarrative />

      {/* Divider */}
      <DimensionLineDivider />

      {/* Features */}
      <section className="mx-auto max-w-default px-6 py-16 md:py-24">
        <Heading level="h2" accent="PRECISION">
          PRECISION SCOPING
        </Heading>
        <p className="mt-4 max-w-narrow text-neutral-600 text-body">
          soll builds a complete dependency graph and uses it to determine the
          exact set of files affected by any change.
        </p>
        <div className="mt-12 grid grid-cols-1 md:grid-cols-3 gap-8 md:gap-12">
          {features.map((f) => (
            <div key={f.title} className="flex flex-col gap-3">
              <div className="flex items-center gap-3">
                <CenterMark size={24} opacity={0.6} />
                <h3 className="font-display text-h4 uppercase tracking-h4 text-neutral-950">
                  {f.title}
                </h3>
              </div>
              <p className="text-neutral-600 text-body leading-relaxed">
                {f.description}
              </p>
            </div>
          ))}
        </div>
      </section>

      {/* Code Example */}
      <section className="bg-neutral-50 px-6 py-16 md:py-24">
        <div className="mx-auto max-w-default">
          <Heading level="h2" accent="AFFECTED">
            FIND AFFECTED FILES
          </Heading>
          <p className="mt-4 max-w-narrow text-neutral-600 text-body">
            One changed file out of 847 — soll finds the 3 files that are
            actually affected. Everything else stays untouched.
          </p>
          <div className="mt-10 max-w-wide">
            <CodeBlock
              code={affectedExample}
              language="bash"
              filename="terminal"
            />
          </div>
        </div>
      </section>

      {/* Get Started */}
      <section className="mx-auto max-w-default px-6 py-16 md:py-24">
        <Heading level="h2" accent="STARTED">
          GET STARTED
        </Heading>
        <p className="mt-4 max-w-narrow text-neutral-600 text-body">
          Install soll and start analyzing your import graph in seconds.
        </p>
        <div className="mt-10 max-w-wide">
          <CodeBlock
            code={installExample}
            language="bash"
            filename="terminal"
          />
        </div>
        <div className="mt-10">
          <a href="/docs/getting-started" className={primaryLink}>
            Read the Docs
          </a>
        </div>
      </section>

      {/* Footer */}
      <Footer columns={footerColumns} />
    </main>
  );
}

function DimensionLineDivider() {
  return (
    <div className="mx-auto max-w-default px-6 py-1">
      <svg
        width="100%"
        height="10"
        className="block"
        aria-hidden="true"
      >
        <line
          x1="0"
          y1="1"
          x2="0"
          y2="9"
          stroke="#1A7A7A"
          strokeWidth="1"
        />
        <line
          x1="0"
          y1="5"
          x2="100%"
          y2="5"
          stroke="#1A7A7A"
          strokeWidth="1"
        />
        <line
          x1="100%"
          y1="1"
          x2="100%"
          y2="9"
          stroke="#1A7A7A"
          strokeWidth="1"
        />
      </svg>
    </div>
  );
}
