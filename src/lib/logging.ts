import { invoke, isTauri } from "@tauri-apps/api/core";

const logGroupMembers: Record<string, readonly string[]> = {
  "Hệ thống": ["Ứng dụng", "Frontend"],
  "PLC": ["PLC", "Thu thập"],
  "Cơ sở dữ liệu": ["Database"],
  "Sản xuất": ["SKU", "Recipe", "Danh mục"],
  "Tài khoản": ["Tài khoản"],
  "Alarm": ["Alarm"],
};
export const logGroups = Object.keys(logGroupMembers);
export const logGroupLabel = (group: string) => logGroups.find(label => logGroupMembers[label].includes(group)) ?? group;
export type LogLevel = "INFO" | "WARN" | "ERROR";
export interface LogFilter { from?: string; to?: string; level?: LogLevel; group?: string; search?: string; events?: string[] }
export interface LogEntry {
  id: string; at: string; level: LogLevel; group: string; event: string; message: string; actor: string;
  context: { recordSeq?: number; stickNo?: number; sku?: string; productionSession?: string;
    alarm?: { address: number; name: string; station?: number; state?: number; mAddress?: number;
      coilState?: boolean; value?: number | null; firstObservedAt: string | null; observationGap: boolean } };
  detail?: string;
}
export interface LogPage { items: LogEntry[]; total: number; writeFailed: boolean; dropped: number }
/** Historical WORD logs keep their original address space; never relabel them as Coils. */
export const alarmLogAddress = (alarm: NonNullable<LogEntry["context"]["alarm"]>) =>
  alarm.mAddress != null ? `M${alarm.mAddress}`
    : typeof alarm.coilState === "boolean" ? `Coil ${alarm.address}` : `D${alarm.address} (WORD cũ)`;
export const alarmLogValue = (alarm: LogEntry["context"]["alarm"]) =>
  typeof alarm?.coilState === "boolean" ? String(alarm.coilState) : alarm?.value ?? "—";
// Share the same expansion for listing and export; persisted groups remain unchanged.
const toBackendFilter = ({ group, ...filter }: LogFilter) => ({
  ...filter, groups: group ? logGroupMembers[group] ?? [group] : undefined,
});
// Share only in-flight reads, including StrictMode effect replays; never cache results.
const pendingLists = new Map<string, Promise<LogPage>>();
export const logsApi = {
  list: (filter: LogFilter, page: number, accessKey: string) => {
    const args = { filter: toBackendFilter(filter), page };
    const key = JSON.stringify([accessKey, args]);
    const pending = pendingLists.get(key);
    if (pending) return pending;
    const request = invoke<LogPage>("logs_list", args).finally(() => pendingLists.delete(key));
    pendingLists.set(key, request);
    return request;
  },
  detail: (id: string) => invoke<LogEntry>("logs_detail", { id }),
  export: (filter: LogFilter) => invoke<number | null>("logs_export", { filter: toBackendFilter(filter) }),
  clear: () => invoke<void>("logs_clear"),
  openFolder: () => invoke<void>("logs_open_folder"),
};

export type LogOperation = "report" | "history" | "measurement" | "recipe" | "catalog" | "production" | "plc" | "database" | "app_info" | "auth" | "events" | "alarm";
type FrontendEvent = "load_failed" | "events_failed" | "excel_failed" | "pdf_failed" | "recipe_copied" | "recipe_copy_failed";
/** Fire and forget; never pass raw errors, form values, credentials or session IDs. */
export function logFrontend(event: FrontendEvent, operation: LogOperation, sku?: string, sourceSku?: string) {
  if (!isTauri()) return;
  void invoke("logs_frontend_event", { event, operation, sku: sku ?? null, sourceSku: sourceSku ?? null }).catch(() => {});
}

export function logLoadFailure(operation: LogOperation, error: unknown) {
  // SQL errors already have a backend entry with an allowlisted SQLSTATE.
  if (typeof error === "string" && (error.startsWith("Lỗi truy vấn cơ sở dữ liệu:") || error === "Chưa kết nối cơ sở dữ liệu")) return;
  logFrontend("load_failed", operation);
}
