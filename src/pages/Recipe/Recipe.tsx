import { useEffect, useRef, useState } from "react";
import { Alert, Button, Card, Empty, InputNumber, Modal, Select, Space, Spin, Table, Tabs, Tag, message } from "antd";
import { CopyOutlined, SettingOutlined } from "@ant-design/icons";
import { useBlocker } from "react-router";
import { isTauri } from "@tauri-apps/api/core";
import PageHeader from "../../components/PageHeader";
import ProductionConfirmation from "../../components/ProductionConfirmation";
import { useRecipeFailureModal } from "../../components/RecipeFailureModal";
import { useLive, useLiveRecipe, useProduction } from "../../app/LiveProvider";
import { useAuth } from "../../app/AuthProvider";
import { errorText } from "../../lib/db";
import { logLoadFailure } from "../../lib/logging";
import { recipeApi, recipeErrors, recipeApplyBlockReason, recipeCommonValid, recipePositionLabel } from "../../lib/recipe";
import { productionStatus } from "../../lib/production";
import type { Recipe as RecipeData, RecipePoint, RecipeStation, StationName } from "../../lib/recipe";
import { CatalogModal, CopyRecipeModal } from "./RecipeModals";
import "./Recipe.css";

const selectionStorageKey = "recipe-page-selection";
type RecipePageSelection = { customer?: string; sku?: string; tab: StationName };
function readRecipePageSelection(): RecipePageSelection {
  try {
    const value = JSON.parse(sessionStorage.getItem(selectionStorageKey) ?? "null") as Partial<RecipePageSelection> | null;
    return { customer: value?.customer, sku: value?.sku, tab: value?.tab === "tip" ? "tip" : "butt" };
  } catch { return { tab: "butt" }; }
}

const pointFields: { key: keyof RecipePoint; title: string }[] = [
  { key: "posLinear", title: "Vị trí tịnh tiến (mm)" },
  { key: "posPressFixed", title: "Vị trí đè cố định (mm)" },
  { key: "posForce", title: "Vị trí đo lực (mm)" },
  { key: "bendMin", title: "Độ cong Min (mm)" },
  { key: "bendMax", title: "Độ cong Max (mm)" },
];
function StationEditor({ name, station, disabled, onChange }: {
  name: StationName; station: RecipeStation; disabled: boolean; onChange: (station: RecipeStation) => void;
}) {
  const label = name === "butt" ? "TIP" : "BUTT";
  return <div className="recipe-station">
    <label className="filter-field recipe-load-field"><span>Cài đặt lực ép trạm {label} (g)</span>
      <InputNumber value={station.load} disabled={disabled} onChange={load => onChange({ ...station, load })} />
    </label>
    <Table className="recipe-points" size="small" pagination={false} scroll={{ x: 960 }} rowKey="index"
      dataSource={station.points.map((point, index) => ({ ...point, index }))} columns={[
        { title: "Vị trí", key: "point", width: 200, render: (_, row) => recipePositionLabel(name, row.index) },
        ...pointFields.map(field => ({ title: field.title, key: field.key, align: "center" as const,
          render: (_: unknown, row: RecipePoint & { index: number }) => <InputNumber
            aria-label={`${label} · ${recipePositionLabel(name, row.index)} · ${field.title}`}
            value={row[field.key]} placeholder="Chưa nhập" step={0.1} disabled={disabled}
            onChange={value => onChange({ ...station, points: station.points.map((point, i) =>
              i === row.index ? { ...point, [field.key]: value } : point) })} />,
        })),
      ]} />
  </div>;
}

