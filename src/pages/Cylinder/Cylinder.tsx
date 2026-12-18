import { useEffect, useRef, useState } from "react";
import { Alert, Button, Card, InputNumber, message, Modal, Space, Spin, Table } from "antd";
import { useBlocker } from "react-router";
import PageHeader from "../../components/PageHeader";
import { useLive, useLiveRecipe } from "../../app/LiveProvider";
import { useAuth } from "../../app/AuthProvider";
import { errorText } from "../../lib/db";
import { cylinderApi, type CylinderConfig, type CylinderParameters, type CylinderReport } from "../../lib/cylinder";
import "./Cylinder.css";

type Draft = Record<keyof CylinderParameters, (number | null)[]>;
const blank = (): Draft => ({ speed: Array(5).fill(null), acc: Array(5).fill(null), dec: Array(5).fill(null) });
const names = ["Cố định gậy trạm TIP", "Ép lực trạm TIP", "Tịnh tiến gậy trạm TIP", "Cố định gậy trạm BUTT", "Ép lực trạm BUTT"];
const fields = [{ key: "speed", title: "Tốc độ xylanh" }, { key: "acc", title: "Thời gian tăng tốc" }, { key: "dec", title: "Thời gian giảm tốc" }] as const;
const parametersOf = (c: CylinderConfig): Draft => ({ speed: [...c.speed], acc: [...c.acc], dec: [...c.dec] });

