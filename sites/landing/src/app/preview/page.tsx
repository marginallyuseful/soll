import { Heading } from "@/components/ui/heading";
import { Button } from "@/components/ui/button";
import { TextInput } from "@/components/ui/text-input";
import { Select } from "@/components/ui/select";
import { Checkbox } from "@/components/ui/checkbox";
import { CodeBlock } from "@/components/ui/code-block";
import { InlineCode } from "@/components/ui/inline-code";
import { Footer } from "@/components/ui/footer";
import { DimensionLine } from "@/components/drawing/dimension-line";
import { CrossHatch } from "@/components/drawing/cross-hatch";
import { HiddenEdge } from "@/components/drawing/hidden-edge";
import { Annotation } from "@/components/drawing/annotation";
import { CenterMark } from "@/components/drawing/center-mark";
import { SectionCut } from "@/components/drawing/section-cut";
import { BlueprintGrid } from "@/components/drawing/blueprint-grid";

const footerColumns = [
  {
    title: "Product",
    links: [
      { label: "Documentation", href: "/docs" },
      { label: "Getting Started", href: "/docs/getting-started" },
      { label: "CLI Reference", href: "/docs/cli" },
    ],
  },
  {
    title: "Community",
    links: [
      { label: "GitHub", href: "https://github.com/marginallyuseful/soll" },
      { label: "Discord", href: "/discord" },
      { label: "Changelog", href: "/changelog" },
    ],
  },
];

const sampleCode = `import { defineConfig } from 'soll';

export default defineConfig({
  languages: ['typescript', 'rust'],
  base: 'main',
  // Conservative: expand to file-level on ambiguity
  fallback: 'file',
});`;

export default function PreviewPage() {
  return (
    <div className="min-h-screen bg-white">
      {/* Design Tokens */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h1" accent="GUIDE">
          STYLE GUIDE
        </Heading>
        <p className="mt-6 text-body text-neutral-800 max-w-narrow">
          Component preview for the soll style guide. All design tokens, core UI components, and
          engineering drawing primitives on one page.
        </p>
      </section>

      <SectionCut label="A" width={800} className="mx-auto block" />

      {/* Typography */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="TYPOGRAPHY">
          TYPOGRAPHY
        </Heading>
        <div className="mt-12 space-y-8">
          <Heading level="h1" accent="ANALYSIS">
            STATIC IMPORT ANALYSIS
          </Heading>
          <Heading level="h2" accent="WORKS">
            HOW IT WORKS
          </Heading>
          <Heading level="h3">File Discovery</Heading>
          <Heading level="h4">Configuration Options</Heading>
          <p className="max-w-narrow text-body text-neutral-800">
            Soll builds a file-level import graph for your TypeScript project and uses it to
            determine exactly which tests, lint rules, and build steps are affected by your changes.
            The <a href="#">affected set calculation</a> is conservative by design.
          </p>
          <p className="text-small text-neutral-600">
            Caption style — used for secondary information, notes, and attributions.
          </p>
        </div>
      </section>

      <SectionCut label="B" width={800} className="mx-auto block" />

      {/* Buttons */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="BUTTONS">
          BUTTONS
        </Heading>
        <div className="mt-12 space-y-8">
          <div className="flex gap-4 items-center flex-wrap">
            <Button variant="primary" size="sm">
              SMALL
            </Button>
            <Button variant="primary" size="md">
              MEDIUM
            </Button>
            <Button variant="primary" size="lg">
              LARGE
            </Button>
            <Button variant="primary" disabled>
              DISABLED
            </Button>
          </div>
          <div className="flex gap-4 items-center flex-wrap">
            <Button variant="secondary">SECONDARY</Button>
            <Button variant="ghost">GHOST</Button>
          </div>
        </div>
      </section>

      <SectionCut label="C" width={800} className="mx-auto block" />

      {/* Forms */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="FORMS">
          FORMS
        </Heading>
        <div className="mt-12 max-w-[480px] space-y-6">
          <TextInput label="Repository URL" name="repo" placeholder="https://github.com/org/repo" />
          <TextInput
            label="Config Path"
            name="config"
            error="File not found. Check the path and try again."
          />
          <Select
            label="Language"
            name="language"
            options={[
              { value: "typescript", label: "TypeScript" },
              { value: "rust", label: "Rust" },
              { value: "kotlin", label: "Kotlin" },
              { value: "php", label: "PHP" },
            ]}
          />
          <Checkbox label="Include devDependencies in graph" name="devdeps" />
        </div>
      </section>

      <SectionCut label="D" width={800} className="mx-auto block" />

      {/* Code */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="CODE">
          CODE BLOCKS
        </Heading>
        <div className="mt-12 max-w-wide">
          <CodeBlock code={sampleCode} language="typescript" filename="soll.config.ts" />
          <p className="mt-6 text-body text-neutral-800">
            Run <InlineCode>soll affected --changed src/index.ts</InlineCode> to see the affected
            set.
          </p>
        </div>
      </section>

      <SectionCut label="E" width={800} className="mx-auto block" />

      {/* Drawing Primitives */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="DRAWING">
          DRAWING PRIMITIVES
        </Heading>
        <div className="mt-12 grid grid-cols-2 gap-12">
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">DimensionLine</p>
            <DimensionLine label="248px" width={240} />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">CrossHatch</p>
            <CrossHatch width={120} height={60} />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">HiddenEdge</p>
            <HiddenEdge width={240} />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">Annotation</p>
            <Annotation label="resolver module" />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">CenterMark</p>
            <CenterMark size={60} />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">SectionCut</p>
            <SectionCut label="F" width={240} />
          </div>
        </div>
      </section>

      <SectionCut label="G" width={800} className="mx-auto block" />

      {/* Blueprint Grid */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="BLUEPRINT">
          BLUEPRINT GRID
        </Heading>
        <BlueprintGrid className="mt-12 p-12 min-h-[200px]">
          <Heading level="h3">Full Intensity Mode</Heading>
          <p className="text-body text-neutral-800 mt-4">
            Grid paper background with drawing primitives overlaid. For hero and decorative
            sections.
          </p>
          <div className="mt-8 flex gap-8 items-center">
            <DimensionLine label="320px" width={200} />
            <CenterMark size={40} />
            <Annotation label="module resolver" />
          </div>
        </BlueprintGrid>
      </section>

      {/* Footer */}
      <Footer columns={footerColumns} />
    </div>
  );
}
