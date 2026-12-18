import { useLive } from "../app/LiveProvider";
import { useContext, type ReactNode } from "react";
import { Button } from "antd";
import { FileTextOutlined } from "@ant-design/icons";
import { OpenSystemLogs } from "./SystemLogDrawer";
import GlobalAlarmBanner from "./GlobalAlarmBanner";
import { useAuth } from "../app/AuthProvider";
import { navigationFor, type NavigationKey } from "../lib/navigation";

function Pill({ tone, text, title }: { tone: "connected" | "error" | "unverified"; text: string; title?: string }) {
  return (
    <span className={`page-status-pill page-status-${tone}`} title={title}>
      <i aria-hidden="true" />
      {text}
    </span>
  );
}

/** Numbered workspace title with PLC status and shared actions. */
export default function PageHeader({ title, pageKey, extraBeforeStatus, extra }: { title?: string; pageKey?: NavigationKey; extraBeforeStatus?: ReactNode; extra?: ReactNode }) {
  const { plcStatus, info } = useLive();
  const { role } = useAuth();
  const page = navigationFor(role).find(item => item.key === pageKey);
  const openLogs = useContext(OpenSystemLogs);
  const ip = info?.plcAddr.replace(/:\d+$/, "") ?? "";
  const status = <div className="page-status" aria-live="polite">
    {plcStatus?.state === "connected" ? (
      <Pill tone="connected" text={`PLC ${ip} · Đã kết nối`} />
    ) : plcStatus?.state === "disconnected" ? (
      <Pill tone="error" text={`PLC ${ip} · Mất kết nối`} title="Kiểm tra kết nối PLC. Xem Nhật ký hệ thống để biết chi tiết." />
    ) : (
      <Pill tone="unverified" text={`PLC ${ip} · Đang kết nối…`} />
    )}
    <Button icon={<FileTextOutlined />} onClick={() => openLogs?.()}>Nhật ký</Button>
  </div>;
  return (
    <><header className="page-heading">
      <h1 className="page-title">{page ? `${page.number} · ${title ?? page.label}` : title}</h1>
      {extraBeforeStatus ? <div className="page-heading-actions">{extraBeforeStatus}{status}</div> : status}
      {extra}
    </header><GlobalAlarmBanner /></>
  );
}
