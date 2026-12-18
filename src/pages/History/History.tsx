import { useState } from "react";
import { Alert, Button, Card, DatePicker, Empty, Select, Table } from "antd";
import type { ColumnsType } from "antd/es/table";
import type { Dayjs } from "dayjs";
import { useLive } from "../../app/LiveProvider";
import PageHeader from "../../components/PageHeader";
import StickTable from "../../components/StickTable";
import { useOpenStick } from "../../lib/useOpenStick";
import { db, type SkuSummary, type StickFilter } from "../../lib/db";
import { fmtDateTime, fmtInt, fmtRate } from "../../lib/format";
import { useDebouncedValue } from "../../lib/useDebouncedValue";
import { useQuery } from "../../lib/useQuery";
import { skuFilterOptions } from "../../lib/recipe";
import "./History.css";

const PAGE_SIZE = 10;

interface Draft {
  from?: Dayjs | null;
  to?: Dayjs | null;
  productCode?: string;
  result?: number;
}

/** Whole days in local time: `from` at 00:00, `to` exclusive at 00:00 of the next day. */
function toFilter(d: Draft): StickFilter {
  return {
    from: d.from ? d.from.startOf("day").toISOString() : undefined,
    to: d.to ? d.to.add(1, "day").startOf("day").toISOString() : undefined,
    productCode: d.productCode,
    result: d.result,
  };
}

const skuColumns: ColumnsType<SkuSummary> = [
  { title: "SKU", dataIndex: "productCode", render: (v) => v || "Chưa gán SKU", align: "left" },
  { title: "Gậy đầu tiên", dataIndex: "firstAt", render: fmtDateTime },
  { title: "Gậy gần nhất", dataIndex: "lastAt", render: fmtDateTime },
  { title: "Tổng số gậy", dataIndex: "total", render: fmtInt },
  { title: "OK", dataIndex: "ok", render: fmtInt, className: "history-ok" },
  { title: "NG", dataIndex: "ng", render: fmtInt, className: "history-ng" },
  { title: "NG TIP", dataIndex: "buttNg", render: fmtInt },
  { title: "NG BUTT", dataIndex: "tipNg", render: fmtInt },
  { title: "Tỷ lệ OK", render: (_, r) => fmtRate(r.ok, r.total) },
];

