import React, { useState } from "react";
import { points } from "./api";
type Props = {
  id: string;
  data: any;
  t: (s: string) => string;
  disabled: boolean;
  write: (value: unknown) => Promise<void>;
  segments: { id: string; name: string }[];
};
export default function Editors({
  id,
  data,
  t,
  disabled,
  write,
  segments,
}: Props) {
  const [action, setAction] = useState("split_segment"),
    [a, first] = useState(segments[0]?.id || ""),
    [b, second] = useState(segments[1]?.id || "");
  const [name, setName] = useState(""),
    [mat, material] = useState("generic");
  const [bounds, bound] = useState({ x1: 0, y1: 0, x2: 50, y2: 50 }),
    [kind, setKind] = useState("regular");
  const [walls, setWalls] = useState<any[]>(data.virtualWalls || []),
    [zones, setZones] = useState<any[]>(data.restrictedZones || []);
  const format = (v: any) =>
    [v?.hour || 0, v?.minute || 0]
      .map((n) => String(n).padStart(2, "0"))
      .join(":");
  const [from, setFrom] = useState(format(data.start)),
    [to, setTo] = useState(format(data.end)),
    [enabled, enable] = useState(!!data.enabled);
  const time = (s: string) => {
    const [hour, minute] = s.split(":").map(Number);
    return { hour, minute };
  };
  function submit(e: React.FormEvent) {
    e.preventDefault();
    if (id === "DoNotDisturbCapability")
      void write({ enabled, start: time(from), end: time(to) });
    if (id === "CombinedVirtualRestrictionsCapability")
      void write({ virtualWalls: walls, restrictedZones: zones });
    if (id === "MapSegmentRenameCapability")
      void write({ action: "rename_segment", segment_id: a, name });
    if (id === "MapSegmentMaterialControlCapability")
      void write({ action: "set_material", segment_id: a, material: mat });
    if (id === "MapSegmentEditCapability")
      void write(
        action === "join_segments"
          ? { action, segment_a_id: a, segment_b_id: b }
          : {
              action,
              segment_id: a,
              pA: { x: bounds.x1, y: bounds.y1 },
              pB: { x: bounds.x2, y: bounds.y2 },
            },
      );
  }
  const select = (value: string, set: (s: string) => void) => (
    <select
      aria-label={t("room")}
      value={value}
      onChange={(e) => set(e.target.value)}
    >
      {segments.map((s) => (
        <option key={s.id} value={s.id}>
          {s.name || t("room") + " " + s.id}
        </option>
      ))}
    </select>
  );
  const coords = (
    <fieldset>
      <legend>{t("coordinates")}</legend>
      {(["x1", "y1", "x2", "y2"] as const).map((k) => (
        <label key={k}>
          {t(k)}
          <input
            type="number"
            min="0"
            max="65535"
            value={bounds[k]}
            onChange={(e) => bound({ ...bounds, [k]: +e.target.value })}
          />
        </label>
      ))}
    </fieldset>
  );
  return (
    <form onSubmit={submit}>
      {id === "DoNotDisturbCapability" ? (
        <>
          <label>
            {t("enabled")}
            <input
              type="checkbox"
              checked={enabled}
              onChange={(e) => enable(e.target.checked)}
            />
          </label>
          <label>
            {t("from")}
            <input
              type="time"
              required
              value={from}
              onChange={(e) => setFrom(e.target.value)}
            />
          </label>
          <label>
            {t("to")}
            <input
              type="time"
              required
              value={to}
              onChange={(e) => setTo(e.target.value)}
            />
          </label>
        </>
      ) : id === "CombinedVirtualRestrictionsCapability" ? (
        <>
          {[...walls, ...zones].map((r, i) => (
            <div key={i}>
              {t(r.type || "wall")}{" "}
              {Object.values(r.points || {})
                .map((v: any) => [v.x, v.y].join(","))
                .join(" · ")}{" "}
              <button
                type="button"
                onClick={() =>
                  i < walls.length
                    ? setWalls(walls.filter((_, n) => n !== i))
                    : setZones(zones.filter((_, n) => n !== i - walls.length))
                }
              >
                {t("remove")}
              </button>
            </div>
          ))}
          <label>
            {t("restrict")}
            <select value={kind} onChange={(e) => setKind(e.target.value)}>
              {["wall", "regular", "mop"].map((k) => (
                <option key={k} value={k}>
                  {t(k)}
                </option>
              ))}
            </select>
          </label>
          {coords}
          <button
            type="button"
            disabled={
              disabled ||
              (kind === "wall"
                ? walls.length
                : zones.filter((z) => z.type === kind).length) >= 10
            }
            onClick={() =>
              kind === "wall"
                ? setWalls([
                    ...walls,
                    {
                      points: {
                        pA: { x: bounds.x1, y: bounds.y1 },
                        pB: { x: bounds.x2, y: bounds.y2 },
                      },
                    },
                  ])
                : setZones([...zones, { type: kind, points: points(bounds) }])
            }
          >
            {t("new")}
          </button>
        </>
      ) : (
        <>
          {select(a, first)}
          {id === "MapSegmentRenameCapability" ? (
            <label>
              {t("name")}
              <input
                required
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </label>
          ) : id === "MapSegmentMaterialControlCapability" ? (
            <label>
              {t("material")}
              <select value={mat} onChange={(e) => material(e.target.value)}>
                {["generic", "wood", "tile"].map((k) => (
                  <option key={k} value={k}>
                    {t(k)}
                  </option>
                ))}
              </select>
            </label>
          ) : (
            <>
              <select
                aria-label={t("action")}
                value={action}
                onChange={(e) => setAction(e.target.value)}
              >
                <option value="split_segment">{t("split")}</option>
                <option value="join_segments">{t("join")}</option>
              </select>
              {action === "split_segment" ? coords : select(b, second)}
            </>
          )}
        </>
      )}
      <button disabled={disabled}>{t("save")}</button>
    </form>
  );
}
