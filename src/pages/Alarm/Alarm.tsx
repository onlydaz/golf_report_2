import { useMemo, useState } from "react";
import { Alert, Button, Card, Input, Segmented, Tabs } from "antd";
import { AlertOutlined } from "@ant-design/icons";
import { useAuth } from "../../app/AuthProvider";
import { useAlarm } from "../../app/AlarmProvider";
import PageHeader from "../../components/PageHeader";
import AlarmTable, { ALARM_PAGE_SIZE, AlarmNotice } from "../../components/AlarmTable";
import { SystemLogContent } from "../../components/SystemLogDrawer";
import { alarmQualityLabel } from "../../lib/alarm";
import { fmtDateTime, fmtInt } from "../../lib/format";
import AlarmConfigEditor from "./AlarmConfig";
import "./Alarm.css";

export default function Alarm() {
  const { role, user } = useAuth();
  const { snapshot, error, refresh, activeRows, fresh } = useAlarm();
  const [tab, setTab] = useState("live");
  const [filter, setFilter] = useState("all");
  const [search, setSearch] = useState("");
  const [page, setPage] = useState(1);
  const active = activeRows.length;
  const configured = snapshot?.startAddress != null;
  const rows = useMemo(() => {
    const term = search.trim().toLocaleLowerCase("vi");
    return (snapshot?.rows ?? []).filter(row => (filter === "all" || row.active === true)
      && `Coil ${row.address} ${row.name}`.toLocaleLowerCase("vi").includes(term));
  }, [snapshot, filter, search]);
  const metrics = [
    { label: fresh ? "Cảnh báo đang hoạt động" : "Cảnh báo cuối đã biết", value: configured ? fmtInt(active) : "—",
      note: !fresh ? "Chưa xác nhận được trạng thái hiện tại" : active ? "Máy đang có cảnh báo" : null,
      tone: active ? "alarm-metric-active" : fresh ? "alarm-metric-ok" : configured ? "alarm-metric-unverified" : "", icon: active > 0 },
    { label: "Số tín hiệu theo dõi", value: configured ? fmtInt(snapshot!.coilCount) : "—",
      note: configured ? `Coil ${snapshot!.startAddress} – ${snapshot!.startAddress! + snapshot!.coilCount - 1}` : "Chưa thiết lập vùng giám sát" },
    { label: "Trạng thái giám sát", value: snapshot ? alarmQualityLabel[snapshot.quality] : "Chưa có dữ liệu", text: true,
      note: fresh ? null : snapshot ? snapshot.reason ?? (configured ? "Chưa xác nhận được trạng thái hiện tại" : "Chưa thiết lập vùng giám sát") : "Đang tải trạng thái" },
    { label: "Cập nhật gần nhất", value: fmtDateTime(snapshot?.sampledAt), text: true,
      note: fresh ? null : snapshot?.sampledAt ? "Thời điểm cập nhật trước gián đoạn" : "Chưa có lần cập nhật thành công" },
  ];
  const items = [
    { key: "live", label: "Trạng thái cảnh báo", children: <>
      <div className="alarm-toolbar"><Segmented value={filter} onChange={value => { setFilter(String(value)); setPage(1); }}
        options={[{ label: "Tất cả", value: "all" }, { label: "Đang cảnh báo", value: "active" }]} />
        <Input.Search aria-label="Tìm cảnh báo" placeholder="Tìm cảnh báo..." allowClear value={search}
          onChange={e => { setSearch(e.target.value); setPage(1); }} />
        <span className="alarm-help">{rows.length} / {snapshot?.rows.length ?? 0} tín hiệu</span></div>
      {!configured && <div className="alarm-empty-help"><span>Chưa cấu hình tín hiệu để giám sát.</span>
        {role === "ADMIN" && <Button type="link" onClick={() => setTab("config")}>Thiết lập vùng giám sát</Button>}</div>}
      <AlarmTable snapshot={snapshot} rows={rows} page={Math.min(page, Math.max(1, Math.ceil(rows.length / ALARM_PAGE_SIZE)))} onPageChange={setPage} />
      {!fresh && <p className="alarm-help">Giữ trạng thái cuối đã biết; mất kết nối hoặc tạm hoãn không có nghĩa cảnh báo đã kết thúc.</p>}
    </> },
    { key: "history", label: "Lịch sử", children: <>
      <SystemLogContent fixedGroup="Alarm" open={tab === "history"} />
      <p className="alarm-history-note">Lịch sử có thể không đầy đủ khi giám sát bị gián đoạn hoặc nhật ký cũ bị xóa.</p>
    </> },
    ...(role === "ADMIN" ? [{ key: "config", label: "Cấu hình", children: <AlarmConfigEditor key={user?.id} /> }] : []),
  ];
  return <div className="alarm-page">
    <PageHeader pageKey="/alarms" />
    {error && <Alert type="error" showIcon title={error} action={<Button onClick={() => void refresh()}>Thử lại</Button>} />}
    <AlarmNotice snapshot={snapshot} />
    <div className="alarm-overview">{metrics.map(metric => <Card key={metric.label} className={`section-card alarm-metric ${metric.tone ?? ""}`}>
      <div className="kicker">{metric.icon && <AlertOutlined aria-hidden="true" />} {metric.label}</div><strong className={metric.text ? "alarm-metric-text" : "alarm-metric-number"}>{metric.value}</strong>
      {metric.note && <small>{metric.note}</small>}</Card>)}</div>
    <Card className="section-card alarm-tabs"><Tabs classNames={{ content: "alarm-tab-panel" }} activeKey={tab === "config" && role !== "ADMIN" ? "live" : tab}
      onChange={setTab} items={items} /></Card>
    <p className="alarm-help">Phần mềm chỉ theo dõi cảnh báo, không điều khiển hoặc thay thế hệ thống an toàn của máy.</p>
  </div>;
}
