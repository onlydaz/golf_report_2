import { createContext, useEffect, useRef, useState, type Key } from "react";
import { Alert, Button, DatePicker, Drawer, Input, Modal, Select, Space, Table, Tag, message } from "antd";
import type { ColumnsType } from "antd/es/table";
import dayjs, { type Dayjs } from "dayjs";
import { useAuth } from "../app/AuthProvider";
import { errorText } from "../lib/db";
import { fmtDateTime } from "../lib/format";
import { logGroups, logGroupLabel, logsApi, type LogEntry, type LogFilter, type LogLevel, type LogPage } from "../lib/logging";
import "./SystemLogDrawer.css";

export const OpenSystemLogs = createContext<(() => void) | null>(null);
const columns: ColumnsType<LogEntry> = [
  { title: "Thời gian", dataIndex: "at", render: fmtDateTime, width: 175 },
  { title: "Mức độ", dataIndex: "level", width: 90, align: "center", render: (level: LogLevel) => <Tag color={level === "ERROR" ? "red" : level === "WARN" ? "gold" : "blue"}>{level}</Tag> },
  { title: "Nhóm", dataIndex: "group", width: 110, align: "center", render: logGroupLabel },
  { title: "Nội dung", render: (_, entry) => <>
    <div>{entry.message}</div>
    <small>{[
      entry.context.sku ? `SKU ${entry.context.sku}` : null,
      entry.context.recordSeq != null ? `Seq ${entry.context.recordSeq}` : null,
      entry.context.stickNo != null ? `Gậy ${entry.context.stickNo}` : null,
    ].filter(Boolean).join(" · ")}</small>
  </> },
  { title: "Người thực hiện", dataIndex: "actor", width: 150 },
];
const todayFilter = (): LogFilter => ({ from: dayjs().startOf("day").toISOString(), to: dayjs().add(1, "day").startOf("day").toISOString() });

