import { Spin } from "antd";
import { useAuth } from "./AuthProvider";
import { LiveProvider, useLiveRecipe } from "./LiveProvider";
import MainLayout from "../layouts/MainLayout";
import { AuthScreen } from "../pages/Login/Login";
import ExitConfirmation from "./ExitConfirmation";

function AuthenticatedLayout() {
  const { draftDirty, applying } = useLiveRecipe();
  return <><ExitConfirmation draftDirty={draftDirty} applying={applying} /><MainLayout /></>;
}

export default function AuthGate() {
  const { ready } = useAuth();
  if (!ready) return <><ExitConfirmation /><AuthScreen><Spin aria-label="Đang kiểm tra đăng nhập" /></AuthScreen></>;
  return <LiveProvider><AuthenticatedLayout /></LiveProvider>;
}
