import { useContext } from "react";
import { Button } from "antd";
import { AlertOutlined } from "@ant-design/icons";
import { useAlarm } from "../app/AlarmProvider";
import { alarmQualityLabel } from "../lib/alarm";
import { OpenAlarms } from "./AlarmDrawer";

/** Shared PageHeader places this below the heading on every workspace page. */
export default function GlobalAlarmBanner() {
  const { snapshot, activeRows, fresh } = useAlarm();
  const openAlarms = useContext(OpenAlarms);
  if (!activeRows.length) return null;
  const names = activeRows.slice(0, 3).map(row => row.name).join(" · ");
  const remaining = activeRows.length - 3;
  return <section className="global-alarm-banner" aria-label="Cảnh báo máy" role="status" aria-live="polite">
    <AlertOutlined className="global-alarm-icon" aria-hidden="true" />
    <div className="global-alarm-content">
      <div className="global-alarm-heading"><strong>{fresh ? "MÁY ĐANG CÓ CẢNH BÁO" : "CẢNH BÁO CUỐI ĐÃ BIẾT"}</strong>
        <span className="global-alarm-count">{activeRows.length} cảnh báo</span></div>
      <p title={names}>{names}</p>
      {remaining > 0 && <span className="global-alarm-more">Còn {remaining} cảnh báo khác</span>}
      {!fresh && <div className="alarm-observation-warning">
        {snapshot ? alarmQualityLabel[snapshot.quality] : "Chưa có dữ liệu"} · Chưa xác nhận được trạng thái hiện tại.
        {snapshot?.reason && <span>{snapshot.reason}</span>}
      </div>}
    </div>
    <Button className="global-alarm-action" onClick={() => openAlarms?.()}>Xem cảnh báo</Button>
  </section>;
}
