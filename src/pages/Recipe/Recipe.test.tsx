// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Role } from "../../lib/auth";
import { copyRecipeStations, emptyPoint, recipeApi, type Recipe as RecipeData } from "../../lib/recipe";
import Recipe from "./Recipe";

const state = vi.hoisted(() => ({ role: "LEADER" as Role }));
vi.mock("../../app/AuthProvider", () => ({ useAuth: () => ({ role: state.role }) }));
vi.mock("react-router", async importOriginal => ({
  ...await importOriginal<typeof import("react-router")>(),
  useBlocker: () => ({ state: "unblocked" }),
}));
vi.mock("../../lib/recipe", async importOriginal => ({
  ...await importOriginal<typeof import("../../lib/recipe")>(),
  recipeApi: { get: vi.fn(), save: vi.fn(), apply: vi.fn(), reconcile: vi.fn(), create: vi.fn() },
}));
vi.mock("../../app/LiveProvider", () => ({
  useLive: () => ({ dbStatus: { connected: true }, plcStatus: { state: "connected" },
    catalog: { data: [target], loading: false, error: "" } }),
  useProduction: () => ({ snapshot: null }),
  useLiveRecipe: () => ({ applying: false, setApplying: vi.fn(), setDraftDirty: vi.fn(), status: {
    commissioned: true, maxWriteWords: 100, confirmationReference: "OK", busy: false,
    needsReconcile: false, blockedReason: null, readError: null,
    handshake: { pcCmd: 0, plcAck: 0, plcIdle: 1, actSku: "TARGET", actRev: 2 },
  } }),
}));
// The real modal's copy/overwrite behavior is covered in RecipeModals.test.tsx.
vi.mock("./RecipeModals", () => ({
  CopyRecipeModal: ({ target: draft, onCopy, onClose }: {
    target: RecipeData; onCopy: (value: RecipeData) => void; onClose: () => void;
  }) => <button onClick={() => { onCopy(copyRecipeStations(draft, source)); onClose(); }}>Chọn nguồn</button>,
  CatalogModal: () => <div>Danh mục quản trị</div>,
}));

const station = () => ({ enabled: 0, numPoints: null, maxRot: null, settleTime: null,
  loadTol: null, bendTol: null, points: Array.from({ length: 10 }, emptyPoint) });
const target: RecipeData = { id: 1, customer: "TM", sku: "TARGET", configured: true, recipeRev: 2,
  updatedAt: "", stations: { butt: station(), tip: station() } };
const source: RecipeData = { ...target, id: 2, sku: "SOURCE", recipeRev: 9,
  stations: { butt: { ...station(), loadTol: 5 }, tip: station() } };
let root: Root;
let container: HTMLDivElement;
function button(text: string) {
  return Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find(node => node.textContent?.includes(text));
}
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  Object.defineProperty(window, "matchMedia", { configurable: true, value: () => ({
    matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {},
  }) });
  vi.clearAllMocks();
  vi.mocked(recipeApi.get).mockResolvedValue(structuredClone(target));
  vi.mocked(recipeApi.save).mockImplementation(async draft => ({ ...draft, recipeRev: draft.recipeRev + 1 }));
  vi.mocked(recipeApi.apply).mockResolvedValue({ outcome: "success", message: "OK" });
  container = document.createElement("div"); document.body.append(container); root = createRoot(container);
});
afterEach(async () => { await act(async () => root.unmount()); container.remove(); });
async function mount(role: Role) {
  state.role = role;
  await act(async () => root.render(<Recipe />));
  await act(async () => {
    document.querySelector('[aria-label="Mã hàng (SKU)"]')!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
  });
  await act(async () => document.querySelector<HTMLElement>('.ant-select-item-option[title="TARGET"]')!.click());
}

it.each(["LEADER", "ADMIN"] as const)("lets %s edit, copy, save and apply using the target revision", async role => {
  await mount(role);
  expect(container.querySelector('[aria-label="BUTT · Sử dụng trạm"]')).not.toBeNull();
  expect(button("Quản lý mã hàng") !== undefined).toBe(role === "ADMIN");
  await act(async () => button("Sao chép công thức")!.click());
  await act(async () => button("Chọn nguồn")!.click());
  expect(recipeApi.save).not.toHaveBeenCalled();
  expect(recipeApi.apply).not.toHaveBeenCalled();
  expect(button("Lưu công thức")!.disabled).toBe(false);
  await act(async () => button("Lưu công thức")!.click());
  expect(recipeApi.save).toHaveBeenCalledWith({ ...target, stations: source.stations });
  expect(button("Lưu công thức")!.disabled).toBe(true);
  await act(async () => button("Nạp xuống PLC")!.click());
  await act(async () => button("Xác nhận")!.click());
  expect(recipeApi.apply).toHaveBeenCalledExactlyOnceWith("TARGET", 3);
  expect(recipeApi.create).not.toHaveBeenCalled();
});

it("closes catalog management when Admin access is lost", async () => {
  await mount("ADMIN");
  await act(async () => button("Quản lý mã hàng")!.click());
  expect(container.textContent).toContain("Danh mục quản trị");
  state.role = "LEADER";
  await act(async () => root.render(<Recipe />));
  expect(container.textContent).not.toContain("Danh mục quản trị");
  expect(button("Quản lý mã hàng")).toBeUndefined();
  expect(button("Sao chép công thức")).toBeDefined();
});
