import { useEffect, useMemo, useState } from "react";
import { Alert, Button, Card, Input, Segmented, Select, Tabs } from "antd";
import { useLocation } from "react-router";
import { useAlarm } from "../../app/AlarmProvider";
import PageHeader from "../../components/PageHeader";
import AlarmTable, { ALARM_PAGE_SIZE, AlarmNotice } from "../../components/AlarmTable";
import { SystemLogContent } from "../../components/SystemLogDrawer";
import { alarmRowFresh, alarmSort, alarmStationName, alarmStations, type AlarmStation } from "../../lib/alarm";
import "./Alarm.css";

export default function Alarm() {
  const { snapshot, error, refresh, fresh } = useAlarm();
  const [tab, setTab] = useState("live");
  const [filter, setFilter] = useState("active");
  const [station, setStation] = useState<AlarmStation>();
  const [search, setSearch] = useState("");
  const [page, setPage] = useState(1);
  const location = useLocation();
  useEffect(() => {
    if (!location.state?.showActiveAlarms) return;
    setTab("live");
    setFilter("active");
    setStation(undefined);
    setSearch("");
    setPage(1);
  }, [location.key, location.state]);
  const rows = useMemo(() => {
    const term = search.trim().toLocaleLowerCase("vi");
    return (snapshot?.rows ?? []).filter(row => (filter === "all" || row.active === true)
      && (station === undefined || row.station === station)
      && `M${row.address} State ${row.state} ${alarmStationName(row.station)} ${row.name}`.toLocaleLowerCase("vi").includes(term))
      .sort(alarmSort);
  }, [snapshot, filter, station, search]);
  const metrics = [undefined, ...alarmStations].map(stationId => {
    const members = snapshot?.rows.filter(row => stationId === undefined || row.station === stationId) ?? [];
    const active = members.filter(row => row.active === true).length;
    const known = members.some(row => row.active !== null);
    const updated = !!snapshot && members.length > 0 && members.every(row => alarmRowFresh(snapshot, row));
    return {
      label: stationId === undefined ? "Tổng cảnh báo" : alarmStationName(stationId),
      value: known ? active : "—",
      note: !known ? "Chưa có dữ liệu" : !updated ? "Chưa cập nhật · giữ trạng thái gần nhất" : active ? "Đang cảnh báo" : "Không có cảnh báo",
      tone: active ? "alarm-metric-active" : updated ? "alarm-metric-ok" : "alarm-metric-unverified",
    };
  });
  const items = [
    { key: "live", label: "Trạng thái cảnh báo", children: <>
      <div className="alarm-toolbar">
        <Segmented value={filter} onChange={value => { setFilter(String(value)); setPage(1); }}
          options={[{ label: "Đang cảnh báo", value: "active" }, { label: "Tất cả", value: "all" }]} />
        <Select<AlarmStation> className="alarm-station-filter" aria-label="Lọc trạm" placeholder="Tất cả trạm" allowClear value={station}
          options={alarmStations.map(value => ({ value, label: alarmStationName(value) }))}
          onChange={value => { setStation(value); setPage(1); }} />
        <Input.Search aria-label="Tìm cảnh báo" placeholder="Tên cảnh báo, địa chỉ M hoặc mã trạng thái…" allowClear value={search}
          onChange={e => { setSearch(e.target.value); setPage(1); }} />
      </div>
      <AlarmTable snapshot={snapshot} rows={rows} page={Math.min(page, Math.max(1, Math.ceil(rows.length / ALARM_PAGE_SIZE)))} onPageChange={setPage} />
      {!fresh && <p className="alarm-help">Giữ trạng thái cuối đã biết; mất kết nối hoặc tạm hoãn không có nghĩa cảnh báo đã kết thúc.</p>}
    </> },
    { key: "history", label: "Lịch sử", children: <>
      <SystemLogContent fixedGroup="Alarm" open={tab === "history"} />
      <p className="alarm-history-note">Lịch sử có thể không đầy đủ khi giám sát bị gián đoạn hoặc nhật ký cũ bị xóa.</p>
    </> },
  ];
  return <div className="alarm-page">
    <PageHeader pageKey="/alarms" />
    {error ? <Alert type="error" showIcon title="Không cập nhật được trạng thái cảnh báo"
      action={<Button onClick={() => void refresh()}>Cập nhật lại</Button>} /> : <AlarmNotice snapshot={snapshot} />}
    <div className="alarm-overview">{metrics.map(metric => <Card key={metric.label} className={`section-card alarm-metric ${metric.tone}`}>
      <div className="kicker">{metric.label}</div>
      <strong className="alarm-metric-number">{metric.value}</strong>
      <small>{metric.note}</small>
    </Card>)}</div>
    <Card className="section-card alarm-tabs"><Tabs classNames={{ content: "alarm-tab-panel" }} activeKey={tab}
      onChange={setTab} items={items} /></Card>
    <p className="alarm-help">Phần mềm chỉ theo dõi cảnh báo, không điều khiển hoặc thay thế hệ thống an toàn của máy.</p>
  </div>;
}
