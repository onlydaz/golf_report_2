import { useEffect, useRef, useState } from "react";
import { Alert, Button, Form, Input, Modal, Popconfirm, Select, Table, Tag, message } from "antd";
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
        title: "Ghi đè bản nháp quy cách?",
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
  return <Modal open centered title="Sao chép quy cách" okText="Sao chép vào bản nháp" cancelText="Hủy"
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
      <Form.Item label="SKU nguồn đã có quy cách">
        <Select aria-label="SKU nguồn" placeholder="Chọn SKU nguồn" showSearch value={sku} disabled={busy || !customer}
          options={sources.filter(row => row.customer === customer).map(row => ({ value: row.sku, label: row.sku }))}
          onChange={value => { setSku(value); setError(""); }} />
      </Form.Item>
    </Form>
    {!sources.length && <Alert type="info" showIcon title="Chưa có SKU nguồn khác đã thiết lập quy cách." />}
    {(error || catalog.error) && <Alert type="error" showIcon title={error || catalog.error} />}
  </Modal>;
}

export function CatalogModal({ disabled, onClose }: { disabled: boolean; onClose: () => void }) {
  const { catalog, customers } = useLive();
  const [customerName, setCustomerName] = useState("");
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
  const mutateCustomer = async (action: () => Promise<void>) => {
    if (disabled || inFlight.current) return;
    inFlight.current = true; setBusy(true); setError("");
    try { await action(); if (active.current) { setCustomerName(""); form.resetFields(["customer"]); messages.success("Đã cập nhật khách hàng."); } }
    catch (e) { if (active.current) setError(errorText(e)); }
    finally { inFlight.current = false; if (active.current) setBusy(false); }
  };
  const deleteSku = async (sku: string) => {
    if (disabled || inFlight.current) return;
    inFlight.current = true; setBusy(true); setError("");
    try { await recipeApi.deleteSku(sku); }
    catch (e) { if (active.current) setError(errorText(e)); }
    finally { inFlight.current = false; if (active.current) setBusy(false); }
  };
  return <Modal open centered width={1060} className="catalog-modal" title={null} footer={null}
    closable={!busy} keyboard={!busy} maskClosable={false} onCancel={onClose}>
    {holder}
    <div className="catalog-modal-grid">
      <section className="catalog-panel catalog-customer-panel">
        <h3>Quản lý khách hàng</h3>
        <div className="catalog-entry catalog-customer-entry">
          <div className="catalog-customers">
            <Input value={customerName} disabled={busy || disabled} placeholder="Tên khách hàng mới" onChange={e => setCustomerName(e.target.value)} />
            <Button disabled={busy || disabled || !customerName.trim()} onClick={() => void mutateCustomer(() => recipeApi.createCustomer(customerName.trim()))}>Thêm khách hàng</Button>
          </div>
        </div>
        <div className="catalog-error-slot" />
        <Table size="small" rowKey="name" pagination={{ pageSize: 5, hideOnSinglePage: true }} loading={customers.loading}
          dataSource={(customers.data ?? []).map(name => ({ name }))} columns={[
            { title: "Khách hàng", dataIndex: "name" },
            { title: "", render: (_, row) => <Popconfirm title={`Xóa khách hàng ${row.name}?`} onConfirm={() => mutateCustomer(() => recipeApi.deleteCustomer(row.name))}>
              <Button danger size="small" disabled={busy || disabled}>Xóa</Button></Popconfirm> },
          ]} />
      </section>
      <section className="catalog-panel catalog-sku-panel">
        <h3>Quản lý mã hàng</h3>
        <div className="catalog-entry catalog-sku-entry">
          <Form className="catalog-sku-form" form={form} layout="vertical" disabled={busy || disabled} onFinish={create} preserve={false} clearOnDestroy>
            <Form.Item name="customer" label="Khách hàng" rules={[
              { required: true, whitespace: true, message: "Vui lòng chọn khách hàng." },
            ]}>
              <Select aria-label="Khách hàng của mã hàng mới" options={(customers.data ?? []).map(value => ({ value, label: value }))} placeholder="Chọn khách hàng" />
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
        </div>
        <div className="catalog-error-slot">
          {(error || catalog.error || customers.error) && <Alert className="auth-error" type="error" showIcon title={error || catalog.error || customers.error} />}
        </div>
        <Table size="small" rowKey="id" dataSource={catalog.data} loading={catalog.loading} pagination={{ pageSize: 10, showSizeChanger: false, hideOnSinglePage: false }}
          columns={[
            { title: "Khách hàng", dataIndex: "customer", align: "center" },
            { title: "SKU", dataIndex: "sku", align: "center" },
            { title: "Quy cách", dataIndex: "configured", align: "center", render: (configured: boolean) =>
              <Tag color={configured ? "green" : "gold"}>{configured ? "Đã thiết lập" : "Chưa thiết lập"}</Tag> },
            { title: "", align: "center", render: (_, row) => <Popconfirm title={`Xóa mã hàng ${row.sku}?`}
              onConfirm={() => deleteSku(row.sku)}>
              <Button danger size="small" disabled={busy || disabled}>Xóa</Button>
            </Popconfirm> },
          ]} />
      </section>
    </div>
  </Modal>;
}
