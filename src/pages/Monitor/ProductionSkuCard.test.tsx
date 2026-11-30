// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ProductionSkuCard } from "./Monitor";
import { productionApi, type ProductionSnapshot } from "../../lib/production";

const { state, setApplying } = vi.hoisted(() => {
  const state = { applying: false };
  return { state, setApplying: vi.fn((value: boolean) => { state.applying = value; }) };
});
const snapshot: ProductionSnapshot = {
  selection: { customer: "TM", sku: "MH1253R" }, mode: { kind: "recipe", revision: 1 },
  error: null, revision: 1, sessionId: "old-session", sessionStartedAt: "2026-11-26T00:00:00Z",
};
vi.mock("../../app/AuthProvider", () => ({ useAuth: () => ({ role: "OPERATOR", user: null }) }));
vi.mock("../../app/LiveProvider", () => ({
  useLive: () => ({ dbStatus: { connected: true }, plcStatus: { state: "connected" }, catalog: {
    loading: false, error: "", data: ["MH1253R", "MH1287S"].map((sku, index) => ({
      id: index + 1, customer: "TM", sku, recipeRev: 1, updatedAt: "", configured: true,
    })),
  } }),
  useProduction: () => ({ snapshot }),
  useLiveRecipe: () => ({ applying: state.applying, setApplying }),
  useControl: () => ({ control: null, lastPoll: null, pollError: null }),
}));
vi.mock("../../lib/production", async importOriginal => ({
  ...await importOriginal<typeof import("../../lib/production")>(),
  productionApi: { confirm: vi.fn() },
}));

let root: Root;
let container: HTMLDivElement;
beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  Object.defineProperty(window, "matchMedia", { configurable: true, value: () => ({
    matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {},
  }) });
  vi.clearAllMocks(); state.applying = false;
  container = document.createElement("div"); document.body.append(container); root = createRoot(container);
  await act(async () => { root.render(<ProductionSkuCard />); });
});
afterEach(async () => { await act(async () => { root.unmount(); }); container.remove(); });

function button(text: string) {
  return Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find(node => node.textContent?.includes(text))!;
}
async function chooseSku() {
  await act(async () => { button("Đổi SKU").click(); });
  await act(async () => {
    document.querySelector('[aria-label="SKU sản xuất"]')!
      .dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
  });
  await act(async () => {
    document.querySelector<HTMLElement>('.ant-select-item-option[title="MH1287S"]')!.click();
  });
}

it("keeps the current SKU visible and blocks duplicate requests until confirmation succeeds", async () => {
  let resolve!: (value: ProductionSnapshot) => void;
  vi.mocked(productionApi.confirm).mockReturnValue(new Promise(done => { resolve = done; }));
  await chooseSku();
  await act(async () => { button("Xác nhận SKU").click(); });
  expect(productionApi.confirm).toHaveBeenCalledExactlyOnceWith({ customer: "TM", sku: "MH1287S" });
  expect(setApplying.mock.calls).toEqual([[true]]);
  expect(container.querySelector(".monitor-sku")!.textContent).toBe("MH1253R");
  expect(document.querySelector(".ant-modal")!.textContent).toContain("Lựa chọn mã hàng");
  expect(button("Xác nhận SKU").disabled).toBe(true);
  expect(button("Hủy").disabled).toBe(true);
  await act(async () => { button("Xác nhận SKU").click(); });
  expect(productionApi.confirm).toHaveBeenCalledTimes(1);
  await act(async () => { resolve({ ...snapshot, selection: { customer: "TM", sku: "MH1287S" }, sessionId: "new-session" }); });
  expect(setApplying.mock.calls).toEqual([[true], [false]]);
  await vi.waitFor(() => {
    expect(document.querySelector<HTMLDivElement>(".ant-modal-wrap")?.style.display ?? "none").toBe("none");
  });
  // Only production://changed updates the card; a command reply never changes it optimistically.
  expect(container.querySelector(".monitor-sku")!.textContent).toBe("MH1253R");
});

it.each(["PLC từ chối công thức", "Chưa xác định kết quả nạp; cần đối chiếu PLC"])(
  "keeps the chosen SKU and modal after error: %s", async message => {
    vi.mocked(productionApi.confirm).mockRejectedValue(message);
    await chooseSku();
    await act(async () => { button("Xác nhận SKU").click(); });
    expect(document.querySelector(".ant-modal")!.textContent).toContain(message);
    expect(document.querySelector(".ant-modal")!.textContent).toContain("MH1287S");
    expect(container.querySelector(".monitor-sku")!.textContent).toBe("MH1253R");
    expect(setApplying.mock.calls).toEqual([[true], [false]]);
    expect(button("Xác nhận SKU").disabled).toBe(false);
  },
);

it("disables SKU changes while another recipe operation is in progress", async () => {
  state.applying = true;
  await act(async () => { root.render(<ProductionSkuCard />); });
  expect(button("Đổi SKU").disabled).toBe(true);
  expect(productionApi.confirm).not.toHaveBeenCalled();
});
