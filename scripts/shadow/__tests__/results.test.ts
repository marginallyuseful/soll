/**
 * Tests for test-result parsers (JUnit XML and TAP).
 *
 * These parsers are trust-critical: every soundness number derives from
 * correctly parsed test results. The fixtures exercise the contract:
 * - JUnit: pass (no failure/error/skip), fail (<failure> or <error>),
 *   skip (<skipped>), and classname+name id composition.
 * - TAP: ok/not ok lines plus `# SKIP` directives (node:test TAP14 shape).
 */

import { describe, expect, test } from "bun:test";
import { parseJUnit, parseTap } from "../results.ts";
import type { TestResult } from "../types.ts";

describe("parseJUnit", () => {
  test("parses pass, fail, skip, and classname+name composition", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="MyTests" tests="4">
    <testcase classname="com.example.MyClass" name="testPass" time="0.123" />
    <testcase classname="com.example.MyClass" name="testFail" time="0.456">
      <failure message="Expected true but got false" type="AssertionError">
        Stack trace here
      </failure>
    </testcase>
    <testcase classname="com.example.OtherClass" name="testError" time="0.001">
      <error message="Null pointer" type="NullPointerException">
        Stack trace here
      </error>
    </testcase>
    <testcase classname="com.example.SkipClass" name="testSkipped" time="0">
      <skipped />
    </testcase>
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([
      { id: "com.example.MyClass#testPass", status: "pass", file: "MyTests" },
      { id: "com.example.MyClass#testFail", status: "fail", file: "MyTests" },
      { id: "com.example.OtherClass#testError", status: "fail", file: "MyTests" },
      { id: "com.example.SkipClass#testSkipped", status: "skip", file: "MyTests" },
    ]);
  });

  test("handles testcase with no classname (just name as id)", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="Tests">
    <testcase name="my-test-name" time="0.1" />
    <testcase name="another test" time="0.2">
      <failure message="boom" />
    </testcase>
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([
      { id: "my-test-name", status: "pass", file: "Tests" },
      { id: "another test", status: "fail", file: "Tests" },
    ]);
  });

  test("handles empty test suite", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="Empty" tests="0" />
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([]);
  });

  test("decodes XML entities in name attribute", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="EntityTests">
    <testcase name="test &quot;q&quot;" time="0.1" />
    <testcase name="a &amp; b" time="0.1" />
    <testcase name="&lt;tag&gt;" time="0.1" />
    <testcase name="it&apos;s fine" time="0.1" />
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([
      { id: 'test "q"', status: "pass", file: "EntityTests" },
      { id: "a & b", status: "pass", file: "EntityTests" },
      { id: "<tag>", status: "pass", file: "EntityTests" },
      { id: "it's fine", status: "pass", file: "EntityTests" },
    ]);
  });

  test("throws on unclosed testcase element", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="Bad">
    <testcase name="test1" time="0.1">
    <testcase name="test2" time="0.1" />
  </testsuite>
</testsuites>`;

    expect(() => parseJUnit(xml)).toThrow("malformed JUnit: unclosed <testcase>");
  });

  test("throws on testcase missing name attribute", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="MissingName">
    <testcase classname="com.example.Test" time="0.1" />
  </testsuite>
</testsuites>`;

    expect(() => parseJUnit(xml)).toThrow("malformed JUnit: <testcase> missing name attribute");
  });

  test("does not treat encoded failure elements as real failures", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="EncodedText">
    <testcase name="test with text" time="0.1">
      <system-out>Output contains &lt;failure&gt; as text</system-out>
    </testcase>
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([{ id: "test with text", status: "pass", file: "EncodedText" }]);
  });

  test("treats empty classname as absent", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="EmptyClassname">
    <testcase classname="" name="my-test" time="0.1" />
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([{ id: "my-test", status: "pass", file: "EmptyClassname" }]);
  });

  test("handles self-closing testcase with whitespace before slash", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="Whitespace">
    <testcase name="test1" time="0.1"  />
    <testcase name="test2" time="0.1"   />
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([
      { id: "test1", status: "pass", file: "Whitespace" },
      { id: "test2", status: "pass", file: "Whitespace" },
    ]);
  });
});

