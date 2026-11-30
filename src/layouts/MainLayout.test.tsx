import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { expect, it, vi } from "vitest";
import type { Role } from "../lib/auth";
import MainLayout from "./MainLayout";

const state = vi.hoisted(() => ({ role: "OPERATOR" as Role }));
vi.mock("../app/AuthProvider", () => ({ useAuth: () => ({
  role: state.role,
  user: state.role === "OPERATOR" ? null : { id: 1, username: "staff", role: state.role },
}) }));
vi.mock("../app/LiveProvider", () => ({
  useLive: () => ({ dbStatus: { connected: true } }),
  useLiveRecipe: () => ({ applying: false }),
}));
vi.mock("../components/ChangePasswordModal", () => ({ default: () => null }));
vi.mock("../pages/Login/Login", () => ({ default: () => null }));

it.each([
  ["OPERATOR", 3, "Người vận hành", "user"],
  ["LEADER", 5, "Trưởng ca", "team"],
  ["ADMIN", 6, "Quản trị viên", "safety-certificate"],
] as const)("renders the menu and account identity for %s", (role, count, label, icon) => {
  state.role = role;
  const html = renderToStaticMarkup(<MemoryRouter><MainLayout /></MemoryRouter>);
  expect(html.match(/role="menuitem"/g)).toHaveLength(count);
  expect(html).toContain(`aria-label="${icon}"`);
  expect(html.split(label)).toHaveLength(2);
  expect(html.includes("Kết nối PLC")).toBe(role !== "OPERATOR");
  expect(html.includes("Công thức đo")).toBe(role !== "OPERATOR");
  expect(html.includes("Quản lý tài khoản")).toBe(role === "ADMIN");
  expect(html).not.toContain("Tổ trưởng");
});
