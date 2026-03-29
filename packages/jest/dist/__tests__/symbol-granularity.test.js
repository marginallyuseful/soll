"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
const symbol_granularity_1 = require("../symbol-granularity");
describe("symbol_granularity — buildTestNamePattern", () => {
    test("symbol_granularity empty list returns never-matching pattern", () => {
        expect((0, symbol_granularity_1.buildTestNamePattern)([])).toBe("$^");
    });
    test("symbol_granularity single name returns escaped pattern", () => {
        const pattern = (0, symbol_granularity_1.buildTestNamePattern)(["logs messages"]);
        expect(pattern).toContain("logs messages");
    });
    test("symbol_granularity multiple names joined with pipe", () => {
        const pattern = (0, symbol_granularity_1.buildTestNamePattern)(["test one", "test two"]);
        expect(pattern).toContain("|");
        expect(pattern).toContain("test one");
        expect(pattern).toContain("test two");
    });
    test("symbol_granularity special chars in test names are escaped", () => {
        const pattern = (0, symbol_granularity_1.buildTestNamePattern)(["handles (error)"]);
        expect(pattern).toContain("\\(error\\)");
    });
    test("symbol_granularity pattern matches the test name", () => {
        const pattern = (0, symbol_granularity_1.buildTestNamePattern)(["my test case"]);
        expect(new RegExp(pattern).test("my test case")).toBe(true);
    });
    test("symbol_granularity pattern does not match other names", () => {
        const pattern = (0, symbol_granularity_1.buildTestNamePattern)(["test A"]);
        expect(new RegExp(pattern).test("test B")).toBe(false);
    });
});
describe("symbol_granularity — computeSymbolGranularityResult", () => {
    const makeCases = (...args) => args.map((a) => ({ ...a, symbols: [] }));
    test("symbol_granularity result has correct shape", () => {
        const result = (0, symbol_granularity_1.computeSymbolGranularityResult)({
            affectedTestCases: makeCases({ file: "a.test.ts", name: "test A", kind: "test" }),
            totalTestFileCount: 5,
        });
        expect(result).toHaveProperty("testPathPattern");
        expect(result).toHaveProperty("testNamePattern");
        expect(result).toHaveProperty("affectedTestFiles");
        expect(result).toHaveProperty("affectedTestCases");
        expect(result).toHaveProperty("skipped");
    });
    test("symbol_granularity deduplicates affected file paths", () => {
        const cases = makeCases({ file: "a.test.ts", name: "test 1", kind: "test" }, { file: "a.test.ts", name: "test 2", kind: "test" }, { file: "b.test.ts", name: "test 3", kind: "test" });
        const result = (0, symbol_granularity_1.computeSymbolGranularityResult)({
            affectedTestCases: cases,
            totalTestFileCount: 10,
        });
        expect(result.affectedTestFiles.length).toBe(2);
    });
    test("symbol_granularity skipped = total - unique affected files", () => {
        const cases = makeCases({ file: "a.test.ts", name: "t1", kind: "test" }, { file: "b.test.ts", name: "t2", kind: "test" });
        const result = (0, symbol_granularity_1.computeSymbolGranularityResult)({
            affectedTestCases: cases,
            totalTestFileCount: 10,
        });
        expect(result.skipped).toBe(8);
    });
    test("symbol_granularity testNamePattern contains all test names", () => {
        const cases = makeCases({ file: "a.test.ts", name: "formats data", kind: "test" }, { file: "b.test.ts", name: "handles errors", kind: "it" });
        const result = (0, symbol_granularity_1.computeSymbolGranularityResult)({
            affectedTestCases: cases,
            totalTestFileCount: 5,
        });
        expect(result.testNamePattern).toContain("formats data");
        expect(result.testNamePattern).toContain("handles errors");
    });
    test("symbol_granularity empty cases returns no-op patterns", () => {
        const result = (0, symbol_granularity_1.computeSymbolGranularityResult)({
            affectedTestCases: [],
            totalTestFileCount: 5,
        });
        expect(result.testPathPattern).toBe("$^");
        expect(result.testNamePattern).toBe("$^");
        expect(result.skipped).toBe(5);
    });
    test("symbol_granularity affectedTestCases passed through", () => {
        const cases = [
            { file: "a.test.ts", name: "test A", kind: "test", symbols: ["foo"] },
        ];
        const result = (0, symbol_granularity_1.computeSymbolGranularityResult)({
            affectedTestCases: cases,
            totalTestFileCount: 3,
        });
        expect(result.affectedTestCases).toHaveLength(1);
        expect(result.affectedTestCases[0].name).toBe("test A");
        expect(result.affectedTestCases[0].symbols).toContain("foo");
    });
});
//# sourceMappingURL=symbol-granularity.test.js.map