import ExcelJS from "exceljs";
import type { ExportBatch, StickFilter } from "./db";
import { db } from "./db";
import { PLC_LOAD_SOURCE, fmtDateTime } from "./format";
import { resultLabel } from "../components/Result";
import type { ReportChartImage } from "./reportChartImages";
import type { ReportBranding } from "./reportBranding";

const MAX_ROWS = 1_048_576;
const numeric = (v: number | null) => v != null && Number.isFinite(v) ? v : null;

export interface ReportExportOptions {
  label: string;
  images: AsyncIterable<ReportChartImage>;
  branding?: ReportBranding;
}

export function reportHeaderRow(s: ExcelJS.Worksheet) {
  return Number(s.pageSetup.printTitlesRow?.split(":")[0] || 1);
}

function addHeading(book: ExcelJS.Workbook, s: ExcelJS.Worksheet, columns: number, branding: ReportBranding) {
  const logo = book.addImage({ base64: branding.logo, extension: "png" });
  s.addImage(logo, { tl: { col: 0, row: 0.15 }, ext: { width: 240, height: 240 * branding.logoRatio }, editAs: "oneCell" });
  s.getRow(1).height = 32; s.getRow(2).height = 32; s.getRow(3).height = 8;
  s.mergeCells(1, 4, 2, columns);
  const title = s.getCell(1, 4);
  title.value = branding.title;
  title.font = { name: "Calibri", size: 18, bold: true, color: { argb: "FF123B5D" } };
  title.alignment = { horizontal: "right", vertical: "middle", wrapText: true };
  s.mergeCells(4, 1, 4, columns);
  const section = s.getCell(4, 1);
  section.value = s.name;
  section.font = { name: "Calibri", size: 13, bold: true, color: { argb: "FF123B5D" } };
  section.alignment = { vertical: "middle" };
  s.getRow(4).height = 24;
  s.getRow(5).height = 10;
}

function sheet(book: ExcelJS.Workbook, name: string, headers: string[], branding?: ReportBranding) {
  const headerRow = branding ? 6 : 1;
  const s = book.addWorksheet(name, {
    views: [{ state: "normal", showGridLines: false }],
    pageSetup: { paperSize: 8 as ExcelJS.PaperSize, orientation: "landscape", fitToPage: true, fitToWidth: 1, fitToHeight: 0 },
  });
  if (branding) addHeading(book, s, headers.length, branding);
  s.addRow(headers);
  s.columns.forEach((c, i) => { c.width = Math.min(40, Math.max(14, headers[i].length + 4)); });
  const row = s.getRow(headerRow);
  s.pageSetup.printTitlesRow = `${headerRow}:${headerRow}`;
  row.height = 32;
  row.eachCell((c) => {
    c.font = { name: "Calibri", size: 11, bold: true, color: { argb: "FFFFFFFF" } };
    c.fill = { type: "pattern", pattern: "solid", fgColor: { argb: "FF123B5D" } };
    c.alignment = { horizontal: "center", vertical: "middle", wrapText: true };
    c.border = { bottom: { style: "thin", color: { argb: "FFB8C9DA" } } };
  });
  return s;
}

function addRow(s: ExcelJS.Worksheet, values: ExcelJS.CellValue[], decimals: number[], results: number[], integers: number[] = []) {
  if (s.rowCount >= MAX_ROWS) throw new Error("Dữ liệu vượt giới hạn dòng Excel. Hãy chọn khoảng thời gian ngắn hơn.");
  const row = s.addRow(values);
  row.height = 26;
  row.eachCell({ includeEmpty: true }, (c, col) => {
    c.font = { name: "Calibri", size: 11, color: { argb: "FF243B53" } };
    c.alignment = { horizontal: "center", vertical: "middle", wrapText: true };
    c.fill = { type: "pattern", pattern: "solid", fgColor: { argb: (row.number - reportHeaderRow(s)) % 2 === 1 ? "FFFFFFFF" : "FFF3F7FB" } };
    c.border = { bottom: { style: "hair", color: { argb: "FFE1E8EF" } } };
    if (decimals.includes(col)) c.numFmt = "0.00";
    if (integers.includes(col)) c.numFmt = "0";
    if (results.includes(col) && (c.value === "OK" || c.value === "NG")) {
      c.font = { ...c.font, bold: true, color: { argb: c.value === "OK" ? "FF167451" : "FFB43F49" } };
      c.fill = { type: "pattern", pattern: "solid", fgColor: { argb: c.value === "OK" ? "FFE3F5EB" : "FFFFEBEB" } };
    }
    const column = s.getColumn(col);
    column.width = Math.min(40, Math.max(column.width ?? 14, String(c.value ?? "").length + 3));
  });
}

