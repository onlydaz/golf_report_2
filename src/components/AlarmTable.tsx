import { Alert, Empty, Table, Tag } from "antd";
import type { ColumnsType } from "antd/es/table";
import { alarmQualityLabel, alarmRowFresh, alarmStationName, type AlarmRow, type AlarmSnapshot } from "../lib/alarm";
import { fmtDateTime } from "../lib/format";

export const ALARM_PAGE_SIZE = 20;

export function AlarmNotice({ snapshot }: { snapshot: AlarmSnapshot | null }) {
  if (!snapshot || snapshot.quality === "fresh") return null;
  const description = snapshot.quality === "disconnected"
    ? "Kiểm tra kết nối PLC. Các trạng thái đang hiển thị là lần cập nhật gần nhất."
    : snapshot.quality === "paused"
      ? "Việc cập nhật đang tạm dừng. Các trạng thái đang hiển thị là lần cập nhật gần nhất."
      : snapshot.quality === "error"
        ? "Không cập nhật được trạng thái cảnh báo. Kiểm tra PLC và Nhật ký hệ thống."
        : "Chưa nhận được dữ liệu mới. Các trạng thái đang hiển thị là lần cập nhật gần nhất.";
  return <Alert className="alarm-notice" showIcon
    type={snapshot.quality === "disconnected" || snapshot.quality === "error" ? "error" : "warning"}
    title={alarmQualityLabel[snapshot.quality]}
    description={description} />;
}

function AlarmState({ row, snapshot }: { row: AlarmRow; snapshot: AlarmSnapshot }) {
  if (row.active === null) return <Tag>Chưa có dữ liệu</Tag>;
  const fresh = alarmRowFresh(snapshot, row);
  return <span className="alarm-state">
    <Tag color={row.active ? "red" : fresh ? "green" : "gold"} className={row.active ? "alarm-active-tag" : ""}>
      {row.active ? "Đang cảnh báo" : "Bình thường"}
    </Tag>
    {!fresh && <small>Chưa cập nhật · giữ trạng thái gần nhất</small>}
  </span>;
}

export default function AlarmTable({ snapshot, rows, page, onPageChange }: {
  snapshot: AlarmSnapshot | null; rows: AlarmRow[]; page: number; onPageChange: (page: number) => void;
}) {
  const columns: ColumnsType<AlarmRow> = [
    { title: "Tên cảnh báo", dataIndex: "name", width: 330, render: (name, row) =>
      <span className={row.active ? "alarm-name alarm-name-active" : "alarm-name"}>{name}</span> },
    { title: "Trạm", dataIndex: "station", width: 150, render: alarmStationName },
    { title: "Địa chỉ M", dataIndex: "address", width: 110, render: value => `M${value}` },
    { title: "Thời điểm phát hiện", dataIndex: "firstObservedAt", width: 190, render: value =>
      <time className="alarm-detected-time">{fmtDateTime(value)}</time> },
    { title: "Trạng thái", width: 210, render: (_, row) => snapshot && <AlarmState row={row} snapshot={snapshot} /> },
  ];
  return <Table<AlarmRow> className="alarm-table" size="small" rowKey="address" columns={columns} dataSource={rows}
    rowClassName={row => row.active ? "alarm-row-active" : ""}
    scroll={{ x: 990 }} pagination={{ current: page, pageSize: ALARM_PAGE_SIZE, showSizeChanger: false,
      onChange: onPageChange, showTotal: total => `${total} cảnh báo` }}
    locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={snapshot?.quality === "fresh"
      ? "Không có cảnh báo phù hợp với bộ lọc." : "Không tìm thấy mục phù hợp; chưa xác nhận đầy đủ trạng thái máy."} /> }} />;
}
