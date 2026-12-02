import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface ProductionSelection { customer: string; sku: string }
export type ProductionMode = { kind: "existing_plc" } | { kind: "recipe"; revision: number | null };
export interface ProductionSnapshot {
  selection: ProductionSelection | null; error: string | null; revision: number;
  mode: ProductionMode;
  sessionId: string; sessionStartedAt: string;
}
export function productionStatus(snapshot: ProductionSnapshot | undefined, connected: boolean) {
  const confirmed = connected && !!snapshot?.selection && !snapshot?.error;
  const label = !snapshot?.selection ? "Chưa chọn SKU" : !confirmed ? "Chưa xác nhận SKU" : snapshot?.mode.kind === "existing_plc"
    ? "Sử dụng thông số hiện có của PLC" : "Sử dụng Recipe đã xác nhận với PLC";
  return { confirmed, label };
}
export const productionApi = {
  get: () => invoke<ProductionSnapshot>("production_get"),
  confirm: (selection: ProductionSelection) =>
    invoke<ProductionSnapshot>("production_confirm", { ...selection }),
  onChanged: (cb: (value: ProductionSnapshot) => void) => listen<ProductionSnapshot>("production://changed", e => cb(e.payload)),
};
