import React, { useState } from "react";
import { RobotMap } from "./api";
import {
  isFull,
  isValid,
  Restriction,
  RestrictionKind,
  restrictionKinds,
  restrictionLabel,
} from "./restrictions";
type Props = {
  t: (key: string) => string;
  map: RobotMap | null;
  list: Restriction[] | null;
  change: (list: Restriction[]) => void;
  kind: RestrictionKind;
  setKind: (kind: RestrictionKind) => void;
  dirty: boolean;
  disabled: boolean;
  save: () => void;
};
export default function RestrictionPanel({
  t,
  map,
  list,
  change,
  kind,
  setKind,
  dirty,
  disabled,
  save,
}: Props) {
  const [coordinates, edit] = useState<number | null>(null);
  if (!list || !map) return <p>{t("loading")}</p>;
  function append() {
    const center = (size: number) =>
      Math.round(size / 2 / map!.pixelSize) * map!.pixelSize;
    const x = center(map!.size.x),
      y = center(map!.size.y);
    change([
      ...list!,
      { kind, x1: x - 50, y1: y - 50, x2: x + 50, y2: y + 50 },
    ]);
  }
  return (
    <>
      <section className="selectionInfo">
        <div className="mapTabs" role="group" aria-label={t("restrict")}>
          {restrictionKinds.map((k) => (
            <button
              key={k}
              aria-pressed={kind === k}
              onClick={() => setKind(k)}
            >
              {t(restrictionLabel(k))}
            </button>
          ))}
        </div>
        <div className="zoneTools">
          <button disabled={isFull(list, kind)} onClick={append}>
            {t("new")}
          </button>
        </div>
        {list.map((r, i) => {
          const name = t(restrictionLabel(r.kind));
          const width = Math.abs(r.x2 - r.x1),
            height = Math.abs(r.y2 - r.y1);
          return (
            <div className="zoneRow" key={i}>
              <button
                className="zoneTitle"
                aria-expanded={coordinates === i}
                onClick={() => edit(coordinates === i ? null : i)}
              >
                <b>{i + 1}</b>
                {name}{" "}
                <small>
                  {r.kind === "wall"
                    ? Math.round(Math.hypot(width, height))
                    : width + " × " + height}{" "}
                  cm
                </small>
              </button>
              <button
                aria-label={t("remove") + " " + name + " " + (i + 1)}
                onClick={() => {
                  change(list.filter((_, j) => j !== i));
                  edit(null);
                }}
              >
                ×
              </button>
              {coordinates === i && (
                <fieldset>
                  <legend>{t("coordinates")} (cm)</legend>
                  {(["x1", "y1", "x2", "y2"] as const).map((k) => (
                    <label key={k}>
                      {t(k)}
                      <input
                        type="number"
                        min={0}
                        step={map.pixelSize}
                        max={
                          (k[0] === "x" ? map.size.x : map.size.y) -
                          map.pixelSize
                        }
                        value={r[k]}
                        onChange={(e) =>
                          change(
                            list.map((old, j) =>
                              j === i
                                ? { ...old, [k]: Number(e.target.value) }
                                : old,
                            ),
                          )
                        }
                      />
                    </label>
                  ))}
                </fieldset>
              )}
            </div>
          );
        })}
      </section>
      <div className="selectionActions">
        <button
          className="primary"
          disabled={disabled || !dirty || !list.every((r) => isValid(r, map))}
          onClick={save}
        >
          {t("save")}
        </button>
      </div>
    </>
  );
}
