import { useEffect, useMemo, useRef, useState } from "react";
import { Alert, Button, Card, Empty, Modal, Select, Spin, Table, Tag, message } from "antd";
import { SwapOutlined } from "@ant-design/icons";
import type { ColumnsType } from "antd/es/table";
import { useNavigate } from "react-router";
import { useAuth } from "../../app/AuthProvider";
import { useControl, useLive, useLiveRecipe, useProduction, type SaveState } from "../../app/LiveProvider";
import BendChart from "../../components/BendChart";
import PageHeader from "../../components/PageHeader";
import PointTable from "../../components/PointTable";
import { ResultTag, ResultTiles } from "../../components/Result";
import { useOpenStick } from "../../lib/useOpenStick";
import { useQuery } from "../../lib/useQuery";
import { db, errorText, type StickPage, type StickRow, type StickStats } from "../../lib/db";
import { productionApi, productionStatus, type ProductionSelection } from "../../lib/production";
import { customerOptions } from "../../lib/recipe";
import { type StickRecord } from "../../lib/plc";
import { PLC_LOAD_SOURCE, fmtInt, fmtKg, fmtNum, fmtRate, fmtTime } from "../../lib/format";
import "./Monitor.css";

const RECENT_PAGE_SIZE = 6;
const CHART_SIZE = 30;
/** No control-area read for this long means polling has stalled. */
const STALE_MS = 3000;

function count(v: number | undefined, loading: boolean) {
  return v === undefined && loading ? <Spin size="small" /> : fmtInt(v ?? 0);
}

export function ProductionSkuCard() {
  const { role } = useAuth();
  const canOperate = role !== "OPERATOR";
  const { snapshot } = useProduction();
  const { applying, setApplying } = useLiveRecipe();
  const { dbStatus, plcStatus, catalog } = useLive();
  const [open, setOpen] = useState(false);
  useEffect(() => { if (!canOperate) setOpen(false); }, [canOperate]);
  const [customer, setCustomer] = useState<ProductionSelection["customer"]>();
  const [sku, setSku] = useState<string>();
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState("");
  const inFlight = useRef(false);
  const [messages, messageHolder] = message.useMessage();
  const list = catalog.data ?? [];
  const selected = list.find(row => row.customer === customer && row.sku === sku);
  const showSelection = () => {
    setCustomer(snapshot?.selection?.customer ?? list[0]?.customer);
    setSku(snapshot?.selection?.sku);
    setError(""); setOpen(true);
  };
  const confirm = async () => {
    if (!canOperate || !selected || applying || inFlight.current) return;
    inFlight.current = true; setConfirming(true); setApplying(true); setError("");
    try {
      await productionApi.confirm({ customer: selected.customer, sku: selected.sku });
      setOpen(false); messages.success("Đã xác nhận SKU sản xuất.");
    } catch (e) { setError(errorText(e)); }
    finally { inFlight.current = false; setConfirming(false); setApplying(false); }
  };
  return <>
    {messageHolder}
    <Card className="section-card">
      <div className="kicker" title={productionStatus(snapshot, plcStatus?.state === "connected").label}>
        SKU đang chạy
      </div>
      <strong className="monitor-sku">{snapshot?.selection?.sku ?? "0"}</strong>
      <div className="monitor-sku-actions">
        <small>Khách hàng: {snapshot?.selection?.customer ?? "—"}</small>
        {canOperate && <Button size="small" icon={<SwapOutlined />} disabled={applying} onClick={showSelection}>Đổi SKU</Button>}
      </div>
    </Card>
    <Modal centered open={open} title="Lựa chọn mã hàng" okText="Xác nhận SKU" cancelText="Hủy"
      confirmLoading={confirming} closable={!confirming} maskClosable={!confirming} keyboard={!confirming}
      cancelButtonProps={{ disabled: confirming }}
      okButtonProps={{ disabled: confirming || applying || !selected || catalog.loading || !dbStatus.connected }}
      onCancel={() => { if (!inFlight.current) setOpen(false); }} onOk={() => { void confirm(); }}>
      <div className="monitor-sku-selection">
        <label className="filter-field"><span>Khách hàng</span>
          <Select aria-label="Khách hàng sản xuất" value={customer} disabled={confirming}
            options={customerOptions(list)}
            onChange={value => { setCustomer(value); setSku(undefined); setError(""); }} />
        </label>
        <label className="filter-field"><span>Mã hàng (SKU)</span>
          <Select aria-label="SKU sản xuất" value={sku} placeholder="Chọn mã hàng" loading={catalog.loading}
            disabled={confirming || !dbStatus.connected} showSearch
            options={list.filter(row => row.customer === customer).map(row => ({ value: row.sku, label: row.sku }))}
            onChange={value => { setSku(value); setError(""); }} />
        </label>
        {(error || catalog.error) && <Alert type="error" showIcon title={error || catalog.error} />}
      </div>
    </Modal>
  </>;
}

