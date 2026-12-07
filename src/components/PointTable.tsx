import { Empty, Table, Tag } from "antd";
import type { ColumnsType } from "antd/es/table";
import type { StickRecord } from "../lib/plc";
import { PLC_LOAD_SOURCE_G, fmtGrams, fmtNum } from "../lib/format";
import { ResultTag } from "./Result";
import { decidingAttempt, stationPoints, stationOf, type StationKey } from "./stick";

interface Row {
  key: string;
  label: string;
  position?: number | null;
  loadG?: number;
  pushDist?: number;
  bend?: number;
  attempts?: number;
  result: number;
  skipped?: boolean;
}

const columns: ColumnsType<Row> = [
  { title: "Trạm / Điểm", dataIndex: "label" },
  { title: <>Vị trí<br />(mm)</>, dataIndex: "position", width: "13%", align: "center", render: (v) => fmtNum(v) },
  { title: <span title={PLC_LOAD_SOURCE_G}>Lực đo cài<br />đặt (g)</span>, dataIndex: "loadG", width: "13%", align: "center", render: (v) => fmtGrams(v) },
  { title: <>Lực đo thực<br />tế (g)</>, dataIndex: "pushDist", width: "19%", align: "center", render: (v) => fmtGrams(v) },
  { title: <>Độ cong<br />(mm)</>, dataIndex: "bend", width: "14%", align: "center", render: (v) => fmtNum(v) },
  { title: <>Số<br />lần đo</>, dataIndex: "attempts", render: (v) => v ?? "—", align: "center", width: 54 },
  { title: "Kết quả", dataIndex: "result", width: "13%", align: "center", render: (v, r) => r.skipped ? <Tag color="default">Bỏ qua</Tag> : <ResultTag value={v} /> },
];

/** Fixed 4 BUTT + 1 TIP rows, including skipped slots without measurements. */
export default function PointTable({ record, loading }: { record?: StickRecord; loading?: boolean }) {
  const rows: Row[] = record
    ? (["BUTT", "TIP"] as StationKey[]).flatMap((key) => {
        const s = stationOf(record, key);
        return stationPoints(s, key).map((p, i) => {
          const a = decidingAttempt(p);
          return {
            key: `${key}-${i}`,
            label: `${key} · P${i + 1}`,
            position: p.skipped ? undefined : p.position,
            loadG: p.skipped || !p.result ? undefined : s.load,
            pushDist: a?.pushDist,
            bend: a?.bend,
            attempts: p.skipped ? undefined : p.attemptCount,
            result: p.result,
            skipped: p.skipped,
          };
        });
      })
    : [];
  return (
    <Table<Row>
      className="point-table"
      size="small"
      rowKey="key"
      pagination={false}
      tableLayout="fixed"
      loading={loading}
      dataSource={rows}
      columns={columns}
      locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="Chưa có dữ liệu điểm đo" /> }}
    />
  );
}
