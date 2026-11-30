// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { CatalogModal, CopyRecipeModal } from "./RecipeModals";
import { emptyPoint, recipeApi, type Recipe } from "../../lib/recipe";

vi.mock("../../lib/recipe", async importOriginal => ({
  ...await importOriginal<typeof import("../../lib/recipe")>(),
  recipeApi: { get: vi.fn(), create: vi.fn(), save: vi.fn(), apply: vi.fn() },
}));
vi.mock("../../app/LiveProvider", () => ({ useLive: () => ({ catalog: {
  data: [target, source], loading: false, error: "",
} }) }));
const station = () => ({ enabled: 1, numPoints: 1, maxRot: 0, settleTime: 0, loadTol: 0, bendTol: 0,
  points: Array.from({ length: 10 }, emptyPoint) });
const target: Recipe = { id: 1, customer: "TM", sku: "TARGET", configured: false, recipeRev: 0, updatedAt: "",
  stations: { butt: station(), tip: station() } };
const source: Recipe = { id: 2, customer: "Khách hàng mới", sku: "SOURCE", configured: true, recipeRev: 9, updatedAt: "",
  stations: { butt: station(), tip: station() } };
source.stations.butt.points[0].load = 123;
const onCopy = vi.fn();
const onClose = vi.fn();
const onBusyChange = vi.fn();
let root: Root;
let container: HTMLDivElement;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  Object.defineProperty(window, "matchMedia", { configurable: true, value: () => ({
    matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {},
  }) });
  vi.clearAllMocks();
  vi.mocked(recipeApi.get).mockResolvedValue(source);
  container = document.createElement("div"); document.body.append(container); root = createRoot(container);
});
afterEach(async () => { await act(async () => { root.unmount(); }); container.remove(); });
function button(text: string) {
  return Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find(node => node.textContent?.includes(text))!;
}
async function select(label: string, title: string) {
  await act(async () => {
    document.querySelector(`[aria-label="${label}"]`)!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
  });
  await act(async () => {
    document.querySelector<HTMLElement>(`.ant-select-item-option[title="${title}"]`)!.click();
  });
}
async function openCopy(dirty = false) {
  await act(async () => { root.render(<CopyRecipeModal target={target} dirty={dirty} disabled={false}
    onBusyChange={onBusyChange} onCopy={onCopy} onClose={onClose} />); });
  await select("Khách hàng nguồn", source.customer);
  await select("SKU nguồn", source.sku);
}

async function submitCatalog(customer: string, sku: string) {
  await act(async () => {
    const setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    for (const [label, value] of [["Khách hàng của mã hàng mới", customer], ["SKU mới", sku]]) {
      const input = document.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;
      setValue.call(input, value); input.dispatchEvent(new Event("input", { bubbles: true }));
    }
    document.querySelector(".ant-modal form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await new Promise(done => setTimeout(done, 30));
  });
}

it("copies across customers into the target draft without saving or applying", async () => {
  await openCopy();
  await act(async () => { button("Sao chép vào bản nháp").click(); });
  expect(recipeApi.get).toHaveBeenCalledWith("SOURCE");
  expect(onCopy).toHaveBeenCalledWith({ ...target, stations: source.stations });
  expect(onClose).toHaveBeenCalledOnce();
  expect(recipeApi.save).not.toHaveBeenCalled(); expect(recipeApi.apply).not.toHaveBeenCalled();
});

it("keeps an edited draft when the overwrite confirmation is cancelled", async () => {
  await openCopy(true);
  await act(async () => { button("Sao chép vào bản nháp").click(); });
  expect(onCopy).not.toHaveBeenCalled();
  await act(async () => { button("Tiếp tục sửa").click(); });
  expect(onCopy).not.toHaveBeenCalled(); expect(onClose).not.toHaveBeenCalled();
  expect(onBusyChange.mock.calls).toEqual([[true], [false]]);
});

it("keeps the draft and dialog after a source-load failure", async () => {
  vi.mocked(recipeApi.get).mockRejectedValue("Không tải được nguồn");
  await openCopy();
  await act(async () => { button("Sao chép vào bản nháp").click(); });
  expect(document.body.textContent).toContain("Không tải được nguồn");
  expect(onCopy).not.toHaveBeenCalled(); expect(onClose).not.toHaveBeenCalled();
});

it("discards a late source response after the Admin dialog is unmounted", async () => {
  let resolve!: (recipe: Recipe) => void;
  vi.mocked(recipeApi.get).mockReturnValue(new Promise(done => { resolve = done; }));
  await openCopy();
  await act(async () => { button("Sao chép vào bản nháp").click(); });
  await act(async () => { root.render(null); });
  await act(async () => { resolve(source); });
  expect(onCopy).not.toHaveBeenCalled();
});

it("validates duplicate catalog SKUs without calling create", async () => {
  await act(async () => { root.render(<CatalogModal disabled={false} onClose={onClose} />); });
  await submitCatalog("New customer", "TARGET");
  expect(recipeApi.create).not.toHaveBeenCalled();
  expect(document.body.textContent).toContain("Mã hàng đã tồn tại");
});

it("creates a trimmed customer/SKU without saving a recipe, applying PLC, or changing the target", async () => {
  vi.mocked(recipeApi.create).mockResolvedValue({
    id: 3, customer: "Khách hàng mới", sku: "NEW", recipeRev: 0, configured: false, updatedAt: "",
  });
  await act(async () => { root.render(<CatalogModal disabled={false} onClose={onClose} />); });
  await submitCatalog(" Khách hàng mới ", " NEW ");
  expect(recipeApi.create).toHaveBeenCalledWith("Khách hàng mới", "NEW");
  expect(document.querySelector<HTMLInputElement>('[aria-label="SKU mới"]')!.value).toBe("");
  expect(recipeApi.save).not.toHaveBeenCalled(); expect(recipeApi.apply).not.toHaveBeenCalled();
  expect(onCopy).not.toHaveBeenCalled(); expect(onClose).not.toHaveBeenCalled();
});