function SummaryCards({ stats, loading, startedAt }: { stats?: StickStats; loading: boolean; startedAt?: string }) {
  const total = stats?.total ?? 0;
  return (
    <>
      <Card className="section-card monitor-count monitor-count-ok">
        <div className="kicker">OK</div>
        <strong>{count(stats?.ok, loading)}</strong>
        <small>{fmtRate(stats?.ok ?? 0, total)} tổng số gậy</small>
      </Card>
      <Card className="section-card monitor-count monitor-count-ng">
        <div className="kicker">NG</div>
        <strong>{count(stats?.ng, loading)}</strong>
        <small>{fmtRate(stats?.ng ?? 0, total)} tổng số gậy</small>
      </Card>
      <Card className="section-card monitor-count">
        <div className="kicker">Tổng số gậy</div>
        <strong>{count(stats?.total, loading)}</strong>
        <small>Từ {startedAt ? fmtTime(startedAt).slice(0, 5) : "—"}</small>
      </Card>
      <Card className="section-card">
        <div className="kicker">Theo trạm</div>
        <div className="monitor-stations">
          {(
            [
              ["BUTT", stats?.buttOk, stats?.buttNg],
              ["TIP", stats?.tipOk, stats?.tipNg],
            ] as const
          ).map(([name, ok, ng]) => (
            <div key={name}>
              <b>{name}</b>
              <div className="monitor-station-counts">
                <span>OK<strong>{count(ok, loading)}</strong></span>
                <span>NG<strong>{count(ng, loading)}</strong></span>
              </div>
            </div>
          ))}
        </div>
      </Card>
    </>
  );
}

function PlcStateCard() {
  const { plcStatus } = useLive();
  const { lastPoll, pollError } = useControl();
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  const stale = !lastPoll || now - lastPoll.getTime() > STALE_MS;
  const [label, tone] =
    plcStatus?.state === "disconnected"
      ? ["Mất kết nối PLC", "error"]
      : plcStatus?.state !== "connected"
        ? ["Đang kết nối PLC…", "muted"]
        : pollError
          ? ["Lỗi đọc PLC", "error"]
          : stale
            ? ["Chưa đọc được PLC", "muted"]
            : ["Đang thu dữ liệu", "running"];
  return (
    <Card className="section-card">
      <div className="kicker">Trạng thái máy</div>
      <strong className={`monitor-machine monitor-machine-${tone}`}>{label}</strong>
    </Card>
  );
}

function SaveTag({ save }: { save: SaveState }) {
  if (save.state === "saved") return null;
  if (save.state === "error") return <Tag color="red" title={save.message}>Lưu thất bại</Tag>;
  return <Tag color="orange">Đang lưu…</Tag>;
}

/** Last stick: the live record of this run, else the newest saved one. */
function CurrentStick({
  current,
  loading,
  onOpen,
}: {
  current?: { record: StickRecord; receivedAt: Date | string; save: SaveState };
  loading: boolean;
  onOpen: () => void;
}) {
  const r = current?.record;
  return (
    <Card className="section-card monitor-current">
      <div className="monitor-current-heading">
        <h2>Gậy vừa kiểm tra · {r ? `#${r.stickNo}` : "Chưa có kết quả đo trong phiên hiện tại"}</h2>
        {r && (
          <span title={PLC_LOAD_SOURCE}>
            {fmtTime(current.receivedAt)} · Lực đè cài đặt BUTT {fmtKg(r.butt.load)} kg / TIP{" "}
            {fmtKg(r.tip.load)} kg
          </span>
        )}
      </div>
      <ResultTiles butt={r?.butt.result} tip={r?.tip.result} overall={r?.overallResult} />
      {current && current.save.state !== "saved" && (
        <div className="monitor-save">
          Lưu CSDL <SaveTag save={current.save} />
          {current.save.state === "error" && <span className="monitor-save-error">{current.save.message}</span>}
        </div>
      )}
      <PointTable record={r} loading={loading && !r} />
      {r && (
        <Button className="monitor-open" onClick={onOpen}>
          Xem các lần đo từng điểm
        </Button>
      )}
    </Card>
  );
}

