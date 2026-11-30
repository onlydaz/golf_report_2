// @vitest-environment jsdom
import { act, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { LiveProvider, useLive } from "./LiveProvider";
import { recipeApi } from "../lib/recipe";

const events = vi.hoisted(() => ({
  changed: undefined as (() => void) | undefined,
  database: undefined as ((status: { connected: boolean; error: null }) => void) | undefined,
}));
vi.mock("../lib/recipe", async importOriginal => ({
  ...await importOriginal<typeof import("../lib/recipe")>(),
  recipeApi: { list: vi.fn(), onChanged: (cb: () => void) => {
    events.changed = cb; return Promise.resolve(() => {});
  } },
}));
vi.mock("../lib/db", async importOriginal => {
  const original = await importOriginal<typeof import("../lib/db")>();
  return { ...original, db: { ...original.db,
    status: async () => ({ connected: true, error: null }), appInfo: async () => null,
  }, onDbStatus: (cb: typeof events.database) => { events.database = cb; return Promise.resolve(() => {}); },
  onSaved: async () => () => {}, onDbError: async () => () => {} };
});
vi.mock("../lib/plc", async importOriginal => ({
  ...await importOriginal<typeof import("../lib/plc")>(),
  plc: { status: async () => ({ state: "disconnected" }) },
  onPlcStatus: async () => () => {}, onControlArea: async () => () => {},
  onPollError: async () => () => {}, onRecord: async () => () => {},
  onPlcDiagnostics: async () => () => {}, getPlcDiagnostics: async () => ({ revision: 0, logs: [] }),
}));
vi.mock("../lib/production", () => ({ productionApi: {
  onChanged: async () => () => {}, get: async () => ({ selection: null, revision: 0 }),
} }));

it("refreshes the shared catalog on changes and reconnection without remounting an editor", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  let mounts = 0;
  function Editor() {
    const { catalog } = useLive();
    const [draft] = useState("unsaved recipe");
    useEffect(() => { mounts++; }, []);
    return <div>{draft}<span>{catalog.data?.map(row => row.sku).join(",")}</span></div>;
  }
  const summary = { id: 1, customer: "Khách hàng mới", sku: "NEW", recipeRev: 0, updatedAt: "", configured: false };
  vi.mocked(recipeApi.list).mockResolvedValue([]);
  const container = document.createElement("div"); document.body.append(container);
  const root = createRoot(container);
  try {
    await act(async () => { root.render(<LiveProvider><Editor /></LiveProvider>); });
    vi.mocked(recipeApi.list).mockResolvedValue([summary]);
    await act(async () => { events.changed!(); });
    expect(container.textContent).toContain("NEW");
    expect(container.textContent).toContain("unsaved recipe"); expect(mounts).toBe(1);
    const calls = vi.mocked(recipeApi.list).mock.calls.length;
    await act(async () => { events.database!({ connected: false, error: null }); });
    await act(async () => { events.database!({ connected: true, error: null }); });
    expect(vi.mocked(recipeApi.list).mock.calls.length).toBe(calls + 1);
    expect(container.textContent).toContain("unsaved recipe"); expect(mounts).toBe(1);
  } finally {
    await act(async () => { root.unmount(); }); container.remove();
  }
});