export default function Cylinder() {
  const { role } = useAuth();
  const { setApplying, setDraftDirty } = useLiveRecipe();
  const { dbStatus, plcStatus } = useLive();
  const [draft, setDraft] = useState<Draft>(blank);
  const [saved, setSaved] = useState<CylinderConfig>();
  const [report, setReport] = useState<CylinderReport>();
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [applyingNow, setApplyingNow] = useState(false);
  const [error, setError] = useState("");
  const inFlight = useRef(false);
  const loaded = useRef(false);
  const active = useRef(true);
  const suppressPreviousReport = useRef(false);
  const dirty = JSON.stringify(draft) !== JSON.stringify(saved ? parametersOf(saved) : blank());
  useEffect(() => { setDraftDirty(dirty); return () => setDraftDirty(false); }, [dirty, setDraftDirty]);
  const blocker = useBlocker(({ currentLocation, nextLocation }) => (dirty || busy) && currentLocation.pathname !== nextLocation.pathname);
  useEffect(() => {
    active.current = true;
    let off: (() => void) | undefined;
    let disposed = false;
    if (role !== "ADMIN" || !dbStatus.connected) { setLoading(false); return () => { active.current = false; disposed = true; }; }
    if (!loaded.current) setLoading(true);
    const refresh = async () => {
      try {
        const snapshot = await cylinderApi.get();
        if (disposed) return;
        if (!suppressPreviousReport.current) setReport(snapshot.transfer);
        if (!loaded.current) {
          setSaved(snapshot.config ?? undefined);
          setDraft(snapshot.config ? parametersOf(snapshot.config) : blank());
          loaded.current = true;
        }
        setError("");
      } catch (e) { if (!disposed) setError(errorText(e)); }
      finally { if (!disposed) setLoading(false); }
    };
    void (async () => {
      const stop = await cylinderApi.onChanged(() => void refresh());
      if (disposed) { stop(); return; }
      off = stop; await refresh();
    })().catch(e => { if (!disposed) { setError(errorText(e)); setLoading(false); } });
    return () => { disposed = true; active.current = false; off?.(); };
  }, [role, dbStatus.connected]);
  const run = async (action: () => Promise<void>) => {
    if (inFlight.current || role !== "ADMIN") return;
    inFlight.current = true; setBusy(true); setApplying(true); setError("");
    try { await action(); }
    catch (e) { if (active.current) setError(errorText(e)); }
    finally { inFlight.current = false; setApplying(false); if (active.current) setBusy(false); }
  };
  const reload = () => run(async () => {
    const snapshot = await cylinderApi.get();
    if (active.current) {
      setSaved(snapshot.config ?? undefined); setDraft(snapshot.config ? parametersOf(snapshot.config) : blank());
      if (!suppressPreviousReport.current) setReport(snapshot.transfer);
      loaded.current = true;
    }
  });
  const save = () => run(async () => {
    const values = fields.flatMap(f => draft[f.key]);
    if (values.some(v => v == null || !Number.isInteger(v) || v < -32768 || v > 32767)) {
      throw new Error("Nhập đủ 15 số nguyên từ -32768 đến 32767. Đây là giới hạn dữ liệu, không phải giới hạn vận hành xylanh.");
    }
    suppressPreviousReport.current = true;
    let config: CylinderConfig;
    try { config = await cylinderApi.save(draft as CylinderParameters); }
    catch (e) { suppressPreviousReport.current = false; throw e; }
    if (active.current) {
      setSaved(config); setDraft(parametersOf(config));
      setReport(undefined);
      message.success("Đã lưu thông số xylanh.");
    }
  });
  const apply = async () => {
    if (inFlight.current || role !== "ADMIN" || !saved || dirty || busy) return;
    setApplyingNow(true);
    suppressPreviousReport.current = true;
    setReport(undefined);
    try {
      await run(async () => {
        if (!saved || dirty) return;
        const result = await cylinderApi.apply(saved.updatedAt);
        if (active.current) {
          suppressPreviousReport.current = false;
          setReport(result);
          if (result.outcome === "success") message.success("Đã nạp thông số xylanh thành công.");
        }
      });
    } finally { setApplyingNow(false); }
  };
  return <div className="cylinder-page">
    <PageHeader title="Cấu hình xylanh điện" pageKey="/cylinder" />
    {error && <Alert type="error" showIcon title={error} />}
    {report && (report.outcome === "unknown" || report.outcome === "failed") &&
      <Alert showIcon type={report.outcome === "unknown" ? "warning" : "error"}
        title={report.outcome === "failed" ? report.message : "Chưa xác định được kết quả nạp. Có thể thông số đã được gửi một phần hoặc toàn bộ. Vui lòng kiểm tra PLC và nhật ký kỹ thuật trước khi nạp lại."}
        description="Chi tiết thao tác được lưu trong Nhật ký hệ thống." />}
    <Spin spinning={loading}><Card className="section-card" title="Thông số xylanh điện">
      <p className="cylinder-description">Thông số dùng chung cho tất cả mã hàng sản xuất.</p>
      <Table className="cylinder-config-table" size="small" rowKey="index" pagination={false} scroll={{ x: 850 }} dataSource={names.map((name, index) => ({ name, index }))}
        columns={[
          { title: "Chức năng xylanh", render: (_, row) => <>{row.name} <small className="cylinder-code">JXC91_0{row.index + 1}</small></>, width: "34%" },
          ...fields.map(field => ({ title: field.title, key: field.key, width: "22%", render: (_: unknown, row: { index: number }) =>
            <InputNumber aria-label={`JXC91_0${row.index + 1} ${field.title}`} value={draft[field.key][row.index]} precision={0}
              disabled={busy || loading || role !== "ADMIN" || !dbStatus.connected}
              onChange={value => setDraft(current => ({ ...current, [field.key]: current[field.key].map((v, i) => i === row.index ? value : v) }))} />,
          })),
        ]} />
      <p className="cylinder-note">Chỉ được nạp thông số khi máy đã dừng.</p>
      <Space wrap>
        <Button type="default" disabled={busy || dirty || !dbStatus.connected} onClick={() => void reload()}>Tải lại</Button>
        <Button type="primary" loading={busy && dirty} disabled={!dirty || loading || !dbStatus.connected} onClick={() => void save()}>Lưu thông số</Button>
        <Button type="primary" loading={applyingNow} disabled={busy || !saved || dirty || plcStatus?.state !== "connected"}
          onClick={() => void apply()}>
          {applyingNow ? "Đang nạp…" : "Nạp xuống máy"}
        </Button>
      </Space>
    </Card></Spin>
    <Modal open={blocker.state === "blocked"} title={busy ? "Đang xử lý cấu hình" : "Có thay đổi chưa lưu"}
      okText="Bỏ thay đổi và rời trang" cancelText="Ở lại" okButtonProps={{ disabled: busy }}
      onOk={() => { if (!busy && blocker.state === "blocked") blocker.proceed(); }}
      onCancel={() => { if (blocker.state === "blocked") blocker.reset(); }}>Vui lòng lưu hoặc bỏ thay đổi trước khi rời trang.</Modal>
  </div>;
}
