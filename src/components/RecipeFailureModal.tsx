import { Modal } from "antd";
import { recipeFailure } from "../lib/recipeFailure";
import "./RecipeFailureModal.css";

export function useRecipeFailureModal() {
  const [modal, holder] = Modal.useModal();
  const show = (sku: string, error: unknown, fallbackTitle?: string) => {
    const failure = recipeFailure(error, fallbackTitle);
    const compare = failure.registers.some(row => row.expected !== null);
    modal.error({
      centered: true, width: 560, title: failure.title, okText: "Đã hiểu",
      content: <div className="recipe-failure">
        <p><strong>SKU: {sku}</strong></p>
        <p>{failure.message}</p>
        {failure.writeRange && <p>Vùng ghi liên quan: <strong className="recipe-failure-affected">{failure.writeRange}</strong></p>}
        {failure.registers.length > 0 && <table>
          <caption>{failure.evidenceLabel}</caption>
          <thead><tr><th>Thanh ghi</th><th>Tên</th>{compare && <th>Yêu cầu</th>}<th>{compare ? "Thực tế" : "Giá trị"}</th></tr></thead>
          <tbody>{failure.registers.map(row => <tr key={row.address}>
            <td>{row.address}</td><td>{row.name}</td>{compare && <td>{row.expected ?? "—"}</td>}
            <td className={row.affected ? "recipe-failure-affected" : undefined}>{row.value ?? "Không đọc được"}</td>
          </tr>)}</tbody>
        </table>}
        <p>{failure.guidance}</p>
      </div>,
    });
  };
  return { show, holder };
}
