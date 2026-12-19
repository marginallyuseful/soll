import { expect, test } from "vitest";
import { a as renamed } from "../src/alias-barrel";

test("alias", () => {
  expect(renamed).toBe(1);
});
