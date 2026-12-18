import type { Role } from "./auth";

const pages = [
  { key: "/monitor", label: "Giám sát" },
  { key: "/history", label: "Lịch sử" },
  { key: "/reports", label: "Báo cáo" },
  { key: "/plc", label: "Kết nối PLC" },
  { key: "/cylinder", label: "Cấu hình xylanh" },
  { key: "/recipe", label: "Quy cách đo" },
  { key: "/alarms", label: "Cảnh báo máy" },
  { key: "/users", label: "Quản lý tài khoản" },
] as const;

export type NavigationKey = (typeof pages)[number]["key"];

/** Display order only; route guards and backend authorization stay unchanged. */
export function navigationFor(role: Role) {
  return pages.filter(page => (role !== "OPERATOR" || (page.key !== "/plc" && page.key !== "/recipe"))
    && ((page.key !== "/users" && page.key !== "/cylinder") || role === "ADMIN"))
    .map((page, index) => ({ ...page, number: index + 1 }));
}
