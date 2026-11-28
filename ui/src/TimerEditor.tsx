import React, { useEffect, useState } from "react";
import { api, cap } from "./api";
import type { Common } from "./Saved";

export type TimerAction = {
  type: string;
  params: {
    segment_ids?: string[];
    iterations?: number;
    custom_order?: boolean;
  };
};
export type Timer = {
  id: string;
  hour: number;
  minute: number;
  dow: number[];
  label?: string;
  enabled: boolean;
  action: TimerAction;
  pre_actions?: { type: string; params: { value: string } }[];
};
type Setup = {
  actions: string[];
  rooms: { id: string; name?: string }[];
  passes: number;
  presets: Record<string, string[]>;
};
const controls: Record<string, string> = {
  fan_speed_control: "FanSpeedControlCapability",
  water_usage_control: "WaterUsageControlCapability",
  operation_mode_control: "OperationModeControlCapability",
};
export const clockTime = (h: number, m: number) =>
  [h, m].map((v) => String(v).padStart(2, "0")).join(":");
const weekdays = [1, 2, 3, 4, 5, 6, 0];
export default function TimerEditor({
  timer,
  t,
  run,
  disabled,
  save,
  cancel,
  caps,
}: Common & {
  timer?: Timer;
  save: (value: object) => Promise<void>;
  cancel: () => void;
  caps?: string[];
}) {
  const [name, setName] = useState(timer?.label || ""),
    [time, setTime] = useState(
      timer ? clockTime(timer.hour, timer.minute) : "09:00",
    ),
    [days, setDays] = useState(timer?.dow || [1, 2, 3, 4, 5]),
    [enabled, setEnabled] = useState(timer?.enabled ?? true);
  const [kind, setKind] = useState(timer?.action.type || "full_cleanup"),
    [rooms, setRooms] = useState(timer?.action.params.segment_ids || []),
    [passes, setPasses] = useState(timer?.action.params.iterations || 1);
  const [chosen, choose] = useState<Record<string, string>>(() =>
    Object.fromEntries(
      (timer?.pre_actions || []).map((a) => [a.type, a.params.value]),
    ),
  );
  const [setup, setSetup] = useState<Setup>(),
    [failed, fail] = useState(false);
  useEffect(() => {
    let active = true;
    async function load() {
      const props = await api("timers/properties");
      const actions: string[] = props.supportedActions.filter(
        (v: string) =>
          v === "full_cleanup" ||
          (v === "segment_cleanup" &&
            (!caps || caps.includes("MapSegmentationCapability"))),
      );
      const [segments, limits] = actions.includes("segment_cleanup")
        ? await Promise.all([
            api(cap("MapSegmentationCapability")),
            api(cap("MapSegmentationCapability") + "/properties"),
          ])
        : [[], null];
      const options = await Promise.all(
        (props.supportedPreActions as string[])
          .filter((k) => controls[k] && (!caps || caps.includes(controls[k])))
          .map(async (k) => [k, await api(cap(controls[k]) + "/presets")]),
      );
      if (active)
        setSetup({
          actions,
          rooms: segments,
          passes: limits?.iterationCount?.max || 1,
          presets: Object.fromEntries(options),
        });
    }
    load().catch(() => {
      if (active) fail(true);
    });
    return () => {
      active = false;
    };
  }, [caps]);
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    const [hour, minute] = time.split(":").map(Number);
    const selected = rooms.filter((id) =>
      setup?.rooms.some((r) => r.id === id),
    );
    const params =
      kind === "segment_cleanup"
        ? {
            segment_ids: selected,
            iterations: passes,
            custom_order: timer?.action.params.custom_order ?? false,
          }
        : {};
    await save({
      label: name,
      hour,
      minute,
      enabled,
      dow: days,
      action: { type: kind, params },
      pre_actions: Object.entries(chosen)
        .filter(([, v]) => v)
        .map(([type, value]) => ({ type, params: { value } })),
    });
  }
  const ready =
    setup?.actions.includes(kind) &&
    days.length > 0 &&
    (kind === "full_cleanup" ||
      (rooms.length > 0 &&
        rooms.every((id) => setup.rooms.some((r) => r.id === id))));
  return (
    <form onSubmit={submit} className="savedForm">
      <h2>{t(timer ? "edit" : "newTimer")}</h2>
      <label>
        {t("name")}
        <input
          value={name}
          maxLength={24}
          onChange={(e) => setName(e.target.value)}
        />
      </label>
      <fieldset className="dayGroup">
        <legend>{t("days")}</legend>
        {weekdays.map((d) => (
          <label key={d}>
            <input
              type="checkbox"
              checked={days.includes(d)}
              onChange={() =>
                setDays((list) =>
                  list.includes(d) ? list.filter((v) => v !== d) : [...list, d],
                )
              }
            />
            {t("week").split(" ")[d]}
          </label>
        ))}
      </fieldset>
      <label>
        {t("utcTime")}
        <input
          required
          type="time"
          value={time}
          onChange={(e) => setTime(e.target.value)}
        />
      </label>
      {failed ? (
        <p role="alert">{t("failed")}</p>
      ) : setup ? (
        <>
          <label>
            {t("timerTarget")}
            <select value={kind} onChange={(e) => setKind(e.target.value)}>
              {setup.actions.map((action) => (
                <option key={action} value={action}>
                  {t(action)}
                </option>
              ))}
            </select>
          </label>
          {kind === "segment_cleanup" && (
            <>
              <fieldset>
                <legend>{t("rooms")}</legend>
                {Array.from(
                  new Set([...setup.rooms.map((r) => r.id), ...rooms]),
                ).map((id) => (
                  <label key={id}>
                    <input
                      type="checkbox"
                      checked={rooms.includes(id)}
                      onChange={() =>
                        setRooms((list) =>
                          list.includes(id)
                            ? list.filter((v) => v !== id)
                            : [...list, id],
                        )
                      }
                    />
                    {setup.rooms.find((r) => r.id === id)?.name ||
                      t("room") + " " + id}
                  </label>
                ))}
              </fieldset>
              <label>
                {t("passes")}
                <input
                  type="number"
                  min={1}
                  max={setup.passes}
                  value={passes}
                  onChange={(e) => setPasses(e.target.valueAsNumber || 1)}
                />
              </label>
            </>
          )}
          {Object.entries(setup.presets).map(([key, options]) => (
            <label key={key}>
              {t(controls[key])}
              <select
                value={chosen[key] || ""}
                onChange={(e) =>
                  choose((v) => ({ ...v, [key]: e.target.value }))
                }
              >
                <option value="">{t("currentPreset")}</option>
                {options.map((v) => (
                  <option value={v} key={v}>
                    {t(v)}
                  </option>
                ))}
              </select>
            </label>
          ))}
        </>
      ) : (
        <p>{t("loading")}</p>
      )}
      <label>
        <input
          type="checkbox"
          checked={enabled}
          onChange={(e) => setEnabled(e.target.checked)}
        />
        {t("enabled")}
      </label>
      <div className="row">
        <button type="button" onClick={cancel}>
          {t("cancel")}
        </button>
        <button className="primary" disabled={disabled || !ready}>
          {t("save")}
        </button>
      </div>
    </form>
  );
}
