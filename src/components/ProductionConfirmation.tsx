import { useLive, useProduction } from "../app/LiveProvider";
import { productionStatus } from "../lib/production";
import "./ProductionConfirmation.css";

export default function ProductionConfirmation() {
  const { snapshot } = useProduction();
  const { plcStatus } = useLive();
  const status = productionStatus(snapshot, plcStatus?.state === "connected");
  return <small className="production-confirmation" data-confirmed={status.confirmed} role="status">
    {status.label}
  </small>;
}
