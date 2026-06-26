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
 * Decode XML entities in a string.
 *
 * Handles the five standard XML entities: &lt; &gt; &quot; &apos; &amp;
 * Decodes &amp; last to correctly handle double-encoded entities like &amp;lt;
 *
 * @param s - String potentially containing XML entities
 * @returns Decoded string
 */
function decodeXmlEntities(s: string): string {
  return s
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&amp;/g, "&");
}

/**
 * Extract an XML attribute value from a tag string.
 * Returns the first match for the given attribute name.
 * Uses word boundary to avoid matching partial attribute names
 * (e.g., "name" should not match inside "classname").
 */
function extractAttribute(tag: string, attrName: string): string | null {
  const pattern = new RegExp(`\\b${attrName}=["']([^"']*)["']`);
  const match = pattern.exec(tag);
  return match ? decodeXmlEntities(match[1]) : null;
}

/**
 * Parse JUnit XML output into normalized test results.
 *
 * Extracts all <testcase> elements and maps them to TestResult objects.
 * Test id composition: if classname attribute exists and is non-empty,
 * use `classname#name`, otherwise use just the name attribute.
 *
 * Status determination:
 * - fail: has <failure> or <error> child element
 * - skip: has <skipped> child element
 * - pass: no failure/error/skip children
 *
 * Throws on malformed XML:
 * - Unclosed <testcase> element (not self-closing, no closing tag)
 * - Missing name attribute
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
      throw new Error("malformed JUnit: <testcase> missing name attribute");
    }
    
    const id = classname && classname.trim().length > 0 
      ? `${classname}#${name}` 
      : name;
    
    const isSelfClosing = /\/>\s*$/.test(openingTag);
    let testcaseContent: string;
    
    if (isSelfClosing) {
      testcaseContent = openingTag;
    } else {
      const closingIndex = xml.indexOf("</testcase>", startIndex);
      if (closingIndex === -1) {
        throw new Error("malformed JUnit: unclosed <testcase>");
      }
      testcaseContent = xml.slice(startIndex, closingIndex + 11);
    }
    
    let status: TestStatus = "pass";
    if (/<failure[\s>/]/.test(testcaseContent) || /<error[\s>/]/.test(testcaseContent)) {
      status = "fail";
    } else if (/<skipped[\s>/]/.test(testcaseContent)) {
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
 * - `ok N` or `ok N - description` -> pass (unless # SKIP directive)
 * - `not ok N` or `not ok N - description` -> fail
 * - `# SKIP` or `# skip` directive marks test as skip
 *
 * Test id is extracted from the description if present, otherwise the test
 * number is used as a stable identifier.
 * Empty TAP (1..0) returns an empty array.
 *
 * @param tap - TAP output string
 * @returns Array of TestResult objects in test order
 */
export function parseTap(tap: string): TestResult[] {
  const results: TestResult[] = [];
  const lines = tap.split("\n");
  
  const testLinePattern = /^(not )?ok\s+(\d+)(?:\s*-\s*(.+))?$/;
  
  for (const line of lines) {
    const trimmed = line.trim();
    const match = testLinePattern.exec(trimmed);
    
    if (!match) {
      continue;
    }
    
    const isNotOk = match[1] !== undefined;
    const testNumber = match[2];
    const description = match[3];
    
    const hasSkipDirective = /#\s*skip\b/i.test(description || "");
    
    let id: string;
    if (description) {
      const idMatch = description.match(/^(.+?)(?:\s*#\s*skip\b.*)?$/i);
      id = idMatch ? idMatch[1].trim() : description.trim();
    } else {
      id = testNumber;
    }
    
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
