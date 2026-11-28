import React, { useEffect, useState } from "react";
import { api, cap } from "./api";
import type { Common } from "./Saved";
export const presetTypes: Record<string, string> = {
  OperationModeControlCapability: "operation_mode",
  FanSpeedControlCapability: "fan_speed",
  WaterUsageControlCapability: "water_grade",
};
type Props = Common & { caps: string[]; select: (c: string) => void };
export default function PresetBands({ caps, t, disabled, run, select }: Props) {
  const [available, setAvailable] = useState<Record<string, string[]>>({}),
    [current, setCurrent] = useState<Record<string, string>>({});
  useEffect(() => {
    let active = true;
    async function load() {
      const attrs = await api("robot/state/attributes");
      if (!active) return;
      setCurrent(
        Object.fromEntries(
          attrs.filter((a: any) => a.type).map((a: any) => [a.type, a.value]),
        ),
      );
      for (const c of Object.keys(presetTypes).filter((c) =>
        caps.includes(c),
      )) {
        const rows = await api(cap(c) + "/presets");
        if (!active) return;
        setAvailable((v) => ({ ...v, [c]: rows }));
      }
    }
    load().catch(() => {});
    return () => {
      active = false;
    };
  }, [caps]);
  return (
    <>
      {Object.entries(presetTypes)
        .filter(([c]) => caps.includes(c))
        .map(([c, type]) => (
          <section className="presetBand" key={c}>
            <button className="bandTitle" onClick={() => select(c)}>
              {t(c)}
            </button>
            <div>
              {(available[c] || []).map((value) => (
                <button
                  key={value}
                  aria-pressed={value === current[type]}
                  disabled={disabled}
                  onClick={() =>
                    run(async () => {
                      await api(cap(c) + "/preset", "PUT", { name: value });
                      const attrs = await api("robot/state/attributes");
                      const observed = attrs.find(
                        (a: any) => a.type === type,
                      )?.value;
                      if (observed)
                        setCurrent((v) => ({ ...v, [type]: observed }));
                    })
                  }
                >
                  {t(value)}
                </button>
              ))}
            </div>
          </section>
        ))}
    </>
  );
}
