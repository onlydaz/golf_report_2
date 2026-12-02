export interface RegisterEvidence {
  address: string;
  name: string;
  value: string | null;
  expected: string | null;
  affected: boolean;
}

export interface RecipeFailure {
  code: string;
  title: string;
  message: string;
  guidance: string;
  registers: RegisterEvidence[];
  evidenceLabel: string;
  writeRange: string | null;
}

/** Validate the IPC envelope only. All diagnosis and operator text come from Rust. */
export function recipeFailure(value: unknown, fallbackTitle = "Nạp công thức chưa thành công"): RecipeFailure {
  const failure = value && typeof value === "object" && "failure" in value ? value.failure : undefined;
  if (failure && typeof failure === "object"
    && "code" in failure && typeof failure.code === "string"
    && "title" in failure && typeof failure.title === "string"
    && "message" in failure && typeof failure.message === "string"
    && "guidance" in failure && typeof failure.guidance === "string"
    && "evidenceLabel" in failure && typeof failure.evidenceLabel === "string"
    && "writeRange" in failure && (failure.writeRange === null || typeof failure.writeRange === "string")
    && "registers" in failure && Array.isArray(failure.registers)
    && failure.registers.every(row => row && typeof row === "object"
      && typeof row.address === "string" && typeof row.name === "string"
      && (row.value === null || typeof row.value === "string")
      && (row.expected === null || typeof row.expected === "string") && typeof row.affected === "boolean")) {
    return failure as RecipeFailure;
  }
  return {
    code: "response_unavailable", title: fallbackTitle,
    message: "Không nhận được kết quả thao tác từ backend.",
    guidance: "Kiểm tra kết nối và Nhật ký; chưa đủ bằng chứng xác nhận SKU.",
    registers: [],
    evidenceLabel: "Chưa có dữ liệu tại bước lỗi", writeRange: null,
  };
}
