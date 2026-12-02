import { Button } from "antd";
import { WarningOutlined } from "@ant-design/icons";
import { useMatch, useNavigate } from "react-router";
import { useAlarm } from "../app/AlarmProvider";
import { alarmQualityLabel, alarmStationName, alarmStations } from "../lib/alarm";

/** Shared PageHeader places this below the heading on every workspace page. */
export default function GlobalAlarmBanner() {
  const { snapshot, activeRows, fresh } = useAlarm();
  const navigate = useNavigate();
  const onAlarmPage = useMatch("/alarms");
  if (!activeRows.length) return null;
  return <section className="global-alarm-banner" aria-label="Cảnh báo máy" role="status" aria-live="polite">
    <WarningOutlined className="global-alarm-icon" aria-hidden="true" />
    <div className="global-alarm-content">
      <div className="global-alarm-heading"><strong>{fresh ? "MÁY ĐANG CÓ CẢNH BÁO" : "CẢNH BÁO CUỐI ĐÃ BIẾT"}</strong>
        <span className="global-alarm-count">{activeRows.length} cảnh báo</span></div>
      <div className="global-alarm-stations">{alarmStations.map(station => <span key={station}>
        {alarmStationName(station)}: <strong>{activeRows.filter(row => row.station === station).length}</strong>
      </span>)}</div>
      {!fresh && <div className="alarm-observation-warning">
        {snapshot ? alarmQualityLabel[snapshot.quality] : "Chưa có dữ liệu"} · Chưa xác nhận được trạng thái hiện tại.
        {snapshot?.reason && <span>{snapshot.reason}</span>}
      </div>}
    </div>
    {!onAlarmPage && <Button className="global-alarm-action"
      onClick={() => navigate("/alarms", { state: { showActiveAlarms: true } })}>Xem cảnh báo</Button>}
  </section>;
}
