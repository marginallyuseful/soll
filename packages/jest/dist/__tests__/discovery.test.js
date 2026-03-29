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
const fs = __importStar(require("fs"));
const os = __importStar(require("os"));
const path = __importStar(require("path"));
const discovery_1 = require("../discovery");
/** Creates a temp directory with a tsconfig.json and source files. */
function createTempProject(opts) {
    const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "file-scopr-discovery-test-")));
    fs.writeFileSync(path.join(dir, "tsconfig.json"), JSON.stringify(opts.tsconfig, null, 2));
    for (const file of opts.files) {
        const filePath = path.join(dir, file);
        fs.mkdirSync(path.dirname(filePath), { recursive: true });
        fs.writeFileSync(filePath, `// ${file}`);
    }
    return dir;
}
describe("discovery — discoverSourceFiles", () => {
    let project;
    afterEach(() => {
        if (project) {
            fs.rmSync(project, { recursive: true, force: true });
        }
    });
    test("discovery finds .ts files matching tsconfig include", () => {
        project = createTempProject({
            tsconfig: {
                compilerOptions: { target: "ES2020" },
                include: ["src"],
            },
            files: ["src/index.ts", "src/utils.ts", "lib/other.ts"],
        });
        const files = (0, discovery_1.discoverSourceFiles)(project);
        expect(files).toContain(path.join(project, "src/index.ts"));
        expect(files).toContain(path.join(project, "src/utils.ts"));
        expect(files).not.toContain(path.join(project, "lib/other.ts"));
    });
    test("discovery finds .tsx files", () => {
        project = createTempProject({
            tsconfig: {
                compilerOptions: { target: "ES2020", jsx: "react" },
                include: ["src"],
            },
            files: ["src/App.tsx", "src/index.ts"],
        });
        const files = (0, discovery_1.discoverSourceFiles)(project);
        expect(files).toContain(path.join(project, "src/App.tsx"));
        expect(files).toContain(path.join(project, "src/index.ts"));
    });
    test("discovery respects exclude patterns", () => {
        project = createTempProject({
            tsconfig: {
                compilerOptions: { target: "ES2020" },
                include: ["src"],
                exclude: ["src/generated"],
            },
            files: ["src/index.ts", "src/generated/types.ts"],
        });
        const files = (0, discovery_1.discoverSourceFiles)(project);
        expect(files).toContain(path.join(project, "src/index.ts"));
        expect(files).not.toContain(path.join(project, "src/generated/types.ts"));
    });
    test("discovery returns absolute paths", () => {
        project = createTempProject({
            tsconfig: {
                compilerOptions: { target: "ES2020" },
                include: ["src"],
            },
            files: ["src/index.ts"],
        });
        const files = (0, discovery_1.discoverSourceFiles)(project);
        for (const f of files) {
            expect(path.isAbsolute(f)).toBe(true);
        }
    });
    test("discovery handles glob patterns in include", () => {
        project = createTempProject({
            tsconfig: {
                compilerOptions: { target: "ES2020" },
                include: ["src/**/*.ts"],
            },
            files: ["src/a.ts", "src/nested/b.ts", "other/c.ts"],
        });
        const files = (0, discovery_1.discoverSourceFiles)(project);
        expect(files).toContain(path.join(project, "src/a.ts"));
        expect(files).toContain(path.join(project, "src/nested/b.ts"));
        expect(files).not.toContain(path.join(project, "other/c.ts"));
    });
    test("discovery returns empty array when no files match", () => {
        project = createTempProject({
            tsconfig: {
                compilerOptions: { target: "ES2020" },
                include: ["nonexistent"],
            },
            files: ["src/index.ts"],
        });
        const files = (0, discovery_1.discoverSourceFiles)(project);
        expect(files).toEqual([]);
    });
    test("discovery returns empty array when tsconfig.json is missing", () => {
        project = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "file-scopr-discovery-test-")));
        // No tsconfig.json created
        const files = (0, discovery_1.discoverSourceFiles)(project);
        expect(files).toEqual([]);
    });
    test("discovery returns empty array when tsconfig.json has parse errors", () => {
        project = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "file-scopr-discovery-test-")));
        fs.writeFileSync(path.join(project, "tsconfig.json"), "NOT JSON");
        const files = (0, discovery_1.discoverSourceFiles)(project);
        expect(files).toEqual([]);
    });
    test("discovery uses default include when not specified", () => {
        project = createTempProject({
            tsconfig: {
                compilerOptions: { target: "ES2020" },
            },
            files: ["index.ts", "src/utils.ts"],
        });
        const files = (0, discovery_1.discoverSourceFiles)(project);
        // Without explicit include, TS includes all .ts files in the directory tree
        expect(files).toContain(path.join(project, "index.ts"));
        expect(files).toContain(path.join(project, "src/utils.ts"));
    });
});
//# sourceMappingURL=discovery.test.js.map