import React from "react";
import * as Dialog from "@radix-ui/react-dialog";
import type { Options } from "./jobChoices";
type Props = {
  t: (s: string) => string;
  choices: Record<string, string[]>;
  values: Options;
  set: (id: string, v: string) => void;
  storedPasses: boolean;
  permanent: boolean;
  persist: (v: boolean) => void;
  passes: number;
  setPasses: (n: number) => void;
  maxPasses: number;
  open: boolean;
  close: () => void;
  submit?: () => void;
  disabled: boolean;
};
export default function JobOptions({
  t,
  choices,
  values,
  set,
  permanent,
  persist,
  passes,
  setPasses,
  maxPasses,
  storedPasses,
  open,
  close,
  submit,
  disabled,
}: Props) {
  const quick = values.CleanRouteControlCapability === "quick";
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(v) => {
        if (!v) close();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="shade" />
        <Dialog.Content
          className="sheet jobOptions"
          aria-describedby={undefined}
        >
          <Dialog.Title>{t("jobOptions")}</Dialog.Title>
          {Object.entries(choices).map(([id, opts]) => (
            <label key={id}>
              {t(id)}
              <select
                value={values[id] || ""}
                onChange={(e) => {
                  set(id, e.target.value);
                  if (
                    id === "CleanRouteControlCapability" &&
                    e.target.value === "quick"
                  )
                    persist(false);
                }}
              >
                {!values[id] && <option value="">{t("deviceSetting")}</option>}
                {opts.map((v) => (
                  <option key={v} value={v}>
                    {t(v)}
                  </option>
                ))}
              </select>
            </label>
          ))}
          {maxPasses > 1 && (
            <label>
              {t("passes")}
              <select
                value={passes}
                onChange={(e) => setPasses(Number(e.target.value))}
              >
                {storedPasses && (
                  <option value={0}>{t("favoritePasses")}</option>
                )}
                {Array.from({ length: maxPasses }, (_, i) => (
                  <option key={i + 1} value={i + 1}>
                    {i + 1}
                  </option>
                ))}
              </select>
            </label>
          )}
          <label>
            {t("applyOptions")}
            <select
              value={permanent && !quick ? "default" : "once"}
              onChange={(e) => persist(e.target.value === "default")}
            >
              <option value="once">{t("onlyOnce")}</option>
              <option disabled={quick} value="default">
                {t("saveDefault")}
              </option>
            </select>
          </label>
          {quick && <small>{t("quickOnce")}</small>}
          <button
            disabled={disabled}
            className="primary"
            onClick={submit || close}
          >
            {t(submit ? "startJob" : "doneOptions")}
          </button>
          {submit && <Dialog.Close>{t("cancel")}</Dialog.Close>}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
