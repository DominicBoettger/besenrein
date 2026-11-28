import React from "react";
import { afterEach, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import SettingsDetail from "../src/SettingsDetail";
import { translate } from "../src/api";
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
const base = {
  t: (s: string) => translate("en", s),
  run: async (f: () => Promise<unknown>) => {
    await f();
    return true;
  },
  disabled: false,
  select: () => {},
  back: () => {},
  revision: 0,
};
it("keeps the configured quiet-hour interval when toggling DND", async () => {
  let config = {
    enabled: true,
    start: { hour: 22, minute: 10 },
    end: { hour: 7, minute: 45 },
  };
  const sends: unknown[] = [];
  vi.stubGlobal("fetch", async (_url: string, opts: any) => {
    if (opts.method === "PUT") {
      config = JSON.parse(opts.body);
      sends.push(config);
    }
    return Response.json(config);
  });
  render(
    <SettingsDetail
      {...base}
      section="general"
      caps={["DoNotDisturbCapability"]}
    />,
  );
  const toggle = screen.getByRole("switch", { name: "Quiet hours" });
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("true"));
  fireEvent.click(toggle);
  await waitFor(() =>
    expect(sends).toEqual([
      {
        enabled: false,
        start: { hour: 22, minute: 10 },
        end: { hour: 7, minute: 45 },
      },
    ]),
  );
});
it("requires confirmation for the inline cliff sensor switch", async () => {
  const q = {
    id: "test-cliffs",
    title: "Cliff Sensors",
    options: ["on", "off"],
    value: "on",
    description: "Fall hazard",
  };
  const sends: unknown[] = [];
  vi.stubGlobal("fetch", async (_url: string, opts: any) => {
    if (opts.method === "PUT") sends.push(JSON.parse(opts.body));
    return Response.json([q]);
  });
  render(
    <SettingsDetail {...base} section="sensors" caps={["QuirksCapability"]} />,
  );
  fireEvent.click(await screen.findByRole("switch", { name: "Cliff Sensors" }));
  expect(sends).toEqual([]);
  const submit = screen.getByRole("button", {
    name: "Turn off",
  }) as HTMLButtonElement;
  expect(submit.disabled).toBe(true);
  fireEvent.click(
    screen.getByRole("checkbox", { name: "I understand the risk" }),
  );
  expect(submit.disabled).toBe(false);
  fireEvent.click(submit);
  await waitFor(() =>
    expect(sends).toEqual([{ id: "test-cliffs", value: "off" }]),
  );
});

it("saves the night level and interval separately from the current speaker volume", async () => {
  let quiet = {
    enabled: true,
    quietStart: "20:00",
    quietEnd: "08:00",
    quietVolume: 0,
  };
  const writes: unknown[] = [];
  vi.stubGlobal("fetch", async (url: string, opts: any) => {
    if (!url.endsWith("/quiet-volume")) return Response.json({ volume: 73 });
    if (opts.method === "PUT") {
      const patch = JSON.parse(opts.body);
      writes.push(patch);
      quiet = { ...quiet, ...patch };
    }
    return Response.json(quiet);
  });
  render(
    <SettingsDetail
      {...base}
      section="general"
      caps={["SpeakerVolumeControlCapability"]}
    />,
  );
  fireEvent.change(await screen.findByRole("spinbutton"), {
    target: { value: "7" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() =>
    expect(writes).toEqual([
      { quietStart: "20:00", quietEnd: "08:00", quietVolume: 7 },
    ]),
  );
});
