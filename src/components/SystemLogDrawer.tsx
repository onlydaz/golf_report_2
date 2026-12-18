import { createContext, useEffect, useRef, useState, type Key } from "react";
import { Alert, Button, DatePicker, Drawer, Input, Modal, Select, Space, Spin, Table, Tag, message } from "antd";
import type { ColumnsType } from "antd/es/table";
import dayjs, { type Dayjs } from "dayjs";
import { useAuth } from "../app/AuthProvider";
import { errorText } from "../lib/db";
import { fmtDateTime } from "../lib/format";
import { alarmStationName } from "../lib/alarm";
import { alarmLogAddress, alarmLogValue, logGroups, logGroupLabel, logsApi, type LogEntry, type LogFilter, type LogLevel, type LogPage } from "../lib/logging";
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
const alarmColumns: ColumnsType<LogEntry> = [
  { title: "Thời gian", dataIndex: "at", render: fmtDateTime, width: 175 },
  { title: "Địa chỉ", width: 155, render: (_, entry) => entry.context.alarm ? alarmLogAddress(entry.context.alarm) : "—" },
  { title: "Tên cảnh báo", width: 180, render: (_, entry) => entry.context.alarm?.name ?? "Giám sát cảnh báo" },
  { title: "Trạm", width: 140, render: (_, entry) => entry.context.alarm?.station != null ? alarmStationName(entry.context.alarm.station) : "—" },
  { title: "Sự kiện", width: 115, render: (_, entry) => <Tag color={entry.event === "alarm_activated" ? "red" : entry.event === "alarm_cleared" ? "green" : "blue"}>
    {entry.event === "alarm_activated" ? "Phát sinh" : entry.event === "alarm_cleared" ? "Kết thúc" : "Hệ thống"}</Tag> },
  { title: "Tín hiệu", width: 80, align: "center", render: (_, entry) => alarmLogValue(entry.context.alarm) },
  { title: "Nội dung", dataIndex: "message" },
];

export default function SystemLogDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  return <Drawer className="system-log-drawer" title="Nhật ký hệ thống" open={open} onClose={onClose} placement="right" size="large"
    styles={{ wrapper: { width: "min(100vw, 1100px)" } }}>
    <SystemLogContent open={open} />
  </Drawer>;
}

