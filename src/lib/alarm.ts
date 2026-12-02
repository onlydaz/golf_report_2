import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type AlarmQuality = "unconfigured" | "disabled" | "waiting" | "fresh" | "disconnected" | "paused" | "error" | "stale";
export interface AlarmDefinition { address: number; name: string }
export interface AlarmConfig {
  enabled: boolean;
  startAddress: number | null;
  coilCount: number;
  pollIntervalMs: number;
  definitions: AlarmDefinition[];
}
export interface AlarmConfigView { revision: number; config: AlarmConfig }
export interface AlarmRow extends AlarmDefinition {
  index: number;
  value: boolean | null;
  active: boolean | null;
  firstObservedAt: string | null;
  observationGap: boolean;
}
export interface AlarmSnapshot {
  revision: number;
  configRevision: number;
  enabled: boolean;
  startAddress: number | null;
  coilCount: number;
  pollIntervalMs: number;
  quality: AlarmQuality;
  reason: string | null;
  sampledAt: string | null;
  rows: AlarmRow[];
}
export const alarmApi = {
  snapshot: () => invoke<AlarmSnapshot>("alarm_snapshot"),
  config: () => invoke<AlarmConfigView>("alarm_config_get"),
  save: (config: AlarmConfig, expectedRevision: number) => invoke<AlarmConfigView>("alarm_config_save", { config, expectedRevision }),
  onSnapshot: (receive: (snapshot: AlarmSnapshot) => void) => listen<AlarmSnapshot>("alarm://snapshot", e => receive(e.payload)),
};
export const alarmQualityLabel: Record<AlarmQuality, string> = {
  unconfigured: "Chưa cấu hình", disabled: "Đã tắt giám sát", waiting: "Chờ cập nhật",
  fresh: "Đang giám sát", disconnected: "Mất kết nối PLC",
  paused: "Tạm hoãn cập nhật", error: "Lỗi giám sát", stale: "Dữ liệu đã cũ",
};
export const alarmFresh = (snapshot?: AlarmSnapshot | null) => snapshot?.quality === "fresh";