export default function Recipe() {
  const { role } = useAuth();
  const canEdit = role === "LEADER" || role === "ADMIN";
  const canManageCatalog = role === "ADMIN";
  const { dbStatus, plcStatus, catalog, customers } = useLive();
  const production = useProduction();
  const [messages, messageHolder] = message.useMessage();
  const [modal, modalHolder] = Modal.useModal();
  const failureModal = useRecipeFailureModal();
  const list = catalog.data ?? [];
  const [initialSelection] = useState(readRecipePageSelection);
  const [customer, setCustomer] = useState<string | undefined>(initialSelection.customer);
  const [copyOpen, setCopyOpen] = useState(false);
  const [catalogOpen, setCatalogOpen] = useState(false);
  const [copying, setCopying] = useState(false);
  const [sku, setSku] = useState<string | undefined>(initialSelection.sku);
  const [activeTab, setActiveTab] = useState<StationName>(initialSelection.tab);
  const [saved, setSaved] = useState<RecipeData>();
  const [draft, setDraft] = useState<RecipeData>();
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const { applying, setApplying, setDraftDirty } = useLiveRecipe();
  const transferInFlight = useRef(false);
  const [loadError, setLoadError] = useState("");
  const [saveError, setSaveError] = useState("");
  const [showValidation, setShowValidation] = useState(false);
  const dirty = !!draft && JSON.stringify([draft.clubType, draft.clubLengthMm, draft.stations]) !== JSON.stringify([saved?.clubType, saved?.clubLengthMm, saved?.stations]);
  const busy = loading || saving || applying || copying;
  const writing = saving || applying;
  const plcConnected = plcStatus?.state === "connected";
  const confirmed = productionStatus(production.snapshot, plcConnected).confirmed;
  const appliedMode = production.snapshot?.mode;
  const applyBlocked = recipeApplyBlockReason(saved, dirty, dbStatus.connected, plcConnected, busy)
    ?? (loadError ? "Không tải được quy cách. Hãy tải lại." : null);
  const errors = draft ? recipeErrors(draft) : [];
  const blocker = useBlocker(({ currentLocation, nextLocation }) =>
    (dirty || writing) && currentLocation.pathname !== nextLocation.pathname);
  const closeState = useRef({ dirty, writing });
  closeState.current = { dirty, writing };
  const currentDraft = useRef(draft);
  currentDraft.current = draft;

  useEffect(() => {
    setDraftDirty(dirty);
    return () => setDraftDirty(false);
  }, [dirty, setDraftDirty]);

  useEffect(() => {
    // Desktop close is handled once, globally, with backend shutdown validation.
    if (isTauri()) return;
    const beforeUnload = (event: BeforeUnloadEvent) => {
      if (closeState.current.dirty || closeState.current.writing) { event.preventDefault(); event.returnValue = ""; }
    };
    window.addEventListener("beforeunload", beforeUnload);
    return () => window.removeEventListener("beforeunload", beforeUnload);
  }, []);

  const runTransfer = async () => {
    if (!canEdit || transferInFlight.current || busy || applyBlocked || !saved) return;
    transferInFlight.current = true;
    setApplying(true);
    try {
      const report = await recipeApi.apply(saved.sku, saved.recipeRev);
      if (report.outcome === "success") {
        messages.success(`Đã nạp quy cách ${saved.sku} · phiên bản ${saved.recipeRev}.`);
      } else failureModal.show(saved.sku, report);
    } catch (error) {
      failureModal.show(saved.sku, error);
    } finally {
      transferInFlight.current = false; setApplying(false);
    }
  };

  useEffect(() => {
    if (!customers.data || dirty || busy || (customer && customers.data.includes(customer))) return;
    setCustomer(customers.data[0]);
    if (customer) setSku(undefined);
  }, [customer, customers.data, dirty, busy]);

  useEffect(() => {
    if (!catalog.data || !customers.data || dirty || busy) return;
    if (sku && !catalog.data.some(row => row.customer === customer && row.sku === sku)) setSku(undefined);
  }, [catalog.data, customers.data, customer, sku, dirty, busy]);

  useEffect(() => {
    if (!customers.data || !catalog.data) return;
    try { sessionStorage.setItem(selectionStorageKey, JSON.stringify({ customer, sku, tab: activeTab })); }
    catch { /* Session storage may be unavailable in restricted webviews. */ }
  }, [activeTab, catalog.data, customer, customers.data, sku]);

  useEffect(() => {
    // Reconnection must not replace an editor's draft.
    if (!sku || !dbStatus.connected || !customers.data || !catalog.data
      || !catalog.data.some(row => row.customer === customer && row.sku === sku)
      || currentDraft.current?.sku === sku) {
      setLoading(false);
      return;
    }
    let active = true;
    setLoading(true);
    setLoadError("");
    setSaveError("");
    setShowValidation(false);
    recipeApi.get(sku).then(value => {
      if (!active) return;
      setSaved(value); setDraft(value);
    }).catch(e => { if (active) { logLoadFailure("recipe", e); setLoadError(errorText(e)); } })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [sku, customer, catalog.data, customers.data, dbStatus.connected]);

  const discardThen = async (action: () => void) => {
    if (busy) return;
    if (dirty && !await modal.confirm({ title: "Quy cách có thay đổi chưa lưu",
      content: "Bạn có muốn bỏ các thay đổi để tiếp tục?", okText: "Bỏ thay đổi", cancelText: "Tiếp tục sửa" })) return;
    setDraft(undefined); setSaved(undefined); setLoadError(""); setSaveError(""); setShowValidation(false);
    action();
  };

  const save = async () => {
    if (!canEdit || !draft || busy) return;
    setShowValidation(true);
    if (errors.length) { messages.error("Vui lòng kiểm tra thông số ở cả hai trạm."); return; }
    setSaving(true); setSaveError("");
    try {
      const result = await recipeApi.save(draft);
      setDraft(result); setSaved(result); setShowValidation(false);
      messages.success(`Đã lưu quy cách ${result.sku} · phiên bản ${result.recipeRev}.`);
    } catch (e) {
      setSaveError(errorText(e)); messages.error("Không lưu được quy cách. Dữ liệu đang sửa được giữ lại.");
    } finally { setSaving(false); }
  };

  const stationTabs = canEdit && draft && <Tabs activeKey={activeTab} onChange={key => setActiveTab(key as StationName)} items={(["butt", "tip"] as const).map(name => ({ key: name, label: `Trạm ${name === "butt" ? "TIP" : "BUTT"}`,
    children: <StationEditor name={name} station={draft.stations[name]} disabled={!canEdit || busy || !!loadError || !recipeCommonValid(draft)}
      onChange={station => { if (canEdit) setDraft(current => current && ({ ...current, stations: { ...current.stations, [name]: station } })); }} />,
  }))} />;
  const applyButton = canEdit && <Button type="primary" loading={applying} disabled={!!applyBlocked}
    title={applyBlocked ?? undefined} onClick={() => runTransfer()}>Nạp xuống máy</Button>;

  return <div className="recipe-page">
    {messageHolder}{modalHolder}{failureModal.holder}
    <PageHeader pageKey="/recipe" />
    <Card className="section-card" title="Chọn mã hàng" extra={canEdit && <Space wrap>
      {draft && saved && !loadError && <Button icon={<CopyOutlined />} disabled={busy || !dbStatus.connected}
        onClick={() => setCopyOpen(true)}>Sao chép quy cách</Button>}
      {canManageCatalog && <Button icon={<SettingOutlined />} disabled={busy || !dbStatus.connected} onClick={() => setCatalogOpen(true)}>Quản lý mã hàng</Button>}
    </Space>}>
      <div className="recipe-selection">
        <label className="filter-field"><span>Khách hàng</span>
          <Select aria-label="Khách hàng" value={customer} placeholder="Chọn khách hàng" disabled={busy} options={(customers.data ?? []).map(value => ({ value, label: value }))}
            onChange={value => { if (value !== customer) void discardThen(() => {
              setCustomer(value); setSku(undefined);
            }); }} />
        </label>
        <label className="filter-field"><span>Mã hàng (SKU)</span>
          <Select aria-label="Mã hàng (SKU)" value={sku} placeholder="Chọn mã hàng" disabled={busy || !dbStatus.connected}
            options={list.filter(row => row.customer === customer).map(row => ({ value: row.sku, label: row.sku }))}
            onChange={value => { if (value !== sku) void discardThen(() => setSku(value)); }} />
        </label>
        {canEdit && saved && <div className="recipe-summary">
          <Space wrap>
            <Tag color={saved.configured ? "green" : "gold"}>{saved.configured ? "Đã lưu quy cách" : "Chưa thiết lập"}</Tag>
            {saved.configured && <Tag>Phiên bản: {saved.recipeRev}</Tag>}
            {dirty && <Tag color="orange">Có thay đổi chưa lưu</Tag>}</Space>
        </div>}
      </div>
      <div className="recipe-production">
        <span>SKU sản xuất: <strong>{production.snapshot?.selection?.sku ?? "—"}</strong></span>
        <ProductionConfirmation />
      </div>
    </Card>
    {customers.error && <Alert type="error" showIcon title="Không tải được danh mục khách hàng" description={customers.error} />}
    {catalog.error && <Alert type="error" showIcon title="Không tải được danh mục mã hàng" description={catalog.error} />}
    {loadError && <Alert type="error" showIcon title="Không tải được quy cách" description={loadError} />}
    {saveError && <Alert type="error" showIcon title="Lưu quy cách thất bại" description={saveError} />}
    <Card className="section-card" title="Quy cách sản xuất trong phiên ứng dụng">
      <div className="recipe-plc-summary">
        <div><span>SKU đã xác nhận</span><strong>{confirmed ? production.snapshot?.selection?.sku : "—"}</strong></div>
        <div><span>Phiên bản đã nạp</span><strong>{confirmed && appliedMode?.kind === "recipe" ? appliedMode.revision ?? "—" : "—"}</strong></div>
        <div><span>Trạng thái nạp quy cách</span><strong className="recipe-change-status" data-allowed={!applyBlocked}>
          {applyBlocked ? "Chưa sẵn sàng nạp" : "Chờ kiểm tra máy trước khi nạp"}
        </strong></div>
      </div>
      {applyBlocked && applyBlocked !== "PLC chưa kết nối." && <Alert className="recipe-plc-condition" type="info" showIcon title={applyBlocked} />}
      <p className="recipe-help">Chỉ nạp khi máy đã dừng. Thông tin phiên ứng dụng dùng để theo dõi, không thay thế dữ liệu xác nhận từ PLC.</p>
    </Card>
    {showValidation && errors.length > 0 && <Alert type="error" showIcon title="Thông số chưa hợp lệ"
      description={<ul className="recipe-errors">{errors.map((error, i) => <li key={i}>{error}</li>)}</ul>} />}
    <Spin spinning={loading}>
      <Card className="section-card">
        {canEdit && draft && <div className="recipe-selection">
          <label className="filter-field"><span>Loại gậy</span><Select value={draft.clubType || undefined} placeholder="Chọn loại gậy"
            disabled={busy || !!loadError} options={[{ value: 1, label: "Gậy dài" }, { value: 2, label: "Gậy ngắn" }]}
            onChange={clubType => setDraft(current => current && ({ ...current, clubType }))} /></label>
          <label className="filter-field"><span>Chiều dài gậy (mm)</span><InputNumber value={draft.clubLengthMm} precision={0}
            disabled={busy || !!loadError} onChange={clubLengthMm => setDraft(current => current && ({ ...current, clubLengthMm }))} /></label>
        </div>}
        {stationTabs || <Empty description={loading ? "Đang tải quy cách…" : "Chọn mã hàng để thiết lập quy cách đo"} />}
      </Card>
    </Spin>
    {canEdit && <div className="recipe-actions">
      <span>Lưu quy cách theo SKU, bao gồm cả BUTT và TIP.</span>
      <Space>{applyButton}
        <Button type="primary" loading={saving} disabled={!draft || !dirty || busy || !!loadError || !dbStatus.connected} onClick={save}>Lưu quy cách</Button></Space>
    </div>}
    {canEdit && copyOpen && draft && <CopyRecipeModal target={draft} dirty={dirty}
      disabled={loading || saving || applying || !dbStatus.connected} onBusyChange={setCopying}
      onCopy={next => { setDraft(next); setSaveError(""); setShowValidation(false); }}
      onClose={() => setCopyOpen(false)} />}
    {canManageCatalog && catalogOpen && <CatalogModal disabled={busy || !dbStatus.connected} onClose={() => setCatalogOpen(false)} />}
    <Modal open={blocker.state === "blocked"} title={writing ? "Đang xử lý quy cách" : "Quy cách có thay đổi chưa lưu"}
      okText="Bỏ thay đổi và rời trang" cancelText="Ở lại trang" okButtonProps={{ disabled: writing }}
      onOk={() => { if (blocker.state === "blocked" && !writing) blocker.proceed(); }}
      onCancel={() => { if (blocker.state === "blocked") blocker.reset(); }}>
      {writing ? "Vui lòng chờ thao tác lưu/nạp hoàn tất." : "Các thay đổi chưa lưu sẽ bị mất khi rời trang."}
    </Modal>
  </div>;
}