/** Shared filters, paging, permissions and export for the system drawer and Alarm history tab. */
export function SystemLogContent({ open = true, fixedGroup }: { open?: boolean; fixedGroup?: string }) {
  const { role, user } = useAuth();
  const technical = role !== "OPERATOR";
  const [range, setRange] = useState<[Dayjs | null, Dayjs | null] | null>(() => [dayjs().startOf("day"), dayjs().add(1, "day").startOf("day")]);
  const [level, setLevel] = useState<LogLevel>();
  const [group, setGroup] = useState<string | undefined>(fixedGroup);
  const [event, setEvent] = useState<string>();
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<LogFilter>(() => ({ ...todayFilter(), group: fixedGroup }));
  const [page, setPage] = useState(1);
  const [revision, setRevision] = useState(0);
  const [data, setData] = useState<LogPage>();
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(open);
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
    logsApi.list(filter, page, JSON.stringify([role, user?.id])).then(value => { if (active) setData(value); })
      .catch(e => { if (active) { setError(errorText(e)); setData(undefined); } })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; generation.current++; };
  }, [open, filter, page, revision, role, user?.id]);

  const apply = () => {
    if (loading || busy || detailLoading) return;
    if (range && (!range[0] || !range[1] || !range[0].isBefore(range[1]))) {
      messages.warning("Vui lòng chọn đủ thời gian và bảo đảm thời điểm bắt đầu trước thời điểm kết thúc."); return;
    }
    setFilter({ from: range?.[0]?.toISOString(), to: range?.[1]?.toISOString(), level, group: fixedGroup ?? group,
      search: search.trim() || undefined, events: event ? [event] : undefined });
    setPage(1);
  };
  const reset = () => {
    if (loading || busy || detailLoading) return;
    const defaults = { ...todayFilter(), group: fixedGroup };
    setRange([dayjs(defaults.from), dayjs(defaults.to)]);
    setLevel(undefined);
    setGroup(fixedGroup);
    setEvent(undefined);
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
  const exportButton = technical && <Button disabled={loading || busy || !!detailLoading} onClick={() => void runAction(async () => {
    const count = await logsApi.export(filter);
    if (count !== null && mounted.current) messages.success(`Đã xuất ${count} dòng nhật ký.`);
  })}>Xuất nhật ký</Button>;
  return <>
    {holder}{modalHolder}
    <form className="system-log-filters" onSubmit={e => { e.preventDefault(); apply(); }}>
      <DatePicker.RangePicker showTime value={range} onChange={value => setRange(value)} format="DD/MM/YYYY HH:mm" aria-label="Khoảng thời gian nhật ký" />
      {fixedGroup === "Alarm" ? <Select aria-label="Sự kiện cảnh báo" placeholder="Tất cả sự kiện" allowClear value={event} onChange={setEvent}
        options={[{ value: "alarm_activated", label: "Phát sinh" }, { value: "alarm_cleared", label: "Kết thúc" },
          { value: "alarm_monitor_unavailable", label: "Gián đoạn giám sát" }, { value: "alarm_monitor_recovered", label: "Khôi phục giám sát" },
          { value: "alarm_config_changed", label: "Thay đổi cấu hình" }]} /> : <>
        <Select<LogLevel> aria-label="Mức độ nhật ký" placeholder="Mọi mức độ" allowClear value={level} onChange={setLevel} options={["INFO", "WARN", "ERROR"].map(value => ({ value, label: value }))} />
        <Select aria-label="Nhóm nhật ký" placeholder="Mọi nhóm" allowClear value={group} onChange={setGroup} options={logGroups.map(value => ({ value, label: value }))} />
      </>}
      <Input aria-label={fixedGroup === "Alarm" ? "Tìm kiếm cảnh báo" : "Tìm nội dung nhật ký"}
        placeholder={fixedGroup === "Alarm" ? "Tìm kiếm cảnh báo..." : "Tìm kiếm nhật ký..."}
        maxLength={128} value={search} onChange={e => setSearch(e.target.value)} allowClear />
      <Space className="system-log-filter-actions">
        <Button htmlType="submit" type="primary" disabled={busy || loading || !!detailLoading}>Lọc</Button>
        <Button loading={loading} disabled={busy || loading || !!detailLoading} onClick={reset}>Làm mới</Button>
        {fixedGroup === "Alarm" && exportButton}
      </Space>
    </form>
    {fixedGroup !== "Alarm" && <Space wrap className="system-log-actions">
      {exportButton}
      {role === "ADMIN" && !fixedGroup && <>
        <Button disabled={busy} onClick={() => void runAction(logsApi.openFolder)}>Mở thư mục nhật ký</Button>
        <Button danger disabled={busy || loading || !!detailLoading} onClick={() => void modal.confirm({ title: "Xóa toàn bộ nhật ký hệ thống?",
          content: "Xóa toàn bộ nhật ký hệ thống và lịch sử cảnh báo đã lưu, không chỉ các dòng đang hiển thị. Nhật ký kết nối tại trang Kết nối PLC vẫn được giữ nguyên.",
          okText: "Xóa toàn bộ", cancelText: "Hủy", okButtonProps: { danger: true },
          onOk: () => runAction(async () => { await logsApi.clear(); if (mounted.current) { setDetails({}); setExpanded([]); setPage(1); setRevision(v => v + 1); messages.success("Đã xóa nhật ký hệ thống."); } }),
        })}>Xóa nhật ký</Button>
      </>}
    </Space>}
    {error && <Alert type="error" showIcon title={error}
      action={<Button disabled={loading || busy || !!detailLoading} onClick={() => setRevision(v => v + 1)}>Thử lại</Button>} />}
    {data?.writeFailed && <Alert type="warning" showIcon title="Không ghi được nhật ký cục bộ. Hãy kiểm tra quyền thư mục hoặc dung lượng ổ đĩa. Thu thập PLC vẫn tiếp tục." />}
    {!!data?.dropped && <Alert type="warning" showIcon title={`Đã bỏ qua ${data.dropped} dòng trong phiên này do hàng đợi nhật ký đầy hoặc worker không sẵn sàng.`} />}
    {!error && !data && <Spin aria-label="Đang đọc nhật ký" />}
    {!error && data && <Table<LogEntry> size="small" rowKey="id" columns={fixedGroup === "Alarm" ? alarmColumns : columns} dataSource={data.items} loading={loading || !!detailLoading}
      scroll={{ x: 850 }} pagination={{ current: page, pageSize: 50, total: data.total, showSizeChanger: false, onChange: setPage, disabled: loading || busy || !!detailLoading,
        showTotal: total => `${total} dòng` }}
      expandable={technical ? { expandedRowKeys: expanded, onExpand: (_, entry) => void expand(entry),
        expandedRowRender: entry => <pre className="system-log-detail">{JSON.stringify({ event: entry.event, ...entry.context, detail: details[entry.id]?.detail ?? "Không có chi tiết bổ sung" }, null, 2)}</pre> } : undefined}
      locale={{ emptyText: fixedGroup === "Alarm" ? "Không có cảnh báo theo bộ lọc" : "Không có nhật ký theo bộ lọc" }} />}
  </>;
}