/** Merge using original rows, never cell values already replaced by a merge. */
function mergeGroups<T>(s: ExcelJS.Worksheet, rows: T[], startRow: number, key: (r: T) => string, columns: number[]) {
  for (let start = 0; start < rows.length;) {
    let end = start + 1;
    while (end < rows.length && key(rows[end]) === key(rows[start])) end++;
    if (end - start > 1) columns.forEach((c) => s.mergeCells(startRow + start, c, startRow + end - 1, c));
    start = end;
  }
}

/** A complete stick belongs to one batch, so merged groups never cross batch boundaries. */
export function appendExportBatch(book: ExcelJS.Workbook, batch: ExportBatch) {
  const [summary, points, attempts] = book.worksheets;
  batch.sticks.forEach((r) => addRow(summary, [r.id, r.productCode, r.stickNo, fmtDateTime(r.receivedAt), r.recordSeq,
    resultLabel(r.overallResult), r.buttResult == null ? null : resultLabel(r.buttResult), numeric(r.buttLoadG),
    r.tipResult == null ? null : resultLabel(r.tipResult), numeric(r.tipLoadG)], [], [6, 7, 9], [8, 10]));
  const pointStart = points.rowCount + 1;
  batch.points.forEach((p) => addRow(points, [p.stickId, p.productCode, p.stickNo, p.station, p.pointNo,
    p.skipped ? "—" : numeric(p.positionMm), p.skipped ? "SKIPPED" : resultLabel(p.result), p.skipped ? "—" : p.attemptCount, p.skipped ? "—" : p.decideAttempt], [6], [7]));
  const attemptStart = attempts.rowCount + 1;
  // Legacy pushDistMm contains PLC grams; preserve the value and round only its display.
  batch.attempts.forEach((a) => addRow(attempts, [a.stickId, a.productCode, a.stickNo, a.station, a.pointNo,
    a.attemptNo, numeric(a.pushDistMm), numeric(a.bendMm)], [8], [], [7]));
  mergeGroups(points, batch.points, pointStart, (r) => String(r.stickId), [1, 2, 3]);
  mergeGroups(points, batch.points, pointStart, (r) => `${r.stickId}/${r.station}`, [4]);
  mergeGroups(attempts, batch.attempts, attemptStart, (r) => String(r.stickId), [1, 2, 3]);
  mergeGroups(attempts, batch.attempts, attemptStart, (r) => `${r.stickId}/${r.station}`, [4]);
  mergeGroups(attempts, batch.attempts, attemptStart, (r) => `${r.stickId}/${r.station}/${r.pointNo}`, [5]);
  summary.autoFilter = { from: { row: reportHeaderRow(summary), column: 1 }, to: { row: summary.rowCount, column: 10 } };
}

