import { expect, test } from "vitest";
import { local } from "../src/mixed";

test("mixed", () => {
  expect(local).toBe(1);
});
