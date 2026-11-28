import React from "react";
import { afterEach, expect, it, vi } from "vitest";
import {
  render,
  screen,
  waitFor,
  fireEvent,
  cleanup,
} from "@testing-library/react";
import Saved from "../src/Saved";
import { translate } from "../src/api";
vi.mock("../src/Map", () => ({ default: () => null }));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
const props = {
  t: (key: string) => translate("en", key),
  go: () => {},
  kind: "rooms",
  selection: [],
  disabled: false,
  run: async (fn: () => Promise<unknown>) => {
    await fn();
    return true;
  },
};
function server(routes: Record<string, unknown>) {
  const writes: { method: string; path: string; body: unknown }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init: RequestInit) => {
      const path = url.replace("/api/v2/", "");
      if (init.method !== "GET")
        writes.push({
          method: init.method!,
          path,
          body: init.body ? JSON.parse(String(init.body)) : undefined,
        });
      return new Response(JSON.stringify(routes[path] ?? {}), {
        headers: { "content-type": "application/json" },
      });
    }),
  );
  return writes;
}
it("saves a UTC room schedule with ordered preset actions and the requested passes", async () => {
  const writes = server({
    timers: {},
    "timers/properties": {
      supportedActions: ["full_cleanup", "segment_cleanup"],
      supportedPreActions: ["fan_speed_control"],
    },
    "robot/capabilities/MapSegmentationCapability": [
      { id: "2", name: "Study" },
    ],
    "robot/capabilities/MapSegmentationCapability/properties": {
      iterationCount: { max: 3 },
    },
    "robot/capabilities/FanSpeedControlCapability/presets": ["min", "medium"],
  });
  render(<Saved {...props} view="schedule" />);
  fireEvent.change(await screen.findByLabelText("Cleaning area"), {
    target: { value: "segment_cleanup" },
  });
  fireEvent.click(screen.getByLabelText("Study"));
  fireEvent.change(screen.getByLabelText("Passes"), { target: { value: "2" } });
  fireEvent.change(
    screen.getByLabelText(props.t("FanSpeedControlCapability")),
    { target: { value: "medium" } },
  );
  fireEvent.change(screen.getByLabelText("Time (UTC)"), {
    target: { value: "07:35" },
  });
  fireEvent.click(screen.getByLabelText("Mo"));
  fireEvent.click(screen.getByText("Save"));
  await waitFor(() =>
    expect(writes).toEqual([
      {
        method: "POST",
        path: "timers",
        body: {
          action: {
            type: "segment_cleanup",
            params: { segment_ids: ["2"], iterations: 2, custom_order: false },
          },
          pre_actions: [
            { type: "fan_speed_control", params: { value: "medium" } },
          ],
          label: "",
          hour: 7,
          minute: 35,
          dow: [2, 3, 4, 5],
          enabled: true,
        },
      },
    ]),
  );
});
it("replaces a missing room on the current map and retains the existing favorite UUID", async () => {
  const writes = server({
    favorites: [
      {
        id: "original",
        name: "Study run",
        kind: "rooms",
        items: [{ segmentId: "9", iterations: 1 }],
        haButton: true,
        canStart: false,
        needsReview: true,
        unavailableReason: "missing_room",
      },
    ],
  });
  render(
    <Saved
      {...props}
      view="favorites"
      map={{
        size: { x: 200, y: 100 },
        pixelSize: 5,
        entities: [],
        layers: [
          {
            type: "segment",
            metaData: { segmentId: "2", name: "Study" },
            compressedPixels: [0, 0, 2],
          },
        ],
      }}
    />,
  );
  expect(
    (
      (await screen.findByRole("button", {
        name: /Run now/,
      })) as HTMLButtonElement
    ).disabled,
  ).toBe(true);
  fireEvent.click(screen.getByText("Review"));
  expect((screen.getByText("Save") as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByLabelText("Room 9"));
  fireEvent.click(screen.getByLabelText("Study"));
  fireEvent.click(screen.getByText("Save"));
  await waitFor(() =>
    expect(writes).toEqual([
      {
        method: "PUT",
        path: "favorites/original",
        body: {
          name: "Study run",
          haButton: true,
          kind: "rooms",
          items: [{ segmentId: "2", iterations: 1 }],
          review: true,
        },
      },
    ]),
  );
});
