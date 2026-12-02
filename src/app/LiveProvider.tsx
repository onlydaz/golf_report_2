import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { db, errorText, onDbError, onDbStatus, onSaved, type AppInfo, type DbStatus } from "../lib/db";
import { recipeApi, type RecipeCatalog, type RecipePlcStatus } from "../lib/recipe";
import { useQuery } from "../lib/useQuery";
import { logLoadFailure } from "../lib/logging";
import {
  onControlArea,
  onPlcStatus,
  onPollError,
  onRecord,
  plc,
  getPlcDiagnostics, onPlcDiagnostics, clearPlcConnectionLog, type PlcDiagnostics,
  type ControlArea,
  type PlcError,
  type PlcStatus,
  type StickRecord,
} from "../lib/plc";
import { useEvents } from "../lib/useEvents";
import { productionApi, type ProductionSnapshot } from "../lib/production";

export type SaveState =
  | { state: "pending" }
  | { state: "saved"; id: number }
  | { state: "error"; message: string };

/** Last record read from the PLC in this run, with its save outcome. */
export interface LiveRecord {
  productionSession: string;
  record: StickRecord;
  receivedAt: Date;
  save: SaveState;
  plcProductCode?: string;
}

interface Live {
  plcStatus: PlcStatus | null;
  dbStatus: DbStatus;
  info: AppInfo | null;
  last: LiveRecord | null;
  /** Incremented on every `db://saved`, so pages can re-query. */
  savedTick: number;
  catalog: RecipeCatalog;
}

/** Changes every poll (500 ms): kept apart so pages that do not show it are not re-rendered. */
interface LiveControl {
  control: ControlArea | null;
  lastPoll: Date | null;
  pollError: PlcError | null;
}

const LiveContext = createContext<Live | null>(null);
const ProductionContext = createContext<{
  snapshot?: ProductionSnapshot;
} | null>(null);
const RecipeContext = createContext<{
  status?: RecipePlcStatus;
  applying: boolean;
  setApplying: (value: boolean) => void;
  draftDirty: boolean;
  setDraftDirty: (dirty: boolean) => void;
} | null>(null);
const DiagnosticsContext = createContext<{
  diagnostics: PlcDiagnostics | null; diagnosticsError: string; clearLog: () => Promise<void>;
} | null>(null);
const ControlContext = createContext<LiveControl>({ control: null, lastPoll: null, pollError: null });

