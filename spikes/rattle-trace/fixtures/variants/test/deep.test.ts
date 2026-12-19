import { expect, test } from "vitest";
import { x } from "../src/outer";

test("deep", () => {
  expect(x).toBe(1);
});
