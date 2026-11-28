import React, { useEffect, useState } from "react";
import { api, RobotMap, Zone } from "./api";
import * as Dialog from "@radix-ui/react-dialog";
import MapCanvas from "./Map";
import TimerEditor, { clockTime, Timer } from "./TimerEditor";
import "./saved.css";
export type Common = {
  t: (key: string) => string;
  run: (f: () => Promise<unknown>) => Promise<boolean>;
  disabled: boolean;
};
type Item = Partial<Zone> & { segmentId?: string; iterations?: number };
type Favorite = {
  id: string;
  name: string;
  kind: string;
  items: Item[];
  haButton: boolean;
  needsReview?: boolean;
  unavailableReason?: string;
  canStart: boolean;
  jobOptions?: Record<string, string>;
};
type Props = Common & {
  choices?: Record<string, string[]>;
  openFavorite?: (f: Favorite) => void;
  jobOptions?: Record<string, string>;
  view: string;
  go: (view: string) => void;
  kind: string;
  selection: unknown[];
  map?: RobotMap | null;
  caps?: string[];
};

function FavoriteForm({
  item,
  selection,
  kind,
  map,
  t,
  disabled,
  save,
  cancel,
  review,
  choices,
  jobOptions,
}: Pick<
  Props,
  "selection" | "kind" | "map" | "t" | "disabled" | "choices" | "jobOptions"
> & {
  item?: Favorite;
  review: boolean;
  save: (body: object) => Promise<void>;
  cancel: () => void;
}) {
  const [name, setName] = useState(item?.name || ""),
    [ha, setHa] = useState(item?.haButton ?? true),
    [storePasses, setStorePasses] = useState(true);
  const [options, setOptions] = useState(
    item?.jobOptions || (!item && jobOptions) || {},
  );
  const [items, setItems] = useState<Item[]>(
    item?.items || (selection as Item[]),
  );
  const rooms = map?.layers.filter((l) => l.metaData.segmentId) || [];
  const group = item?.kind || kind;
  const roomName = (id: string) =>
    rooms.find((r) => r.metaData.segmentId === id)?.metaData.name ||
    t("room") + " " + id;
  const valid =
    group === "zones"
      ? items.every((i) => i.x1 !== i.x2 && i.y1 !== i.y2)
      : items.every((i) =>
          rooms.some((r) => r.metaData.segmentId === i.segmentId),
        );
  function adjust(index: number, patch: Item) {
    setItems((list) =>
      list.map((v, i) => (i === index ? { ...v, ...patch } : v)),
    );
  }
  function toggleRoom(id: string) {
    setItems((list) =>
      list.some((i) => i.segmentId === id)
        ? list.filter((i) => i.segmentId !== id)
        : [...list, { segmentId: id, iterations: 1 }],
    );
  }
  async function submit(event: React.FormEvent) {
    event.preventDefault();
    const body: Record<string, unknown> = { name: name.trim(), haButton: ha };
    if (!item || review) {
      body.kind = group;
      body.items = items;
      if (!storePasses) body.storePasses = false;
    }
    if (JSON.stringify(options) !== JSON.stringify(item?.jobOptions || {}))
      body.jobOptions = options;
    if (review) body.review = true;
    await save(body);
  }
  return (
    <form onSubmit={submit} className="savedForm">
      {choices && Object.keys(choices).length > 0 && (
        <details>
          <summary>{t("jobOptions")}</summary>
          {Object.entries(choices).map(([id, opts]) => (
            <label key={id}>
              {t(id)}
              <select
                value={options[id] || ""}
                onChange={(e) => {
                  const next = { ...options };
                  if (e.target.value) next[id] = e.target.value;
                  else delete next[id];
                  setOptions(next);
                }}
              >
                <option value="">{t("deviceSetting")}</option>
                {opts.map((v) => (
                  <option key={v} value={v}>
                    {t(v)}
                  </option>
                ))}
              </select>
            </label>
          ))}
        </details>
      )}
      {item ? (
        <h2>{t(review ? "review" : "rename")}</h2>
      ) : (
        <Dialog.Title>{t("saveFav")}</Dialog.Title>
      )}
      {!item && (
        <div className="savedSummary">
          <span className="savedIcon" aria-hidden="true">
            ☆
          </span>
          <div>
            <strong>
              {items.length} {t(group)}
            </strong>
            <small>
              {items
                .map((it, i) =>
                  group === "rooms"
                    ? roomName(it.segmentId!)
                    : t("zone") + " " + (i + 1),
                )
                .join(" · ")}
            </small>
          </div>
        </div>
      )}
      <label>
        {t("name")}
        <input
          required
          maxLength={40}
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
      </label>
      {(!item || review) && (
        <>
          {review && <h3>{t("savedSelection")}</h3>}
          {review && <p>{t("reviewMsg")}</p>}
          {review && map && (
            <MapCanvas
              map={map}
              flat
              stale={false}
              mode={group}
              rooms={items.flatMap((i) => (i.segmentId ? [i.segmentId] : []))}
              zones={group === "zones" ? (items as Zone[]) : []}
              onRoom={toggleRoom}
              onZone={(z) => {
                if (items.length < 5)
                  setItems((list) => [...list, { ...z, iterations: 1 }]);
              }}
              t={t}
            />
          )}
          {review && group === "rooms" && (
            <fieldset>
              <legend>{t("rooms")}</legend>
              {Array.from(
                new Set([
                  ...rooms.map((r) => r.metaData.segmentId!),
                  ...items.map((i) => i.segmentId!),
                ]),
              ).map((id) => (
                <label key={id}>
                  <input
                    type="checkbox"
                    checked={items.some((i) => i.segmentId === id)}
                    onChange={() => toggleRoom(id)}
                  />
                  {roomName(id)}
                </label>
              ))}
            </fieldset>
          )}
          <details open={review || undefined}>
            <summary>{t("passes")}</summary>
            {items.map((it, i) => (
              <fieldset key={it.segmentId || i}>
                <legend>
                  {group === "rooms"
                    ? roomName(it.segmentId!)
                    : t("zone") + " " + (i + 1)}
                </legend>
                {review && group === "zones" && (
                  <>
                    {(["x1", "y1", "x2", "y2"] as const).map((k) => (
                      <label key={k}>
                        {t(k)}
                        <input
                          required
                          type="number"
                          min={0}
                          max={k[0] === "x" ? map?.size.x : map?.size.y}
                          value={it[k]}
                          onChange={(e) =>
                            adjust(i, { [k]: e.target.valueAsNumber })
                          }
                        />
                      </label>
                    ))}
                    <button
                      type="button"
                      onClick={() =>
                        setItems((list) => list.filter((_, j) => j !== i))
                      }
                    >
                      {t("remove")}
                    </button>
                  </>
                )}
                <label>
                  {t("passes")}
                  <input
                    disabled={!storePasses}
                    type="number"
                    required
                    min={1}
                    max={3}
                    value={it.iterations ?? 1}
                    onChange={(e) =>
                      adjust(i, { iterations: e.target.valueAsNumber || 1 })
                    }
                  />
                </label>
              </fieldset>
            ))}
          </details>
          {review && group === "zones" && items.length < 5 && (
            <button
              type="button"
              onClick={() =>
                setItems((list) => [
                  ...list,
                  { x1: 0, y1: 0, x2: 5, y2: 5, iterations: 1 },
                ])
              }
            >
              {t("addZone")}
            </button>
          )}
          <label className="savedSwitch">
            <input
              type="checkbox"
              checked={storePasses}
              onChange={(e) => setStorePasses(e.target.checked)}
            />
            {t("storePasses")}
          </label>
        </>
      )}
      <label className="savedSwitch">
        <input
          type="checkbox"
          checked={ha}
          onChange={(e) => setHa(e.target.checked)}
        />
        {t("ha")}
      </label>
      <div className="row">
        <button type="button" onClick={cancel}>
          {t("cancel")}
        </button>
        <button
          className="primary"
          disabled={
            disabled ||
            !name.trim() ||
            (review && (!map || !items.length || !valid))
          }
        >
          {t("save")}
        </button>
      </div>
    </form>
  );
}

