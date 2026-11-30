import { invoke, isTauri } from "@tauri-apps/api/core";

export const logGroups = ["Ứng dụng", "PLC", "Database", "Thu thập", "SKU", "Recipe", "Tài khoản", "Danh mục", "Frontend"];
export type LogLevel = "INFO" | "WARN" | "ERROR";
export interface LogFilter { from?: string; to?: string; level?: LogLevel; group?: string; search?: string }
export interface LogEntry {
  id: string; at: string; level: LogLevel; group: string; event: string; message: string; actor: string;
  context: { recordSeq?: number; stickNo?: number; sku?: string; productionSession?: string };
  detail?: string;
}
export interface LogPage { items: LogEntry[]; total: number; writeFailed: boolean; dropped: number }
export const logsApi = {
  list: (filter: LogFilter, page: number) => invoke<LogPage>("logs_list", { filter, page }),
  detail: (id: string) => invoke<LogEntry>("logs_detail", { id }),
  export: (filter: LogFilter) => invoke<number | null>("logs_export", { filter }),
  clear: () => invoke<void>("logs_clear"),
  openFolder: () => invoke<void>("logs_open_folder"),
};

export type LogOperation = "report" | "history" | "measurement" | "recipe" | "catalog" | "production" | "plc" | "database" | "app_info" | "auth" | "events";
type FrontendEvent = "load_failed" | "events_failed" | "excel_failed" | "recipe_copied" | "recipe_copy_failed";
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
