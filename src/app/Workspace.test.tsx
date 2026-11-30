// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { MemoryRouter, useLocation } from "react-router";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Role } from "../lib/auth";
import Workspace from "./Workspace";

const state = vi.hoisted(() => ({ role: "OPERATOR" as Role }));
vi.mock("./AuthProvider", () => ({ useAuth: () => ({ role: state.role,
  user: state.role === "OPERATOR" ? null : { id: 1, role: state.role },
}) }));
vi.mock("../pages/Monitor/Monitor", () => ({ default: () => <div>monitor</div> }));
vi.mock("../pages/History/History", () => ({ default: () => <div>history</div> }));
vi.mock("../pages/Reports/Reports", () => ({ default: () => <div>reports</div> }));
vi.mock("../pages/PlcConnection/PlcConnection", () => ({ default: () => <div>plc</div> }));
vi.mock("../pages/Recipe/Recipe", () => ({ default: () => <div>recipe</div> }));
vi.mock("../pages/Users/Users", () => ({ default: () => <div>users</div> }));
vi.mock("../pages/MeasurementDetail/MeasurementDetail", () => ({ default: () => null }));

let root: Root;
let container: HTMLDivElement;
function Path() { return <output>{useLocation().pathname}</output>; }
async function render(path: string) {
  await act(async () => { root.render(<MemoryRouter initialEntries={[path]}><Workspace /><Path /></MemoryRouter>); });
}
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div"); document.body.append(container); root = createRoot(container);
});
afterEach(async () => { await act(async () => root.unmount()); container.remove(); });

it.each(["OPERATOR", "LEADER", "ADMIN"] as const)("guards direct routes for %s", async role => {
  state.role = role;
  for (const path of ["/monitor", "/history", "/reports", "/plc", "/recipe", "/users"]) {
    // Remount the router for each direct URL.
    await act(async () => root.render(null));
    await render(path);
    const allowed = path === "/users" ? role === "ADMIN"
      : path === "/plc" || path === "/recipe" ? role !== "OPERATOR" : true;
    expect(container.querySelector("output")!.textContent).toBe(allowed ? path : "/monitor");
  }
});

it.each([
  ["LEADER", "/plc"], ["LEADER", "/recipe"],
  ["ADMIN", "/plc"], ["ADMIN", "/recipe"], ["ADMIN", "/users"],
] as const)("redirects %s from %s after logout or idle demotion", async (role, path) => {
  state.role = role;
  await render(path);
  expect(container.querySelector("output")!.textContent).toBe(path);
  state.role = "OPERATOR";
  await render(path);
  expect(container.querySelector("output")!.textContent).toBe("/monitor");
});
