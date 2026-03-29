"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
const index_1 = require("../index");
describe("jest_scaffold — package exports and types", () => {
    test("jest_scaffold getAffectedTests is a function", () => {
        expect(typeof index_1.getAffectedTests).toBe("function");
    });
    test("jest_scaffold getAffectedTests returns AffectedTestResult shape", () => {
        const config = {
            root: "/tmp",
            include: ["a.ts", "b.ts"],
            changedFiles: ["a.ts"],
        };
        const result = (0, index_1.getAffectedTests)(config);
        expect(result).toHaveProperty("testPathPattern");
        expect(result).toHaveProperty("affectedTestFiles");
        expect(result).toHaveProperty("skipped");
        expect(typeof result.testPathPattern).toBe("string");
        expect(Array.isArray(result.affectedTestFiles)).toBe(true);
        expect(typeof result.skipped).toBe("number");
    });
    test("jest_scaffold skipped equals test file count when no files affected", () => {
        const config = {
            root: "/tmp",
            include: ["a.test.ts", "b.test.ts", "c.test.ts"],
            changedFiles: [],
        };
        const result = (0, index_1.getAffectedTests)(config);
        expect(result.skipped).toBe(3);
    });
    test("jest_scaffold empty testPathPattern when no affected tests", () => {
        const config = {
            root: "/tmp",
            include: [],
            changedFiles: [],
        };
        const result = (0, index_1.getAffectedTests)(config);
        expect(result.testPathPattern).toBe("$^");
        expect(result.affectedTestFiles).toEqual([]);
    });
    test("jest_scaffold optional fields have correct types when present", () => {
        const result = {
            testPathPattern: "foo.test.ts",
            affectedTestFiles: ["/path/to/foo.test.ts"],
            skipped: 5,
            testNamePattern: "my test",
            affectedTestCases: [
                {
                    file: "/path/to/foo.test.ts",
                    name: "my test",
                    kind: "test",
                    symbols: ["PLogger"],
                },
            ],
        };
        expect(result.testNamePattern).toBe("my test");
        expect(result.affectedTestCases).toHaveLength(1);
        expect(result.affectedTestCases[0].kind).toBe("test");
    });
    test("jest_scaffold only counts test files for skipped, not all files", () => {
        const config = {
            root: "/tmp",
            include: ["src/a.ts", "src/b.ts", "src/a.test.ts"],
            changedFiles: [],
        };
        const result = (0, index_1.getAffectedTests)(config);
        // Only a.test.ts matches the test pattern — non-test files don't count
        expect(result.skipped).toBe(1);
    });
    test("jest_scaffold test pattern anchors to end of path", () => {
        const config = {
            root: "/tmp",
            // "a.test.ts.bak" should NOT match the test pattern
            include: ["a.test.ts.bak", "b.test.ts"],
            changedFiles: [],
        };
        const result = (0, index_1.getAffectedTests)(config);
        expect(result.skipped).toBe(1);
    });
    test("jest_scaffold granularity option is accepted", () => {
        const config = {
            root: "/tmp",
            include: [],
            changedFiles: [],
            granularity: "symbol",
        };
        expect(() => (0, index_1.getAffectedTests)(config)).not.toThrow();
    });
});
//# sourceMappingURL=index.test.js.map