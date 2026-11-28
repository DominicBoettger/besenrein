import React, { useEffect, useState } from "react";
import { api } from "./api";
import type { Common } from "./Saved";

const routes: Record<string, string> = {
  events: "events",
  logs: "valetudo/log/content",
  update: "updater/config",
  version: "valetudo/version",
  system: "system/host/info",
  diagnostics: "system/firmware/diagnostics",
  auth: "valetudo/config/interfaces/http/auth/basic",
  network: "networkadvertisement/config",
  mqtt: "valetudo/config/interfaces/mqtt",
  ntp: "ntpclient/config",
};
const additional: Record<string, string> = {
  logs: "valetudo/log/level",
  mqtt: "mqtt/properties",
  network: "networkadvertisement/properties",
  update: "updater/state",
  ntp: "ntpclient/status",
};
const fields: Record<string, string[]> = {
  auth: ["enabled", "username", "password"],
  network: ["enabled"],
  ntp: ["enabled", "server", "port", "timeout", "interval"],
  mqtt: [
    "enabled",
    "connection.host",
    "connection.port",
    "identity.identifier",
    "interfaces.homeassistant.enabled",
    "customizations.provideMapData",
    "customizations.topicPrefix",
    "connection.tls.enabled",
    "connection.tls.ca",
    "connection.authentication.credentials.enabled",
    "connection.authentication.credentials.username",
    "connection.authentication.credentials.password",
    "connection.authentication.clientCertificate.enabled",
    "connection.authentication.clientCertificate.certificate",
    "connection.authentication.clientCertificate.key",
  ],
};

function Values({ value, t }: { value: any; t: Common["t"] }) {
  if (value == null) return <>—</>;
  if (typeof value === "boolean") return <>{t(value ? "yes" : "no")}</>;
  if (typeof value !== "object") return <>{String(value)}</>;
  if (Array.isArray(value))
    return (
      <ul>
        {value.map((v, i) => (
          <li key={i}>
            <Values value={v} t={t} />
          </li>
        ))}
      </ul>
    );
  return (
    <dl>
      {Object.entries(value)
        .filter(([k]) => !["__class", "metaData"].includes(k))
        .map(([k, v]) => (
          <React.Fragment key={k}>
            <dt>{t(k)}</dt>
            <dd>
              <Values
                value={
                  k === "lastAction" && typeof v === "string"
                    ? v
                      ? t("guard." + v)
                      : null
                    : v
                }
                t={t}
              />
            </dd>
          </React.Fragment>
        ))}
    </dl>
  );
}

export default function SystemPanel({
  id,
  t,
  run,
}: Pick<Common, "t" | "run" | "disabled"> & { id: string }) {
  const [data, update] = useState<any>(),
    [info, setInfo] = useState<any>(),
    [error, fail] = useState(false);
  const [revision, refresh] = useState(0),
    [saving, setSaving] = useState(false);
  useEffect(() => {
    let active = true;
    update(undefined);
    fail(false);
    Promise.all([api(routes[id]), additional[id] ? api(additional[id]) : null])
      .then(([d, i]) => {
        if (active) {
          update(d);
          setInfo(i);
        }
      })
      .catch(() => {
        if (active) fail(true);
      });
    return () => {
      active = false;
    };
  }, [id, revision]);
  async function write(path: string, body: unknown) {
    setSaving(true);
    try {
      if (await run(() => api(path, "PUT", body))) refresh((r) => r + 1);
    } finally {
      setSaving(false);
    }
  }
  if (error) return <p role="alert">{t("failed")}</p>;
  if (data === undefined) return <p>{t("loading")}</p>;
  if (id === "events")
    return (
      <>
        {!data.length && <p>{t("noEvents")}</p>}
        {data.map((e: any) => (
          <article key={e.id}>
            <p>{e.message}</p>
            <button
              disabled={saving || e.processed}
              onClick={() =>
                write("events/" + encodeURIComponent(e.id) + "/interact", {
                  interaction: "ok",
                })
              }
            >
              {t(e.processed ? "processed" : "acknowledge")}
            </button>
          </article>
        ))}
      </>
    );
  if (id === "logs")
    return (
      <>
        <pre>{data}</pre>
        <label>
          {t("logLevel")}
          <select
            value={info.current}
            disabled={saving}
            onChange={(e) => write(additional.logs, { level: e.target.value })}
          >
            {info.presets.map((v: string) => (
              <option key={v}>{v}</option>
            ))}
          </select>
        </label>
        <button onClick={() => refresh((r) => r + 1)}>{t("refresh")}</button>
      </>
    );
  if (id === "update")
    return (
      <>
        <Values value={info} t={t} />
        <p>{t("releaseRecovery")}</p>
        <label>
          {t("channel")}
          <select
            disabled={saving}
            value={data.updateProvider}
            onChange={(e) =>
              write(routes.update, { updateProvider: e.target.value })
            }
          >
            <option value="github">{t("stable")}</option>
            <option value="github_nightly">{t("beta")}</option>
          </select>
        </label>
      </>
    );
  if (!fields[id]) return <Values value={data} t={t} />;
  function change(path: string, value: unknown) {
    const keys = path.split(".");
    update((original: any) => {
      const next = structuredClone(original);
      const parent = keys.slice(0, -1).reduce((node, key) => node[key], next);
      parent[keys[keys.length - 1]] = value;
      return next;
    });
  }
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        void write(routes[id], data);
      }}
    >
      {info && id !== "mqtt" && <Values value={info} t={t} />}
      {fields[id].map((path) => {
        const value = path.split(".").reduce((node, k) => node?.[k], data);
        const label = t("field_" + path.replaceAll(".", "_"));
        if (typeof value === "boolean")
          return (
            <label key={path}>
              <input
                type="checkbox"
                checked={value}
                onChange={(e) => change(path, e.target.checked)}
              />
              {label}
            </label>
          );
        if (/\.(ca|key|certificate)$/.test(path))
          return (
            <label key={path}>
              {label}
              <textarea
                value={value ?? ""}
                onChange={(e) => change(path, e.target.value)}
                spellCheck={false}
              />
            </label>
          );
        const numeric = typeof value === "number";
        return (
          <label key={path}>
            {label}
            <input
              type={
                numeric
                  ? "number"
                  : path.endsWith("password")
                    ? "password"
                    : "text"
              }
              value={value ?? ""}
              onChange={(e) =>
                change(path, numeric ? Number(e.target.value) : e.target.value)
              }
            />
          </label>
        );
      })}
      {id === "mqtt" && (
        <fieldset>
          <legend>{t("optionalEntities")}</legend>
          {info.optionalExposableCapabilities.map((c: string) => (
            <label key={c}>
              <input
                type="checkbox"
                checked={data.optionalExposedCapabilities.includes(c)}
                onChange={(e) =>
                  change(
                    "optionalExposedCapabilities",
                    e.target.checked
                      ? [...data.optionalExposedCapabilities, c]
                      : data.optionalExposedCapabilities.filter(
                          (s: string) => s !== c,
                        ),
                  )
                }
              />
              {t(c)}
            </label>
          ))}
        </fieldset>
      )}
      <button disabled={saving}>{t("save")}</button>
    </form>
  );
}
