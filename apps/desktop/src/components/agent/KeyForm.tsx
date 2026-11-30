import { useState, type FormEvent } from "react";
import { useAgent } from "../../stores/agent";

/**
 * Write-only key entry. The typed key lives in this component's state only until submit,
 * is cleared before the request is sent, and is never echoed back: the UI only learns `hasKey`.
 */
export function KeyForm({ providerId, label, hasKey }: { providerId: string; label: string; hasKey: boolean }) {
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [replacing, setReplacing] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const key = value.trim();
    if (key === "" || busy) return;
    setValue("");
    setBusy(true);
    const ok = await useAgent.getState().saveKey(providerId, key);
    setBusy(false);
    if (ok) setReplacing(false);
  };

  if (hasKey && !replacing) {
    return (
      <div className="flex items-center gap-2 text-xs">
        <span className="text-ok">Key stored {"✓"}</span>
        <button type="button" className="text-dim underline-offset-2 hover:text-fg hover:underline" onClick={() => setReplacing(true)}>Replace</button>
        <button type="button" className="text-dim underline-offset-2 hover:text-err hover:underline" onClick={() => void useAgent.getState().deleteKey(providerId)}>Remove</button>
      </div>
    );
  }
  return (
    <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-1.5" autoComplete="off">
      <label className="flex flex-col gap-1 text-xs text-dim">
        {label} API key
        <input
          type="password"
          name={`key-${providerId}`}
          autoComplete="off"
          spellCheck={false}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder="Paste key"
          className="rounded border border-line-strong bg-bg px-2 py-1 font-mono text-sm text-fg focus:border-accent"
        />
      </label>
      <div className="flex items-center gap-2">
        <button type="submit" disabled={busy || value.trim() === ""} className="rounded border border-accent px-2 py-0.5 text-xs text-accent hover:bg-accent-dim disabled:opacity-40">Save</button>
        {replacing && <button type="button" onClick={() => setReplacing(false)} className="text-xs text-dim hover:text-fg">Cancel</button>}
        <span className="text-2xs text-faint">Goes to the OS keychain; never shown again.</span>
      </div>
    </form>
  );
}
