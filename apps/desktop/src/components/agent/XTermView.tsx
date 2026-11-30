import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type ITheme } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useRef } from "react";
import type { CliTemplate } from "../../bindings/CliTemplate";
import { cliKill, cliResize, cliSpawn, cliWrite } from "../../ipc/agents";
import { createOutputSink } from "../../lib/cliOutput";
import { useTheme } from "../../stores/theme";
import { reportError } from "../../stores/toast";

export const RESIZE_DEBOUNCE_MS = 100;

const css = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

/** Terminal colours come from the app tokens so dark and light both match the shell. */
export function termTheme(): ITheme {
  return {
    background: css("--color-bg"),
    foreground: css("--color-fg"),
    cursor: css("--color-accent"),
    cursorAccent: css("--color-bg"),
    selectionBackground: css("--color-accent-dim"),
    black: css("--color-surface"),
    brightBlack: css("--color-faint"),
    red: css("--color-err"),
    green: css("--color-ok"),
    yellow: css("--color-warn"),
    blue: css("--color-kind-paper"),
    magenta: css("--color-kind-sota"),
    cyan: css("--color-kind-run"),
    white: css("--color-dim"),
    brightWhite: css("--color-fg"),
  };
}

interface Props {
  template: CliTemplate;
  onExit: (code: number | null) => void;
}

/** Owns one PTY session: spawn on mount, kill on unmount. Remount (key) to restart. */
export default function XTermView({ template, onExit }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const exit = useRef(onExit);
  exit.current = onExit;
  const theme = useTheme((s) => s.theme);
  const term = useRef<Terminal | null>(null);

  useEffect(() => {
    if (term.current) term.current.options.theme = termTheme();
  }, [theme]);

  useEffect(() => {
    const el = host.current;
    if (!el) return;
    const t = new Terminal({
      fontFamily: css("--font-mono") || "monospace",
      fontSize: 12,
      cursorBlink: true,
      scrollback: 5000,
      theme: termTheme(),
    });
    const fit = new FitAddon();
    t.loadAddon(fit);
    t.open(el);
    try {
      fit.fit();
    } catch {
      /* host not measurable yet; the ResizeObserver fits once it is */
    }
    term.current = t;

    let pid: number | null = null;
    let exited = false;
    let disposed = false;
    const sink = createOutputSink((d) => t.write(d));

    const input = t.onData((d) => {
      if (pid !== null && !exited) void cliWrite(pid, d).catch(reportError);
    });
    let resizeTimer: ReturnType<typeof setTimeout> | undefined;
    const sendSize = t.onResize(({ cols, rows }) => {
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(() => {
        if (pid !== null && !exited) void cliResize(pid, cols, rows).catch(reportError);
      }, RESIZE_DEBOUNCE_MS);
    });
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(() => {
      try {
        fit.fit();
      } catch {
        /* hidden pane: keep the previous size */
      }
    }) : null;
    observer?.observe(el);

    void cliSpawn({ templateId: template.id, mode: "terminal", prompt: null, cols: t.cols, rows: t.rows }, (ev) => {
      if (ev.type === "output") sink.push(ev.data);
      else if (ev.type === "exited") {
        exited = true;
        sink.flush();
        if (!disposed) exit.current(ev.code);
      }
    }).then(
      (id) => {
        if (disposed || exited) {
          if (disposed && !exited) void cliKill(id).catch(() => undefined);
          return;
        }
        pid = id;
        t.focus();
      },
      (e) => {
        if (!disposed) {
          reportError(e);
          exit.current(null);
        }
      },
    );

    return () => {
      disposed = true;
      clearTimeout(resizeTimer);
      observer?.disconnect();
      input.dispose();
      sendSize.dispose();
      sink.dispose();
      if (pid !== null && !exited) void cliKill(pid).catch(() => undefined);
      t.dispose();
      term.current = null;
    };
  }, [template.id]);

  return <div ref={host} role="application" aria-label={`${template.label} terminal`} className="h-full w-full overflow-hidden bg-bg p-1.5" />;
}
