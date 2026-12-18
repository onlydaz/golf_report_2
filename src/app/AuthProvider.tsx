import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { authApi, operatorSession, type SessionState, type User, type Role } from "../lib/auth";
import { errorText } from "../lib/db";
import { logLoadFailure } from "../lib/logging";

interface AuthContextValue {
  user: User | null;
  role: Role;
  notice: string;
  ready: boolean;
  error: string;
  login: (username: string, password: string) => Promise<void>;
  logout: () => Promise<void>;
  changePassword: (currentPassword: string, newPassword: string) => Promise<void>;
}

const AuthContext = createContext<AuthContextValue | null>(null);

function sameSession(a: SessionState, b: SessionState) {
  return a.role === b.role && a.sessionId === b.sessionId && a.reason === b.reason
    && a.user?.id === b.user?.id
    && a.user?.username === b.user?.username
    && a.user?.displayName === b.user?.displayName
    && a.user?.role === b.user?.role
    && a.user?.isActive === b.user?.isActive
    && a.user?.createdAt === b.user?.createdAt
    && a.user?.updatedAt === b.user?.updatedAt;
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const [session, setSession] = useState<SessionState>(operatorSession);
  const [notice, setNotice] = useState("");
  const [ready, setReady] = useState(false);
  const [error, setError] = useState("");
  const revision = useRef(0);
  const changing = useRef(false);

  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    let refreshing = false;
    const refresh = async () => {
      if (refreshing) return;
      refreshing = true;
      const version = revision.current;
      try {
        if (changing.current) return;
        const current = await authApi.me();
        if (active && version === revision.current) {
          setSession(previous => sameSession(previous, current) ? previous : current);
          setError(""); setReady(true);
          if (current.reason) setNotice(current.reason === "idle"
            ? "Đã trở về chế độ Người vận hành sau 15 phút không hoạt động."
            : "Phiên đăng nhập không còn hợp lệ. Đã trở về chế độ Người vận hành.");
        }
      } catch (e) {
        if (active) logLoadFailure("auth", e);
        if (active && version === revision.current) {
          // Fail closed; the next refresh can recover a session after a DB outage.
          setSession(operatorSession); setError(errorText(e)); setReady(true);
        }
      } finally {
        refreshing = false;
        if (active) { clearTimeout(timer); timer = setTimeout(refresh, 1000); }
      }
    };
    void refresh();
    const onVisible = () => { if (document.visibilityState === "visible") void refresh(); };
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      active = false; clearTimeout(timer);
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, []);

  useEffect(() => {
    if (!session.sessionId) return;
    const id = session.sessionId;
    let lastSent = 0;
    let lastInput = 0;
    let pending: ReturnType<typeof setTimeout> | undefined;
    let disposed = false;
    const send = () => {
      pending = undefined;
      lastSent = Date.now();
      // A timer resumed after sleep/background throttling is not fresh user input.
      const age = Date.now() - lastInput;
      if (!disposed && age >= 0 && age <= 2000) void authApi.activity(id).catch(() => {});
    };
    const activity = (event: Event) => {
      if (!event.isTrusted || document.visibilityState !== "visible") return;
      lastInput = Date.now();
      const wait = 1000 - (Date.now() - lastSent);
      if (wait <= 0) { clearTimeout(pending); send(); }
      else if (!pending) pending = setTimeout(send, wait);
    };
    const events = ["pointermove", "pointerdown", "keydown", "wheel", "touchstart", "touchmove"];
    events.forEach(name => window.addEventListener(name, activity, { passive: true, capture: true }));
    return () => {
      disposed = true; clearTimeout(pending);
      events.forEach(name => window.removeEventListener(name, activity, true));
    };
  }, [session.sessionId]);

  const changeSession = useCallback(async (request: () => Promise<SessionState>) => {
    if (changing.current) throw new Error("Đang xử lý tài khoản. Vui lòng chờ.");
    changing.current = true;
    revision.current++;
    try {
      const next = await request();
      setSession(previous => sameSession(previous, next) ? previous : next);
      setNotice(""); setError(""); setReady(true);
    }
    finally { revision.current++; changing.current = false; }
  }, []);

  const login = useCallback((username: string, password: string) =>
    changeSession(() => authApi.login(username, password)), [changeSession]);
  const logout = useCallback(() => changeSession(async () => {
    await authApi.logout();
    return operatorSession;
  }), [changeSession]);
  const changePassword = useCallback((current: string, next: string) =>
    changeSession(() => authApi.changePassword(current, next)), [changeSession]);
  const value = useMemo<AuthContextValue>(() => ({
    user: session.user, role: session.role, notice, ready, error, login, logout, changePassword,
  }), [session, notice, ready, error, login, logout, changePassword]);

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth() {
  const auth = useContext(AuthContext);
  if (!auth) throw new Error("useAuth outside AuthProvider");
  return auth;
}
