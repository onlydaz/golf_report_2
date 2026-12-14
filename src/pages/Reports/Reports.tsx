import { useRef, useState } from "react";
import { Alert, Button, Card, DatePicker, Empty, Select, Spin, Table, message } from "antd";
import type { ColumnsType } from "antd/es/table";
import { FileExcelOutlined, FilePdfOutlined } from "@ant-design/icons";
import dayjs, { type Dayjs } from "dayjs";
import { save } from "@tauri-apps/plugin-dialog";
import { writeFile } from "@tauri-apps/plugin-fs";
import { useLive } from "../../app/LiveProvider";
import PageHeader from "../../components/PageHeader";
import { useOpenStick } from "../../lib/useOpenStick";
import { ResultTag } from "../../components/Result";
import { db, errorText, type PointSummary, type StickFilter, type StickRow } from "../../lib/db";
import { PLC_LOAD_SOURCE, fmtDateTime, fmtInt, fmtGrams, fmtNum, fmtRate } from "../../lib/format";
import { useDebouncedValue } from "../../lib/useDebouncedValue";
import { useQuery } from "../../lib/useQuery";
import { logFrontend } from "../../lib/logging";
import { skuFilterOptions } from "../../lib/recipe";
import { QualityCharts, Histogram } from "./ReportCharts";
import "./Reports.css";

interface Draft {
  preset: "today" | "week" | "custom";
  from: Dayjs | null; to: Dayjs | null;
  productCode?: string; result?: number; buttResult?: number; tipResult?: number;
}
const defaults = (): Draft => ({ preset: "week", from: dayjs().subtract(6, "day").startOf("day"), to: dayjs().startOf("day") });
const toFilter = (d: Draft): StickFilter => ({
  from: d.from!.startOf("day").toISOString(), to: d.to!.add(1, "day").startOf("day").toISOString(),
  productCode: d.productCode, result: d.result,
  buttResult: d.buttResult, tipResult: d.tipResult,
});
const empty = (description = "Không có dữ liệu theo bộ lọc") => <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={description} />;
const pointColumns: ColumnsType<PointSummary> = [
  { title: "Trạm / Điểm", render: (_, p) => `${p.station} · P${p.pointNo}`, align: "left" },
  { title: "Vị trí (mm)", render: (_, p) => p.positionMin === p.positionMax ? fmtNum(p.positionMin) : `${fmtNum(p.positionMin)} – ${fmtNum(p.positionMax)}` },
  { title: <span title={PLC_LOAD_SOURCE}>Lực đè cài đặt TB (g)</span>, dataIndex: "loadG", render: fmtGrams },
  { title: "Lực đè thực tế TB (g)", dataIndex: "pushDistMm", render: fmtGrams },
  { title: "Độ cong TB (mm)", dataIndex: "bendMm", render: (v) => fmtNum(v) },
  { title: "Số mẫu quyết định", dataIndex: "samples", render: fmtInt },
  { title: "Tổng điểm", dataIndex: "points", render: fmtInt },
  { title: "OK", dataIndex: "ok", render: fmtInt },
  { title: "NG", dataIndex: "ng", render: fmtInt },
  { title: "SKIPPED", dataIndex: "skipped", render: fmtInt },
];

const measurementColumns: ColumnsType<StickRow> = [
  { title: "Thời gian đo", dataIndex: "receivedAt", render: fmtDateTime, width: 180 },
  { title: "SKU", dataIndex: "productCode", render: (v) => v || "Chưa gán SKU" },
  { title: "Số gậy", dataIndex: "stickNo", render: (v) => `#${v}`, width: 90 },
  { title: <span title={PLC_LOAD_SOURCE}>Lực đè cài đặt BUTT (g)</span>, dataIndex: "buttLoadG", render: fmtGrams, width: 145 },
  { title: <span title={PLC_LOAD_SOURCE}>Lực đè cài đặt TIP (g)</span>, dataIndex: "tipLoadG", render: fmtGrams, width: 135 },
  { title: "BUTT", dataIndex: "buttResult", render: (v) => <ResultTag value={v} />, width: 90 },
  { title: "TIP", dataIndex: "tipResult", render: (v) => <ResultTag value={v} />, width: 90 },
  { title: "Overall", dataIndex: "overallResult", render: (v) => <ResultTag value={v} />, width: 90 },
];

