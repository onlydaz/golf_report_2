import { Alert, Empty, Table, Tag } from "antd";
import type { ColumnsType } from "antd/es/table";
import { alarmFresh, alarmQualityLabel, type AlarmRow, type AlarmSnapshot } from "../lib/alarm";
import { fmtDateTime } from "../lib/format";

export const ALARM_PAGE_SIZE = 20;

export function AlarmNotice({ snapshot }: { snapshot: AlarmSnapshot | null }) {
  if (!snapshot || ["fresh", "unconfigured", "disabled"].includes(snapshot.quality)) return null;
  // Initial waiting is shown in the status card; collection pauses have an explanatory reason.
  if (snapshot.quality === "waiting" && !snapshot.reason) return null;
  return <Alert className="alarm-notice" showIcon type={snapshot.quality === "disconnected" || snapshot.quality === "error" ? "error" : "warning"}
    title={alarmQualityLabel[snapshot.quality]} description={snapshot.reason ?? "Hiển thị dữ liệu cuối đã biết; chưa xác nhận được trạng thái hiện tại."} />;
}

export function AlarmState({ row, snapshot }: { row: AlarmRow; snapshot: AlarmSnapshot }) {
  if (row.active === null) return <Tag>Chưa có dữ liệu</Tag>;
  if (!alarmFresh(snapshot)) return <Tag className={row.active ? "alarm-active-tag" : ""} color={row.active ? "red" : "gold"}>
    {row.active ? "Cảnh báo cuối đã biết" : "Tín hiệu cuối: False"}</Tag>;
  return row.active ? <Tag color="red" className="alarm-active-tag">Đang cảnh báo</Tag> : <Tag color="green">Bình thường</Tag>;
}

export default function AlarmTable({ snapshot, rows, page, onPageChange }: {
  snapshot: AlarmSnapshot | null; rows: AlarmRow[]; page: number; onPageChange: (page: number) => void;
}) {
  const columns: ColumnsType<AlarmRow> = [
    { title: "STT", key: "position", width: "7%", align: "center", render: (_, __, index) => (page - 1) * ALARM_PAGE_SIZE + index + 1 },
    { title: "Địa chỉ", dataIndex: "address", width: "13%", align: "left", render: value => `Coil ${value}` },
    { title: "Tên cảnh báo", dataIndex: "name", width: "28%", align: "left", render: (name, row) => <span className={`alarm-name${row.active ? " alarm-name-active" : ""}`}>{name}</span> },
    { title: "Tín hiệu", dataIndex: "value", width: "10%", align: "center", render: (value: boolean | null) =>
      <span className={value === true ? "alarm-value-active" : ""}>{value === null ? "—" : value ? "True" : "False"}</span> },
    { title: "Trạng thái", width: "20%", align: "left", render: (_, row) => snapshot && <AlarmState row={row} snapshot={snapshot} /> },
    { title: "Thời điểm phát hiện", dataIndex: "firstObservedAt", width: "22%", align: "left", render: value => <time className="alarm-detected-time">{fmtDateTime(value)}</time> },
  ];
  return <Table<AlarmRow> className="alarm-table" size="small" tableLayout="fixed" rowKey="address" columns={columns} dataSource={rows}
    rowClassName={row => row.active ? "alarm-row-active" : ""}
    scroll={{ x: 920 }} pagination={{ current: page, pageSize: ALARM_PAGE_SIZE, showSizeChanger: false,
      onChange: onPageChange, showTotal: total => `${total} tín hiệu` }}
    locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={snapshot?.startAddress == null
      ? "Chưa cấu hình tín hiệu cảnh báo" : "Không có tín hiệu theo bộ lọc"} /> }} />;
}
