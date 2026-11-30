import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useRef, useState } from "react";
import { relTime } from "../../lib/format";
import { useAgent } from "../../stores/agent";
import { useCli } from "../../stores/cli";
import { usePanes } from "../../stores/panes";
import { KeyForm } from "./KeyForm";

const ROW_H = 40;
const field = "rounded border border-line-strong bg-bg px-2 py-1 text-sm text-fg focus:border-accent";

function NewChat({ onDone }: { onDone: () => void }) {
  const providers = useAgent((s) => s.providers);
  const [pid, setPid] = useState("");
  const [model, setModel] = useState("");
  const provider = providers.find((p) => p.id === pid) ?? providers[0];
  const models = provider?.models ?? [];
  const chosen = models.find((m) => m.id === model)?.id ?? models[0]?.id ?? "";
  const keyMissing = !!provider && provider.needsKey && !provider.hasKey;

  return (
    <div className="flex flex-col gap-2 border-b border-line bg-raised px-3 py-2.5">
      {providers.length === 0 ? (
        <p className="text-xs text-faint">No providers available.</p>
      ) : (
        <>
          <label className="flex flex-col gap-1 text-xs text-dim">
            Provider
            <select aria-label="Provider" className={field} value={provider?.id ?? ""} onChange={(e) => { setPid(e.target.value); setModel(""); }}>
              {providers.map((p) => (
                <option key={p.id} value={p.id}>{p.label}{p.needsKey && !p.hasKey ? " (no key)" : ""}</option>
              ))}
            </select>
          </label>
          <label className="flex flex-col gap-1 text-xs text-dim">
            Model
            <select aria-label="Model" className={field} value={chosen} onChange={(e) => setModel(e.target.value)}>
              {models.map((m) => (
                <option key={m.id} value={m.id}>{m.label}</option>
              ))}
            </select>
          </label>
          {provider && provider.needsKey && <KeyForm key={provider.id} providerId={provider.id} label={provider.label} hasKey={provider.hasKey} />}
          <div className="flex gap-2">
            <button
              type="button"
              disabled={!provider || chosen === "" || keyMissing}
              onClick={() => {
                if (provider) void useAgent.getState().newChat(provider.id, chosen).then(onDone);
              }}
              className="rounded-md bg-accent px-2.5 py-1 text-xs font-medium text-accent-fg hover:opacity-90 disabled:opacity-40"
            >
              Start chat
            </button>
            <button type="button" onClick={onDone} className="rounded-md px-2 py-1 text-xs text-dim hover:text-fg">Cancel</button>
          </div>
        </>
      )}
    </div>
  );
}

function Sessions() {
  const sessions = useAgent((s) => s.sessions);
  const activeId = useAgent((s) => s.activeId);
  const parent = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({ count: sessions.length, getScrollElement: () => parent.current, estimateSize: () => ROW_H, overscan: 10, initialRect: { width: 240, height: 400 } });

  if (sessions.length === 0) return <p className="px-3 py-3 text-xs text-faint">No chats yet. Start one above.</p>;
  return (
    <div ref={parent} role="listbox" aria-label="Chats" className="min-h-0 flex-1 overflow-auto">
      <div style={{ height: v.getTotalSize(), position: "relative" }}>
        {v.getVirtualItems().map((vi) => {
          const s = sessions[vi.index];
          if (!s) return null;
          const active = s.id === activeId;
          return (
            <button
              key={s.id}
              type="button"
              role="option"
              aria-selected={active}
              onClick={() => void useAgent.getState().select(s.id)}
              style={{ position: "absolute", top: 0, left: 0, width: "100%", height: ROW_H, transform: `translateY(${vi.start}px)` }}
              className={`flex flex-col justify-center px-3 text-left ${active ? "bg-accent-dim" : "hover:bg-hover"}`}
            >
              <span className="truncate text-sm">{s.title || "Untitled chat"}</span>
              <span className="flex gap-2 truncate font-mono text-2xs tabular-nums text-faint">
                <span className="truncate">{s.model}</span>
                <span>{s.messages} msg</span>
                <span className="ml-auto shrink-0">{relTime(s.updated)}</span>
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}

function CliAgents() {
  const templates = useCli((s) => s.templates);
  useEffect(() => {
    void useCli.getState().load();
  }, []);
  return (
    <section aria-label="CLI agents" className="shrink-0 border-t border-line">
      <h3 className="px-3 pb-1 pt-2 text-xs font-medium text-dim">CLI agents</h3>
      {templates.length === 0 && <p className="px-3 pb-2 text-xs text-faint">No CLI templates.</p>}
      <ul className="pb-1">
        {templates.map((t) => (
          <li key={t.id}>
            <button
              type="button"
              disabled={!t.available}
              onClick={() => usePanes.getState().showCli(t.id)}
              title={t.available ? t.terminal.join(" ") : "Not found on PATH"}
              className="flex w-full items-center gap-2 px-3 py-1 text-left text-sm hover:bg-hover disabled:opacity-50 disabled:hover:bg-transparent"
            >
              <span className={`size-1.5 shrink-0 rounded-full ${t.available ? "bg-ok" : "bg-faint"}`} aria-hidden="true" />
              <span className="min-w-0 flex-1 truncate">{t.label}</span>
              <span className="shrink-0 font-mono text-2xs text-faint">{!t.available ? "not installed" : t.trusted ? "trusted" : "needs trust"}</span>
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

export function SessionRail() {
  const nonce = useAgent((s) => s.newChatNonce);
  const [creating, setCreating] = useState(nonce > 0);
  useEffect(() => {
    if (nonce > 0) setCreating(true);
  }, [nonce]);
  return (
    <div className="flex h-full min-h-0 flex-col bg-surface">
      <div className="flex shrink-0 items-center justify-between border-b border-line px-3 py-1.5">
        <h3 className="text-xs font-medium text-dim">Chats</h3>
        <button type="button" onClick={() => setCreating(true)} aria-expanded={creating} className="rounded border border-line-strong px-2 py-0.5 text-xs hover:bg-hover">New chat</button>
      </div>
      {creating && <NewChat onDone={() => setCreating(false)} />}
      <Sessions />
      <CliAgents />
    </div>
  );
}
