import { useEffect, useRef, useState } from "react";
import { Alert, Button, Empty, Input, InputNumber, Space, Spin, Switch, Table, message } from "antd";
import { alarmApi, type AlarmConfig, type AlarmConfigView, type AlarmDefinition } from "../../lib/alarm";
import { errorText } from "../../lib/db";
import { useAlarm } from "../../app/AlarmProvider";

export default function AlarmConfigEditor() {
  const { refresh } = useAlarm();
  const [saved, setSaved] = useState<AlarmConfigView>();
  const [draft, setDraft] = useState<AlarmConfig>();
  const [address, setAddress] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [messages, holder] = message.useMessage();
  const mounted = useRef(false);
  const inFlight = useRef(false);
  const restore = (view: AlarmConfigView) => {
    setSaved(view);
    setDraft({ ...view.config, definitions: view.config.definitions.map(d => ({ ...d })) });
    setAddress(view.config.startAddress === null ? "" : String(view.config.startAddress));
    setError("");
  };
  useEffect(() => {
    let disposed = false;
    mounted.current = true;
    void alarmApi.config().then(view => { if (!disposed) restore(view); })
      .catch(e => { if (!disposed) setError(errorText(e)); });
    return () => { disposed = true; mounted.current = false; };
  }, []);

  const fields = (): AlarmConfig => {
    if (!draft) throw new Error("Chưa tải được cấu hình Alarm.");
    if (!/^\d+$/.test(address.trim())) throw new Error("Nhập địa chỉ Coil PDU dạng số thập phân tính từ 0; không nhập địa chỉ D hoặc tên thiết bị.");
    const start = Number(address.trim());
    if (!Number.isInteger(start) || start < 0 || start + draft.coilCount > 65536) throw new Error("Vùng Coil vượt giới hạn địa chỉ PDU 0–65535.");
    if (!Number.isInteger(draft.coilCount) || draft.coilCount < 1 || draft.coilCount > 100) throw new Error("Số Coil phải từ 1 đến 100.");
    if (!Number.isInteger(draft.pollIntervalMs) || draft.pollIntervalMs < 500 || draft.pollIntervalMs > 60000) throw new Error("Chu kỳ đọc phải từ 500 đến 60.000 ms.");
    return { ...draft, startAddress: start };
  };
  const generate = () => {
    try {
      const config = fields();
      const names = new Map(config.definitions.map(d => [d.address, d.name]));
      setDraft({ ...config, definitions: Array.from({ length: config.coilCount }, (_, index) => {
        const coil = config.startAddress! + index;
        return { address: coil, name: names.get(coil) ?? `Alarm Coil ${coil}` };
      }) });
      setError("");
    } catch (e) { setError(errorText(e)); }
  };
  const persist = async (config: AlarmConfig) => {
    if (!saved || inFlight.current) return;
    inFlight.current = true; setBusy(true); setError("");
    try {
      const view = await alarmApi.save(config, saved.revision);
      if (mounted.current) {
        restore(view);
        messages.success(view.config.enabled ? "Đã bật giám sát Alarm." : "Đã lưu cấu hình; giám sát Alarm đang tắt.");
      }
      await refresh();
    } catch (e) { if (mounted.current) setError(errorText(e)); }
    finally { inFlight.current = false; if (mounted.current) setBusy(false); }
  };
  const save = () => {
    try {
      const config = fields();
      if (config.definitions.length !== config.coilCount || config.definitions.some((d, i) => d.address !== config.startAddress! + i)) {
        throw new Error("Hãy cập nhật danh sách địa chỉ theo vùng đọc trước khi lưu.");
      }
      if (config.definitions.some(d => !d.name.trim())) throw new Error("Cần đặt tên cho toàn bộ Coil Alarm.");
      void persist({ ...config, enabled: false });
    } catch (e) { setError(errorText(e)); }
  };
  const toggle = (enabled: boolean) => {
    if (!saved || !draft) return;
    if (enabled) {
      if (saved.config.startAddress === null) { setError("Lưu cấu hình vùng đọc trước khi bật giám sát."); return; }
      const expectedAddress = saved.config.startAddress === null ? "" : String(saved.config.startAddress);
      if (address.trim() !== expectedAddress || JSON.stringify(draft) !== JSON.stringify(saved.config)) {
        setError("Lưu hoặc khôi phục bản nháp trước khi bật giám sát."); return;
      }
    }
    void persist({ ...saved.config, enabled });
  };
  const reload = async () => {
    if (inFlight.current) return;
    inFlight.current = true; setBusy(true);
    try { const view = await alarmApi.config(); if (mounted.current) restore(view); }
    catch (e) { if (mounted.current) setError(errorText(e)); }
    finally { inFlight.current = false; if (mounted.current) setBusy(false); }
  };

  if (!draft || !saved) return <>{holder}{error ? <Alert type="error" showIcon title={error}
    action={<Button loading={busy} onClick={() => void reload()}>Tải lại</Button>} /> : <Spin aria-label="Đang tải cấu hình Alarm" />}</>;
  const locked = saved.config.enabled || busy;
  return <div className="alarm-config">
    {holder}
    <div className="alarm-config-heading">
      <div><h3>Giám sát cảnh báo máy</h3><p className="alarm-help">{saved.config.enabled
        ? "Tắt giám sát trước khi sửa vùng đọc hoặc tên Alarm." : "Lưu cấu hình và xác nhận mapping kỹ thuật trước khi bật giám sát."}</p></div>
      <Space><span>{saved.config.enabled ? "Đang bật" : "Đang tắt"}</span>
        <Switch aria-label="Bật hoặc tắt giám sát Alarm" checked={saved.config.enabled} loading={busy} onChange={toggle} /></Space>
    </div>
    <div className="alarm-config-fields">
      <label className="filter-field"><span>Địa chỉ Coil bắt đầu (PDU, từ 0)</span><Input value={address} placeholder="Địa chỉ thập phân" maxLength={5} inputMode="numeric" disabled={locked}
        onChange={e => setAddress(e.target.value)} aria-label="Địa chỉ Coil bắt đầu Alarm" /></label>
      <label className="filter-field"><span>Số lượng Coil</span><InputNumber value={draft.coilCount || null} min={1} max={100} precision={0} disabled={locked}
        onChange={value => setDraft({ ...draft, coilCount: value ?? 0 })} aria-label="Số Coil Alarm" /></label>
      <label className="filter-field"><span>Chu kỳ đọc (ms)</span><InputNumber value={draft.pollIntervalMs || null} min={500} max={60000} precision={0} disabled={locked}
        onChange={value => setDraft({ ...draft, pollIntervalMs: value ?? 0 })} aria-label="Chu kỳ đọc Alarm" /></label>
    </div>
    <div className="alarm-config-range"><p className="alarm-help">{draft.startAddress === null ? "Chưa thiết lập vùng đọc."
      : `Danh sách hiện tại: Coil ${draft.startAddress} – ${draft.startAddress + draft.definitions.length - 1}`}</p>
      <Button disabled={locked} onClick={generate}>Tạo / cập nhật danh sách địa chỉ</Button></div>
    <Table<AlarmDefinition> className="alarm-table" size="small" rowKey="address" dataSource={draft.definitions} pagination={false} scroll={{ x: 600, y: 420 }}
      locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="Nhập vùng đọc rồi tạo danh sách địa chỉ" /> }}
      columns={[
        { title: "Index", width: 75, align: "center", render: (_, __, index) => index },
        { title: "Địa chỉ Coil", dataIndex: "address", width: 120, render: value => `Coil ${value}` },
        { title: "Tên Alarm", render: (_, row) => <Input aria-label={`Tên Alarm Coil ${row.address}`} value={row.name} maxLength={100} disabled={locked}
          onChange={e => setDraft({ ...draft, definitions: draft.definitions.map(d => d.address === row.address ? { ...d, name: e.target.value } : d) })} /> },
        { title: "Kích hoạt", width: 100, align: "center", render: () => "true" },
      ]} />
    {error && <Alert className="alarm-notice" type="error" showIcon title={error} />}
    <div className="alarm-config-actions"><Button disabled={locked} onClick={() => restore(saved)}>Khôi phục bản đã lưu</Button>
      <Button disabled={busy} onClick={() => void reload()}>Tải lại cấu hình</Button>
      <Button type="primary" loading={busy} disabled={locked} onClick={save}>Lưu cấu hình</Button></div>
    <p className="alarm-help">Nhập địa chỉ Modbus Coil PDU thập phân tính từ 0 đã được kỹ thuật xác nhận cho AS200;
      không nhập số tham chiếu tính từ 1 hoặc suy ra từ địa chỉ D. Mỗi Coil là một Alarm true/false, chỉ đọc FC01.
      Chu kỳ là mục tiêu cập nhật; tạm hoãn trong thao tác Recipe/SKU.</p>
  </div>;
}
