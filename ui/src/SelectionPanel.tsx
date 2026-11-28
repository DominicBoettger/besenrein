import React, { useState } from "react";
import { RobotMap, Zone } from "./api";
type Props = {
  t: (key: string) => string;
  mode: string;
  map: RobotMap | null;
  rooms: string[];
  toggleRoom: (id: string) => void;
  zones: Zone[];
  setZones: (z: Zone[]) => void;
  undo: () => void;
  canUndo: boolean;
  addZone: (z: Zone) => void;
  limits: { zones: number; passes: number };
  passes: number;
  setPasses: (n: number) => void;
  disabled: boolean;
  clean: () => void;
  save: () => void;
};
export default function SelectionPanel({
  t,
  mode,
  map,
  rooms,
  toggleRoom,
  zones,
  setZones,
  undo,
  canUndo,
  addZone,
  limits,
  passes,
  setPasses,
  disabled,
  clean,
  save,
}: Props) {
  const selectingRooms = mode === "rooms",
    count = selectingRooms ? rooms.length : zones.length;
  const segments = map?.layers.filter((l) => l.metaData.segmentId) || [];
  const [coordinates, edit] = useState<number | null>(null),
    [roomList, showRooms] = useState(true);
  const valid = selectingRooms
    ? rooms.every((id) => segments.some((s) => s.metaData.segmentId === id))
    : zones.every(
        (z) =>
          z.x1 < z.x2 &&
          z.y1 < z.y2 &&
          z.x1 >= 0 &&
          z.y1 >= 0 &&
          z.x2 <= (map?.size.x || 0) &&
          z.y2 <= (map?.size.y || 0),
      );
  function append() {
    if (!map) return;
    const picks =
      segments[zones.length % Math.max(segments.length, 1)]?.compressedPixels;
    const row = Math.floor((picks?.length || 0) / 6) * 3;
    const x1 = (picks?.[row] || 0) * map.pixelSize,
      y1 = (picks?.[row + 1] || 0) * map.pixelSize;
    addZone({
      x1,
      y1,
      x2: Math.min(map.size.x, x1 + 50),
      y2: Math.min(map.size.y, y1 + 50),
    });
    edit(zones.length);
  }
  return (
    <>
      <section className="selectionInfo">
        <div className="sectionHead">
          <h2>{t(mode)}</h2>
          <small>
            {count} / {selectingRooms ? segments.length : limits.zones}
          </small>
        </div>
        {selectingRooms ? (
          <>
            <ul className="selectedRooms">
              {rooms.map((id, i) => (
                <li key={id}>
                  <b>{i + 1}</b>
                  {segments.find((s) => s.metaData.segmentId === id)?.metaData
                    .name || t("room") + " " + id}
                  <small>{passes}×</small>
                  <button
                    aria-label={
                      t("remove") +
                      " " +
                      (segments.find((s) => s.metaData.segmentId === id)
                        ?.metaData.name || id)
                    }
                    onClick={() => toggleRoom(id)}
                  >
                    ×
                  </button>
                </li>
              ))}
            </ul>
            <details
              className="keyboardRooms"
              open={roomList}
              onToggle={(e) => showRooms(e.currentTarget.open)}
            >
              <summary>{t("choose")}</summary>{" "}
              <div className="roomChoices">
                {segments.map((s) => {
                  const id = s.metaData.segmentId!,
                    index = rooms.indexOf(id);
                  return (
                    <label key={id}>
                      <input
                        type="checkbox"
                        checked={index >= 0}
                        onChange={() => toggleRoom(id)}
                      />
                      <span className="choiceBadge" aria-hidden="true">
                        {index >= 0 ? index + 1 : ""}
                      </span>
                      {s.metaData.name || t("room") + " " + id}
                    </label>
                  );
                })}
              </div>
            </details>
          </>
        ) : (
          <>
            <div className="zoneTools">
              <button
                disabled={!map || zones.length >= limits.zones}
                onClick={append}
              >
                {t("new")}
              </button>
              <button
                disabled={!canUndo}
                onClick={() => {
                  undo();
                  edit(null);
                }}
              >
                {t("undo")}
              </button>
              <button
                disabled={!zones.length}
                onClick={() => {
                  setZones([]);
                  edit(null);
                }}
              >
                {t("clearSelection")}
              </button>
            </div>
            {zones.map((z, i) => (
              <div className="zoneRow" key={i}>
                <button
                  className="zoneTitle"
                  aria-expanded={coordinates === i}
                  onClick={() => edit(coordinates === i ? null : i)}
                >
                  <b>{i + 1}</b>
                  {t("zone")} {i + 1}
                </button>
                <button
                  aria-label={t("remove") + " " + t("zone") + " " + (i + 1)}
                  onClick={() => {
                    setZones(zones.filter((_, j) => j !== i));
                    edit(null);
                  }}
                >
                  ×
                </button>
                {coordinates === i && (
                  <fieldset>
                    <legend>{t("coordinates")}</legend>
                    {(["x1", "y1", "x2", "y2"] as const).map((k) => (
                      <label key={k}>
                        {t(k)}
                        <input
                          type="number"
                          min={0}
                          max={k[0] === "x" ? map?.size.x : map?.size.y}
                          value={z[k]}
                          onChange={(e) =>
                            setZones(
                              zones.map((r, j) =>
                                j === i
                                  ? { ...r, [k]: Number(e.target.value) }
                                  : r,
                              ),
                            )
                          }
                        />
                      </label>
                    ))}
                  </fieldset>
                )}
              </div>
            ))}
          </>
        )}
      </section>
      <div className="passesRow">
        <label htmlFor="job-passes">{t("sharedPasses")}</label>
        <button
          aria-label={t("fewerPasses")}
          disabled={passes <= 1}
          onClick={() => setPasses(passes - 1)}
        >
          −
        </button>
        <input
          id="job-passes"
          type="number"
          min={1}
          max={limits.passes}
          value={passes}
          onChange={(e) =>
            setPasses(
              Math.max(1, Math.min(limits.passes, e.target.valueAsNumber || 1)),
            )
          }
        />
        <button
          aria-label={t("morePasses")}
          disabled={passes >= limits.passes}
          onClick={() => setPasses(passes + 1)}
        >
          +
        </button>
      </div>
      <div className="selectionActions">
        <button
          className="primary"
          disabled={disabled || !count || !valid}
          onClick={clean}
        >
          {t("start")}
        </button>
        <button disabled={disabled || !count || !valid} onClick={save}>
          <span aria-hidden="true">☆ </span>
          {t("saveFav")}
        </button>
      </div>
    </>
  );
}
