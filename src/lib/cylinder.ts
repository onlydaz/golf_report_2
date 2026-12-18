import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
export interface CylinderParameters { speed: number[]; acc: number[]; dec: number[] }
export interface CylinderConfig extends CylinderParameters { updatedAt: string }
export interface CylinderReport { outcome: "waiting" | "not_configured" | "failed" | "unknown" | "success"; message: string; writeRange: string | null }
export interface CylinderSnapshot { config: CylinderConfig | null; transfer: CylinderReport }
export const cylinderApi = {
  get: () => invoke<CylinderSnapshot>("cylinder_get"),
  save: (parameters: CylinderParameters) => invoke<CylinderConfig>("cylinder_save", { parameters }),
  apply: (updatedAt: string) => invoke<CylinderReport>("cylinder_apply", { updatedAt }),
  onChanged: (cb: () => void) => listen("cylinder://changed", cb),
};
