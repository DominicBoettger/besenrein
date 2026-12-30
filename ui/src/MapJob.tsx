import React from "react";
import { RobotMap } from "./api";
type Props = {
  map: RobotMap | null;
  status: string;
  caps: string[];
  disabled: boolean;
  t: (key: string) => string;
  basic: (action: string) => unknown;
  stopped?: boolean;
  selectMode: (view: string) => void;
};
export default function MapJob({
  map,
  status,
  caps,
  disabled,
  t,
  basic,
  selectMode,
  stopped,
}: Props) {
  const active =
    map?.layers.filter((l) => l.type === "segment" && l.metaData.active) || [];
  const obstacles = map?.entities.filter((e) => e.type === "obstacle") || [];
  const resting = ["idle", "docked"].includes(status);
  return (
    <>
      <section className="mapJobInfo">
        <h2>{t("obstacles")}</h2>
        <div className="mapPins">
          {obstacles.length ? (
            obstacles.map((e, i) => (
              <span key={e.metaData.id || i}>
                <b aria-hidden="true">!</b>
                {e.metaData.label || t("obstacle")}
              </span>
            ))
          ) : (
            <small>{t("noObstacles")}</small>
          )}
        </div>
      </section>
      <section className="mapJobInfo">
        <h2>{t("currentJob")}</h2>
        <ul>
          {(active.length
            ? active.map(
                (l) =>
                  l.metaData.name || t("room") + " " + l.metaData.segmentId,
              )
            : [t(status)]
          ).map((name, i) => (
            <li key={i}>
              <span aria-hidden="true">●</span>
              {name} {active.length > 0 && <small>{t(status)}</small>}
            </li>
          ))}
        </ul>
      </section>
      <div className="mapJobActions">
        {caps.includes("BasicControlCapability") && (
          <>
            <button
              className="primary"
              disabled={disabled}
              onClick={() =>
                basic(resting || status === "paused" ? "start" : "pause")
              }
            >
              {t(
                resting
                  ? stopped
                    ? "restartJob"
                    : "cleanAll"
                  : status === "paused"
                    ? "resume"
                    : "pause",
              )}
            </button>
            {(status !== "docked" || stopped) && (
              <button disabled={disabled} onClick={() => basic("home")}>
                {t("returnDock")}
              </button>
            )}
            {!resting && (
              <button disabled={disabled} onClick={() => basic("stop")}>
                {t("endJob")}
              </button>
            )}
          </>
        )}
      </div>
      {!resting && caps.includes("BasicControlCapability") && (
        <small>{t("stopHint")}</small>
      )}
      <div className="minorActions">
        {caps.includes("MapSegmentationCapability") && (
          <button onClick={() => selectMode("rooms")}>{t("choose")}</button>
        )}
        {caps.includes("ZoneCleaningCapability") && (
          <button onClick={() => selectMode("zones")}>{t("zones")}</button>
        )}
        {caps.includes("CombinedVirtualRestrictionsCapability") && (
          <button onClick={() => selectMode("restrict")}>
            {t("restrict")}
          </button>
        )}
      </div>
    </>
  );
}
