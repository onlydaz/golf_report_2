import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { alarmApi, alarmDisplaySnapshot, alarmFresh, alarmSort, type AlarmRow, type AlarmSnapshot } from "../lib/alarm";
import { errorText } from "../lib/db";
import { logLoadFailure } from "../lib/logging";
import { useLive } from "./LiveProvider";

const AlarmContext = createContext<{
  snapshot: AlarmSnapshot | null; error: string; refresh: () => Promise<void>;
  activeRows: AlarmRow[]; fresh: boolean;
} | null>(null);

export function AlarmProvider({ children }: { children: ReactNode }) {
  const [snapshot, setSnapshot] = useState<AlarmSnapshot | null>(null);
  const [error, setError] = useState("");
  const [now, setNow] = useState(Date.now());
  // Display clock only: no IPC requests or PLC reads.
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  const { plcStatus } = useLive();
  const receive = useCallback((next: AlarmSnapshot) => {
    setSnapshot(previous => !previous || next.revision >= previous.revision ? next : previous);
    setError("");
  }, []);
  const refresh = useCallback(async () => {
    try { receive(await alarmApi.snapshot()); }
    catch (e) { setError(errorText(e)); logLoadFailure("alarm", e); }
  }, [receive]);
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const off = await alarmApi.onSnapshot(next => { if (!disposed) receive(next); });
        if (disposed) { off(); return; }
        unlisten = off;
        const next = await alarmApi.snapshot();
        if (!disposed) receive(next);
      } catch (e) {
        if (!disposed) { setError(errorText(e)); logLoadFailure("alarm", e); }
      }
    })();
    const visible = () => { if (!disposed && document.visibilityState === "visible") void refresh(); };
    window.addEventListener("focus", visible);
    document.addEventListener("visibilitychange", visible);
    return () => { disposed = true; unlisten?.(); window.removeEventListener("focus", visible); document.removeEventListener("visibilitychange", visible); };
  }, [receive, refresh]);
  const current = useMemo(() => {
    if (!snapshot) return snapshot;
    if (error) return alarmDisplaySnapshot(snapshot, now, "error", error);
    if (plcStatus && plcStatus.state !== "connected") return alarmDisplaySnapshot(snapshot, now, "disconnected",
      "PLC chưa kết nối; giữ trạng thái cuối đã biết.");
    return alarmDisplaySnapshot(snapshot, now);
  }, [snapshot, plcStatus, now, error]);
  const activeRows = useMemo(() => current?.rows.filter(row => row.active === true).sort(alarmSort) ?? [], [current]);
  return <AlarmContext.Provider value={{ snapshot: current, error, refresh, activeRows, fresh: alarmFresh(current) }}>{children}</AlarmContext.Provider>;
}

export function useAlarm() {
  const value = useContext(AlarmContext);
  if (!value) throw new Error("useAlarm outside AlarmProvider");
  return value;
}
