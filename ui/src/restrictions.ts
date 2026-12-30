import { points, RobotMap, Zone } from "./api";

export const restrictionKinds = ["regular", "mop", "wall"] as const;
export type RestrictionKind = (typeof restrictionKinds)[number];
export type Restriction = Zone & { kind: RestrictionKind };
export const restrictionLimit = 10;
export const restrictionLabel = (kind: string) =>
  kind === "mop" ? "noMopZone" : kind;

export function fromCapability(data: any): Restriction[] {
  const read = (kind: RestrictionKind, a: any, b: any): Restriction => ({
    kind,
    x1: a.x,
    y1: a.y,
    x2: b.x,
    y2: b.y,
  });
  return [
    ...data.restrictedZones.map((z: any) =>
      read(z.type, z.points.pA, z.points.pC),
    ),
    ...data.virtualWalls.map((w: any) =>
      read("wall", w.points.pA, w.points.pB),
    ),
  ];
}
// The capability replaces the complete set, so every restriction is sent.
export function toCapability(list: Restriction[]) {
  return {
    virtualWalls: list
      .filter((r) => r.kind === "wall")
      .map((r) => ({
        points: { pA: { x: r.x1, y: r.y1 }, pB: { x: r.x2, y: r.y2 } },
      })),
    restrictedZones: list
      .filter((r) => r.kind !== "wall")
      .map((r) => ({ type: r.kind, points: points(r) })),
  };
}
export const isFull = (list: Restriction[], kind: RestrictionKind) =>
  list.filter((r) => r.kind === kind).length >= restrictionLimit;

// The robot stores whole map cells and rejects the outermost map edge.
export function isValid(r: Restriction, map: RobotMap) {
  const inside = (v: number, size: number) =>
    v >= 0 && v <= size - map.pixelSize;
  return (
    [r.x1, r.x2].every((x) => inside(x, map.size.x)) &&
    [r.y1, r.y2].every((y) => inside(y, map.size.y)) &&
    (r.kind === "wall"
      ? r.x1 !== r.x2 || r.y1 !== r.y2
      : r.x1 < r.x2 && r.y1 < r.y2)
  );
}
