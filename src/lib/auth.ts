import { invoke } from "@tauri-apps/api/core";

export interface User {
  id: number;
  username: string;
  displayName: string;
  role: "ADMIN" | "LEADER";
  isActive: boolean;
  createdAt: string;
  updatedAt: string;
}

export type Role = "OPERATOR" | "LEADER" | "ADMIN";
export interface SessionState {
  role: Role;
  user: User | null;
  sessionId: string | null;
  reason: "idle" | "revoked" | null;
}
export const operatorSession: SessionState = { role: "OPERATOR", user: null, sessionId: null, reason: null };
export const roleLabel = (role: Role) => role === "ADMIN" ? "Quản trị viên" : role === "LEADER" ? "Trưởng ca" : "Người vận hành";

export const authApi = {
  me: () => invoke<SessionState>("auth_me"),
  activity: (sessionId: string) => invoke<void>("auth_activity", { sessionId }),
  login: (username: string, password: string) => invoke<SessionState>("auth_login", { username, password }),
  logout: () => invoke<void>("auth_logout"),
  changePassword: (currentPassword: string, newPassword: string) =>
    invoke<SessionState>("auth_change_password", { currentPassword, newPassword }),
};

export const usersApi = {
  list: () => invoke<User[]>("users_list"),
  create: (username: string, displayName: string, password: string) =>
    invoke<void>("users_create", { username, displayName, password }),
  update: (id: number, displayName: string) => invoke<void>("users_update", { id, displayName }),
  resetPassword: (id: number, password: string) => invoke<void>("users_reset_password", { id, password }),
  setActive: (id: number, isActive: boolean) => invoke<void>("users_set_active", { id, isActive }),
};