describe("parseJUnit file attribution", () => {
  test("vitest shape: testsuite name as file path", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="packages/x/foo.test.ts" tests="2">
    <testcase name="test one" time="0.1" />
    <testcase name="test two" time="0.2">
      <failure message="boom" />
    </testcase>
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([
      { id: "test one", status: "pass", file: "packages/x/foo.test.ts" },
      { id: "test two", status: "fail", file: "packages/x/foo.test.ts" },
    ]);
  });

  test("jest-junit shape: testcase file attribute wins over describe-label suite name", () => {
    // jest-junit with JEST_JUNIT_ADD_FILE_ATTRIBUTE=true names the <testsuite>
    // after the top-level describe block (e.g. "useQuery()") and puts the real
    // path on each <testcase file=...>. The testcase file must win, otherwise a
    // failing test in such a suite gets a bogus file id (the describe label),
    // which soll can never select — a false soundness miss.
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="useQuery()" tests="2">
    <testcase name="with input" classname="useQuery() with input" file="test/react.test.tsx" time="0.1" />
    <testcase name="no input" classname="useQuery() no input" file="test/react.test.tsx" time="0.2">
      <failure message="boom" />
    </testcase>
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([
      { id: "useQuery() with input#with input", status: "pass", file: "test/react.test.tsx" },
      { id: "useQuery() no input#no input", status: "fail", file: "test/react.test.tsx" },
    ]);
  });

  test("mocha shape: testsuite file attribute (absolute path)", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="MySuite" file="/abs/path/foo.spec.ts" tests="1">
    <testcase name="my test" time="0.1" />
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([{ id: "my test", status: "pass", file: "/abs/path/foo.spec.ts" }]);
  });

  test("mocha nested: inner testsuite inherits file from outer", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="OuterSuite" file="/abs/foo.spec.ts" tests="0" />
  <testsuite name="when X" file="/abs/foo.spec.ts" tests="1">
    <testcase name="should work" time="0.1" />
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([{ id: "should work", status: "pass", file: "/abs/foo.spec.ts" }]);
  });

  test("multiple testsuites with different files", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="packages/a/test.ts" tests="1">
    <testcase name="test A" time="0.1" />
  </testsuite>
  <testsuite name="packages/b/test.ts" tests="1">
    <testcase name="test B" time="0.2" />
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([
      { id: "test A", status: "pass", file: "packages/a/test.ts" },
      { id: "test B", status: "pass", file: "packages/b/test.ts" },
    ]);
  });

  test("decodes XML entities in file attribute", () => {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="MySuite" file="/path/with &amp; ampersand.spec.ts" tests="1">
    <testcase name="test" time="0.1" />
  </testsuite>
</testsuites>`;

    const results = parseJUnit(xml);
    expect(results).toEqual([
      { id: "test", status: "pass", file: "/path/with & ampersand.spec.ts" },
    ]);
  });
});

describe("parseTap", () => {
  test("parses ok, not ok, and # SKIP directives", () => {
    const tap = `TAP version 14
1..4
ok 1 - should pass this test
not ok 2 - should fail this test
  ---
  operator: equal
  expected: true
  actual: false
  ...
ok 3 - should skip this test # SKIP temporarily disabled
ok 4 - another passing test
`;

    const results = parseTap(tap);
    expect(results).toEqual([
      { id: "should pass this test", status: "pass" },
      { id: "should fail this test", status: "fail" },
      { id: "should skip this test", status: "skip" },
      { id: "another passing test", status: "pass" },
    ]);
  });

  test("handles lowercase skip directive", () => {
    const tap = `TAP version 14
1..2
ok 1 - test one
ok 2 - test two # skip not ready yet
`;

    const results = parseTap(tap);
    expect(results).toEqual([
      { id: "test one", status: "pass" },
      { id: "test two", status: "skip" },
    ]);
  });

  test("handles test descriptions with hyphens and special chars", () => {
    const tap = `TAP version 14
1..3
ok 1 - my-test-name
not ok 2 - another test with spaces
ok 3 - test with unicode
`;

    const results = parseTap(tap);
    expect(results).toEqual([
      { id: "my-test-name", status: "pass" },
      { id: "another test with spaces", status: "fail" },
      { id: "test with unicode", status: "pass" },
    ]);
  });

  test("handles empty TAP (no tests)", () => {
    const tap = `TAP version 14
1..0
`;

    const results = parseTap(tap);
    expect(results).toEqual([]);
  });

  test("handles TAP without version header", () => {
    const tap = `1..2
ok 1 - test one
not ok 2 - test two
`;

    const results = parseTap(tap);
    expect(results).toEqual([
      { id: "test one", status: "pass" },
      { id: "test two", status: "fail" },
    ]);
  });

  test("handles test with no description", () => {
    const tap = `TAP version 14
1..3
ok 1
not ok 2
ok 3 - this one has a description
`;

    const results = parseTap(tap);
    expect(results).toEqual([
      { id: "1", status: "pass" },
      { id: "2", status: "fail" },
      { id: "this one has a description", status: "pass" },
    ]);
  });

  test("TAP results have no file field", () => {
    const tap = `TAP version 14
1..2
ok 1 - test one
not ok 2 - test two
`;

    const results = parseTap(tap);
    expect(results).toEqual([
      { id: "test one", status: "pass" },
      { id: "test two", status: "fail" },
    ]);
    expect(results[0].file).toBeUndefined();
    expect(results[1].file).toBeUndefined();
  });
});