export function createReportWorkbook(branding?: ReportBranding) {
  const book = new ExcelJS.Workbook();
  book.creator = "Phần Mềm Thu Thập Dữ Liệu Độ Cong Gậy Golf";
  book.created = new Date();
  sheet(book, "Tổng hợp", ["Mã phép đo", "Mã sản phẩm", "Số gậy", "Thời gian nhận", "RecordSeq", "Kết quả tổng thể", "Kết quả BUTT", "Lực đè cài đặt BUTT (g)", "Kết quả TIP", "Lực đè cài đặt TIP (g)"], branding);
  sheet(book, "Điểm đo", ["Mã phép đo", "Mã sản phẩm", "Số gậy", "Trạm đo", "Điểm đo", "Vị trí đo (mm)", "Kết quả", "Số lượt đo", "Lượt quyết định"], branding);
  sheet(book, "Lượt đo", ["Mã phép đo", "Mã sản phẩm", "Số gậy", "Trạm đo", "Điểm đo", "Lượt đo", "Lực đè thực tế (g)", "Độ cong (mm)"], branding);
  const headerRow = reportHeaderRow(book.worksheets[0]);
  for (const column of [8, 10]) book.worksheets[0].getCell(headerRow, column).note = PLC_LOAD_SOURCE;
  for (const s of book.worksheets.slice(1)) s.getCell(headerRow, 1).note = "Các dòng được gộp theo mã phép đo, trạm và điểm. Dùng sheet Tổng hợp để lọc/sắp xếp.";
  return book;
}

/** Both output formats consume this same workbook, query paging and chart sequence. */
export async function buildReportWorkbook(filter: StickFilter, onProgress: (count: number) => void,
  charts?: ReportExportOptions, options: { measuredPointsOnly?: boolean } = {}) {
  const book = createReportWorkbook(charts?.branding);
  const chartImages: ReportChartImage[] = [];
  let afterId = 0;
  let maxId: number | undefined;
  let count = 0;
  do {
    const batch = await db.exportBatch(filter, afterId, maxId);
    maxId = batch.maxId;
    // Filter before adding and merging rows so the existing Excel layout stays aligned.
    const exportBatch = options.measuredPointsOnly
      ? { ...batch, points: batch.points.filter(p => !p.skipped && p.attemptCount > 0) }
      : batch;
    appendExportBatch(book, exportBatch);
    count += batch.sticks.length;
    onProgress(count);
    if (batch.nextId === null) break;
    if (batch.nextId <= afterId) throw new Error("Phân trang xuất dữ liệu không tiến triển.");
    afterId = batch.nextId;
    await new Promise((resolve) => setTimeout(resolve, 0));
  } while (true);
  if (!count) return null;
  if (charts) {
    const page = book.addWorksheet("Biểu đồ", {
      views: [{ showGridLines: false }],
      // Excel uses 8 for A3; ExcelJS's PaperSize declaration omits that value.
      pageSetup: { paperSize: 8 as ExcelJS.PaperSize, orientation: "landscape", fitToPage: true, fitToWidth: 1, fitToHeight: 0 },
    });
    page.columns = Array.from({ length: 16 }, () => ({ width: 10 }));
    page.properties.defaultRowHeight = 20;
    if (charts.branding) {
      addHeading(book, page, 16, charts.branding);
    } else {
      page.mergeCells("A1:P1");
      page.getCell("A1").value = "Biểu đồ báo cáo chất lượng";
      page.getCell("A1").font = { name: "Calibri", size: 18, bold: true, color: { argb: "FF123B5D" } };
      page.getRow(1).height = 30;
      page.mergeCells("A2:P3");
      page.getCell("A2").value = charts.label;
      page.getCell("A2").alignment = { vertical: "middle", wrapText: true };
    }
    let row = charts.branding ? 7 : 5;
    for await (const image of charts.images) {
      chartImages.push(image);
      const id = book.addImage({ base64: image.png, extension: "png" });
      page.addImage(id, { tl: { col: 0, row: row - 1 }, ext: { width: image.width, height: image.height }, editAs: "oneCell" });
      // Excel row heights use points; image dimensions use CSS pixels (96 dpi).
      row += Math.ceil(image.height / (20 * 96 / 72)) + 2;
      page.getRow(row).addPageBreak();
    }
    page.pageSetup.printArea = `A1:P${row}`;
  }
  return { book, count, chartImages };
}

export async function buildReportExcel(filter: StickFilter, onProgress: (count: number) => void,
  charts?: ReportExportOptions) {
  const result = await buildReportWorkbook(filter, onProgress, charts, { measuredPointsOnly: true });
  return result ? { bytes: new Uint8Array(await result.book.xlsx.writeBuffer()), count: result.count } : null;
}
