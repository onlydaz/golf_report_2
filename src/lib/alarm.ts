import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type AlarmQuality = "waiting" | "fresh" | "disconnected" | "paused" | "error" | "stale";
export type AlarmStation = 2 | 3 | 5;
export const alarmStations: AlarmStation[] = [2, 3, 5];
export const alarmStationName = (station: number) =>
  station === 2 ? "Trạm BUTT" : station === 3 ? "Trạm TIP" : station === 5 ? "Trạm tay gắp" : "—";

export interface AlarmRow {
  station: AlarmStation;
  state: number;
  block: number;
  address: number;
  name: string;
  active: boolean | null;
  firstObservedAt: string | null;
  observationGap: boolean;
}
export interface AlarmBlock {
  startAddress: number;
  count: number;
  quality: AlarmQuality;
  reason: string | null;
  sampledAt: string | null;
}
export interface AlarmSnapshot {
  revision: number;
  pollIntervalMs: number;
  quality: AlarmQuality;
  reason: string | null;
  blocks: AlarmBlock[];
  machine: { ready: boolean | null; running: boolean | null };
  rows: AlarmRow[];
}
export const alarmApi = {
  snapshot: () => invoke<AlarmSnapshot>("alarm_snapshot"),
  onSnapshot: (receive: (snapshot: AlarmSnapshot) => void) => listen<AlarmSnapshot>("alarm://snapshot", e => receive(e.payload)),
};
export const alarmQualityLabel: Record<AlarmQuality, string> = {
  waiting: "Chờ cập nhật",
  fresh: "Đang giám sát", disconnected: "Mất kết nối PLC",
  paused: "Tạm hoãn cập nhật", error: "Lỗi giám sát", stale: "Dữ liệu đã cũ",
};
export const alarmFresh = (snapshot?: AlarmSnapshot | null) => snapshot?.quality === "fresh";
export const alarmRowFresh = (snapshot: AlarmSnapshot, row: AlarmRow) =>
  snapshot.blocks[row.block]?.quality === "fresh";
export const alarmSort = (a: AlarmRow, b: AlarmRow) =>
  Number(b.active === true) - Number(a.active === true)
  || (b.firstObservedAt ?? "").localeCompare(a.firstObservedAt ?? "")
  || a.address - b.address;

// Apply to a copied snapshot for display; this never reads PLC or changes retained bit values.
export function alarmDisplaySnapshot(snapshot: AlarmSnapshot, now: number, quality?: AlarmQuality, reason?: string): AlarmSnapshot {
  const blocks = snapshot.blocks.map(block => {
    if (quality) return { ...block, quality, reason: reason ?? null };
    if (["fresh", "waiting"].includes(block.quality) && block.sampledAt
      && now - Date.parse(block.sampledAt) > 2 * snapshot.pollIntervalMs + 1000) {
      return { ...block, quality: "stale" as const, reason: "Chưa cập nhật; giữ trạng thái cuối đã biết." };
    }
    return block;
  });
  const worst = (["disconnected", "error", "paused", "stale", "waiting"] as AlarmQuality[])
    .map(q => blocks.slice(1).find(b => b.quality === q)).find(b => b !== undefined);
  return { ...snapshot, blocks, quality: worst?.quality ?? "fresh",
    reason: worst?.reason ?? null };
}
