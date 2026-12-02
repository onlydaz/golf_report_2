import type { Point, Station, StickRecord } from "../lib/plc";

export type StationKey = "BUTT" | "TIP";

export const stationOf = (r: StickRecord, key: StationKey): Station => (key === "BUTT" ? r.butt : r.tip);

const clampCount = (n: number) => Math.min(Math.max(n, 0), 4);

/** Fixed logical slots; absent values are placeholders, never measurements. */
export const stationPoints = (s: Station, key: StationKey): Point[] =>
  Array.from({ length: key === "BUTT" ? 4 : 1 }, (_, i) => {
    const skipped = key === "BUTT" && i > 0 && s.points[0]?.result === 2;
    if (skipped || !s.points[i] || s.points[i].result === 0) return {
      result: 0, skipped, position: null, attemptCount: 0, decideAttempt: 0, attempts: [],
    };
    return s.points[i];
  });

/** Actual points, independent of the Recipe and PLC count fields. */
export const measuredPoints = (s: Station, key: StationKey): Point[] =>
  stationPoints(s, key).filter(p => !p.skipped && (p.result === 1 || p.result === 2));

/** Number of attempts actually made at a point. */
export const attemptCount = (p: Point) => clampCount(p.attemptCount);

/** The attempt that decided the point's result, if `decideAttempt` is valid. */
export const decidingAttempt = (p: Point) =>
  !p.skipped && (p.result === 1 || p.result === 2) && p.decideAttempt >= 1 && p.decideAttempt <= attemptCount(p) ? p.attempts[p.decideAttempt - 1] : undefined;
