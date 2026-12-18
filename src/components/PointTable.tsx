import { Empty, Table } from "antd";
import type { StickRecord } from "../lib/plc";
import { fmtMeasurement } from "../lib/format";
import { ResultTag } from "./Result";
import { decidingAttempt, ngTypeLabel, pointLabel, stationPoints, stationOf, type StationKey } from "./stick";

export default function PointTable({ record, loading }: { record?: StickRecord; loading?: boolean }) {
  const rows = record ? (["BUTT", "TIP"] as StationKey[]).flatMap(key =>
    stationPoints(stationOf(record, key), key).map((p, i) => ({ ...p, key: `${key}-${i}`, label: pointLabel(key, i + 1), decision: decidingAttempt(p) }))) : [];
  return <Table className="point-table" size="small" rowKey="key" pagination={false} tableLayout="fixed"
    loading={loading} dataSource={rows} columns={[
      { title: "Trạm / Điểm", dataIndex: "label", width: "18%" },
      { title: "Vị trí (mm)", dataIndex: "position", width: "12%", align: "center", render: v => fmtMeasurement(v) },
      { title: "Lực đo thực tế (g)", width: "15%", align: "center", render: (_, p) => p.decision ? fmtMeasurement(p.decision.pushDist, true) : "Chưa đo" },
      { title: "Độ cong (mm)", width: "15%", align: "center", render: (_, p) => p.decision ? fmtMeasurement(p.decision.bend) : "Chưa đo" },
      { title: "Số lần đo", dataIndex: "attemptCount", width: "12%", align: "center" },
      { title: "Loại lỗi", dataIndex: "ngType", width: "16%", align: "center", render: ngTypeLabel },
      { title: "Kết quả", dataIndex: "result", width: "12%", align: "center", render: v => <ResultTag value={v} /> },
    ]} locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="Chưa có dữ liệu điểm đo" /> }} />;
}
