import { describe, expect, test } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import yaml from "js-yaml";

const ROOT = path.resolve(import.meta.dir, "..", "..");
const CI_PATH = path.join(ROOT, ".github/workflows/ci.yml");
const REPOSITORY_URL = "git+https://github.com/marginallyuseful/soll.git";
const PUBLISH_ACTION = "./.github/actions/publish-npm";
const PROVENANCE_FOR_PUSH = "${{ github.event_name != 'pull_request' }}";
const TOKEN_FOR_PULL_REQUESTS_ONLY =
  "${{ github.event_name == 'pull_request' && secrets.GITHUB_TOKEN || '' }}";
const SETUP_NODE = "actions/setup-node@";

interface Step {
  name?: string;
  uses?: string;
  with?: Record<string, string>;
  env?: Record<string, string>;
}

interface Job {
  "runs-on"?: string;
  if?: string;
  permissions?: Record<string, string>;
  steps?: Step[];
}

const ciText = fs.readFileSync(CI_PATH, "utf8");
const ci = yaml.load(ciText) as { jobs: Record<string, Job> };

const publishJobs = Object.entries(ci.jobs).filter(([, job]) =>
  (job.steps ?? []).some((step) => step.uses === PUBLISH_ACTION),
);

function publishableManifests(): string[] {
  const workspaceDirs = fs
    .readdirSync(path.join(ROOT, "packages"), { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => path.join("packages", entry.name));
  return [...workspaceDirs, "crates/napi"]
    .map((dir) => path.join(dir, "package.json"))
    .filter((file) => fs.existsSync(path.join(ROOT, file)))
    .filter((file) => !JSON.parse(fs.readFileSync(path.join(ROOT, file), "utf8")).private);
}

describe("npm trusted publishing", () => {
  test("ci.yml has publish jobs", () => {
    expect(publishJobs.map(([name]) => name).sort()).toEqual(["publish-npm", "publish-npm-cli"]);
  });

  for (const [name, job] of publishJobs) {
    test(`${name} grants id-token: write`, () => {
      expect(job.permissions?.["id-token"]).toBe("write");
    });

    test(`${name} runs on a GitHub-hosted runner`, () => {
      expect(job["runs-on"]).toBe("ubuntu-latest");
    });

    test(`${name} sets up Node 24`, () => {
      const setups = (job.steps ?? []).filter((step) => step.uses?.startsWith(SETUP_NODE));
      expect(setups.map((step) => String(step.with?.["node-version"]))).toEqual(["24"]);
    });

    test(`${name} gives an npm token to pull requests only`, () => {
      const tokens = (job.steps ?? []).flatMap((step) =>
        step.env?.NODE_AUTH_TOKEN === undefined ? [] : [step.env.NODE_AUTH_TOKEN],
      );
      expect(tokens.filter((token) => token !== TOKEN_FOR_PULL_REQUESTS_ONLY)).toEqual([]);
    });

    test(`${name} asks for provenance on non-PR events`, () => {
      const actionSteps = (job.steps ?? []).filter((step) => step.uses === PUBLISH_ACTION);
      for (const step of actionSteps) {
        expect(step.with?.provenance).toBe(PROVENANCE_FOR_PUSH);
      }
    });
  }

  test("no job trigger has a backslash in a contains pattern", () => {
    const withBackslash = Object.entries(ci.jobs)
      .filter(([, job]) => job.if?.includes("\\"))
      .map(([name]) => name);
    expect(withBackslash).toEqual([]);
  });

  test("check-npm-publish has a trigger", () => {
    expect(ci.jobs["check-npm-publish"]?.if).toBeDefined();
  });

  test("ci.yml does not mention NPM_TOKEN", () => {
    const lines = ciText.split("\n").filter((line) => line.includes("NPM_TOKEN"));
    expect(lines).toEqual([]);
  });

  for (const manifest of publishableManifests()) {
    test(`${manifest} has the repository url`, () => {
      const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, manifest), "utf8"));
      expect(pkg.repository?.url).toBe(REPOSITORY_URL);
    });
  }
});
