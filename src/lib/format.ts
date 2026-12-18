const pad = (n: number) => String(n).padStart(2, "0");

export const PLC_LOAD_SOURCE = "Lực ghi nhận trong kết quả đo từ PLC (g), hiển thị nguyên giá trị; không thay bằng thông số cài đặt.";

/** "25/11/2026 10:21:03", local time. */
export function fmtDateTime(v: string | Date | null | undefined): string {
  if (!v) return "—";
  const d = typeof v === "string" ? new Date(v) : v;
  return `${pad(d.getDate())}/${pad(d.getMonth() + 1)}/${d.getFullYear()} ${fmtTime(d)}`;
}

/** "10:21:03", local time. */
export function fmtTime(v: string | Date | null | undefined): string {
  if (!v) return "—";
  const d = typeof v === "string" ? new Date(v) : v;
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

/** Vietnamese number with a fixed number of decimals ("121,4"); "—" for missing values. */
export function fmtNum(v: number | null | undefined, digits = 2): string {
  if (v == null || !Number.isFinite(v)) return "—";
  return v.toLocaleString("vi-VN", { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

/** Integer with thousands separator ("9.012"). */
export const fmtInt = (v: number | null | undefined) => (v == null ? "—" : v.toLocaleString("vi-VN"));

/** Display PLC grams as a rounded integer, retaining the original value. */
export function fmtGrams(g: number | null | undefined): string {
  if (g == null || !Number.isFinite(g)) return "—";
  return g.toLocaleString("vi-VN", { useGrouping: false, maximumFractionDigits: 0 });
}

/** "95,5%" of `part` in `total`. */
export const fmtRate = (part: number, total: number) =>
  `${(total ? (part * 100) / total : 0).toLocaleString("vi-VN", { maximumFractionDigits: 1 })}%`;

/** Measurement cells distinguish missing/non-finite values from a real PLC zero. */
export function fmtMeasurement(value: number | null | undefined, grams = false): string {
  if (value == null) return "Chưa đo";
  if (!Number.isFinite(value)) return "Dữ liệu không hợp lệ";
  return grams ? fmtGrams(value) : fmtNum(value);
}
