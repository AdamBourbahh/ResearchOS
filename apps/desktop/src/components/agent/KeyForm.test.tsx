import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

const ipc = vi.hoisted(() => ({ agentKeySet: vi.fn(), agentKeyDelete: vi.fn(), agentProviders: vi.fn() }));
vi.mock("../../ipc/agents", () => ipc);

import { useAgent } from "../../stores/agent";
import { KeyForm } from "./KeyForm";

const SECRET = "sk-test-SECRET-123456";

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.agentKeySet.mockResolvedValue(undefined);
  ipc.agentProviders.mockResolvedValue([]);
  localStorage.clear();
  useAgent.getState().reset();
});

it("sends the key once, clears the input and never keeps it in state or storage", async () => {
  render(<KeyForm providerId="anthropic" label="Anthropic" hasKey={false} />);
  const input = screen.getByLabelText(/api key/i) as HTMLInputElement;
  expect(input.type).toBe("password");
  fireEvent.change(input, { target: { value: SECRET } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  expect(input.value).toBe("");
  await waitFor(() => expect(ipc.agentKeySet).toHaveBeenCalledWith("anthropic", SECRET));
  await waitFor(() => expect(ipc.agentProviders).toHaveBeenCalled());
  expect(JSON.stringify(useAgent.getState(), (_k, v: unknown) => (typeof v === "function" ? undefined : v))).not.toContain(SECRET);
  expect(JSON.stringify({ ...localStorage })).not.toContain(SECRET);
  expect(document.body.innerHTML).not.toContain(SECRET);
});

it("shows only a stored marker when a key exists, with no key text", () => {
  render(<KeyForm providerId="anthropic" label="Anthropic" hasKey />);
  expect(screen.getByText(/Key stored/)).toBeInTheDocument();
  expect(screen.queryByLabelText(/api key/i)).toBeNull();
});

it("removes a stored key through the store", async () => {
  ipc.agentKeyDelete.mockResolvedValue(undefined);
  render(<KeyForm providerId="openai" label="OpenAI" hasKey />);
  fireEvent.click(screen.getByRole("button", { name: "Remove" }));
  await waitFor(() => expect(ipc.agentKeyDelete).toHaveBeenCalledWith("openai"));
});
