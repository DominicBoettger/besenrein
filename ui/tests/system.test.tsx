import React from "react";
import { afterEach, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import SystemPanel from "../src/SystemPanel";
import { translate } from "../src/api";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
it("round-trips basic auth while preserving the existing password", async () => {
  const requests: RequestInit[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (_url: string, options: RequestInit) => {
      requests.push(options);
      return Response.json({ enabled: true, username: "test", password: "" });
    }),
  );
  render(
    <SystemPanel
      id="auth"
      t={(s) => translate("en", s)}
      disabled={false}
      run={async (fn) => {
        await fn();
        return true;
      }}
    />,
  );
  const username = await screen.findByLabelText("Username");
  fireEvent.change(username, { target: { value: "new-name" } });
  fireEvent.click(screen.getByText("Save"));
  await waitFor(() =>
    expect(requests.find((r) => r.method === "PUT")?.body).toBe(
      JSON.stringify({ enabled: true, username: "new-name", password: "" }),
    ),
  );
});
