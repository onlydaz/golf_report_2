import { createContext } from "react";
import { Alert, Button, Drawer, Empty, Tag } from "antd";
import { WarningOutlined } from "@ant-design/icons";
import { useNavigate } from "react-router";
import { useAlarm } from "../app/AlarmProvider";
import { alarmQualityLabel, alarmStationName, alarmStations } from "../lib/alarm";
import { fmtDateTime } from "../lib/format";
import { AlarmNotice, AlarmState } from "./AlarmTable";
import "../pages/Alarm/Alarm.css";

export const OpenAlarms = createContext<(() => void) | null>(null);

export default function AlarmDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { snapshot, error, refresh, activeRows: rows, fresh } = useAlarm();
  const navigate = useNavigate();
  const known = snapshot?.rows.some(row => row.active !== null);
  return <Drawer className="alarm-drawer" title="CẢNH BÁO MÁY" open={open} onClose={onClose}
    placement="right" size={420} mask={false} autoFocus={false} focusable={{ trap: false, focusTriggerAfterClose: false }}
    footer={<div className="alarm-drawer-footer"><span>Bạn vẫn có thể thao tác trên trang đang mở.</span>
      <Button type="primary" onClick={() => { onClose(); navigate("/alarms"); }}>Mở trang cảnh báo</Button></div>}>
    {error && <Alert type="error" showIcon title={error} action={<Button onClick={() => void refresh()}>Thử lại</Button>} />}
    <div className={`alarm-drawer-summary ${rows.length ? "alarm-drawer-summary-active" : fresh ? "alarm-drawer-summary-ok" : "alarm-drawer-summary-unverified"}`}>
      <WarningOutlined aria-hidden="true" />
      <div><span className="alarm-drawer-summary-title">CẢNH BÁO MÁY</span>
        <strong>{known ? rows.length : "—"}</strong>
        <span>{fresh ? "cảnh báo đang hoạt động" : "cảnh báo cuối đã biết"}</span>
        {!fresh && <small>Chưa cập nhật đầy đủ trạng thái hiện tại.</small>}
      </div></div>
    <AlarmNotice snapshot={snapshot} />
    {!snapshot || !rows.length ? <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={fresh
      ? "Không có cảnh báo đang hoạt động" : "Chưa xác nhận đầy đủ trạng thái hiện tại"} />
      : alarmStations.map(station => {
        const members = rows.filter(row => row.station === station);
        return members.length > 0 && <section key={station}>
          <h3 className="alarm-station-heading">{alarmStationName(station)} · {members.length}</h3>
          {members.map(row => <article className="alarm-quick-item" key={row.address}>
            <strong>{row.name}</strong>
            <div className="alarm-quick-heading"><span>M{row.address}</span><AlarmState row={row} snapshot={snapshot} /></div>
            <small className="alarm-quick-time">Thời điểm phát hiện: <time>{fmtDateTime(row.firstObservedAt)}</time></small>
          </article>)}
        </section>;
      })}
    <div className="alarm-help"><Tag>{snapshot ? alarmQualityLabel[snapshot.quality] : "Chưa có dữ liệu"}</Tag>
      {!fresh && <p>Số lượng và danh sách là dữ liệu cuối đã biết.</p>}</div>
  </Drawer>;
}
