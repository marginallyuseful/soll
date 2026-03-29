"use strict";
/**
 * Git helpers for detecting changed files via merge-base diff.
 *
 * All functions accept a `cwd` parameter for testability and to support
 * monorepo setups where the Jest project root differs from the git root.
 */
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
exports.getDefaultBranch = getDefaultBranch;
exports.getMergeBase = getMergeBase;
exports.getChangedFiles = getChangedFiles;
const child_process_1 = require("child_process");
const fs = __importStar(require("fs"));
const path = __importStar(require("path"));
/**
 * Detects the default branch of the repository (`main` or `master`).
 *
 * Checks local branch names — returns `"main"` if it exists, otherwise
 * falls back to `"master"`.
 */
function getDefaultBranch(cwd) {
    const output = (0, child_process_1.execSync)("git branch --list --format='%(refname:short)'", {
        cwd,
        encoding: "utf-8",
    });
    const branchNames = output.split("\n").filter(Boolean);
    if (branchNames.includes("main")) {
        return "main";
    }
    return "master";
}
/**
 * Returns the merge-base commit hash between HEAD and the given branch.
 *
 * This is the most recent common ancestor — the point where the current
 * branch diverged from `branch`.
 */
function getMergeBase(cwd, branch) {
    return (0, child_process_1.execSync)(`git merge-base HEAD ${branch}`, {
        cwd,
        encoding: "utf-8",
    }).trim();
}
/**
 * Returns the list of files changed since the merge-base with the default branch,
 * plus any uncommitted changes. All paths are returned as absolute paths.
 *
 * Combines:
 * 1. `git diff --name-only <merge-base>...HEAD` — committed changes on the branch
 * 2. `git diff --name-only HEAD` — staged + unstaged uncommitted changes
 * 3. Untracked files via `git ls-files --others --exclude-standard`
 *
 * @param cwd - Working directory (must be inside the git repo)
 * @param defaultBranch - Override the default branch detection (for testing)
 */
function getChangedFiles(cwd, defaultBranch) {
    const branch = defaultBranch ?? getDefaultBranch(cwd);
    const gitRoot = fs.realpathSync((0, child_process_1.execSync)("git rev-parse --show-toplevel", {
        cwd,
        encoding: "utf-8",
    }).trim());
    const files = new Set();
    // Committed changes since merge-base
    try {
        const mergeBase = getMergeBase(cwd, branch);
        const committed = (0, child_process_1.execSync)(`git diff --name-only ${mergeBase}...HEAD`, {
            cwd,
            encoding: "utf-8",
        });
        for (const f of committed.split("\n").filter(Boolean)) {
            files.add(f);
        }
    }
    catch {
        // merge-base fails when HEAD is the same as branch (no divergence) — that's fine
    }
    // Uncommitted changes (staged + unstaged)
    const uncommitted = (0, child_process_1.execSync)("git diff --name-only HEAD", {
        cwd,
        encoding: "utf-8",
    });
    for (const f of uncommitted.split("\n").filter(Boolean)) {
        files.add(f);
    }
    // Untracked files
    const untracked = (0, child_process_1.execSync)("git ls-files --others --exclude-standard", {
        cwd,
        encoding: "utf-8",
    });
    for (const f of untracked.split("\n").filter(Boolean)) {
        files.add(f);
    }
    // Convert to absolute paths
    return [...files].map((f) => path.resolve(gitRoot, f));
}
//# sourceMappingURL=git.js.map