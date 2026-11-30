import { useEffect, useRef, useState } from "react";
import { Alert, AutoComplete, Button, Form, Input, Modal, Select, Table, Tag, message } from "antd";
import { PlusOutlined } from "@ant-design/icons";
import { useLive } from "../../app/LiveProvider";
import { errorText } from "../../lib/db";
import { logFrontend } from "../../lib/logging";
import { copyRecipeStations, customerOptions, recipeApi, skuValidationError, type Recipe } from "../../lib/recipe";

export function CopyRecipeModal({ target, dirty, disabled, onBusyChange, onCopy, onClose }: {
  target: Recipe; dirty: boolean; disabled: boolean;
  onBusyChange: (busy: boolean) => void; onCopy: (draft: Recipe) => void; onClose: () => void;
}) {
  const { catalog } = useLive();
  const sources = (catalog.data ?? []).filter(row => row.configured && row.sku !== target.sku);
  const [customer, setCustomer] = useState<string>();
  const [sku, setSku] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [modal, holder] = Modal.useModal();
  const active = useRef(true);
  const inFlight = useRef(false);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  const selected = sources.find(row => row.customer === customer && row.sku === sku);
  const copy = async () => {
    if (!selected || disabled || inFlight.current) return;
    inFlight.current = true; setBusy(true); onBusyChange(true); setError("");
    try {
      const source = await recipeApi.get(selected.sku);
      if (!active.current) return;
      const next = copyRecipeStations(target, source);
      if (dirty && !await modal.confirm({
        title: "Ghi đè bản nháp công thức?",
        content: `Các thay đổi chưa lưu của ${target.sku} sẽ được thay bằng thông số từ ${source.sku}.`,
        okText: "Sao chép", cancelText: "Tiếp tục sửa",
      })) return;
      if (!active.current) return;
      onCopy(next);
      logFrontend("recipe_copied", "recipe", target.sku, source.sku);
      onClose();
    } catch (e) { logFrontend("recipe_copy_failed", "recipe", target.sku, selected.sku); if (active.current) setError(errorText(e)); }
    finally {
      inFlight.current = false;
      if (active.current) { setBusy(false); onBusyChange(false); }
    }
  };
  return <Modal open centered title="Sao chép công thức" okText="Sao chép vào bản nháp" cancelText="Hủy"
    confirmLoading={busy} closable={!busy} keyboard={!busy} maskClosable={false}
    cancelButtonProps={{ disabled: busy }} okButtonProps={{ disabled: !selected || disabled || busy || catalog.loading }}
    onOk={() => { void copy(); }} onCancel={onClose}>
    {holder}
    <p>Sao chép vào <strong>{target.sku}</strong>, chưa lưu hoặc nạp PLC.</p>
    <Form layout="vertical">
      <Form.Item label="Khách hàng nguồn">
        <Select aria-label="Khách hàng nguồn" placeholder="Chọn khách hàng" value={customer} disabled={busy}
          options={customerOptions(sources)} onChange={value => { setCustomer(value); setSku(undefined); setError(""); }} />
      </Form.Item>
      <Form.Item label="SKU nguồn đã có công thức">
        <Select aria-label="SKU nguồn" placeholder="Chọn SKU nguồn" showSearch value={sku} disabled={busy || !customer}
          options={sources.filter(row => row.customer === customer).map(row => ({ value: row.sku, label: row.sku }))}
          onChange={value => { setSku(value); setError(""); }} />
      </Form.Item>
    </Form>
    {!sources.length && <Alert type="info" showIcon title="Chưa có SKU nguồn khác đã thiết lập công thức." />}
    {(error || catalog.error) && <Alert type="error" showIcon title={error || catalog.error} />}
  </Modal>;
}

export function CatalogModal({ disabled, onClose }: { disabled: boolean; onClose: () => void }) {
  const { catalog } = useLive();
  const [form] = Form.useForm();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [messages, holder] = message.useMessage();
  const active = useRef(true);
  const inFlight = useRef(false);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  const create = async (values: { customer: string; sku: string }) => {
    if (disabled || inFlight.current) return;
    inFlight.current = true; setBusy(true); setError("");
    try {
      const created = await recipeApi.create(values.customer.trim(), values.sku.trim());
      if (!active.current) return;
      form.setFieldsValue({ customer: created.customer, sku: "" });
      messages.success(`Đã thêm mã hàng ${created.sku}.`);
    } catch (e) { if (active.current) setError(errorText(e)); }
    finally { inFlight.current = false; if (active.current) setBusy(false); }
  };
  return <Modal open centered width={600} title="Quản lý mã hàng" footer={null}
    closable={!busy} keyboard={!busy} maskClosable={false} onCancel={onClose}>
    {holder}
    <Form form={form} layout="vertical" disabled={busy || disabled} onFinish={create} preserve={false} clearOnDestroy>
      <Form.Item name="customer" label="Khách hàng" rules={[
        { required: true, whitespace: true, message: "Vui lòng chọn hoặc nhập khách hàng." },
      ]}>
        <AutoComplete aria-label="Khách hàng của mã hàng mới" options={customerOptions(catalog.data ?? [])}
          placeholder="Chọn khách hàng có sẵn hoặc nhập khách hàng mới"
          filterOption={(input, option) => String(option?.value ?? "").toLocaleLowerCase().includes(input.toLocaleLowerCase())} />
      </Form.Item>
      <Form.Item name="sku" label="Mã hàng (SKU)" rules={[{ validator: async (_, value: string | undefined) => {
        const sku = (value ?? "").trim();
        const invalid = skuValidationError(sku);
        if (invalid) throw new Error(invalid);
        if (catalog.data?.some(row => row.sku === sku)) throw new Error("Mã hàng đã tồn tại. Vui lòng nhập SKU khác.");
      } }]}>
        <Input aria-label="SKU mới" placeholder="Nhập mã hàng" autoComplete="off" />
      </Form.Item>
      <Form.Item><Button type="primary" htmlType="submit" icon={<PlusOutlined />} loading={busy} disabled={busy || disabled}>Thêm mã hàng</Button></Form.Item>
    </Form>
    {(error || catalog.error) && <Alert className="auth-error" type="error" showIcon title={error || catalog.error} />}
    <Table size="small" rowKey="id" dataSource={catalog.data} loading={catalog.loading} pagination={{ pageSize: 10, showSizeChanger: false }}
      columns={[
        { title: "Khách hàng", dataIndex: "customer", align: "center" },
        { title: "SKU", dataIndex: "sku", align: "center" },
        { title: "Công thức", dataIndex: "configured", align: "center", render: (configured: boolean) =>
          <Tag color={configured ? "green" : "gold"}>{configured ? "Đã thiết lập" : "Chưa thiết lập"}</Tag> },
      ]} />
  </Modal>;
}
