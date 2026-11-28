import React, { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { api, cap } from "./api";
import { pollRead } from "./pollRead";
import type { Common } from "./Saved";
import "./settings-detail.css";
type Quirk = {
  id: string;
  title: string;
  description: string;
  value: string;
  options: string[];
};
type Props = Common & {
  section: string;
  caps: string[];
  select: (capability: string) => void;
  back: () => void;
  revision: number;
};
const qcap = "QuirksCapability",
  dnd = "DoNotDisturbCapability",
  volume = "SpeakerVolumeControlCapability";
const readbacks: Record<string, string[]> = {
  general: [dnd, volume, "KeyLockCapability"],
  sensors: [
    "CarpetModeControlCapability",
    "CarpetSensorModeControlCapability",
    "ObstacleAvoidanceControlCapability",
    "PetObstacleAvoidanceControlCapability",
    "CameraLightControlCapability",
    qcap,
  ],
  station: [
    "AutoEmptyDockAutoEmptyIntervalControlCapability",
    "AutoEmptyDockAutoEmptyDurationControlCapability",
    "MopDockMopWashTemperatureControlCapability",
    "MopDockMopAutoDryingControlCapability",
    "MopDockMopDryingTimeControlCapability",
    "MopTwistControlCapability",
    "MopExtensionFurnitureLegHandlingControlCapability",
    qcap,
  ],
};
const splitClock = (s: string) => {
  const [hour, minute] = s.split(":").map(Number);
  return { hour, minute };
};
const clock = (v?: { hour: number; minute: number }) =>
  v ? [v.hour, v.minute].map((n) => String(n).padStart(2, "0")).join(":") : "";
export default function SettingsDetail({
  section,
  caps,
  select,
  back,
  t,
  run,
  disabled,
  revision,
}: Props) {
  const [values, update] = useState<Record<string, any>>({}),
    [editVolume, adjust] = useState<number | null>(null);
  type Quiet = {
    enabled: boolean;
    quietVolume: number;
    quietStart: string;
    quietEnd: string;
  };
  const [quiet, setQuiet] = useState<Quiet | null>(null);
  const quietPath = "valetudo/config/quiet-volume";
  const saveQuiet = (patch: Partial<Quiet>) =>
    run(async () => {
      const next = await api(quietPath, "PUT", patch);
      setQuiet(next);
    });
  const [danger, confirm] = useState<Quirk | null>(null),
    [acknowledged, acknowledge] = useState(false),
    [picker, open] = useState<Quirk | null>(null);
  useEffect(() => {
    update({});
    setQuiet(null);
    adjust(null);
    const cancel = readbacks[section]
      .filter((id) => caps.includes(id))
      .map((id) =>
        pollRead(
          cap(id),
          (data) => update((v) => ({ ...v, [id]: data })),
          id === "KeyLockCapability" ? 10000 : undefined,
          () => update((v) => ({ ...v, [id]: undefined })),
        ),
      );
    if (section === "general" && caps.includes(volume))
      cancel.push(pollRead(quietPath, setQuiet));
    return () => cancel.forEach((stop) => stop());
  }, [section, caps, revision]);
  async function write(id: string, body: any) {
    return run(async () => {
      await api(cap(id), "PUT", body);
      if (readbacks[section].includes(id)) {
        const data = await api(cap(id));
        update((v) => ({ ...v, [id]: data }));
      }
    });
  }
  const has = (i: string) => caps.includes(i);
  function row(id: string, label = id, display?: string) {
    if (!has(id)) return null;
    return (
      <button
        key={id}
        className={
          "entry detailRow " +
          (["MapResetCapability"].includes(id) ? "risk" : "")
        }
        onClick={() => select(id)}
      >
        <span>{t(label)}</span>
        <small>{display} ›</small>
      </button>
    );
  }
  function toggle(
    label: string,
    checked: boolean | undefined,
    callback: () => void,
    description?: string,
    risk = false,
  ) {
    return (
      <button
        className={"entry detailRow " + (risk ? "risk" : "")}
        role="switch"
        aria-checked={checked === true}
        aria-label={t(label)}
        disabled={disabled || checked === undefined}
        onClick={callback}
      >
        <span>
          {t(label)}
          {description && <small>{t(description)}</small>}
          {checked === undefined && (
            <small role="status">{t("stateRetry")}</small>
          )}
        </span>
        <i aria-hidden="true" className="track" />
      </button>
    );
  }
  function switchCap(id: string, desc?: string) {
    if (!has(id)) return null;
    const enabled = values[id]?.enabled;
    return toggle(
      id,
      enabled,
      () => void write(id, { action: enabled ? "disable" : "enable" }),
      desc,
    );
  }
  function trigger(id: string, action: string, label: string) {
    if (!has(id)) return null;
    return (
      <button
        className="entry detailRow"
        disabled={disabled}
        onClick={() => void write(id, { action })}
      >
        {t(label)}
      </button>
    );
  }
  const quirks: Quirk[] = Array.isArray(values[qcap]) ? values[qcap] : [];
  function quirk(title: string, on?: string, off = "off") {
    const q = quirks.find((q) => q.title === title);
    if (!q) return null;
    if (on)
      return toggle(
        q.title,
        q.value === on,
        () => {
          if (q.title === "Cliff Sensors" && q.value === "on") {
            acknowledge(false);
            confirm(q);
          } else {
            void write(qcap, { id: q.id, value: q.value === on ? off : on });
          }
        },
        q.title === "Cliff Sensors" ? "cliffWarning" : undefined,
        q.title === "Cliff Sensors",
      );
    if (q.title === "AI Obstacle Classification") {
      return (
        <div className="detailRow classification">
          <span>{t(q.title)}</span>
          <div role="group" aria-label={t(q.title)}>
            {["off", "normal", "high"]
              .filter((v) => q.options.includes(v))
              .map((v) => (
                <button
                  aria-pressed={v === q.value}
                  key={v}
                  disabled={disabled}
                  onClick={() => void write(qcap, { id: q.id, value: v })}
                >
                  {t(v)}
                </button>
              ))}
          </div>
        </div>
      );
    }
    return (
      <button className="entry detailRow" onClick={() => open(q)}>
        <span>{t(q.title)}</span>
        <small>{t(q.value)} ›</small>
      </button>
    );
  }
  function group(label: string, ...children: React.ReactNode[]) {
    if (!children.some(Boolean)) return null;
    return (
      <section className="detailGroup">
        <h3>{t(label)}</h3>
        <div>{React.Children.toArray(children)}</div>
      </section>
    );
  }
  function choice(id: string, k: string) {
    return row(
      id,
      id,
      values[id]?.[k] === undefined ? "…" : t(String(values[id][k])),
    );
  }
  const cfg = values[dnd],
    level = editVolume ?? values[volume]?.volume;
  return (
    <div className="settingsDetail">
      <div className="detailHeading">
        <button aria-label={t("back")} onClick={back}>
          ‹
        </button>
        <h2>{t(section === "station" ? "dockAndMop" : section)}</h2>
      </div>
      {section === "general" && (
        <>
          {has(dnd) &&
            group(
              "DoNotDisturbCapability",
              toggle(
                "quietTime",
                cfg?.enabled,
                () => void write(dnd, { ...cfg, enabled: !cfg.enabled }),
                "quietHint",
              ),
              ...(["start", "end"] as const).map((k) => (
                <label key={k} className="detailRow">
                  {t(k === "start" ? "from" : "to")}
                  <input
                    aria-label={t(k === "start" ? "from" : "to")}
                    type="time"
                    value={clock(cfg?.[k])}
                    disabled={disabled || !cfg?.[k]}
                    onChange={(e) => {
                      if (e.target.value)
                        void write(dnd, {
                          ...cfg,
                          [k]: splitClock(e.target.value),
                        });
                    }}
                  />
                </label>
              )),
            )}
          {group(
            "audioSafety",
            has(volume) && (
              <label className="detailRow slider">
                {t(volume)}
                <span>{level ?? "—"} %</span>
                <input
                  type="range"
                  min="0"
                  max="100"
                  value={level ?? 0}
                  disabled={disabled || level === undefined}
                  onChange={(e) => adjust(+e.target.value)}
                  onBlur={() => {
                    if (editVolume !== null) {
                      void write(volume, {
                        action: "set_volume",
                        value: editVolume,
                      });
                      adjust(null);
                    }
                  }}
                  onPointerUp={(e) => e.currentTarget.blur()}
                  onKeyUp={(e) => {
                    if (e.key === "Enter") e.currentTarget.blur();
                  }}
                />
              </label>
            ),
            trigger(
              "SpeakerTestCapability",
              "play_test_sound",
              "play_test_sound",
            ),
            switchCap("KeyLockCapability", "locksKeys"),
          )}
          {has(volume) &&
            group(
              "nightVolume",
              toggle(
                "nightSchedule",
                quiet?.enabled,
                () => void saveQuiet({ enabled: !quiet?.enabled }),
                "nightHint",
              ),
              quiet && (
                <form
                  key={JSON.stringify(quiet)}
                  onSubmit={(e) => {
                    e.preventDefault();
                    const fields = new FormData(e.currentTarget);
                    void saveQuiet({
                      quietStart: String(fields.get("start")),
                      quietEnd: String(fields.get("end")),
                      quietVolume: Number(fields.get("volume")),
                    });
                  }}
                >
                  {(["quietStart", "quietEnd"] as const).map((k, i) => (
                    <label key={k} className="detailRow">
                      {t(i ? "to" : "from")}
                      <input
                        type="time"
                        required
                        name={i ? "end" : "start"}
                        defaultValue={quiet[k]}
                      />
                    </label>
                  ))}
                  <label className="detailRow">
                    {t("nightLevel")}
                    <input
                      type="number"
                      required
                      min="0"
                      max="100"
                      name="volume"
                      defaultValue={quiet.quietVolume}
                    />
                  </label>
                  <button type="submit" disabled={disabled}>
                    {t("save")}
                  </button>
                </form>
              ),
            )}
          {group(
            "wifi",
            row("WifiConfigurationCapability", "networkSignal"),
            row("WifiScanCapability"),
          )}
          {group(
            "mapsRooms",
            trigger("LocateCapability", "locate", "locate"),
            row("MapSegmentRenameCapability"),
            row("MapSegmentEditCapability"),
            row("MapSegmentMaterialControlCapability"),
            row("CombinedVirtualRestrictionsCapability"),
            row("MappingPassCapability"),
            row("MapResetCapability"),
          )}
          {group("general", row(qcap), row("BasicControlCapability"))}
        </>
      )}
      {section === "sensors" && (
        <>
          {group(
            "carpet",
            switchCap("CarpetModeControlCapability"),
            choice("CarpetSensorModeControlCapability", "mode"),
            quirk("Carpet First", "on"),
            quirk("Deep Carpet Cleaning", "on"),
            quirk("Increased Carpet Avoidance", "on"),
          )}
          {group(
            "obstacles",
            switchCap("ObstacleAvoidanceControlCapability"),
            switchCap("PetObstacleAvoidanceControlCapability"),
            quirk("Stain Cleaning", "on"),
            quirk("AI Obstacle Classification"),
            switchCap("CameraLightControlCapability"),
            quirk("Cliff Sensors", "on"),
          )}
          {group(
            "general",
            row("ObstacleImagesCapability"),
            row("CollisionAvoidantNavigationControlCapability"),
          )}
        </>
      )}
      {section === "station" && (
        <>
          <div className="dockActions">
            {trigger(
              "AutoEmptyDockManualTriggerCapability",
              "trigger",
              "trigger",
            )}
            {row("MopDockCleanManualTriggerCapability")}
            {row("MopDockDryManualTriggerCapability")}
          </div>
          {group(
            "dustDock",
            choice(
              "AutoEmptyDockAutoEmptyIntervalControlCapability",
              "interval",
            ),
            choice(
              "AutoEmptyDockAutoEmptyDurationControlCapability",
              "duration",
            ),
            quirk("Quiet Auto-Empty", "quiet", "normal"),
            quirk("Hair Cutting"),
            quirk("Hair Cutting Turbo", "on"),
          )}
          {group(
            "mopWash",
            quirk("Mop Dock Mop Wash Intensity"),
            choice("MopDockMopWashTemperatureControlCapability", "temperature"),
            quirk("Mop Dock Self-cleaning Frequency"),
            quirk("Mop Cleaning Frequency"),
            switchCap("MopDockMopAutoDryingControlCapability"),
            choice("MopDockMopDryingTimeControlCapability", "duration"),
            switchCap("MopTwistControlCapability"),
            switchCap("MopExtensionFurnitureLegHandlingControlCapability"),
          )}
        </>
      )}
      <Dialog.Root
        open={!!(picker || danger)}
        onOpenChange={(v) => {
          if (!v) {
            open(null);
            confirm(null);
          }
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className={danger ? "shade dangerShade" : "shade"} />
          <Dialog.Content className={danger ? "sheet dangerDialog" : "sheet"}>
            {danger && (
              <span className="dangerIcon" aria-hidden="true">
                ⚠
              </span>
            )}
            <Dialog.Title>
              {t(danger ? "disableCliffsTitle" : picker?.title || "")}
            </Dialog.Title>
            <Dialog.Description>
              {danger ? t("disableCliffsWarning") : picker?.description}
            </Dialog.Description>
            {danger ? (
              <>
                <label className="dangerCheck">
                  <input
                    type="checkbox"
                    checked={acknowledged}
                    onChange={(e) => acknowledge(e.target.checked)}
                  />
                  {t("acknowledgeRisk")}
                </label>
                <div className="dangerActions">
                  <Dialog.Close>{t("cancel")}</Dialog.Close>
                  <button
                    className="risk"
                    disabled={disabled || !acknowledged}
                    onClick={async () => {
                      if (await write(qcap, { id: danger.id, value: "off" }))
                        confirm(null);
                    }}
                  >
                    {t("disableCliffs")}
                  </button>
                </div>
              </>
            ) : (
              picker?.options.map((v) => (
                <button
                  key={v}
                  aria-pressed={v === picker.value}
                  disabled={disabled}
                  onClick={async () => {
                    if (await write(qcap, { id: picker.id, value: v }))
                      open(null);
                  }}
                >
                  {t(v)}
                </button>
              ))
            )}
            {!danger && <Dialog.Close>{t("close")}</Dialog.Close>}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </div>
  );
}
