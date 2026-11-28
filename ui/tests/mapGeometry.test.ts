import { expect, it } from "vitest";
import { perimeter } from "../src/mapGeometry";
it("removes interior edges between adjacent runs and preserves concave room boundaries", () => {
  const edges = perimeter([0, 0, 2, 2, 0, 2, 0, 1, 1, 2, 1, 2]);
  expect(edges).toContainEqual([0, 0, 4, 0]);
  expect(edges).toContainEqual([1, 1, 2, 1]);
  expect(edges).not.toContainEqual([0, 1, 4, 1]);
  expect(edges).toContainEqual([0, 2, 1, 2]);
  expect(edges).toContainEqual([2, 2, 4, 2]);
});
