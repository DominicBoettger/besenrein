import React from "react";
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import Overview from "../src/Overview";
import { translate } from "../src/api";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("recovers a locked overview after reload even when statistics fail", async () => {
  let reads = 0;
  vi.stubGlobal("fetch", async (url: string) => {
    if (url.endsWith("/KeyLockCapability")) {
      reads++;
      if (reads !== 1) return Response.json({ enabled: true });
    }
    if (url.endsWith("/favorites"))
      return Response.json([{ id: "1", name: "Hall" }]);
    return new Response(null, { status: 503 });
  });
  const overview = (
    <Overview
      t={(key) => translate("en", key)}
      caps={["CurrentStatisticsCapability", "KeyLockCapability"]}
      status="docked"
      disabled={false}
      map={null}
      go={vi.fn()}
      mode={vi.fn()}
      basic={vi.fn()}
      openFavorite={vi.fn()}
      run={vi.fn()}
    />
  );
  const first = render(overview);
  expect(screen.getByText(/Unknown.*retry/i)).toBeTruthy();
  expect(await screen.findByText("Hall ▸")).toBeTruthy();
  const check = () =>
    expect(screen.getByRole("switch").getAttribute("aria-checked")).toBe(
      "true",
    );
  await waitFor(check, { timeout: 4000 });
  first.unmount();
  render(overview);
  await waitFor(check);
});