export default function Reports() {
  const { dbStatus } = useLive();
  const [draft, setDraft] = useState<Draft>(defaults);
  const [filter, setFilter] = useState<StickFilter>(() => toFilter(defaults()));
  const [page, setPage] = useState(1);
  const [skuSearch, setSkuSearch] = useState("");
  const debouncedSkuSearch = useDebouncedValue(skuSearch, 300);
  const openStick = useOpenStick();
  const [validation, setValidation] = useState("");
  const [exporting, setExporting] = useState<"xlsx" | "pdf" | null>(null);
  const exportInFlight = useRef(false);
  const [exportCount, setExportCount] = useState(0);
  const [messages, contextHolder] = message.useMessage();
  const report = useQuery(dbStatus.connected, () => db.report(filter), [filter], false, "report");
  const list = useQuery(dbStatus.connected, () => db.list(filter, page, 10), [filter, page], false);
  const skus = useQuery(dbStatus.connected, () => db.skus({}), []);
  const data = report.data;
  const s = data?.stats;
  const maxNg = Math.max(0, ...(data?.points ?? []).map((p) => p.ng));
  const topNg = maxNg ? data!.points.filter((p) => p.ng === maxNg).map((p) => `${p.station} · P${p.pointNo}`).join("\n") : "Không có NG";
  const updateDraft = (patch: Partial<Draft>) => {
    const next = { ...draft, ...patch };
    setDraft(next);
    const valid = next.from && next.to && !next.from.isAfter(next.to, "day");
    setValidation(valid ? "" : "Chọn đủ ngày và bảo đảm Từ ngày không sau Đến ngày.");
    const nextFilter = {
      ...filter,
      productCode: next.productCode, result: next.result,
      buttResult: next.buttResult, tipResult: next.tipResult,
      ...(valid ? toFilter(next) : {}),
    };
    if (JSON.stringify(nextFilter) === JSON.stringify(filter)) return;
    setFilter(nextFilter);
    setPage(1);
  };
  const reset = () => {
    setSkuSearch("");
    setValidation("");
    setPage(1);
    updateDraft({ ...defaults(), productCode: undefined, result: undefined, buttResult: undefined, tipResult: undefined });
  };
  const exportFile = async (format: "xlsx" | "pdf") => {
    if (exportInFlight.current || !dbStatus.connected || validation || report.loading || !data) return;
    exportInFlight.current = true;
    // Both formats use the applied filter and displayed summary captured at the same boundary.
    const exportFilter = { ...filter };
    const exportReport = data;
    const label = format === "xlsx" ? "Excel" : "PDF";
    setExporting(format); setExportCount(0);
    try {
      const path = await save({
        defaultPath: `New-Ocean-${dayjs().format("YYYYMMDD-HHmmss")}.${format}`,
        filters: [{ name: label, extensions: [format] }],
      });
      if (!path) return;
      const [{ reportChartImages, chartFilterLabel }, { reportBranding }] = await Promise.all([
        import("../../lib/reportChartImages"), import("../../lib/reportBranding"),
      ]);
      const options = {
        label: `${chartFilterLabel(exportFilter)} · Cập nhật ${fmtDateTime(exportReport.generatedAt)}`,
        branding: await reportBranding(chartFilterLabel(exportFilter)),
        images: reportChartImages(exportReport, exportFilter),
      };
      const result = format === "xlsx"
        ? await (await import("../../lib/reportExcel")).buildReportExcel(exportFilter, setExportCount, options)
        : await (await import("../../lib/reportPdf")).buildReportPdf(exportFilter, setExportCount, options);
      if (!result) { messages.info(`Không có dữ liệu phù hợp để xuất ${label}.`); return; }
      await writeFile(path, result.bytes);
      messages.success(`Đã xuất ${label} ${fmtInt(result.count)} gậy.`);
    } catch (e) {
      logFrontend(format === "xlsx" ? "excel_failed" : "pdf_failed", "report");
      messages.error(`Xuất ${label} thất bại: ${errorText(e)}`, 8);
    } finally { exportInFlight.current = false; setExporting(null); }
  };
  const cards = [
    { label: "Tổng số gậy", value: fmtInt(s?.total), note: s && s.total - s.ok - s.ng > 0 ? `${fmtInt(s.total - s.ok - s.ng)} chưa đo / kết quả khác` : "", tone: "blue" },
    { label: "Tổng OK", value: fmtInt(s?.ok), note: s ? `${fmtRate(s.ok, s.total)} tổng số gậy` : "", tone: "green" },
    { label: "Tổng NG", value: fmtInt(s?.ng), note: s ? `${fmtRate(s.ng, s.total)} tổng số gậy` : "", tone: "red" },
    { label: "NG nhiều nhất tại", value: data ? topNg : "—", note: maxNg ? `${fmtInt(maxNg)} NG / điểm` : "Theo kết quả điểm từ PLC", tone: "points" },
    { label: "Gậy phải đo lại (≥ 2 lần)", value: fmtInt(data?.retested), note: "Mỗi gậy được đếm một lần", tone: "blue" },
  ];
  return <div className="reports-page">
    {contextHolder}
    <PageHeader pageKey="/reports" />
    <Card className="section-card report-filters">
      <form onSubmit={(e) => e.preventDefault()}>
        <div className="report-filter-grid">
          <div className="filter-field report-presets"><span>Khoảng thời gian</span><div role="group" aria-label="Khoảng thời gian">
            {([["today", "Hôm nay"], ["week", "7 ngày"], ["custom", "Tùy chọn"]] as const).map(([preset, label]) =>
              <Button key={preset} type={draft.preset === preset ? "primary" : "default"} aria-pressed={draft.preset === preset}
                onClick={() => updateDraft({ preset, ...(preset === "custom" ? {} : { from: dayjs().subtract(preset === "week" ? 6 : 0, "day").startOf("day"), to: dayjs().startOf("day") }) })}>{label}</Button>)}
          </div></div>
          <label className="filter-field"><span>Từ ngày</span><DatePicker value={draft.from} format="DD/MM/YYYY" placeholder="Chọn ngày" onChange={(from) => updateDraft({ from, preset: "custom" })} /></label>
          <label className="filter-field"><span>Đến ngày</span><DatePicker value={draft.to} format="DD/MM/YYYY" placeholder="Chọn ngày" onChange={(to) => updateDraft({ to, preset: "custom" })} /></label>
          <label className="filter-field"><span>SKU</span><Select showSearch allowClear onSearch={setSkuSearch} onOpenChange={() => setSkuSearch("")}
            filterOption={(_, option) => String(option?.label ?? "").toLocaleLowerCase("vi").includes(debouncedSkuSearch.toLocaleLowerCase("vi"))} placeholder="Tất cả SKU" value={draft.productCode} loading={skus.loading}
            options={skuFilterOptions((skus.data ?? []).map(row => row.productCode))} onChange={(productCode) => updateDraft({ productCode })} /></label>
        </div>
        <div className="report-filter-bottom">
          <div className="report-result-filters">
          <label className="filter-field"><span>Kết quả Overall</span><Select allowClear placeholder="Tất cả" value={draft.result}
            options={[{ value: 1, label: "OK" }, { value: 2, label: "NG" }, { value: 0, label: "Chưa đo" }]} onChange={(result) => updateDraft({ result })} /></label>
          {([['buttResult', 'Kết quả BUTT'], ['tipResult', 'Kết quả TIP']] as const).map(([field, label]) =>
            <label key={field} className="filter-field"><span>{label}</span><Select value={draft[field] ?? "all"}
              options={[{ value: "all", label: "Tất cả" }, { value: 1, label: "OK" }, { value: 2, label: "NG" }]}
              onChange={(value) => updateDraft({ [field]: value === "all" ? undefined : Number(value) })} /></label>)}
          </div>
        <div className="report-actions">
          <Button onClick={reset} disabled={exporting !== null}>Đặt lại</Button>
          <Button className="report-excel" icon={<FileExcelOutlined />} onClick={() => void exportFile("xlsx")} loading={exporting === "xlsx"}
            disabled={!dbStatus.connected || !!validation || report.loading || !s?.total || exporting !== null}>Xuất Excel</Button>
          <Button className="report-pdf" icon={<FilePdfOutlined />} onClick={() => void exportFile("pdf")} loading={exporting === "pdf"}
            disabled={!dbStatus.connected || !!validation || report.loading || !s?.total || exporting !== null}>Xuất PDF</Button>
          {exporting && <span role="status">Đang xuất {fmtInt(exportCount)} gậy…</span>}
        </div>
        </div>
      </form>
      {validation && <Alert type="warning" showIcon title={validation} />}
    </Card>
    {(report.error || list.error || skus.error) && <Alert type="error" showIcon title={report.error || list.error || skus.error} />}
    <p className="report-note">Bộ lọc đã áp dụng: {dayjs(filter.from).format("DD/MM/YYYY")} – {dayjs(filter.to).subtract(1, "day").format("DD/MM/YYYY")}
      {filter.productCode !== undefined ? ` · SKU ${filter.productCode || "Chưa gán SKU"}` : " · Tất cả SKU"}
      {filter.result !== undefined ? ` · Overall ${filter.result === 1 ? "OK" : filter.result === 2 ? "NG" : "Chưa đo"}` : ""}
      {filter.buttResult !== undefined ? ` · BUTT ${filter.buttResult === 1 ? "OK" : "NG"}` : ""}
      {filter.tipResult !== undefined ? ` · TIP ${filter.tipResult === 1 ? "OK" : "NG"}` : ""}
      {data ? ` · Cập nhật ${fmtDateTime(data.generatedAt)}` : ""}</p>
    <Spin spinning={report.loading}><section className="report-stats">
      {cards.map((c) => <Card key={c.label} className={`section-card report-stat report-stat-${c.tone}`}><span>{c.label}</span><strong>{c.value}</strong>{c.note && <small>{c.note}</small>}</Card>)}
    </section></Spin>
    <QualityCharts key={JSON.stringify(filter)} report={data} loading={report.loading} filter={filter} />
    <Histogram report={data} loading={report.loading} />
    <Card className="section-card" title="Tổng hợp theo điểm đo">
      <Table<PointSummary> className="report-point-table" size="small" rowKey={(p) => `${p.station}-${p.pointNo}`} columns={pointColumns}
        dataSource={data?.points ?? []} loading={report.loading} pagination={false} scroll={{ x: 1100 }} locale={{ emptyText: empty() }} />
    </Card>
    <Card className="section-card" title="Phép đo trong báo cáo" extra={<span className="report-note">{fmtInt(list.data?.total)} gậy</span>}>
      <Table<StickRow> className="report-measurements" rowKey="id" columns={measurementColumns} dataSource={list.data?.items ?? []}
        loading={list.loading} scroll={{ x: 1000 }}
        pagination={{ current: page, pageSize: 10, total: list.data?.total ?? 0, onChange: setPage, showSizeChanger: false, hideOnSinglePage: true }}
        onRow={(r) => ({ onClick: () => openStick({ id: r.id }), tabIndex: 0, "aria-label": `Xem chi tiết gậy #${r.stickNo}`,
          onKeyDown: (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); openStick({ id: r.id }); } } })}
        locale={{ emptyText: empty("Không có gậy phù hợp") }} />
    </Card>
  </div>;
}
