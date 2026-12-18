import { Navigate, Route, Routes, useLocation } from "react-router";
import { useLayoutEffect, useRef } from "react";
import Monitor from "../pages/Monitor/Monitor";
import History from "../pages/History/History";
import Reports from "../pages/Reports/Reports";
import PlcConnection from "../pages/PlcConnection/PlcConnection";
import Cylinder from "../pages/Cylinder/Cylinder";
import Recipe from "../pages/Recipe/Recipe";
import Users from "../pages/Users/Users";
import Alarm from "../pages/Alarm/Alarm";
import { useAuth } from "./AuthProvider";
import MeasurementDetail from "../pages/MeasurementDetail/MeasurementDetail";
import type { MeasurementNavigation } from "../lib/useOpenStick";

/** Keep the originating page mounted so its filters, SKU and pagination survive Back. */
export default function Workspace() {
  const { user, role } = useAuth();
  const location = useLocation();
  const isDetail = location.pathname.startsWith("/measurements/");
  const background = isDetail ? (location.state as MeasurementNavigation | null)?.background : undefined;
  const returnScroll = useRef<number | undefined>(undefined);
  useLayoutEffect(() => {
    const content = document.querySelector(".main-content");
    if (!content) return;
    if (isDetail) {
      returnScroll.current = (location.state as MeasurementNavigation | null)?.scrollTop;
      content.scrollTop = 0;
    } else if (returnScroll.current !== undefined) {
      content.scrollTop = returnScroll.current;
      returnScroll.current = undefined;
    }
  }, [isDetail, location.key, location.state]);
  return <>
    <div hidden={isDetail}>
      <Routes location={background ?? location}>
        <Route path="/monitor" element={<Monitor />} />
        <Route path="/history" element={<History />} />
        <Route path="/reports" element={<Reports />} />
        <Route path="/alarms" element={<Alarm />} />
        <Route path="/plc" element={role !== "OPERATOR" ? <PlcConnection /> : <Navigate to="/monitor" replace />} />
        <Route path="/cylinder" element={role === "ADMIN" ? <Cylinder key={user?.id} /> : <Navigate to="/monitor" replace />} />
        <Route path="/recipe" element={role !== "OPERATOR" ? <Recipe key={user?.id} /> : <Navigate to="/monitor" replace />} />
        <Route path="/users" element={user?.role === "ADMIN" ? <Users /> : <Navigate to="/monitor" replace />} />
        <Route path="/measurements/:id" element={null} />
        <Route path="*" element={<Navigate to="/monitor" replace />} />
      </Routes>
    </div>
    {isDetail && <Routes>
      <Route path="/measurements/:id" element={<MeasurementDetail key={location.key} />} />
    </Routes>}
  </>;
}