export default function SystemLogDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { role, user } = useAuth();
  const technical = role !== "OPERATOR";
  const [range, setRange] = useState<[Dayjs | null, Dayjs | null] | null>(() => [dayjs().startOf("day"), dayjs().add(1, "day").startOf("day")]);
  const [level, setLevel] = useState<LogLevel>();
  const [group, setGroup] = useState<string>();
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<LogFilter>(todayFilter);
  const [page, setPage] = useState(1);
  const [revision, setRevision] = useState(0);
  const [data, setData] = useState<LogPage>();
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [details, setDetails] = useState<Record<string, LogEntry>>({});
  const [expanded, setExpanded] = useState<Key[]>([]);
  const [detailLoading, setDetailLoading] = useState<string>();
  const [messages, holder] = message.useMessage();
  const [modal, modalHolder] = Modal.useModal();
  const generation = useRef(0);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; generation.current++; }; }, []);
  useEffect(() => {
    generation.current++;
    setDetails({}); setExpanded([]); setDetailLoading(undefined);
  }, [role, user?.id, open]);
  useEffect(() => {
    if (!open) return;
    let active = true;
    setLoading(true); setError(""); setDetails({}); setExpanded([]); setDetailLoading(undefined);
    logsApi.list(filter, page).then(value => { if (active) setData(value); })
      .catch(e => { if (active) { setError(errorText(e)); setData(undefined); } })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; generation.current++; };
  }, [open, filter, page, revision, role, user?.id]);

  const apply = () => {
    if (range && (!range[0] || !range[1] || !range[0].isBefore(range[1]))) {
      messages.warning("Chọn đủ thời gian và bảo đảm Từ trước Đến."); return;
    }
    setFilter({ from: range?.[0]?.toISOString(), to: range?.[1]?.toISOString(), level, group, search: search.trim() || undefined });
    setPage(1);
  };
  const reset = () => {
    const defaults = todayFilter();
    setRange([dayjs(defaults.from), dayjs(defaults.to)]);
    setLevel(undefined);
    setGroup(undefined);
    setSearch("");
    setPage(1);
    setFilter(defaults);
  };
  const runAction = async (action: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    try { await action(); }
    catch (e) { if (mounted.current) messages.error(errorText(e)); }
    finally { if (mounted.current) setBusy(false); }
  };
  const expand = async (entry: LogEntry) => {
    if (!technical || detailLoading || loading || busy) return;
    if (expanded.includes(entry.id)) { setExpanded([]); return; }
    if (details[entry.id]) { setExpanded([entry.id]); return; }
    const version = generation.current;
    setDetailLoading(entry.id);
    try {
      const detail = await logsApi.detail(entry.id);
      if (version === generation.current && mounted.current) { setDetails(previous => ({ ...previous, [entry.id]: detail })); setExpanded([entry.id]); }
    } catch (e) { if (version === generation.current && mounted.current) messages.error(errorText(e)); }
    finally { if (version === generation.current && mounted.current) setDetailLoading(undefined); }
  };
  return <Drawer className="system-log-drawer" title="Nhật ký hệ thống" open={open} onClose={onClose} placement="right" size="large"
    styles={{ wrapper: { width: "min(100vw, 1100px)" } }}>
    {holder}{modalHolder}
    <form className="system-log-filters" onSubmit={e => { e.preventDefault(); apply(); }}>
      <DatePicker.RangePicker showTime value={range} onChange={value => setRange(value)} format="DD/MM/YYYY HH:mm" aria-label="Khoảng thời gian nhật ký" />
      <Select<LogLevel> aria-label="Mức độ nhật ký" placeholder="Mọi mức độ" allowClear value={level} onChange={setLevel} options={["INFO", "WARN", "ERROR"].map(value => ({ value, label: value }))} />
      <Select aria-label="Nhóm nhật ký" placeholder="Mọi nhóm" allowClear value={group} onChange={setGroup} options={logGroups.map(value => ({ value, label: value }))} />
      <Input aria-label="Tìm nội dung nhật ký" placeholder="Tìm kiếm nhật ký..." maxLength={128} value={search} onChange={e => setSearch(e.target.value)} allowClear />
      <Space className="system-log-filter-actions">
        <Button htmlType="submit" type="primary" disabled={busy || loading}>Lọc</Button>
        <Button loading={loading} disabled={busy || !!detailLoading} onClick={reset}>Làm mới</Button>
      </Space>
    </form>
    <Space wrap className="system-log-actions">
      {technical && <Button disabled={loading || busy || !!detailLoading} onClick={() => void runAction(async () => {
        const count = await logsApi.export(filter);
        if (count !== null && mounted.current) messages.success(`Đã xuất ${count} dòng nhật ký.`);
      })}>Xuất file log</Button>}
      {role === "ADMIN" && <>
        <Button disabled={busy} onClick={() => void runAction(logsApi.openFolder)}>Mở thư mục log</Button>
        <Button danger disabled={busy || loading || !!detailLoading} onClick={() => void modal.confirm({ title: "Xóa toàn bộ nhật ký hệ thống?",
          content: "Xóa mọi file nhật ký hệ thống đang lưu, không chỉ các dòng theo bộ lọc. Nhật ký kết nối PLC trang 4 được giữ nguyên.",
          okText: "Xóa toàn bộ", cancelText: "Hủy", okButtonProps: { danger: true },
          onOk: () => runAction(async () => { await logsApi.clear(); if (mounted.current) { setDetails({}); setExpanded([]); setPage(1); setRevision(v => v + 1); messages.success("Đã xóa nhật ký hệ thống."); } }),
        })}>Xóa nhật ký</Button>
      </>}
    </Space>
    {error && <Alert type="error" showIcon title={error} />}
    {data?.writeFailed && <Alert type="warning" showIcon title="Không ghi được nhật ký cục bộ. Hãy kiểm tra quyền thư mục hoặc dung lượng ổ đĩa. Thu thập PLC vẫn tiếp tục." />}
    {!!data?.dropped && <Alert type="warning" showIcon title={`Đã bỏ qua ${data.dropped} dòng trong phiên này do hàng đợi nhật ký đầy hoặc worker không sẵn sàng.`} />}
    <Table<LogEntry> size="small" rowKey="id" columns={columns} dataSource={data?.items ?? []} loading={loading || !!detailLoading}
      scroll={{ x: 850 }} pagination={{ current: page, pageSize: 50, total: data?.total ?? 0, showSizeChanger: false, onChange: setPage, disabled: busy || !!detailLoading,
        showTotal: total => `${total} dòng` }}
      expandable={technical ? { expandedRowKeys: expanded, onExpand: (_, entry) => void expand(entry),
        expandedRowRender: entry => <pre className="system-log-detail">{JSON.stringify({ event: entry.event, ...entry.context, detail: details[entry.id]?.detail ?? "Không có chi tiết bổ sung" }, null, 2)}</pre> } : undefined}
      locale={{ emptyText: "Không có nhật ký theo bộ lọc" }} />
  </Drawer>;
}
