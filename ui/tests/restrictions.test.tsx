import React from "react";
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import RestrictionPanel from "../src/RestrictionPanel";
import Tools from "../src/Tools";
import {
  fromCapability,
  isValid,
  Restriction,
  toCapability,
} from "../src/restrictions";
import { points, translate } from "../src/api";
afterEach(cleanup);
const t = (s: string) => translate("en", s);
const map = {
  pixelSize: 5,
  size: { x: 400, y: 300 },
  layers: [],
  entities: [],
};
const area: Restriction = { kind: "regular", x1: 10, y1: 20, x2: 60, y2: 80 };
it("keeps every existing restriction through a load and save", () => {
  const stored = {
    virtualWalls: [{ points: { pA: { x: 90, y: 10 }, pB: { x: 20, y: 40 } } }],
    restrictedZones: [
      { type: "regular", points: points(area) },
      { type: "mop", points: points({ x1: 100, y1: 100, x2: 150, y2: 120 }) },
    ],
  };
  expect(toCapability(fromCapability(stored))).toEqual(stored);
});
it("rejects flat areas and the outermost map edge", () => {
  expect(isValid(area, map)).toBe(true);
  expect(isValid({ ...area, x2: 10 }, map)).toBe(false);
  expect(isValid({ ...area, x2: 400 }, map)).toBe(false);
  expect(isValid({ ...area, kind: "wall", x2: 10 }, map)).toBe(true);
});
it("adds and removes areas and only saves changes", () => {
  const change = vi.fn();
  const props = {
    t,
    map,
    change,
    list: [area],
    kind: "mop" as const,
    setKind: vi.fn(),
    disabled: false,
    save: vi.fn(),
  };
  const { rerender } = render(<RestrictionPanel {...props} dirty={false} />);
  const save = () =>
    screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;
  expect(save().disabled).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Add" }));
  expect(change).toHaveBeenLastCalledWith([
    area,
    { kind: "mop", x1: 150, y1: 100, x2: 250, y2: 200 },
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Delete No-go zone 1" }));
  expect(change).toHaveBeenLastCalledWith([]);
  rerender(<RestrictionPanel {...props} dirty />);
  expect(save().disabled).toBe(false);
});
it("opens the map editor from the settings", () => {
  const drawRestrictions = vi.fn();
  render(
    <Tools
      caps={["CombinedVirtualRestrictionsCapability"]}
      t={t}
      disabled={false}
      run={async () => true}
      lang="en"
      setLang={() => {}}
      drawRestrictions={drawRestrictions}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "General" }));
  fireEvent.click(screen.getByRole("button", { name: /Restrictions/ }));
  expect(drawRestrictions).toHaveBeenCalledOnce();
});
