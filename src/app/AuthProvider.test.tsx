// @vitest-environment jsdom
import { act, useEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AuthProvider, useAuth } from "./AuthProvider";
import { authApi, operatorSession, type SessionState } from "../lib/auth";

vi.mock("../lib/auth", async importOriginal => ({
  ...await importOriginal<typeof import("../lib/auth")>(),
  authApi: { me: vi.fn(), activity: vi.fn(), login: vi.fn(), logout: vi.fn(), changePassword: vi.fn() },
}));

const leader: SessionState = {
  role: "LEADER", sessionId: "first", reason: null,
  user: { id: 1, username: "leader", displayName: "Leader", role: "LEADER", isActive: true, createdAt: "", updatedAt: "" },
};
let auth: ReturnType<typeof useAuth>;
let root: Root;
let container: HTMLDivElement;
let mounts: number;
function Probe() {
  auth = useAuth();
  useEffect(() => { mounts++; }, []);
  return <span>{auth.role}</span>;
}
async function mount() {
  await act(async () => { root.render(<AuthProvider><Probe /></AuthProvider>); });
}

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers(); vi.resetAllMocks(); mounts = 0;
  vi.mocked(authApi.me).mockResolvedValue(operatorSession);
  vi.mocked(authApi.login).mockResolvedValue(leader);
  vi.mocked(authApi.activity).mockResolvedValue(undefined);
  vi.mocked(authApi.logout).mockResolvedValue(undefined);
  container = document.createElement("div"); document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => { root.unmount(); });
  container.remove(); vi.useRealTimers(); vi.restoreAllMocks();
});

describe("operator and elevated sessions", () => {
  it("starts as Operator, keeps children mounted through login and manual logout", async () => {
    await mount();
    expect(auth.ready).toBe(true); expect(auth.role).toBe("OPERATOR"); expect(auth.user).toBeNull();
    await act(async () => { await auth.login("leader", "password"); });
    expect(auth.role).toBe("LEADER");
    await act(async () => { await auth.logout(); });
    expect(auth.role).toBe("OPERATOR"); expect(mounts).toBe(1);
  });

  it("keeps Operator after rejected credentials", async () => {
    await mount(); vi.mocked(authApi.login).mockRejectedValue(new Error("Invalid credentials"));
    await act(async () => { await expect(auth.login("wrong", "wrong")).rejects.toThrow(); });
    expect(auth.role).toBe("OPERATOR"); expect(auth.user).toBeNull();
  });

  it("polls without sending activity and publishes the expiry reason", async () => {
    vi.mocked(authApi.me).mockResolvedValue(leader); await mount();
    await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    expect(authApi.activity).not.toHaveBeenCalled();
    vi.mocked(authApi.me).mockResolvedValue({ ...operatorSession, reason: "idle" });
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    expect(auth.role).toBe("OPERATOR"); expect(auth.notice).toContain("15 phút"); expect(mounts).toBe(1);
  });

  it("throttles trusted input, ignores synthetic input, and discards queued input on logout", async () => {
    const listen = vi.spyOn(window, "addEventListener");
    vi.mocked(authApi.me).mockResolvedValue(leader); await mount();
    const handler = listen.mock.calls.find(([name]) => name === "pointermove")![1] as EventListener;
    handler(new Event("pointermove"));
    expect(authApi.activity).not.toHaveBeenCalled();
    handler({ isTrusted: true } as Event);
    handler({ isTrusted: true } as Event);
    expect(authApi.activity).toHaveBeenCalledExactlyOnceWith("first");
    await act(async () => { await auth.logout(); });
    vi.mocked(authApi.me).mockResolvedValue(operatorSession);
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(authApi.activity).toHaveBeenCalledTimes(1);
  });

  it("refreshes on focus and fails closed when session verification fails", async () => {
    vi.mocked(authApi.me).mockResolvedValue(leader); await mount();
    vi.mocked(authApi.me).mockRejectedValue(new Error("DB offline"));
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(auth.role).toBe("OPERATOR"); expect(auth.error).toContain("DB offline");
  });

  it("does not send an old queued input timer when the machine wakes", async () => {
    const listen = vi.spyOn(window, "addEventListener");
    vi.mocked(authApi.me).mockResolvedValue(leader); await mount();
    const handler = listen.mock.calls.find(([name]) => name === "pointermove")![1] as EventListener;
    handler({ isTrusted: true } as Event);
    handler({ isTrusted: true } as Event);
    vi.setSystemTime(Date.now() + 20 * 60 * 1000);
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    expect(authApi.activity).toHaveBeenCalledTimes(1);
  });

  it("does not let a stale refresh overwrite a successful login", async () => {
    let resolve!: (state: SessionState) => void;
    vi.mocked(authApi.me).mockReturnValue(new Promise(done => { resolve = done; }));
    await mount();
    await act(async () => { await auth.login("leader", "password"); });
    await act(async () => { resolve(operatorSession); });
    expect(auth.role).toBe("LEADER");
  });
});
