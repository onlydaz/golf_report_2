import { useEffect, useMemo, useRef, useState } from "react";
import { errorText } from "./db";
import { logLoadFailure, type LogOperation } from "./logging";

/** Re-run a query when its inputs change; keeps the last good data while reloading. */
export function useQuery<T>(enabled: boolean, run: () => Promise<T>, deps: unknown[], keepPreviousData = true, operation: LogOperation = "database") {
  const key = useMemo(() => ({}), [enabled, ...deps]);
  const [state, setState] = useState<{ key: object; data?: T; error: string; loading: boolean }>();
  const request = useRef<{ key: object; promise: Promise<T> } | undefined>(undefined);
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    setState((s) => ({ key, data: keepPreviousData ? s?.data : undefined, error: "", loading: true }));
    // Reuse the same request when StrictMode replays this effect.
    if (request.current?.key !== key) {
      request.current = { key, promise: Promise.resolve().then(run) };
    }
    request.current.promise
      .then((v) => {
        if (!active) return;
        setState({ key, data: v, error: "", loading: false });
      })
      .catch((e) => {
        if (!active) return;
        logLoadFailure(operation, e);
        setState((s) => ({ key, data: keepPreviousData ? s?.data : undefined, error: errorText(e), loading: false }));
      });
    return () => {
      active = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  return {
    data: keepPreviousData || (enabled && state?.key === key) ? state?.data : undefined,
    error: state?.key === key ? state.error : "",
    loading: enabled && (state?.key !== key || state.loading),
  };
}
