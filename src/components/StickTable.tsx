import { Button, Empty, Table } from "antd";
import { EyeOutlined } from "@ant-design/icons";
import type { ColumnsType } from "antd/es/table";
import type { StickRow } from "../lib/db";
import { PLC_LOAD_SOURCE, fmtDateTime, fmtGrams, fmtMeasurement } from "../lib/format";
import { pointLabel } from "./stick";
import { ResultTag } from "./Result";

/** Saved History results; BUTT has four slots and TIP has one. */
export default function StickTable({ rows, total, page, onPage, onOpen, loading, emptyText, spacious = false }: {
  rows?: StickRow[]; total: number; page: number; onPage: (page: number) => void;
  onOpen: (id: number) => void; loading: boolean; emptyText: string; spacious?: boolean;
}) {
  const columnWidth = (width: number) => width + (spacious ? 24 : 0);
  const columns: ColumnsType<StickRow> = [
    { title: "Thời gian đo", dataIndex: "receivedAt", render: fmtDateTime, width: columnWidth(170) },
    { title: "Số gậy", dataIndex: "stickNo", render: (v) => `#${v}`, width: columnWidth(80) },
    { title: "TIP", children: [
      ...[0, 1, 2, 3].map((i) => ({ title: `${pointLabel("BUTT", i + 1)} (mm)`, key: `b${i}`, width: columnWidth(80), render: (_: unknown, r: StickRow) => fmtMeasurement(r.buttBends[i]) })),
      { title: <span title={PLC_LOAD_SOURCE}>Lực đè cài đặt (g)</span>, dataIndex: "buttLoadG", render: fmtGrams, width: columnWidth(100) },
      { title: "Kết quả", dataIndex: "buttResult", render: (v) => <ResultTag value={v} />, width: columnWidth(80) },
    ] },
    { title: "BUTT", children: [
      { title: "BUTT (mm)", key: "t0", render: (_, r) => fmtMeasurement(r.tipBends[0]), width: columnWidth(80) },
      { title: <span title={PLC_LOAD_SOURCE}>Lực đè cài đặt (g)</span>, dataIndex: "tipLoadG", render: fmtGrams, width: columnWidth(100) },
      { title: "Kết quả", dataIndex: "tipResult", render: (v) => <ResultTag value={v} />, width: columnWidth(80) },
    ] },
    { title: "Kết quả chung", dataIndex: "overallResult", render: (v) => <ResultTag value={v} />, width: columnWidth(110) },
    { title: "", key: "open", width: columnWidth(130), render: (_, r) => <Button type="link" icon={<EyeOutlined />} onClick={() => onOpen(r.id)}>Xem chi tiết</Button> },
  ];
  return <Table<StickRow>
    className="saved-stick-table" size="small" rowKey="id" loading={loading}
    dataSource={rows} columns={columns} scroll={{ x: 1230 + (spacious ? 13 * 24 : 0) }}
    pagination={{ current: page, pageSize: 10, total, onChange: onPage, showSizeChanger: false, hideOnSinglePage: true }}
    locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={emptyText} /> }}
  />;
}
