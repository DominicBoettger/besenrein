import { useState, useEffect } from "react";
import { api, cap, Attribute } from "./api";
export type Options = Record<string, string>;
const types: Options = {
  OperationModeControlCapability: "operation_mode",
  FanSpeedControlCapability: "fan_speed",
  WaterUsageControlCapability: "water_grade",
  CleanRouteControlCapability: "route",
};
export function useJobChoices(
  caps: string[],
  attrs: Attribute[],
  status: string,
  view: string,
  panel: string,
) {
  const [choices, setChoices] = useState<Record<string, string[]>>({});
  const [route, setRoute] = useState("");
  useEffect(() => {
    let live = true;
    Promise.allSettled(
      Object.keys(types)
        .filter((id) => caps.includes(id))
        .map(async (id) => {
          const isRoute = types[id] === "route";
          const body = await api(
            cap(id) + (isRoute ? "/properties" : "/presets"),
          );
          return [id, isRoute ? body.supportedRoutes : body] as const;
        }),
    )
      .then((pairs) => {
        if (live)
          setChoices(
            Object.fromEntries(
              pairs.flatMap((r) =>
                r.status === "fulfilled" && Array.isArray(r.value[1])
                  ? [r.value]
                  : [],
              ),
            ),
          );
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [caps]);
  useEffect(() => {
    let live = true;
    if (caps.includes("CleanRouteControlCapability"))
      api(cap("CleanRouteControlCapability"))
        .then((v) => {
          if (live) setRoute(v.route);
        })
        .catch(() => {});
    return () => {
      live = false;
    };
  }, [caps, status, view, panel]);
  const current: Options = {};
  for (const id of Object.keys(choices)) {
    const val =
      types[id] === "route"
        ? route
        : attrs.find(
            (a) => (a as Attribute & { type?: string }).type === types[id],
          )?.value;
    if (val && choices[id].includes(val)) current[id] = val;
  }
  return { choices, current };
}
