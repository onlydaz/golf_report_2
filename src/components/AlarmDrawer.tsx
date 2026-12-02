import { createContext } from "react";
import { Alert, Button, Drawer, Empty, Tag } from "antd";
import { AlertOutlined } from "@ant-design/icons";
import { useNavigate } from "react-router";
import { useAlarm } from "../app/AlarmProvider";
import { alarmQualityLabel } from "../lib/alarm";
import { fmtDateTime } from "../lib/format";
import { AlarmNotice, AlarmState } from "./AlarmTable";
import "../pages/Alarm/Alarm.css";

export const OpenAlarms = createContext<(() => void) | null>(null);

export default function AlarmDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { snapshot, error, refresh, activeRows: rows, fresh } = useAlarm();
  const navigate = useNavigate();
  return <Drawer className="alarm-drawer" title="CẢNH BÁO MÁY" open={open} onClose={onClose}
    placement="right" size={420} mask={false} autoFocus={false} focusable={{ trap: false, focusTriggerAfterClose: false }}
    footer={<div className="alarm-drawer-footer"><span>Bạn vẫn có thể thao tác trên trang đang mở.</span>
      <Button type="primary" onClick={() => { onClose(); navigate("/alarms"); }}>Mở trang cảnh báo</Button></div>}>
    {error && <Alert type="error" showIcon title={error} action={<Button onClick={() => void refresh()}>Thử lại</Button>} />}
    <div className={`alarm-drawer-summary ${rows.length ? "alarm-drawer-summary-active" : snapshot?.startAddress == null ? "" : fresh ? "alarm-drawer-summary-ok" : "alarm-drawer-summary-unverified"}`}>
      <AlertOutlined aria-hidden="true" />
      <div><span className="alarm-drawer-summary-title">CẢNH BÁO MÁY</span>
        <strong>{snapshot?.startAddress == null ? "—" : rows.length}</strong>
        <span>{fresh ? "cảnh báo đang hoạt động" : "cảnh báo cuối đã biết"}</span>
        {!fresh && <small>Chưa xác nhận được trạng thái hiện tại.</small>}
      </div></div>
    <AlarmNotice snapshot={snapshot} />
    {!snapshot || !rows.length ? <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={snapshot?.startAddress == null
      ? "Chưa cấu hình giám sát" : snapshot?.quality === "fresh" ? "Không có cảnh báo đang hoạt động" : "Chưa xác nhận được trạng thái máy"} />
      : rows.map(row => <article className="alarm-quick-item" key={row.address}>
        <strong>{row.name}</strong>
        <div className="alarm-quick-heading"><span>Coil {row.address}</span><AlarmState row={row} snapshot={snapshot} /></div>
        <small className="alarm-quick-time">Thời điểm phát hiện: <time>{fmtDateTime(row.firstObservedAt)}</time></small>
      </article>)}
    <div className="alarm-help"><Tag>{snapshot ? alarmQualityLabel[snapshot.quality] : "Chưa có dữ liệu"}</Tag>
      <p>Cập nhật gần nhất: {fmtDateTime(snapshot?.sampledAt)}</p>
      {!fresh && <p>Số lượng và danh sách là dữ liệu cuối đã biết; không xác nhận máy an toàn.</p>}</div>
  </Drawer>;
}
