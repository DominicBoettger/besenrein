import React from "react";
import { afterEach, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import Saved from "../src/Saved";
import { translate, points } from "../src/api";
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
it("posts a named favorite with its selection and Home Assistant preference", async () => {
  const fetch = vi
    .fn()
    .mockResolvedValue(
      new Response("[]", { headers: { "content-type": "application/json" } }),
    );
  fetch.mockImplementation(
    async () =>
      new Response("[]", { headers: { "content-type": "application/json" } }),
  );
  vi.stubGlobal("fetch", fetch);
  const go = vi.fn();
  render(
    <Saved
      t={(s) => translate("en", s)}
      go={go}
      view="saveFav"
      selection={[{ segmentId: "1", iterations: 2 }]}
      disabled={false}
      run={async (f) => {
        await f();
        return true;
      }}
      kind="rooms"
    />,
  );
  fireEvent.change(screen.getByLabelText("Name"), {
    target: { value: "Study" },
  });
  fireEvent.click(screen.getByLabelText("Home Assistant button"));
  fireEvent.click(screen.getByText("Save"));
  await waitFor(() => expect(go).toHaveBeenCalledWith("favorites"));
  expect(JSON.parse(fetch.mock.calls.at(-1)![1].body)).toEqual({
    name: "Study",
    kind: "rooms",
    items: [{ segmentId: "1", iterations: 2 }],
    haButton: false,
  });
});
it("preserves the public rectangle point order", () => {
  expect(points({ x1: 2, y1: 3, x2: 5, y2: 7 })).toEqual({
    pA: { x: 2, y: 3 },
    pB: { x: 5, y: 3 },
    pC: { x: 5, y: 7 },
    pD: { x: 2, y: 7 },
  });
});
import Tools from "../src/Tools";
it("requires a second confirmation before submitting a map reset", async () => {
  const calls: unknown[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url, opts) => {
      calls.push([url, opts]);
      return new Response("OK");
    }),
  );
  render(
    <Tools
      caps={["MapResetCapability"]}
      t={(s) => translate("en", s)}
      disabled={false}
      run={async (f) => {
        await f();
        return true;
      }}
      lang="en"
      setLang={() => {}}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "General" }));
  fireEvent.click(screen.getByRole("button", { name: /Map Reset/ }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Reset", exact: true }),
  );
  expect(calls).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "Confirm", exact: true }));
  await waitFor(() => expect(calls).toHaveLength(1));
});
