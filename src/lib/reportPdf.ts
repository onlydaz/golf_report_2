import pdfMake from "pdfmake/build/pdfmake.js";
import pdfFonts from "pdfmake/build/vfs_fonts.js";
import type { Content, ContentTable, TableCell, TDocumentDefinitions } from "pdfmake/interfaces.js";
import type ExcelJS from "exceljs";
import type { StickFilter } from "./db";
import type { ReportBranding } from "./reportBranding";
import { fmtGrams } from "./format";
import { buildReportWorkbook, reportHeaderRow, type ReportExportOptions } from "./reportExcel";

pdfMake.addVirtualFileSystem(pdfFonts);

// A3 landscape matches the Excel chart sheet and keeps all ten table columns readable.
const CONTENT_WIDTH = 1126;

function heading(branding: ReportBranding, section: string, pageBreak: boolean): Content {
  return {
    stack: [
      {
        columns: [
          { image: "logo", width: 220, height: 220 * branding.logoRatio },
          {
            width: "*", text: branding.title, fontSize: 18, bold: true, color: "#123b5d", alignment: "right",
            margin: [0, Math.max(0, (220 * branding.logoRatio - 22) / 2), 0, 0],
          },
        ],
        columnGap: 24,
        margin: [0, 0, 0, 12],
      },
      { text: section, fontSize: 13, bold: true, color: "#123b5d" },
    ],
    margin: [0, 0, 0, 14],
    ...(pageBreak ? { pageBreak: "before" as const } : {}),
  };
}

function pdfCell(cell: ExcelJS.Cell, rowSpan = 1): TableCell {
  const fill = cell.fill.type === "pattern" ? cell.fill.fgColor?.argb : undefined;
  const value = cell.value;
  return {
    text: typeof value === "number" && cell.numFmt === "0" ? fmtGrams(value)
      : typeof value === "number" && cell.numFmt === "0.00"
      ? value.toLocaleString("vi-VN", { minimumFractionDigits: 2, maximumFractionDigits: 2, useGrouping: false })
      : cell.text,
    alignment: "center",
    bold: cell.font.bold ?? false,
    color: cell.font.color?.argb ? `#${cell.font.color.argb.slice(-6)}` : "#243b53",
    ...(fill ? { fillColor: `#${fill.slice(-6)}` } : {}),
    ...(rowSpan > 1 ? { rowSpan } : {}),
    margin: [0, 3, 0, 3],
  };
}

function pdfTable(sheet: ExcelJS.Worksheet): ContentTable {
  const header = reportHeaderRow(sheet);
  const columns = sheet.columnCount;
  const isAttempts = sheet.name === "Lượt đo";
  const isPoints = sheet.name === "Điểm đo";
  const hasMeasurementRows = isAttempts || isPoints;
  const rows: number[] = [];
  if (hasMeasurementRows) {
    // Attempt number (Lượt đo) or attempt count (Điểm đo) identifies an actual measurement row.
    // Styled/merged empty rows reserve no space in either table.
    sheet.eachRow({ includeEmpty: false }, (row, number) => {
      const attempt = row.getCell(isAttempts ? 6 : 8).value;
      if (number === header || (number > header && typeof attempt === "number" && attempt > 0)) {
        rows.push(number);
      }
    });
  } else {
    for (let row = header; row <= sheet.rowCount; row++) rows.push(row);
  }
  const body: TableCell[][] = [];
  for (const [index, row] of rows.entries()) {
    body.push(Array.from({ length: columns }, (_, column): TableCell => {
      const cell = sheet.getCell(row, column + 1);
      // Use Excel's actual merge identity, never group rows by repeated values.
      if (cell.isMerged && cell.master.address !== cell.address) return {};
      let rowSpan = 1;
      if (cell.isMerged) {
        while (index + rowSpan < rows.length
          && sheet.getCell(rows[index + rowSpan], column + 1).master.address === cell.address) rowSpan++;
      }
      return pdfCell(cell, rowSpan);
    }));
  }
  const widths = sheet.columns.map(column => column.width ?? 14);
  const totalWidth = widths.reduce((sum, width) => sum + width, 0);
  return {
    fontSize: 9,
    table: {
      headerRows: 1, keepWithHeaderRows: body.length > 1 ? 1 : 0,
      // Let PDF lay out spanning measurement cells without unbreakable-row height reservations.
      dontBreakRows: !hasMeasurementRows,
      ...(hasMeasurementRows ? { heights: "auto" as const } : {}),
      widths: widths.map(width => width / totalWidth * (CONTENT_WIDTH - columns * 10)),
      body,
    },
    layout: {
      hLineWidth: () => 0.4, vLineWidth: () => 0,
      hLineColor: () => "#e1e8ef",
      paddingLeft: () => 5, paddingRight: () => 5,
      paddingTop: () => 3, paddingBottom: () => 3,
    },
  };
}

export async function buildReportPdf(filter: StickFilter, onProgress: (count: number) => void,
  options: ReportExportOptions & { branding: ReportBranding }) {
  const result = await buildReportWorkbook(filter, onProgress, options, { measuredPointsOnly: true });
  if (!result) return null;
  const content: Content[] = [];
  for (const sheet of result.book.worksheets.slice(0, 3)) {
    content.push(heading(options.branding, sheet.name, content.length > 0), pdfTable(sheet));
  }
  for (const image of result.chartImages) {
    content.push(heading(options.branding, "Biểu đồ", true), {
      image: image.png, fit: [CONTENT_WIDTH, 510], alignment: "center",
    });
  }
  const document: TDocumentDefinitions = {
    pageSize: "A3", pageOrientation: "landscape", pageMargins: [32, 28, 32, 36],
    language: "vi-VN",
    defaultStyle: { font: "Roboto", fontSize: 10, color: "#243b53" },
    info: { title: options.branding.title, author: "New Ocean Group", subject: options.branding.scope },
    images: { logo: options.branding.logo },
    content,
    footer: (page: number, pages: number) => ({
      text: `New Ocean Group  ·  Trang ${page}/${pages}`,
      alignment: "center", fontSize: 9, color: "#627d98", margin: [32, 10, 32, 0],
    }),
  };
  return { bytes: new Uint8Array(await pdfMake.createPdf(document).getBuffer()), count: result.count };
}
