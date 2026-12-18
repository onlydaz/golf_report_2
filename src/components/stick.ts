import type { Point, Station, StickRecord } from "../lib/plc";

export type StationKey = "BUTT" | "TIP";
export const stationLabel = (key: string) => key.toUpperCase() === "BUTT" ? "TIP" : key.toUpperCase() === "TIP" ? "BUTT" : key;
export const pointLabel = (key: string, n: number) => key.toUpperCase() === "BUTT"
  ? `TIP-T${[0, 4, 8, 12][n - 1] ?? n}` : key.toUpperCase() === "TIP" ? "BUTT" : `${key} ${n}`;
export const ngTypeLabel = (code: number | null | undefined) => code == null ? "Chưa có dữ liệu"
  : code === 0 ? "Không có lỗi" : code === 1 ? "NG ngưỡng trên" : code === 2 ? "NG ngưỡng dưới" : `Mã lỗi chưa được nhận diện (${code})`;
export const stationOf = (r: StickRecord, key: StationKey): Station => key === "BUTT" ? r.butt : r.tip;
export const stationPoints = (s: Station, key: StationKey): Point[] => s.points.slice(0, key === "BUTT" ? 4 : 1);
export const attemptCount = (p: Point) => (p.result === 1 || p.result === 2) && Number.isInteger(p.attemptCount)
  && p.attemptCount >= 1 && p.attemptCount <= 4 ? Math.min(p.attemptCount, p.attempts.length) : 0;
export const decidingAttempt = (p: Point) => Number.isInteger(p.decideAttempt) && p.decideAttempt >= 1
  && p.decideAttempt <= attemptCount(p) ? p.attempts[p.decideAttempt - 1] : undefined;
