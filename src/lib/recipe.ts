import { invoke } from "@tauri-apps/api/core";
import type { RecipeFailure } from "./recipeFailure";
import { listen } from "@tauri-apps/api/event";

export type StationName = "butt" | "tip";
export interface RecipePoint {
  posLinear: number | null;
  posPressFixed: number | null;
  posForce: number | null;
  load: number | null;
  bend: number | null; // Retained historical value, never sent to the new BendMax register.
  bendMin?: number | null;
  bendMax?: number | null;
}
export interface RecipeStation {
  load?: number | null;
  enabled: number | null;
  numPoints: number | null;
  maxRot: number | null;
  settleTime: number | null;
  loadTol: number | null;
  bendTol: number | null;
  points: RecipePoint[];
}
interface RecipeSummary {
  id: number;
  customer: string;
  sku: string;
  recipeRev: number;
  updatedAt: string;
  configured: boolean;
  clubType?: number | null;
  clubLengthMm?: number | null;
}
export interface Recipe extends RecipeSummary {
  stations: Record<StationName, RecipeStation>;
}

export interface RecipeCatalog {
  data?: RecipeSummary[];
  loading: boolean;
  error: string;
}

export const customerOptions = (recipes: RecipeSummary[]) =>
  [...new Set(recipes.map(recipe => recipe.customer))].map(value => ({ value, label: value }));

export const skuFilterOptions = (measuredSkus: string[]) =>
  [...new Set(measuredSkus)]
    .sort((a, b) => a.localeCompare(b))
    .map(value => ({ value, label: value || "Chưa gán SKU" }));

export function copyRecipeStations(target: Recipe, source: Recipe): Recipe {
  if (!source.configured || source.sku === target.sku) throw new Error("Vui lòng chọn SKU nguồn khác đã có quy cách đo.");
  return { ...target, clubType: source.clubType, clubLengthMm: source.clubLengthMm, stations: structuredClone(source.stations) };
}

export const skuValidationError = (sku: string): string | null =>
  !sku.trim() || sku.length > 20 || /[^\x01-\x7f]/.test(sku)
    ? "SKU phải có 1–20 ký tự ASCII, không chứa ký tự NUL." : null;

export interface RecipeTransferReport {
  outcome: "success" | "failed" | "unknown";
  message: string;
  failure?: RecipeFailure | null;
}

export function recipeApplyBlockReason(recipe: Recipe | undefined, dirty: boolean,
  dbConnected: boolean, plcConnected: boolean, busy: boolean): string | null {
  if (busy) return "Đang có thao tác quy cách đo. Vui lòng chờ.";
  if (!dbConnected) return "Cơ sở dữ liệu chưa sẵn sàng.";
  if (!plcConnected) return "PLC chưa kết nối.";
  if (!recipe?.configured || recipe.recipeRev <= 0) return "Quy cách đo chưa được thiết lập và lưu.";
  if (dirty) return "Cần lưu các thay đổi trước khi nạp PLC.";
  if (recipeErrors(recipe).length) return "Quy cách đo đã lưu chưa hợp lệ.";
  return null;
}

export const recipeApi = {
  list: () => invoke<RecipeSummary[]>("recipe_list"),
  customers: () => invoke<string[]>("customer_list"),
  createCustomer: (name: string) => invoke<void>("customer_create", { name }),
  deleteCustomer: (name: string) => invoke<void>("customer_delete", { name }),
  create: (customer: string, sku: string) => invoke<RecipeSummary>("recipe_create", { customer, sku }),
  deleteSku: (sku: string) => invoke<void>("recipe_delete", { sku }),
  onChanged: (cb: () => void) => listen<null>("recipe://changed", cb),
  get: (sku: string) => invoke<Recipe>("recipe_get", { sku }),
  save: (recipe: Recipe) => invoke<Recipe>("recipe_save", {
    recipe: { sku: recipe.sku, recipeRev: recipe.recipeRev, clubType: recipe.clubType, clubLengthMm: recipe.clubLengthMm, stations: recipe.stations },
  }),
  apply: (sku: string, recipeRev: number) => invoke<RecipeTransferReport>("recipe_apply", { sku, recipeRev }),
};

const real = (value: number | null | undefined): value is number => value != null && Number.isFinite(value) && Number.isFinite(Math.fround(value));
export const recipeCommonValid = (recipe: Recipe) => [1, 2].includes(recipe.clubType ?? 0)
  && Number.isInteger(recipe.clubLengthMm) && (recipe.clubLengthMm ?? 0) > 0 && recipe.clubLengthMm! <= 32767;

export function recipeErrors(recipe: Recipe): string[] {
  const errors: string[] = [];
  const invalidSku = skuValidationError(recipe.sku);
  if (invalidSku) errors.push(invalidSku);
  if (!recipeCommonValid(recipe)) errors.push("Chọn loại gậy và nhập chiều dài nguyên dương (mm, số nguyên).");
  for (const name of ["butt", "tip"] as const) {
    const s = recipe.stations[name];
    const label = name === "butt" ? "TIP" : "BUTT";
    if (s.points.length !== 10) errors.push(`${label}: phải có đúng 10 vị trí cấu hình.`);
    if (!real(s.load) || Math.fround(s.load) <= 0) errors.push(`${label}: nhập lực chung lớn hơn 0 (g).`);
    s.points.forEach((p, i) => {
      for (const [value, max, field] of [[p.posLinear, 1300, "tịnh tiến"], [p.posPressFixed, 80, "đè cố định"], [p.posForce, 400, "đo lực"]] as const) {
        if (value != null && (!real(value) || value < 0 || value > max)) errors.push(`${label}, vị trí ${i}: ${field} phải từ 0 đến ${max} mm.`);
      }
      if ([p.bendMin, p.bendMax].some(v => v != null && !real(v))) errors.push(`${label}, vị trí ${i}: ngưỡng độ cong phải là số REAL hợp lệ.`);
      if (i >= 1 && i <= (name === "butt" ? 4 : 1)
        && [p.posLinear, p.posPressFixed, p.posForce, p.bendMin, p.bendMax].some(v => v == null)) errors.push(`${label}, vị trí ${i}: vui lòng nhập đủ ba vị trí và hai ngưỡng độ cong.`);
    });
  }
  return errors;
}

/** Recipe position indexes are distinct from measurement point numbers. */
export function recipePositionLabel(station: StationName, index: number) {
  if (index === 0) return "Gốc";
  if (station === "butt") return ["", "T0", "T4", "T8", "T12", "Điểm đầu quẹt mực OK", "Điểm kết thúc gậy", "Điểm đầu quẹt mực NG"][index] ?? `P${index}`;
  return index === 1 ? "BUTT" : `P${index}`;
}
