import React, { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { api, cap, Language } from "./api";
import SettingsDetail from "./SettingsDetail";
import Icon from "./Icons";
import PresetBands, { presetTypes } from "./PresetBands";
import Editors from "./Editors";
import SystemPanel from "./SystemPanel";
import type { Common } from "./Saved";
const extra: Record<string, string> = {
  mqtt: "",
  auth: "",
  network: "",
  ntp: "",
  events: "events",
  logs: "valetudo/log/content",
  version: "valetudo/version",
  diagnostics: "system/firmware/diagnostics",
  system: "system/host/info",
  update: "updater/state",
};
const actions: Record<string, string[]> = {
  BasicControlCapability: ["start", "pause", "home", "stop"],
  LocateCapability: ["locate"],
  MappingPassCapability: ["start_mapping"],
  MapResetCapability: ["reset"],
  AutoEmptyDockManualTriggerCapability: ["trigger"],
  MopDockDryManualTriggerCapability: ["start", "stop"],
  MopDockCleanManualTriggerCapability: ["start", "stop"],
  SpeakerTestCapability: ["play_test_sound"],
};
const mapEdits = [
  "MapSegmentEditCapability",
  "MapSegmentRenameCapability",
  "MapSegmentMaterialControlCapability",
];
const preset = Object.keys(presetTypes);
function group(id: string) {
  if (/Dock/.test(id)) return "station";
  if (/Carpet|Obstacle|Camera|Collision/.test(id)) return "sensors";
  if (/Speed|Route|Mode|WaterUsage|Mop|Statistics/.test(id)) return "job";
  return "general";
}
type Props = Common & {
  caps: string[];
  lang: Language;
  displayName?: string;
  setDisplayName?: (s: string) => void;
  setLang: (l: Language) => void;
  drawRestrictions?: () => void;
};
export default function Tools({
  caps,
  t,
  run,
  disabled,
  lang,
  setLang,
  displayName = "",
  setDisplayName,
  drawRestrictions,
}: Props) {
  const [name, editName] = useState(displayName);
  useEffect(() => editName(displayName), [displayName]);
  const [revision, refresh] = useState(0);
  const [segments, setSegments] = useState<{ id: string; name: string }[]>([]),
    [confirm, setConfirm] = useState<null | (() => void)>(null);
  const [section, open] = useState(""),
    [id, select] = useState(""),
    [data, setData] = useState<any>(),
    [opts, setOpts] = useState<string[]>([]),
    [draft, setDraft] = useState(""),
    [password, setPassword] = useState(""),
    [loadError, fail] = useState(false);
  useEffect(() => {
    let active = true;
    setData(undefined);
    setOpts([]);
    setDraft("");
    setPassword("");
    fail(false);
    if (!id || Object.hasOwn(extra, id)) return;
    async function read() {
      const base = cap(id);
      let d: any,
        options: string[] = [];
      if (actions[id]) d = {};
      else if (mapEdits.includes(id)) {
        d = {};
        const rooms = await api(cap("MapSegmentationCapability"));
        if (active) setSegments(rooms);
      } else if (preset.includes(id)) {
        const attrs = await api("robot/state/attributes");
        d = { name: attrs.find((a: any) => a.type === presetTypes[id])?.value };
        options = await api(base + "/presets");
      } else {
        d = await api(base);
        if (
          d &&
          !Array.isArray(d) &&
          typeof d === "object" &&
          Object.keys(d).length === 1 &&
          !("enabled" in d)
        ) {
          const props = await api(base + "/properties");
          options = (Object.entries(props).find(
            ([k, v]) => k.startsWith("supported") && Array.isArray(v),
          )?.[1] || []) as string[];
        }
      }
      if (active) {
        setData(d);
        setOpts(options);
        setDraft(JSON.stringify(d, null, 2));
      }
    }
    read().catch(() => {
      if (active) fail(true);
    });
    return () => {
      active = false;
    };
  }, [id]);
  async function write(body: unknown, suffix = "") {
    if (await run(() => api(cap(id) + suffix, "PUT", body))) {
      refresh((i) => i + 1);
      select("");
    }
  }
  const groups = ["job", "sensors", "general", "station", "system"];
  const list = caps.filter(
    (c) =>
      group(c) === section &&
      !["MapSegmentationCapability", "ZoneCleaningCapability"].includes(c),
  );
  const key = Object.keys(data || {})[0];
  return (
    <section className="panel tools">
      {["general", "sensors", "station"].includes(section) ? (
        <SettingsDetail
          {...{ section, caps, t, disabled, run, revision }}
          select={(c) =>
            c === "CombinedVirtualRestrictionsCapability"
              ? drawRestrictions?.()
              : select(c)
          }
          back={() => open("")}
        />
      ) : section ? (
        <>
          <button onClick={() => open("")}>‹ {t("back")}</button>
          <h2>{t(section)}</h2>
          {section === "job" && (
            <PresetBands {...{ caps, t, disabled, run, select }} />
          )}
          {(section === "system"
            ? Object.keys(extra)
            : list.filter((c) => section !== "job" || !preset.includes(c))
          ).map((c) => (
            <button className="entry" key={c} onClick={() => select(c)}>
              {t(c)} <span>›</span>
            </button>
          ))}
        </>
      ) : (
        <>
          <div className="toolRows">
            {groups
              .filter((g) => g === "system" || caps.some((c) => group(c) === g))
              .map((g) => (
                <button
                  className="entry category"
                  key={g}
                  onClick={() => open(g)}
                  aria-label={t(g)}
                >
                  <i>
                    <Icon name={g} />
                  </i>
                  <span>
                    <strong>{t(g)}</strong>
                    <small>{t("desc_" + g)}</small>
                  </span>
                  <b>›</b>
                </button>
              ))}
          </div>
          <form
            onSubmit={async (e) => {
              e.preventDefault();
              const friendlyName = name.trim();
              if (
                await run(() =>
                  api("valetudo/config/customizations", "PUT", {
                    friendlyName,
                  }),
                )
              )
                setDisplayName?.(friendlyName);
            }}
          >
            <label>
              {t("displayName")}
              <input
                value={name}
                maxLength={64}
                placeholder={t("brand")}
                onChange={(e) => editName(e.target.value)}
              />
            </label>
            <button disabled={disabled || name.trim() === displayName}>
              {t("save")}
            </button>
          </form>
          <label>
            {t("language")}
            <select
              value={lang}
              onChange={(e) => setLang(e.target.value as Language)}
            >
              <option value="de">{t("de")}</option>
              <option value="en">{t("en")}</option>
            </select>
          </label>
        </>
      )}
      <Dialog.Root
        open={!!id}
        onOpenChange={(v) => {
          if (!v) {
            select("");
            setConfirm(null);
          }
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="shade" />
          <Dialog.Content aria-describedby={undefined} className="sheet">
            <Dialog.Title>{t(id)}</Dialog.Title>
            {Object.hasOwn(extra, id) ? (
              <SystemPanel {...{ id, t, run, disabled }} />
            ) : confirm ? (
              <>
                <h3>{t("danger")}</h3>
                <button
                  onClick={() => {
                    confirm();
                    setConfirm(null);
                  }}
                >
                  {t("confirm")}
                </button>
                <button onClick={() => setConfirm(null)}>{t("back")}</button>
              </>
            ) : loadError ? (
              <p role="alert">{t("failed")}</p>
            ) : data === undefined ? (
              <p>{t("loading")}</p>
            ) : actions[id] ? (
              actions[id].map((a) => (
                <button
                  key={a}
                  disabled={disabled}
                  onClick={() => {
                    if (["start_mapping", "reset"].includes(a))
                      setConfirm(() => () => void write({ action: a }));
                    else void write({ action: a });
                  }}
                >
                  {t(a)}
                </button>
              ))
            ) : id === "QuirksCapability" ? (
              data.map((q: any) => (
                <label key={q.id}>
                  {q.title || q.id}
                  <small>{q.description}</small>
                  <select
                    disabled={disabled}
                    defaultValue={q.value}
                    onChange={(e) => {
                      const value = e.target.value;
                      if (q.description?.includes("DANGEROUS"))
                        setConfirm(() => () => void write({ id: q.id, value }));
                      else void write({ id: q.id, value });
                    }}
                  >
                    {q.options.map((v: string) => (
                      <option key={v}>{v}</option>
                    ))}
                  </select>
                </label>
              ))
            ) : typeof data?.enabled === "boolean" &&
              Object.keys(data).length === 1 ? (
              <button
                disabled={disabled}
                role="switch"
                aria-checked={data.enabled}
                onClick={() =>
                  write({ action: data.enabled ? "disable" : "enable" })
                }
              >
                {t("enabled")}
              </button>
            ) : opts.length ? (
              opts.map((v) => (
                <button
                  disabled={disabled}
                  aria-pressed={data[key] === v}
                  key={v}
                  onClick={() =>
                    write({ [key]: v }, preset.includes(id) ? "/preset" : "")
                  }
                >
                  {t(v)}
                </button>
              ))
            ) : id === "SpeakerVolumeControlCapability" ? (
              <label>
                {t("level")}
                <input
                  type="range"
                  min="0"
                  max="100"
                  defaultValue={data.volume}
                  disabled={disabled}
                  onChange={(e) => setDraft(e.target.value)}
                />
                <button
                  disabled={disabled}
                  onClick={() =>
                    write({
                      action: "set_volume",
                      value: Number.isFinite(+draft) ? +draft : data.volume,
                    })
                  }
                >
                  {t("save")}
                </button>
              </label>
            ) : id === "WifiConfigurationCapability" ? (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const fd = new FormData(e.currentTarget);
                  void write({
                    ssid: fd.get("ssid"),
                    credentials: {
                      type: "wpa2_psk",
                      typeSpecificSettings: { password },
                    },
                  });
                }}
              >
                <label>
                  {t("ssid")}
                  <input
                    required
                    name="ssid"
                    defaultValue={data.details?.ssid}
                  />
                </label>
                <label>
                  {t("password")}
                  <input
                    type="password"
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                  />
                </label>
                <button disabled={disabled}>{t("save")}</button>
              </form>
            ) : id === "CurrentStatisticsCapability" ? (
              <dl>
                {data.map((s: any) => (
                  <React.Fragment key={s.type}>
                    <dt>{t(s.type === "time" ? "duration" : s.type)}</dt>
                    <dd>
                      {s.type === "time"
                        ? Math.round(s.value / 60) + " min"
                        : s.value / 10000 + " m²"}
                    </dd>
                  </React.Fragment>
                ))}
              </dl>
            ) : id === "WifiScanCapability" ? (
              <ul>
                {(Array.isArray(data) ? data : data.networks || []).map(
                  (n: any, i: number) => (
                    <li key={i}>
                      {n.details?.ssid || n.bssid} {n.details?.signal}
                    </li>
                  ),
                )}
              </ul>
            ) : (
              <Editors
                key={id}
                {...{ id, data, t, disabled, write, segments }}
              />
            )}
            <Dialog.Close>{t("close")}</Dialog.Close>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </section>
  );
}