export default function History() {
  const { dbStatus } = useLive();
  const connected = dbStatus.connected;
  const [draft, setDraft] = useState<Draft>({});
  const [filter, setFilter] = useState<StickFilter>({});
  const [selectedSku, setSelected] = useState<string>();
  const [page, setPage] = useState(1);
  const [skuPage, setSkuPage] = useState(1);
  const [skuSearch, setSkuSearch] = useState("");
  const debouncedSkuSearch = useDebouncedValue(skuSearch, 300);
  const openStick = useOpenStick();
  const [filterError, setFilterError] = useState("");

  const skuOptions = useQuery(connected, () => db.skus({}), [], false);
  const stats = useQuery(connected, () => db.stats(filter), [filter], false);
  const hasFilter = Object.values(filter).some((value) => value !== undefined);
  const filteredSkus = useQuery(connected && hasFilter, () => db.skus(filter), [filter], false);
  // The unfiltered summary already supplies the SKU table and dropdown.
  const skus = hasFilter ? filteredSkus : skuOptions;
  const skuList = skus.data;
  const selected = skuList?.some((s) => s.productCode === selectedSku)
    ? selectedSku : skuList?.[0]?.productCode;

  const sticks = useQuery(
    connected && selected !== undefined,
    () => db.list({ ...filter, productCode: selected }, page, PAGE_SIZE),
    [filter, selected, page],
    false,
  );

  const updateDraft = (patch: Partial<Draft>) => {
    const next = { ...draft, ...patch };
    setDraft(next);
    const complete = (!next.from && !next.to) || (!!next.from && !!next.to);
    const valid = complete && !(next.from && next.to && next.from.isAfter(next.to, "day"));
    setFilterError(valid ? "" : "Vui lòng chọn đủ ngày và bảo đảm ngày bắt đầu không sau ngày kết thúc.");
    // Other controls still apply immediately while the date range is incomplete.
    const nextFilter = {
      ...filter,
      productCode: next.productCode,
      result: next.result,
      ...(valid ? toFilter(next) : {}),
    };
    if (JSON.stringify(nextFilter) === JSON.stringify(filter)) return;
    setSelected(undefined);
    setPage(1);
    setSkuPage(1);
    setFilter(nextFilter);
  };
  const reset = () => {
    setDraft({});
    setSkuSearch("");
    setSelected(undefined);
    setFilterError("");
    setPage(1);
    setSkuPage(1);
    setFilter((current) => Object.values(current).some((value) => value !== undefined) ? {} : current);
  };

  const s = stats.data;
  const cards: [string, string, string][] = [
    ["Tổng số gậy", fmtInt(s?.total), "blue"],
    ["OK", fmtInt(s?.ok), "green"],
    ["NG", fmtInt(s?.ng), "red"],
    ["Tỷ lệ OK", s ? fmtRate(s.ok, s.total) : "—", "green"],
    ["NG TIP", fmtInt(s?.buttNg), "red"],
    ["NG BUTT", fmtInt(s?.tipNg), "red"],
  ];
  const total = sticks.data?.total ?? 0;
  const shownFrom = total ? (page - 1) * PAGE_SIZE + 1 : 0;
  const shownTo = Math.min(page * PAGE_SIZE, total);
  const error = stats.error || skus.error || sticks.error || skuOptions.error;

  return (
    <div className="history-page">
      <PageHeader pageKey="/history" />

      <Card className="section-card history-filters">
        <form className="history-filter-row" onSubmit={(e) => e.preventDefault()}>
          <label className="filter-field">
            <span>Từ ngày</span>
            <DatePicker value={draft.from} format="DD/MM/YYYY" placeholder="Chọn ngày" onChange={(v) => updateDraft({ from: v })} />
          </label>
          <label className="filter-field">
            <span>Đến ngày</span>
            <DatePicker value={draft.to} format="DD/MM/YYYY" placeholder="Chọn ngày" onChange={(v) => updateDraft({ to: v })} />
          </label>
          <label className="filter-field">
            <span>SKU</span>
            <Select
              showSearch
              onSearch={setSkuSearch}
              onOpenChange={() => setSkuSearch("")}
              filterOption={(_, option) => String(option?.label ?? "").toLocaleLowerCase("vi").includes(debouncedSkuSearch.toLocaleLowerCase("vi"))}
              allowClear
              placeholder="Tất cả SKU"
              value={draft.productCode}
              loading={skuOptions.loading}
              options={skuFilterOptions((skuOptions.data ?? []).map(row => row.productCode))}
              onChange={(v) => updateDraft({ productCode: v })}
            />
          </label>
          <label className="filter-field">
            <span>Kết quả chung</span>
            <Select
              allowClear
              placeholder="Tất cả"
              value={draft.result}
              options={[
                { value: 1, label: "OK" },
                { value: 2, label: "NG" },
                { value: 0, label: "Chưa đo" },
              ]}
              onChange={(v) => updateDraft({ result: v })}
            />
          </label>
          <div className="history-filter-actions">
            <Button onClick={reset}>Đặt lại</Button>
          </div>
        </form>
        {filterError && <Alert type="warning" showIcon title={filterError} />}
      </Card>

      {error && <Alert type="error" showIcon title="Không tải được dữ liệu lịch sử" description={error} />}

      <section className="history-stats" aria-label="Thống kê theo bộ lọc">
        {cards.map(([label, value, tone]) => (
          <Card key={label} className={`section-card history-stat history-stat-${tone}`}>
            <span>{label}</span>
            <strong>{value}</strong>
          </Card>
        ))}
      </section>

      <Card
        className="section-card"
        title="Sản lượng và kết quả theo SKU"
        extra={<span className="history-note">Hiển thị {skus.data?.length ?? 0} SKU · Chọn một dòng để xem gậy</span>}
      >
        <Table<SkuSummary>
          className="history-table history-sku-table"
          size="small"
          rowKey="productCode"
          loading={skus.loading}
          dataSource={skus.data}
          columns={skuColumns}
          pagination={{ current: skuPage, onChange: setSkuPage, pageSize: 10, showSizeChanger: false, hideOnSinglePage: true }}
          scroll={{ x: 900 }}
          rowClassName={(r) => (r.productCode === selected ? "history-sku-selected" : "")}
          onRow={(r) => ({
            tabIndex: 0,
            onKeyDown: (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); setSelected(r.productCode); setPage(1); } },
            onClick: () => {
              setSelected(r.productCode);
              setPage(1);
            },
          })}
          locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="Không tìm thấy gậy phù hợp với bộ lọc." /> }}
        />
      </Card>

      <Card
        className="section-card"
        title={selected !== undefined ? `Chi tiết gậy · ${selected || "Chưa gán SKU"}` : "Chi tiết gậy"}
        extra={<span className="history-note">Hiển thị {shownFrom}–{shownTo} / {fmtInt(total)} gậy</span>}
      >
        <StickTable
          spacious
          rows={selected !== undefined ? sticks.data?.items : []}
          total={total} page={page} onPage={setPage} onOpen={(id) => openStick({ id })}
          loading={sticks.loading}
          emptyText={selected === undefined ? "Chọn một SKU để xem chi tiết gậy" : "Không có gậy phù hợp"}
        />
      </Card>

    </div>
  );
}
