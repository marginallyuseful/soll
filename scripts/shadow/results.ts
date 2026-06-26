/**
 * Test result parsers for JUnit XML and TAP output.
 *
 * These parsers are trust-critical: every downstream soundness number
 * derives from correctly parsed test results. They normalize different
 * test runner formats into a common TestResult[] representation.
 *
 * JUnit XML parser reads <testcase> elements and maps status based on
 * child elements (<failure>/<error> -> fail, <skipped> -> skip, else pass).
 * Test id is `${classname}#${name}` if classname is present, else just name.
 *
 * TAP parser handles TAP14 (node:test format): ok/not ok lines with test
 * descriptions. A `# SKIP` or `# skip` directive marks a skip.
 */

import type { TestResult, TestStatus } from "./types.ts";

/**
 * Extract an XML attribute value from a tag string.
 * Returns the first match for the given attribute name.
 * Uses word boundary to avoid matching partial attribute names
 * (e.g., "name" should not match inside "classname").
 */
function extractAttribute(tag: string, attrName: string): string | null {
  const pattern = new RegExp(`\\b${attrName}=["']([^"']*)["']`);
  const match = pattern.exec(tag);
  return match ? match[1] : null;
}

/**
 * Parse JUnit XML output into normalized test results.
 *
 * Extracts all <testcase> elements and maps them to TestResult objects.
 * Test id composition: if classname attribute exists, use `classname#name`,
 * otherwise use just the name attribute.
 *
 * Status determination:
 * - fail: has <failure> or <error> child element
 * - skip: has <skipped> child element
 * - pass: no failure/error/skip children
 *
 * @param xml - JUnit XML string (well-formed)
 * @returns Array of TestResult objects in document order
 */
export function parseJUnit(xml: string): TestResult[] {
  const results: TestResult[] = [];
  
  const testcasePattern = /<testcase\s+[^>]*>/g;
  let match: RegExpExecArray | null;
  
  while ((match = testcasePattern.exec(xml)) !== null) {
    const openingTag = match[0];
    const startIndex = match.index;
    
    const classname = extractAttribute(openingTag, "classname");
    const name = extractAttribute(openingTag, "name");
    
    if (!name) {
      continue;
    }
    
    const id = classname ? `${classname}#${name}` : name;
    
    const isSelfClosing = openingTag.endsWith("/>");
    let testcaseContent: string;
    
    if (isSelfClosing) {
      testcaseContent = openingTag;
    } else {
      const closingIndex = xml.indexOf("</testcase>", startIndex);
      testcaseContent = closingIndex !== -1 
        ? xml.slice(startIndex, closingIndex + 11)
        : xml.slice(startIndex);
    }
    
    let status: TestStatus = "pass";
    if (testcaseContent.includes("<failure") || testcaseContent.includes("<error")) {
      status = "fail";
    } else if (testcaseContent.includes("<skipped")) {
      status = "skip";
    }
    
    results.push({ id, status });
  }
  
  return results;
}

/**
 * Parse TAP (Test Anything Protocol) output into normalized test results.
 *
 * Handles TAP14 format as emitted by node:test. Parses lines matching:
 * - `ok N - description` -> pass (unless # SKIP directive)
 * - `not ok N - description` -> fail
 * - `# SKIP` or `# skip` directive marks test as skip
 *
 * Test id is extracted from the description portion after the hyphen.
 * Empty TAP (1..0) returns an empty array.
 *
 * @param tap - TAP output string
 * @returns Array of TestResult objects in test order
 */
export function parseTap(tap: string): TestResult[] {
  const results: TestResult[] = [];
  const lines = tap.split("\n");
  
  const testLinePattern = /^(not )?ok\s+\d+\s*-\s*(.+)$/;
  
  for (const line of lines) {
    const trimmed = line.trim();
    const match = testLinePattern.exec(trimmed);
    
    if (!match) {
      continue;
    }
    
    const isNotOk = match[1] !== undefined;
    const description = match[2];
    
    const hasSkipDirective = /#\s*(?:SKIP|skip)\b/i.test(description);
    
    const idMatch = description.match(/^(.+?)(?:\s*#\s*(?:SKIP|skip)\b.*)?$/i);
    const id = idMatch ? idMatch[1].trim() : description.trim();
    
    let status: TestStatus;
    if (hasSkipDirective) {
      status = "skip";
    } else if (isNotOk) {
      status = "fail";
    } else {
      status = "pass";
    }
    
    results.push({ id, status });
  }
  
  return results;
}