export default function Saved(props: Props) {
  const { view, go, t, run, disabled } = props;
  const timers = view === "schedule",
    path = timers ? "timers" : "favorites";
  const [records, setRecords] = useState<(Favorite | Timer)[]>([]),
    [loaded, setLoaded] = useState(false),
    [error, setError] = useState(false);
  const [edit, setEdit] = useState(""),
    [menu, setMenu] = useState(""),
    [review, setReview] = useState(false),
    [remove, askRemove] = useState(""),
    [preview, setPreview] = useState("");
  const read = async () =>
    Object.entries(await api(path)).map(
      ([id, value]) => ({ id, ...(value as object) }) as Favorite | Timer,
    );
  useEffect(() => {
    let current = true;
    setEdit("");
    setMenu("");
    askRemove("");
    setReview(false);
    setRecords([]);
    setLoaded(false);
    setError(false);
    if (view !== "saveFav")
      read()
        .then((data) => {
          if (current) {
            setRecords(data);
            setLoaded(true);
          }
        })
        .catch(() => {
          if (current) setError(true);
        });
    return () => {
      current = false;
    };
  }, [view]);
  async function change(method: string, suffix: string, body?: object) {
    const ok = await run(() => api(path + suffix, method, body));
    if (ok) {
      setEdit("");
      askRemove("");
      setMenu("");
      setReview(false);
    }
    // A conflict may reflect a changed map or an active job. Always reread availability.
    try {
      setRecords(await read());
      setError(false);
    } catch {
      setError(true);
    }
    return ok;
  }
  function editing(id: string, reviewing = false) {
    setEdit(id);
    setReview(reviewing);
    setMenu("");
    askRemove("");
  }
  if (view === "saveFav")
    return (
      <Dialog.Root
        open
        onOpenChange={(open) => {
          if (!open) go(props.kind);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="savedShade" />
          <Dialog.Content className="savedSheet" aria-describedby={undefined}>
            <FavoriteForm
              {...props}
              review={false}
              cancel={() => go(props.kind)}
              save={async (body) => {
                if (await run(() => api("favorites", "POST", body)))
                  go("favorites");
              }}
            />
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    );
  if (error) return <p role="alert">{t("failed")}</p>;
  if (!loaded) return <p role="status">{t("loading")}</p>;
  const newTimer =
    timers && (edit === "new" || (!records.length && edit !== "closed"));
  return (
    <section className="savedPanel">
      {!records.length && (
        <div className="savedEmpty">
          <span aria-hidden="true">{timers ? "▦" : "☆"}</span>
          <h2>{t(timers ? "emptyTimers" : "emptyFav")}</h2>
          <p>{t(timers ? "timerHint" : "favoriteHint")}</p>
        </div>
      )}
      {records.length > 0 && !timers && <p>{t("favoriteHint")}</p>}
      {records.map((record) => {
        const fav = record as Favorite,
          timer = record as Timer,
          id = record.id,
          label = timers
            ? timer.label || clockTime(timer.hour, timer.minute)
            : fav.name;
        if (edit === id)
          return timers ? (
            <TimerEditor
              key={id}
              {...props}
              timer={timer}
              cancel={() => setEdit("")}
              save={async (body) => {
                await change("PUT", "/" + id, body);
              }}
            />
          ) : (
            <FavoriteForm
              key={id}
              {...props}
              item={fav}
              review={review}
              cancel={() => setEdit("")}
              save={async (body) => {
                await change("PUT", "/" + id, body);
              }}
            />
          );
        return (
          <article className="savedRecord" key={id}>
            <div className="savedHeading">
              <span aria-hidden="true" className="savedIcon">
                {timers ? "▦" : fav.kind === "rooms" ? "⌂" : "▧"}
              </span>
              <div>
                <h2>{label}</h2>
                <small>
                  {timers
                    ? [
                        clockTime(timer.hour, timer.minute) + " UTC",
                        timer.dow.map((d) => t("week").split(" ")[d]).join(" "),
                        t(timer.enabled ? "enabled" : "inactive"),
                      ].join(" · ")
                    : fav.items.length + " " + t(fav.kind)}
                </small>
              </div>
              <button
                className="primary"
                disabled={disabled || (!timers && !fav.canStart)}
                aria-label={t("run") + " " + label}
                onClick={async () => {
                  if (!timers && props.openFavorite) {
                    props.openFavorite(fav);
                    return;
                  }
                  const ok = await change(
                    timers ? "PUT" : "POST",
                    "/" + id + (timers ? "/action" : "/start"),
                    timers ? { action: "execute_now" } : undefined,
                  );
                  if (ok) go("map");
                }}
              >
                ▶
              </button>
              <button
                aria-label={t("more") + " " + label}
                aria-expanded={menu === id}
                onClick={() => {
                  setMenu(menu === id ? "" : id);
                  askRemove("");
                }}
              >
                ⋮
              </button>
            </div>
            {preview === id && props.map && !timers && (
              <div>
                <MapCanvas
                  map={props.map}
                  stale={disabled}
                  flat
                  rooms={fav.items.flatMap((i) =>
                    i.segmentId ? [i.segmentId] : [],
                  )}
                  zones={fav.kind === "zones" ? (fav.items as Zone[]) : []}
                  mode=""
                  onRoom={() => {}}
                  onZone={() => {}}
                  t={t}
                />
                <button onClick={() => setPreview("")}>{t("close")}</button>
              </div>
            )}
            {fav.unavailableReason && <p>{t(fav.unavailableReason)}</p>}
            {fav.needsReview && (
              <button onClick={() => editing(id, true)}>{t("review")}</button>
            )}
            {menu === id && (
              <div className="row">
                <button onClick={() => editing(id)}>
                  {t(timers ? "edit" : "rename")}
                </button>
                {!timers && props.map && (
                  <button
                    onClick={() => {
                      setPreview(preview === id ? "" : id);
                      setMenu("");
                    }}
                  >
                    {t("viewSavedMap")}
                  </button>
                )}
                <button onClick={() => askRemove(id)}>{t("remove")}</button>
              </div>
            )}
            {remove === id && (
              <div className="row">
                <p>
                  {t("confirmDelete")} {label}
                </p>
                <button onClick={() => askRemove("")}>{t("cancel")}</button>
                <button
                  disabled={disabled}
                  onClick={() => change("DELETE", "/" + id)}
                >
                  {t("remove")}
                </button>
              </div>
            )}
          </article>
        );
      })}
      {newTimer ? (
        <TimerEditor
          {...props}
          cancel={() => setEdit("closed")}
          save={async (body) => {
            await change("POST", "", body);
          }}
        />
      ) : (
        <button onClick={() => (timers ? editing("new") : go("rooms"))}>
          {t(timers ? "newTimer" : "newFavorite")}
        </button>
      )}
    </section>
  );
}