export function LiveProvider({ children }: { children: ReactNode }) {
  const [production, setProduction] = useState<ProductionSnapshot>();
  const [last, setLast] = useState<LiveRecord | null>(null);
  const productionRef = useRef<ProductionSnapshot | undefined>(undefined);
  const receiveProduction = (next: ProductionSnapshot) => {
    const previous = productionRef.current;
    // Production.get() can invalidate a confirmation immediately on connection
    // change, before the status task publishes a new revision. Accept that loss
    // of confirmation, but never restore confirmation from an equal revision.
    if (previous && (next.revision < previous.revision
      || (next.revision === previous.revision && (previous.error != null || next.error == null)))) return;
    productionRef.current = next;
    setProduction(next);
    if (previous?.sessionId !== next.sessionId) {
      setLast(record => record?.productionSession === next.sessionId ? record : null);
    }
  };
  useEffect(() => {
    let disposed = false;
    let off: (() => void) | undefined;
    void (async () => {
      try {
        const stop = await productionApi.onChanged(value => { if (!disposed) receiveProduction(value); });
        if (disposed) { stop(); return; }
        off = stop;
        const value = await productionApi.get();
        if (!disposed) receiveProduction(value);
      } catch (e) {
        if (!disposed) logLoadFailure("production", e);
        if (!disposed && !productionRef.current) setProduction({ selection: null, revision: -1,
          mode: { kind: "recipe", revision: null }, sessionId: "", sessionStartedAt: "", error: errorText(e) });
      }
    })();
    return () => { disposed = true; off?.(); };
  }, []);
  const [draftDirty, setDraftDirty] = useState(false);
  const [plcStatus, setPlcStatus] = useState<PlcStatus | null>(null);
  const [dbStatus, setDbStatus] = useState<DbStatus>({ connected: false, error: null });
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [savedTick, setSavedTick] = useState(0);
  const [catalogRevision, setCatalogRevision] = useState(0);
  const catalogQuery = useQuery(dbStatus.connected, recipeApi.list, [catalogRevision], true, "catalog");
  const catalog = useMemo(() => ({ data: catalogQuery.data, loading: catalogQuery.loading, error: catalogQuery.error }),
    [catalogQuery.data, catalogQuery.loading, catalogQuery.error]);
  const [recipeApplying, setRecipeApplying] = useState(false);
  const [recipeSnapshot, setRecipeSnapshot] = useState<{ connection: PlcStatus; status: RecipePlcStatus }>();
  const recipeRead = useRef<Promise<RecipePlcStatus> | undefined>(undefined);
  const setApplying = useCallback((value: boolean) => {
    setRecipeSnapshot(undefined); // A completed transfer needs a fresh read, even on the same connection.
    setRecipeApplying(value);
  }, []);
  const recipeStatus = !recipeApplying && plcStatus?.state === "connected" && recipeSnapshot?.connection === plcStatus
    ? recipeSnapshot.status : undefined;

  // One shared read loop for all pages. No reads while disconnected or transferring.
  useEffect(() => {
    if (plcStatus?.state !== "connected" || recipeApplying) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      try {
        // A previous effect may still have a read in flight; discard it before starting another.
        await recipeRead.current?.catch(() => undefined);
        if (!active) return;
        const request = recipeApi.plcStatus();
        recipeRead.current = request;
        const status = await request;
        if (!active) return;
        setRecipeSnapshot({ connection: plcStatus, status });
      } catch (e) {
        if (active) logLoadFailure("recipe", e);
        if (active) setRecipeSnapshot({ connection: plcStatus, status: {
          handshake: null, busy: false, needsReconcile: false, commissioned: false,
          maxWriteWords: null, confirmationReference: "",
          blockedReason: `Không đọc được điều kiện nạp PLC: ${errorText(e)}`, readError: errorText(e),
        } });
      } finally {
        if (active) timer = setTimeout(poll, 2000);
      }
    };
    void poll();
    return () => { active = false; clearTimeout(timer); };
  }, [plcStatus, recipeApplying]);

  const [diagnostics, setDiagnostics] = useState<PlcDiagnostics | null>(null);
  const [diagnosticsError, setDiagnosticsError] = useState("");
  const receiveDiagnostics = (next: PlcDiagnostics) => {
    setDiagnostics((previous) => !previous || next.revision >= previous.revision ? next : previous);
    setDiagnosticsError("");
  };
  const clearLog = async () => { receiveDiagnostics(await clearPlcConnectionLog()); };
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    // Subscribe first, then retrieve startup history. Revision prevents an older snapshot overwriting an event.
    void (async () => {
      try {
        const off = await onPlcDiagnostics((d) => { if (!disposed) receiveDiagnostics(d); });
        if (disposed) { off(); return; }
        unlisten = off;
        const snapshot = await getPlcDiagnostics();
        if (!disposed) receiveDiagnostics(snapshot);
      } catch (e) { if (!disposed) { logLoadFailure("plc", e); setDiagnosticsError(String(e)); } }
    })();
    return () => { disposed = true; unlisten?.(); };
  }, []);
  const [control, setControl] = useState<LiveControl>({ control: null, lastPoll: null, pollError: null });

  useEffect(() => {
    plc.status().then(setPlcStatus).catch(e => logLoadFailure("plc", e));
    db.status().then(setDbStatus).catch(e => logLoadFailure("database", e));
    db.appInfo().then(setInfo).catch(e => logLoadFailure("app_info", e));
  }, []);

  useEvents(() => [
    recipeApi.onChanged(() => setCatalogRevision(value => value + 1)),
    onPlcStatus(setPlcStatus),
    onControlArea((c) => setControl({ control: c, lastPoll: new Date(), pollError: null })),
    onPollError((e) => setControl((prev) => ({ ...prev, pollError: e }))),
    onRecord(({ record, productCode, production: captured, receivedAt }) => {
      // A record can arrive before its production-change event. Its captured snapshot
      // establishes the same backend session; older snapshots never replace it.
      receiveProduction(captured);
      // Match the identity captured by the backend, including unassigned measurements.
      const capturedSku = captured.error == null ? captured.selection?.sku ?? "" : "";
      if (productionRef.current?.sessionId !== captured.sessionId
        || capturedSku !== productCode) return;
      const received = new Date(receivedAt);
      setLast(previous => previous && previous.productionSession === captured.sessionId && previous.receivedAt > received
        ? previous : { record: { ...record, productCode }, productionSession: captured.sessionId,
          plcProductCode: record.productCode, receivedAt: received, save: { state: "pending" } });
    }),
    onDbStatus(setDbStatus),
    onSaved((s) => {
      setLast((l) => (l && l.productionSession === s.productionSession && l.record.recordSeq === s.recordSeq
        ? { ...l, save: { state: "saved", id: s.id } } : l));
      setSavedTick((t) => t + 1);
    }),
    onDbError((e) =>
      setLast((l) =>
        l && l.productionSession === e.productionSession && l.record.recordSeq === e.recordSeq
          ? { ...l, save: { state: "error", message: e.message } } : l,
      ),
    ),
  ]);

  const live = useMemo(
    () => ({ plcStatus, dbStatus, info, last, savedTick, catalog }),
    [plcStatus, dbStatus, info, last, savedTick, catalog],
  );
  const liveRecipe = useMemo(() => ({ status: recipeStatus,
    applying: recipeApplying, setApplying, draftDirty, setDraftDirty }),
    [recipeStatus, recipeApplying, setApplying, draftDirty]);
  return (
    <LiveContext.Provider value={live}>
      <ControlContext.Provider value={control}>
        <DiagnosticsContext.Provider value={{ diagnostics, diagnosticsError, clearLog }}>
          <RecipeContext.Provider value={liveRecipe}>
            <ProductionContext.Provider value={{ snapshot: production }}>
              {children}
            </ProductionContext.Provider>
          </RecipeContext.Provider>
        </DiagnosticsContext.Provider>
      </ControlContext.Provider>
    </LiveContext.Provider>
  );
}

export function useLive(): Live {
  const v = useContext(LiveContext);
  if (!v) throw new Error("useLive outside LiveProvider");
  return v;
}

export const useControl = () => useContext(ControlContext);
export function useProduction() {
  const value = useContext(ProductionContext);
  if (!value) throw new Error("useProduction outside LiveProvider");
  return value;
}
export function useLiveRecipe() {
  const value = useContext(RecipeContext);
  if (!value) throw new Error("useLiveRecipe outside LiveProvider");
  return value;
}
export function usePlcDiagnostics() {
  const value = useContext(DiagnosticsContext);
  if (!value) throw new Error("usePlcDiagnostics outside LiveProvider");
  return value;
}
