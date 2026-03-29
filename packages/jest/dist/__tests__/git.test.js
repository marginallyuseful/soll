"use strict";
var __createBinding = (this && this.__createBinding) || (Object.create ? (function(o, m, k, k2) {
    if (k2 === undefined) k2 = k;
    var desc = Object.getOwnPropertyDescriptor(m, k);
    if (!desc || ("get" in desc ? !m.__esModule : desc.writable || desc.configurable)) {
      desc = { enumerable: true, get: function() { return m[k]; } };
    }
    Object.defineProperty(o, k2, desc);
}) : (function(o, m, k, k2) {
    if (k2 === undefined) k2 = k;
    o[k2] = m[k];
}));
var __setModuleDefault = (this && this.__setModuleDefault) || (Object.create ? (function(o, v) {
    Object.defineProperty(o, "default", { enumerable: true, value: v });
}) : function(o, v) {
    o["default"] = v;
});
var __importStar = (this && this.__importStar) || (function () {
    var ownKeys = function(o) {
        ownKeys = Object.getOwnPropertyNames || function (o) {
            var ar = [];
            for (var k in o) if (Object.prototype.hasOwnProperty.call(o, k)) ar[ar.length] = k;
            return ar;
        };
        return ownKeys(o);
    };
    return function (mod) {
        if (mod && mod.__esModule) return mod;
        var result = {};
        if (mod != null) for (var k = ownKeys(mod), i = 0; i < k.length; i++) if (k[i] !== "default") __createBinding(result, mod, k[i]);
        __setModuleDefault(result, mod);
        return result;
    };
})();
Object.defineProperty(exports, "__esModule", { value: true });
const child_process_1 = require("child_process");
const fs = __importStar(require("fs"));
const os = __importStar(require("os"));
const path = __importStar(require("path"));
const git_1 = require("../git");
/** Creates a temp git repo and returns its path. Caller must clean up. */
function createTempRepo() {
    const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "file-scopr-git-test-")));
    (0, child_process_1.execSync)("git init", { cwd: dir, stdio: "ignore" });
    (0, child_process_1.execSync)('git config user.email "test@test.com"', { cwd: dir, stdio: "ignore" });
    (0, child_process_1.execSync)('git config user.name "Test"', { cwd: dir, stdio: "ignore" });
    // Create initial commit on main
    fs.writeFileSync(path.join(dir, "init.txt"), "init");
    (0, child_process_1.execSync)("git add . && git commit -m 'init'", { cwd: dir, stdio: "ignore" });
    return dir;
}
describe("git — getDefaultBranch", () => {
    let repo;
    beforeEach(() => {
        repo = createTempRepo();
    });
    afterEach(() => {
        fs.rmSync(repo, { recursive: true, force: true });
    });
    test("git detects 'main' as default branch when it exists", () => {
        // createTempRepo creates on the default branch (usually 'main')
        const branch = (0, child_process_1.execSync)("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
        // Rename to main if not already
        if (branch !== "main") {
            (0, child_process_1.execSync)("git branch -m main", { cwd: repo, stdio: "ignore" });
        }
        expect((0, git_1.getDefaultBranch)(repo)).toBe("main");
    });
    test("git detects 'master' as default branch when main does not exist", () => {
        (0, child_process_1.execSync)("git branch -m master", { cwd: repo, stdio: "ignore" });
        expect((0, git_1.getDefaultBranch)(repo)).toBe("master");
    });
});
describe("git — getMergeBase", () => {
    let repo;
    beforeEach(() => {
        repo = createTempRepo();
    });
    afterEach(() => {
        fs.rmSync(repo, { recursive: true, force: true });
    });
    test("git getMergeBase returns a commit hash", () => {
        const currentBranch = (0, child_process_1.execSync)("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
        // Create a feature branch from main
        (0, child_process_1.execSync)("git checkout -b feature", { cwd: repo, stdio: "ignore" });
        fs.writeFileSync(path.join(repo, "feature.txt"), "feature");
        (0, child_process_1.execSync)("git add . && git commit -m 'feature'", { cwd: repo, stdio: "ignore" });
        const mergeBase = (0, git_1.getMergeBase)(repo, currentBranch);
        expect(mergeBase).toMatch(/^[0-9a-f]{40}$/);
    });
    test("git getMergeBase returns the fork point", () => {
        const currentBranch = (0, child_process_1.execSync)("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
        const initialCommit = (0, child_process_1.execSync)("git rev-parse HEAD", { cwd: repo, encoding: "utf-8" }).trim();
        // Add another commit to main
        fs.writeFileSync(path.join(repo, "main-only.txt"), "main");
        (0, child_process_1.execSync)("git add . && git commit -m 'main-only'", { cwd: repo, stdio: "ignore" });
        const forkPoint = (0, child_process_1.execSync)("git rev-parse HEAD", { cwd: repo, encoding: "utf-8" }).trim();
        // Create feature branch and add commit
        (0, child_process_1.execSync)("git checkout -b feature", { cwd: repo, stdio: "ignore" });
        fs.writeFileSync(path.join(repo, "feature.txt"), "feature");
        (0, child_process_1.execSync)("git add . && git commit -m 'feature'", { cwd: repo, stdio: "ignore" });
        const mergeBase = (0, git_1.getMergeBase)(repo, currentBranch);
        expect(mergeBase).toBe(forkPoint);
    });
});
describe("git — getChangedFiles", () => {
    let repo;
    beforeEach(() => {
        repo = createTempRepo();
    });
    afterEach(() => {
        fs.rmSync(repo, { recursive: true, force: true });
    });
    test("git getChangedFiles returns empty array when nothing changed", () => {
        const files = (0, git_1.getChangedFiles)(repo);
        expect(files).toEqual([]);
    });
    test("git getChangedFiles detects committed changes on a feature branch", () => {
        const currentBranch = (0, child_process_1.execSync)("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
        (0, child_process_1.execSync)("git checkout -b feature", { cwd: repo, stdio: "ignore" });
        fs.writeFileSync(path.join(repo, "new-file.ts"), "export const x = 1;");
        (0, child_process_1.execSync)("git add . && git commit -m 'add new-file'", { cwd: repo, stdio: "ignore" });
        const files = (0, git_1.getChangedFiles)(repo, currentBranch);
        expect(files).toContain(path.join(repo, "new-file.ts"));
    });
    test("git getChangedFiles detects uncommitted changes", () => {
        fs.writeFileSync(path.join(repo, "uncommitted.ts"), "export const y = 2;");
        const files = (0, git_1.getChangedFiles)(repo);
        expect(files).toContain(path.join(repo, "uncommitted.ts"));
    });
    test("git getChangedFiles deduplicates files changed in both committed and uncommitted", () => {
        const currentBranch = (0, child_process_1.execSync)("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
        (0, child_process_1.execSync)("git checkout -b feature", { cwd: repo, stdio: "ignore" });
        fs.writeFileSync(path.join(repo, "shared.ts"), "v1");
        (0, child_process_1.execSync)("git add . && git commit -m 'add shared'", { cwd: repo, stdio: "ignore" });
        // Also modify it as uncommitted
        fs.writeFileSync(path.join(repo, "shared.ts"), "v2");
        const files = (0, git_1.getChangedFiles)(repo, currentBranch);
        const occurrences = files.filter((f) => f === path.join(repo, "shared.ts"));
        expect(occurrences).toHaveLength(1);
    });
    test("git getChangedFiles detects staged but uncommitted modifications", () => {
        // Modify a tracked file and stage it (no commit)
        fs.writeFileSync(path.join(repo, "init.txt"), "modified");
        (0, child_process_1.execSync)("git add .", { cwd: repo, stdio: "ignore" });
        const files = (0, git_1.getChangedFiles)(repo);
        expect(files).toContain(path.join(repo, "init.txt"));
    });
    test("git getChangedFiles returns absolute paths when cwd is provided", () => {
        fs.writeFileSync(path.join(repo, "abs.ts"), "export const z = 3;");
        const files = (0, git_1.getChangedFiles)(repo);
        // Files should be absolute paths
        for (const f of files) {
            expect(path.isAbsolute(f)).toBe(true);
        }
    });
});
//# sourceMappingURL=git.test.js.map