function RecentTable({
  page,
  data,
  loading,
  onPage,
  onRefresh,
  onOpen,
}: {
  page: number;
  data?: StickPage;
  loading: boolean;
  onPage: (p: number) => void;
  onRefresh: () => void;
  onOpen: (id: number) => void;
}) {
  const navigate = useNavigate();
  const columns = useMemo<ColumnsType<StickRow>>(
    () => [
      { title: "Thời gian", dataIndex: "receivedAt", render: fmtTime, width: 120 },
      { title: "Số gậy", dataIndex: "stickNo", render: (v) => `#${v}`, width: 90 },
      { title: "SKU", dataIndex: "productCode", render: (v) => v || "—", width: 150 },
      { title: "BUTT P1 / P2 / P3 / P4 (mm)", render: (_, r) => r.buttBends.map((v) => fmtNum(v)).join(" / "), width: 280 },
      { title: "TIP (mm)", render: (_, r) => fmtNum(r.tipBends[0]), width: 100 },
      { title: "BUTT", dataIndex: "buttResult", render: (v) => <ResultTag value={v} />, width: 100 },
      { title: "TIP", dataIndex: "tipResult", render: (v) => <ResultTag value={v} />, width: 100 },
      { title: "Overall", dataIndex: "overallResult", render: (v) => <ResultTag value={v} />, width: 100 },
    ],
    [],
  );
  return (
    <Card
      className="section-card"
      title="Các gậy gần nhất"
      extra={
        <>
          <Button type="text" size="small" loading={loading} onClick={onRefresh}>Làm mới</Button>
          <Button type="link" size="small" onClick={() => navigate("/history")}>Xem toàn bộ lịch sử →</Button>
        </>
      }
    >
      <Table<StickRow>
        className="monitor-recent"
        size="small"
        rowKey="id"
        loading={loading}
        dataSource={data?.items}
        columns={columns}
        scroll={{ x: 1040 }}
        pagination={{ current: page, pageSize: RECENT_PAGE_SIZE, total: data?.total ?? 0, onChange: onPage, hideOnSinglePage: true, showSizeChanger: false }}
        onRow={(r) => ({ onClick: () => onOpen(r.id) })}
        locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="Chưa có gậy nào được lưu" /> }}
      />
    </Card>
  );
}

export default function Monitor() {
  const { dbStatus, info, last, savedTick } = useLive();
  const production = useProduction();
  const connected = dbStatus.connected;
  const [recentPage, setRecentPage] = useState(1);
  const [refresh, setRefresh] = useState(0);
  const openStick = useOpenStick();
  const selection = production.snapshot?.selection;
  const sku = selection?.sku;
  const sessionId = production.snapshot?.sessionId;
  const sessionStartedAt = production.snapshot?.sessionStartedAt;
  const liveCurrent = last && last.productionSession === sessionId && last.record.productCode === sku ? last : undefined;

  // Only fall back to a saved record from this SKU and production session.
  const savedCurrent = useQuery(connected && !!sku && !!sessionId && !liveCurrent, async () => {
    const page = await db.list({ productCode: sku!, productionSession: sessionId! }, 1, 1);
    const id = page.items[0]?.id;
    return id == null ? null : db.detail(id);
  }, [sku, sessionId, savedTick, refresh], false);

  const stats = useQuery(connected && !!sku && !!sessionId,
    () => db.stats({ productCode: sku!, productionSession: sessionId! }), [sku, sessionId, savedTick, refresh], false);
  const recent = useQuery(connected, () => db.list({}, recentPage, RECENT_PAGE_SIZE), [recentPage, savedTick, refresh]);
  const chart = useQuery(connected && !!sku, () => db.list({ productCode: sku! }, 1, CHART_SIZE), [sku, sessionId, savedTick, refresh], false);

  // Chart parameters follow the newest saved result of this SKU, across all sessions.
  const newestId = chart.data?.items[0]?.id;
  const newest = useQuery(connected && !!sku && newestId != null, () => db.detail(newestId!), [sku, sessionId, newestId], false);
  const current = liveCurrent ?? (savedCurrent.data ? {
    record: savedCurrent.data.record,
    receivedAt: savedCurrent.data.receivedAt,
    plcProductCode: savedCurrent.data.plcProductCode,
    save: { state: "saved" as const, id: savedCurrent.data.id },
  } : undefined);
  const latestChartRecord = newest.data && newest.data.record.productCode === sku ? newest.data.record : undefined;

  const error = stats.error || recent.error || chart.error || newest.error || savedCurrent.error;

  return (
    <div className="monitor-page">
      <PageHeader title="1 · Giám sát" />
      {error && <Alert type="error" showIcon title={error} />}

      <section className="monitor-top" aria-label="Tổng quan">
        <ProductionSkuCard />
        <PlcStateCard />
        <SummaryCards stats={stats.data} loading={stats.loading} startedAt={sessionStartedAt} />
      </section>

      <section className="monitor-mid">
        <CurrentStick
          current={current}
          loading={savedCurrent.loading}
          onOpen={() =>
            current &&
            openStick(
              current.save.state === "saved"
                ? { id: current.save.id }
                : { record: current.record, receivedAt: current.receivedAt, plcProductCode: current.plcProductCode },
            )
          }
        />
        <BendChart rows={chart.data?.items ?? []} loading={chart.loading} latestRecord={latestChartRecord} settings={info?.measurement} />
      </section>

      <RecentTable
        page={recentPage}
        data={recent.data}
        loading={recent.loading}
        onPage={setRecentPage}
        onRefresh={() => setRefresh((n) => n + 1)}
        onOpen={(id) => openStick({ id })}
      />

    </div>
  );
}
