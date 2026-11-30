// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import Login from "./Login";

const { login } = vi.hoisted(() => ({ login: vi.fn() }));
vi.mock("../../app/AuthProvider", () => ({ useAuth: () => ({ login, error: "" }) }));
let root: Root;
let container: HTMLDivElement;
const close = vi.fn();
beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  Object.defineProperty(window, "matchMedia", { configurable: true, value: () => ({
    matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {},
  }) });
  vi.clearAllMocks();
  container = document.createElement("div"); document.body.append(container); root = createRoot(container);
  await act(async () => { root.render(<Login onClose={close} />); });
});
afterEach(async () => { await act(async () => { root.unmount(); }); container.remove(); });

async function submit() {
  await act(async () => {
    const inputs = document.querySelectorAll<HTMLInputElement>(".ant-modal input");
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    ["leader", "password"].forEach((value, index) => {
      setter.call(inputs[index], value);
      inputs[index].dispatchEvent(new Event("input", { bubbles: true }));
    });
    document.querySelector(".ant-modal form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await new Promise(resolve => setTimeout(resolve, 30));
  });
}

it("allows cancellation without attempting login", async () => {
  await act(async () => { document.querySelector<HTMLButtonElement>(".ant-modal-close")!.click(); });
  expect(close).toHaveBeenCalledOnce(); expect(login).not.toHaveBeenCalled();
});

it("keeps the dialog open after invalid credentials and clears the password", async () => {
  login.mockRejectedValue(new Error("Sai mật khẩu"));
  await submit();
  expect(login).toHaveBeenCalledWith("leader", "password");
  expect(close).not.toHaveBeenCalled();
  expect(document.body.textContent).toContain("Sai mật khẩu");
  expect(document.querySelector<HTMLInputElement>('input[type="password"]')!.value).toBe("");
});

it("closes after successful login without navigating", async () => {
  login.mockResolvedValue(undefined);
  const location = window.location.href;
  await submit();
  expect(login).toHaveBeenCalledWith("leader", "password");
  expect(close).toHaveBeenCalledOnce(); expect(window.location.href).toBe(location);
});
