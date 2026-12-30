import React, {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useRef,
  useReducer,
  useState,
} from "react";
import { createRoot } from "react-dom/client";
import {
  api,
  Attribute,
  cap,
  HttpError,
  Language,
  points,
  RobotMap,
  translate,
  Zone,
} from "./api";
import { Options, useJobChoices } from "./jobChoices";
const JobOptions = lazy(() => import("./JobOptions"));
import Icon from "./Icons";
import Overview from "./Overview";
import MapCanvas from "./Map";
import MapJob from "./MapJob";
import SelectionPanel from "./SelectionPanel";
import {
  fromCapability,
  isFull,
  Restriction,
  RestrictionKind,
  toCapability,
} from "./restrictions";
import "./map.css";
import "./style.css";
const Tools = lazy(() => import("./Tools"));
const Saved = lazy(() => import("./Saved"));
const RestrictionPanel = lazy(() => import("./RestrictionPanel"));
const restrictions = "CombinedVirtualRestrictionsCapability";
const noFences: Restriction[] = [];
function App() {
  const [displayName, setDisplayName] = useState("");
  useEffect(() => {
    api("valetudo/config/customizations")
      .then((v) => setDisplayName(v?.friendlyName || ""))
      .catch(() => {});
  }, []);
  const [lang, setLang] = useState<Language>(
    localStorage.getItem("language") === "en" ? "en" : "de",
  );
  const t = useCallback((key: string) => translate(lang, key), [lang]);
  const [view, go] = useState("home"),
    [caps, setCaps] = useState<string[]>([]),
    [map, setMap] = useState<RobotMap | null>(null),
    [attrs, attributes] = useState<Attribute[]>([]);
  const [connection, setConnection] = useState("loading"),
    [last, setLast] = useState(0),
    [notice, message] = useState(""),
    [pending, setPending] = useState(false);
  const requestPending = useRef(false);
  const [connectionAttempt, reconnectNow] = useState(0);
  const [flat, setFlat] = useState(false),
    [rooms, setRooms] = useState<string[]>([]),
    [passes, setPasses] = useState(1),
    [kind, setKind] = useState("rooms");
  const [zoneDraft, updateDraft] = useReducer(
    (old: { current: Zone[]; undo: Zone[][] }, next: Zone[] | "undo") => {
      if (next === "undo")
        return old.undo.length
          ? {
              current: old.undo[old.undo.length - 1],
              undo: old.undo.slice(0, -1),
            }
          : old;
      return { current: next, undo: [...old.undo.slice(-19), old.current] };
    },
    { current: [], undo: [] },
  );
  const zones = zoneDraft.current;
  const setZones = (next: Zone[]) => updateDraft(next);
  const [limits, setLimits] = useState({ zones: 1, passes: 1 });
  useEffect(() => {
    document.documentElement.lang = lang;
    localStorage.setItem("language", lang);
  }, [lang]);
  useEffect(() => {
    let active = true,
      received = 0,
      inventoryReady = false,
      inventoryPending = false;
    let reconnect: number, source: EventSource;
    const inventory = async () => {
      if (inventoryReady || inventoryPending) return;
      inventoryPending = true;
      try {
        const list = await api("robot/capabilities");
        if (active && Array.isArray(list)) {
          setCaps(list);
          inventoryReady = true;
        }
      } catch {
      } finally {
        inventoryPending = false;
      }
    };
    const consume = (data: any) => {
      if (!active) return;
      if (!Array.isArray(data?.attributes)) {
        setConnection("stale");
        return;
      }
      received++;
      attributes(data.attributes);
      if (data.map) setMap(data.map);
      setLast(Date.now());
      setConnection("live");
      void inventory();
    };
    const check = async () => {
      const revision = received;
      try {
        const snapshot = await api("robot/state");
        if (received === revision) consume(snapshot);
      } catch (e) {
        if (active && received === revision)
          setConnection(e instanceof HttpError ? "stale" : "offline");
      }
    };
    function connect() {
      if (!active) return;
      source = new EventSource("/api/v2/robot/state/sse");
      source.addEventListener("StateUpdated", (e) =>
        consume(JSON.parse(e.data)),
      );
      source.onerror = () => {
        if (!active) return;
        setConnection("stale");
        void check();
        // A non-200 response permanently closes a native EventSource.
        if (source.readyState === EventSource.CLOSED) {
          source.close();
          clearTimeout(reconnect);
          reconnect = window.setTimeout(connect, 3000);
        }
      };
    }
    void inventory();
    void check();
    connect();
    return () => {
      active = false;
      clearTimeout(reconnect);
      source.close();
    };
  }, [connectionAttempt]);
  useEffect(() => {
    if (caps.includes("ZoneCleaningCapability"))
      api(cap("ZoneCleaningCapability") + "/properties")
        .then((v) =>
          setLimits({ zones: v.zoneCount.max, passes: v.iterationCount.max }),
        )
        .catch(() => {});
  }, [caps]);
  const run = useCallback(async (fn: () => Promise<unknown>) => {
    if (requestPending.current) return false;
    requestPending.current = true;
    message("");
    setPending(true);
    try {
      await fn();
      return true;
    } catch (e) {
      message(
        e instanceof HttpError && [400, 409, 423].includes(e.status)
          ? "busy"
          : "failed",
      );
      return false;
    } finally {
      requestPending.current = false;
      setPending(false);
    }
  }, []);
  const attr = (type: string) =>
    attrs.find((a) => a.__class === type + "StateAttribute");
  const status = attr("Status")?.value || "loading",
    battery = attr("Battery")?.level;
  const [overrides, setOverrides] = useState<Options>({});
  const [permanent, setPermanent] = useState(false);
  const [panel, setPanel] = useState<
    "" | "edit" | "whole" | "selection" | "favorite"
  >("");
  const { choices, current } = useJobChoices(caps, attrs, status, view, panel);
  const [favorite, setFavorite] = useState<any>(null);
  const [stopped, setStopped] = useState(false);
  const [favoritePasses, changeFavoritePasses] = useState<number | null>(null);
  const [roomMax, setRoomMax] = useState(1);
  useEffect(() => {
    if (caps.includes("MapSegmentationCapability"))
      api(cap("MapSegmentationCapability") + "/properties")
        .then((v) => setRoomMax(v.iterationCount.max))
        .catch(() => {});
  }, [caps]);
  const disabled = pending || connection !== "live";
  const [favOverrides, setFavOverrides] = useState<Options>({});
  const values = {
    ...current,
    ...(panel === "favorite" ? favOverrides : overrides),
  };
  function openFavorite(f: any) {
    setFavorite(f);
    setFavOverrides(f.jobOptions || {});
    setPermanent(false);
    changeFavoritePasses(null);
    setPanel("favorite");
  }
  async function basic(action: string) {
    if (action === "start" && status !== "paused") {
      setPanel("whole");
      return;
    }
    if (
      await run(() => api(cap("BasicControlCapability"), "PUT", { action }))
    ) {
      setStopped(action === "stop");
    }
  }
  const [fences, setFences] = useState<Restriction[] | null>(null),
    [fencesDirty, markFences] = useState(false),
    [fenceKind, setFenceKind] = useState<RestrictionKind>("regular");
  useEffect(() => {
    if (view !== "restrict") return;
    let active = true;
    setFences(null);
    markFences(false);
    api(cap(restrictions))
      .then((data) => {
        if (active) setFences(fromCapability(data));
      })
      .catch(() => {
        if (active) message("failed");
      });
    return () => {
      active = false;
    };
  }, [view]);
  function changeFences(next: Restriction[]) {
    setFences(next);
    markFences(true);
  }
  function addFence(z: Zone) {
    if (!fences) return;
    if (isFull(fences, fenceKind)) message("limit");
    else changeFences([...fences, { ...z, kind: fenceKind }]);
  }
  async function saveFences() {
    if (
      fences &&
      (await run(() => api(cap(restrictions), "PUT", toCapability(fences))))
    )
      go("map");
  }
  function navigate(to: string) {
    if (
      view === "restrict" &&
      to !== view &&
      fencesDirty &&
      !window.confirm(t("discardChanges"))
    )
      return;
    go(to);
  }
  const selecting = ["rooms", "zones"].includes(view),
    mode = selecting || view === "restrict" ? view : "",
    selection =
      kind === "rooms"
        ? rooms.map((segmentId) => ({ segmentId, iterations: passes }))
        : zones.map((z) => ({ ...z, iterations: passes }));
  const [defaultPasses, setDefaultPasses] = useState<Record<string, number>>(
    {},
  );
  useEffect(() => {
    api("robot/job-defaults")
      .then((v) => {
        if (v) setDefaultPasses(v);
      })
      .catch(() => {});
  }, []);
  function selectMode(m: string) {
    if (m === "restrict") {
      go(m);
      return;
    }
    if (m !== view) setPasses(defaultPasses[m] || 1);
    setKind(m);
    go(m);
  }
  function toggleRoom(id: string) {
    setRooms((list) =>
      list.includes(id)
        ? list.filter((i) => i !== id)
        : list.length < 10
          ? [...list, id]
          : list,
    );
  }
  function addZone(z: Zone) {
    if (zones.length >= limits.zones) {
      message("limit");
      return;
    }
    setZones([...zones, z]);
  }
  async function clean() {
    if (
      !["idle", "docked"].includes(status) &&
      !window.confirm(t("replaceJob"))
    )
      return;
    setPanel("selection");
  }
  async function submitJob() {
    const args = {
      jobOptions: panel === "favorite" ? favOverrides : overrides,
      saveDefault: permanent && values.CleanRouteControlCapability !== "quick",
    };
    const ok = await run(() => {
      if (panel === "favorite")
        return api("favorites/" + favorite.id + "/start", "POST", {
          ...args,
          ...(favoritePasses === null ? {} : { iterations: favoritePasses }),
        });
      if (panel === "whole")
        return api(cap("BasicControlCapability"), "PUT", {
          action: "start",
          ...args,
        });
      return kind === "rooms"
        ? api(cap("MapSegmentationCapability"), "PUT", {
            action: "start_segment_action",
            segment_ids: rooms,
            iterations: passes,
            ...args,
          })
        : api(cap("ZoneCleaningCapability"), "PUT", {
            action: "clean",
            zones: zones.map((z) => ({ points: points(z) })),
            iterations: passes,
            ...args,
          });
    });
    if (ok) {
      if (args.saveDefault && panel === "selection")
        setDefaultPasses((v) => ({ ...v, [kind]: passes }));
      if (args.saveDefault && panel === "favorite" && favoritePasses !== null)
        setDefaultPasses((v) => ({ ...v, [favorite.kind]: favoritePasses }));
      setPanel("");
      setOverrides({});
      setPermanent(false);
      setStopped(false);
      go("map");
    }
  }
  const tabs = [
    ["home", "⌂"],
    ["map", "◇"],
    ["schedule", "▦"],
    ["settings", "⚙"],
  ];

  return (
    <>
      <header className={mode ? "selectionHeader" : ""}>
        {mode && (
          <button aria-label={t("back")} onClick={() => navigate("map")}>
            ‹
          </button>
        )}
        <div>
          <h1>
            {view === "home"
              ? displayName || t("brand")
              : view === "rooms"
                ? t("choose")
                : t(view)}
          </h1>
          {view === "home" && connection === "live" && (
            <small className="statusLine">{t(status)}</small>
          )}
        </div>
        {selecting ? (
          <button aria-label={t("favorites")} onClick={() => go("favorites")}>
            ☆
          </button>
        ) : mode ? null : view === "map" ? (
          <div className="mapTabs">
            {[false, true].map((f) => (
              <button
                key={Number(f)}
                aria-pressed={flat === f}
                onClick={() => setFlat(f)}
              >
                {t(f ? "flat" : "perspective")}
              </button>
            ))}
          </div>
        ) : (
          <span className="online" data-connection={connection}>
            {t(connection === "live" ? "connected" : connection)}
          </span>
        )}
      </header>
      <main
        className={mode ? "selectingMap" : view === "map" ? "watchingMap" : ""}
      >
        {selecting && (
          <div className="mapTabs">
            {[
              ["rooms", "MapSegmentationCapability"],
              ["zones", "ZoneCleaningCapability"],
            ]
              .filter(([, c]) => caps.includes(c))
              .map(([m]) => (
                <button
                  key={m}
                  aria-pressed={mode === m}
                  onClick={() => selectMode(m)}
                >
                  {t(m)}
                </button>
              ))}
            {mode === "rooms" && (
              <button
                className="selectAll"
                onClick={() => {
                  const ids =
                    map?.layers.flatMap((l) =>
                      l.metaData.segmentId ? [l.metaData.segmentId] : [],
                    ) || [];
                  setRooms(
                    rooms.length === Math.min(ids.length, 10)
                      ? []
                      : ids.slice(0, 10),
                  );
                }}
              >
                {t(
                  rooms.length > 0 &&
                    rooms.length ===
                      Math.min(
                        10,
                        map?.layers.filter((l) => l.metaData.segmentId)
                          .length || 0,
                      )
                    ? "clearSelection"
                    : "selectAll",
                )}
              </button>
            )}
          </div>
        )}
        {notice && (
          <div role="alert" className="warning">
            {t(notice)}{" "}
            <button onClick={() => message("")}>{t("close")}</button>
          </div>
        )}
        {connection !== "live" && (
          <aside className="connectionNotice" role="status">
            <strong>{t(connection)}</strong>
            {connection !== "loading" && (
              <>
                <p>
                  {t(
                    connection === "stale"
                      ? "firmwareUnavailable"
                      : "serviceUnavailable",
                  )}
                </p>
                {last > 0 && (
                  <p>
                    {t("last")} {new Date(last).toLocaleTimeString(lang)}
                  </p>
                )}
                <button onClick={() => reconnectNow((n) => n + 1)}>
                  {t("reconnectNow")}
                </button>
              </>
            )}
          </aside>
        )}
        {connection === "live" && status === "error" && (
          <aside className="faultNotice" role="alert">
            <strong>
              {attr("Status")?.error?.vendorErrorCode === "3-106"
                ? t("tank")
                : attr("Status")?.error?.message || t("error")}
            </strong>
            {attr("Status")?.error?.vendorErrorCode === "3-106" && (
              <p>{t("tankRecovery")}</p>
            )}
            {caps.includes("BasicControlCapability") && (
              <div className="actions">
                <button
                  disabled={disabled}
                  className="primary"
                  onClick={() => basic("start")}
                >
                  {t("resume")}
                </button>
                <button disabled={disabled} onClick={() => basic("home")}>
                  {t("station")}
                </button>
              </div>
            )}
          </aside>
        )}
        {(["home", "map"].includes(view) || mode) && (
          <div className="layout">
            <section
              className={"mapCard " + (view === "home" ? "overviewMap" : "")}
            >
              <div className="sectionHead mapHead">
                <h2>{t("map")}</h2>
                <button onClick={() => setFlat(!flat)} disabled={!!mode}>
                  {t(flat || mode ? "flat" : "perspective")}
                </button>
              </div>
              <MapCanvas
                {...{ map, t, mode }}
                rooms={mode === "restrict" ? [] : rooms}
                zones={mode === "restrict" ? fences || noFences : zones}
                kind={mode === "restrict" ? fenceKind : undefined}
                flat={!!mode || flat}
                stale={connection !== "live"}
                onZonesChange={
                  mode === "restrict"
                    ? (next) => changeFences(next as Restriction[])
                    : setZones
                }
                onRoom={toggleRoom}
                onZone={mode === "restrict" ? addFence : addZone}
              />
              {mode && (
                <p className="mapInstruction">
                  {t(
                    mode === "rooms"
                      ? "tapRooms"
                      : mode === "zones"
                        ? "draw"
                        : fenceKind === "wall"
                          ? "drawWall"
                          : "drawRestriction",
                  )}
                </p>
              )}
              <div className="legend">
                <i>●</i>
                {t("job")} <b>◆</b>
                {t("station")}
              </div>
            </section>
            <section className="side">
              {(selecting ||
                (["idle", "docked"].includes(status) &&
                  (view === "home" || view === "map"))) &&
                Object.keys(choices).length > 0 && (
                  <article className="jobChips">
                    <button onClick={() => setPanel("edit")}>
                      {t("jobOptions")}
                    </button>
                    {Object.entries(values).map(([k, v]) => (
                      <span key={k}>
                        <small>{t(k)}</small> <b>{t(v)}</b>
                      </span>
                    ))}
                    {mode && (
                      <span>
                        <small>{t("passes")}</small> <b>{passes}</b>
                      </span>
                    )}
                  </article>
                )}
              {view === "home" && (
                <Overview
                  {...{
                    caps,
                    battery,
                    status,
                    map,
                    t,
                    disabled,
                    go,
                    basic,
                    stopped,
                    openFavorite,
                    run,
                  }}
                  mode={selectMode}
                />
              )}
              {view === "map" && (
                <MapJob
                  {...{
                    map,
                    status,
                    caps,
                    disabled,
                    t,
                    basic,
                    selectMode,
                    stopped,
                  }}
                />
              )}
              {mode === "restrict" && (
                <Suspense fallback={<p>{t("loading")}</p>}>
                  <RestrictionPanel
                    {...{ t, map, disabled }}
                    list={fences}
                    change={changeFences}
                    kind={fenceKind}
                    setKind={setFenceKind}
                    dirty={fencesDirty}
                    save={saveFences}
                  />
                </Suspense>
              )}
              {selecting && (
                <SelectionPanel
                  {...{
                    t,
                    mode,
                    map,
                    rooms,
                    toggleRoom,
                    zones,
                    setZones,
                    addZone,
                    limits:
                      mode === "rooms"
                        ? { ...limits, passes: roomMax }
                        : limits,
                    passes,
                    setPasses,
                    disabled,
                    clean,
                  }}
                  canUndo={zoneDraft.undo.length > 0}
                  undo={() => updateDraft("undo")}
                  save={() => go("saveFav")}
                />
              )}
            </section>
          </div>
        )}
        <Suspense fallback={<p>{t("loading")}</p>}>
          {["saveFav", "favorites", "schedule"].includes(view) && (
            <Saved
              {...{
                view,
                t,
                run,
                disabled,
                kind,
                selection,
                map,
                caps,
                openFavorite,
                jobOptions: values,
                choices,
              }}
              go={(m) =>
                m === "rooms" || m === "zones" ? selectMode(m) : go(m)
              }
            />
          )}
          {view === "settings" && (
            <Tools
              {...{
                caps,
                t,
                run,
                disabled,
                lang,
                setLang,
                displayName,
                setDisplayName,
              }}
              drawRestrictions={() => go("restrict")}
            />
          )}
        </Suspense>
        {panel && (
          <Suspense fallback={<p>{t("loading")}</p>}>
            <JobOptions
              t={t}
              choices={choices}
              values={values}
              set={(id, value) =>
                (panel === "favorite" ? setFavOverrides : setOverrides)(
                  (old) => ({ ...old, [id]: value }),
                )
              }
              permanent={permanent}
              persist={setPermanent}
              passes={panel === "favorite" ? (favoritePasses ?? 0) : passes}
              setPasses={
                panel === "favorite"
                  ? (n) => changeFavoritePasses(n || null)
                  : setPasses
              }
              storedPasses={panel === "favorite"}
              maxPasses={
                panel === "favorite"
                  ? favorite?.kind === "rooms"
                    ? roomMax
                    : limits.passes
                  : mode
                    ? kind === "rooms"
                      ? roomMax
                      : limits.passes
                    : 1
              }
              open={!!panel}
              close={() => setPanel("")}
              submit={panel === "edit" ? undefined : submitJob}
              disabled={disabled}
            />
          </Suspense>
        )}
      </main>
      <nav className={mode ? "selectionNav" : ""}>
        <strong className="navBrand">
          <i>◉</i>
          {displayName || t("brand")}
        </strong>
        {tabs.map(([k]) => (
          <button
            key={k}
            aria-current={view === k ? "page" : undefined}
            onClick={() => navigate(k)}
          >
            <Icon name={k} />
            {t(k)}
          </button>
        ))}
      </nav>
    </>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
