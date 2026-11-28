import React, { useEffect, useState } from "react";
import { api, cap, RobotMap } from "./api";
import { pollRead } from "./pollRead";
import type { Common } from "./Saved";
type Props = Common & {
  caps: string[];
  battery?: number;
  status: string;
  map: RobotMap | null;
  go: (s: string) => void;
  mode: (s: string) => void;
  stopped?: boolean;
  openFavorite: (f: any) => void;
  basic: (a: string) => unknown;
};
export default function Overview({
  caps,
  battery,
  status,
  map,
  t,
  disabled,
  go,
  mode,
  basic,
  stopped,
  openFavorite,
  run,
}: Props) {
  const [stats, setStats] = useState<Record<string, number>>({}),
    [lock, setLock] = useState<boolean | null>(null),
    [favorites, list] = useState<any[]>([]);
  const idle = ["idle", "docked"].includes(status),
    paused = status === "paused";
  useEffect(() => {
    const cancel: (() => void)[] = [];
    if (caps.includes("CurrentStatisticsCapability"))
      cancel.push(
        pollRead(
          cap("CurrentStatisticsCapability"),
          (stats) =>
            setStats(
              Object.fromEntries(stats.map((r: any) => [r.type, r.value])),
            ),
          10000,
        ),
      );
    if (caps.includes("KeyLockCapability"))
      cancel.push(
        pollRead(
          cap("KeyLockCapability"),
          (v) => setLock(v.enabled),
          10000,
          () => setLock(null),
        ),
      );
    if (idle) cancel.push(pollRead("favorites", list, 10000));
    return () => cancel.forEach((stop) => stop());
  }, [caps, idle]);
  const active = map?.layers.find((l) => l.metaData.active);
  return (
    <>
      {!idle && status !== "error" && (
        <article className="progressCard">
          <strong>{active?.metaData.name || t(status)}</strong>
          <div className="bar" />
          <small>{t("path")}</small>
        </article>
      )}
      <div className="metrics">
        {[
          ["battery", battery == null ? "—" : battery + " %"],
          ["area", stats.area == null ? "—" : stats.area / 10000 + " m²"],
          [
            "duration",
            stats.time == null ? "—" : Math.round(stats.time / 60) + " min",
          ],
        ].map(([k, v]) => (
          <article key={k}>
            <small>{t(k)}</small>
            <strong>{v}</strong>
          </article>
        ))}
      </div>
      {caps.includes("KeyLockCapability") && (
        <article className="lock">
          <div>
            {t("lock")}
            <small>{t("locksKeys")}</small>
            {lock === null && <small role="status">{t("stateRetry")}</small>}
          </div>
          <button
            className="switch"
            aria-label={t("lock")}
            role="switch"
            aria-checked={lock === true}
            disabled={disabled || lock === null}
            onClick={() =>
              run(async () => {
                await api(cap("KeyLockCapability"), "PUT", {
                  action: lock ? "disable" : "enable",
                });
                setLock((await api(cap("KeyLockCapability"))).enabled);
              })
            }
          >
            <span />
          </button>
        </article>
      )}
      {idle && (
        <div className="favoriteList">
          <div className="sectionHead">
            <h3>{t("favorites")}</h3>
            <button onClick={() => go("favorites")}>{t("all")}</button>
          </div>
          {favorites.length ? (
            favorites.slice(0, 2).map((f) => (
              <button
                key={f.id}
                disabled={disabled || !f.canStart}
                onClick={() => openFavorite(f)}
              >
                {f.name} ▸
              </button>
            ))
          ) : (
            <small>{t("emptyFav")}</small>
          )}
        </div>
      )}
      <div className="actions">
        {caps.includes("BasicControlCapability") && status !== "error" && (
          <>
            <button
              className="primary"
              disabled={disabled}
              onClick={() => basic(idle || paused ? "start" : "pause")}
            >
              {t(
                idle
                  ? stopped
                    ? "restartJob"
                    : "cleanAll"
                  : paused
                    ? "resume"
                    : "pause",
              )}
            </button>
            {idle && (stopped || status === "idle") && (
              <button disabled={disabled} onClick={() => basic("home")}>
                {t("returnDock")}
              </button>
            )}
            {!idle && (
              <>
                <button disabled={disabled} onClick={() => basic("stop")}>
                  {t("endJob")}
                </button>
                <button
                  aria-label={t("returnDock")}
                  disabled={disabled}
                  onClick={() => basic("home")}
                >
                  {t("returnDock")}
                </button>
              </>
            )}
          </>
        )}
        {idle && caps.includes("MapSegmentationCapability") && (
          <button onClick={() => mode("rooms")}>{t("choose")}</button>
        )}
      </div>
      {!idle && caps.includes("BasicControlCapability") && (
        <small>{t("stopHint")}</small>
      )}
      <div className="minorActions">
        {!idle && caps.includes("MapSegmentationCapability") && (
          <button onClick={() => mode("rooms")}>{t("choose")}</button>
        )}
        {caps.includes("ZoneCleaningCapability") && (
          <button onClick={() => mode("zones")}>{t("zones")}</button>
        )}
        {!idle && (
          <button onClick={() => go("favorites")}>{t("favorites")}</button>
        )}
      </div>
    </>
  );
}
