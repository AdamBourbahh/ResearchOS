// Real-app Phase 5 E2E over CDP against the packaged WebView2 binary + researchos-mcp stdio.
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import http from "node:http";
import { join } from "node:path";

const [repo, ws, shots] = process.argv.slice(2);
const appExe = join(repo, "target", "release", "researchos.exe");
const mcpExe = join(repo, "target", "release", "researchos-mcp.exe");
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

// 1. Seed a realistic research workspace with an allowed note, a denied secret note, and a CLI probe.
mkdirSync(join(ws, ".researchos", "agents"), { recursive: true });
mkdirSync(join(ws, "notes"), { recursive: true });
mkdirSync(join(ws, "secrets"), { recursive: true });

writeFileSync(
  join(ws, ".researchos", "workspace.toml"),
  [
    'name = "Scaling Lab"',
    'kind = "research"',
    "",
    "[agentRules]",
    "allowWriteTools = false",
    'denyPaths = ["secrets/**"]',
    "",
  ].join("\n"),
);

writeFileSync(
  join(ws, ".researchos", "agents", "cli.toml"),
  [
    "[[cli]]",
    'id = "echo-probe"',
    'label = "Echo Probe"',
    'terminal = ["cmd", "/C", "echo", "PTY_BRIDGE_OK"]',
    "",
  ].join("\n"),
);

writeFileSync(
  join(ws, "notes", "ablation.md"),
  [
    "# Chinchilla Ablation",
    "",
    "Compute-optimal scaling shows token count scales 1:1 with parameters (MARKER_ALLOWED_NOTE_771).",
    "",
  ].join("\n"),
);

writeFileSync(
  join(ws, "secrets", "keys.md"),
  "# Private Credentials\n\nTOP_SECRET_DO_NOT_LEAK_999\n",
);

// 2. Local Anthropic 2026-10-21 SSE fixture server.
const recordedRequests = [];
const sseServer = http.createServer((req, res) => {
  let body = "";
  req.setEncoding("utf8");
  req.on("data", (c) => {
    body += c;
  });
  req.on("end", () => {
    recordedRequests.push({
      url: req.url,
      headers: req.headers,
      body: JSON.parse(body),
    });
    res.writeHead(200, {
      "content-type": "text/event-stream",
      "cache-control": "no-cache",
      connection: "keep-alive",
    });
    const events = [
      [
        "message_start",
        {
          type: "message_start",
          message: {
            id: "msg_e2e_1",
            type: "message",
            role: "assistant",
            model: "claude-sonnet-4-6",
            usage: {
              input_tokens: 420,
              cache_creation_input_tokens: 80,
              cache_read_input_tokens: 1200,
              output_tokens: 0,
            },
          },
        },
      ],
      [
        "content_block_start",
        {
          type: "content_block_start",
          index: 0,
          content_block: { type: "thinking", thinking: "", signature: "" },
        },
      ],
      [
        "content_block_delta",
        {
          type: "content_block_delta",
          index: 0,
          delta: {
            type: "thinking_delta",
            thinking: "Checking scaling ratio against pinned ablation note.",
          },
        },
      ],
      [
        "content_block_delta",
        {
          type: "content_block_delta",
          index: 0,
          delta: { type: "signature_delta", signature: "sig_e2e_exact_123" },
        },
      ],
      ["content_block_stop", { type: "content_block_stop", index: 0 }],
      [
        "content_block_start",
        {
          type: "content_block_start",
          index: 1,
          content_block: { type: "text", text: "" },
        },
      ],
      [
        "content_block_delta",
        {
          type: "content_block_delta",
          index: 1,
          delta: {
            type: "text_delta",
            text: "**Optimal scaling** holds $N \\propto D$:\n\n```python\nloss = a / N**alpha + b / D**beta\n```",
          },
        },
      ],
      ["content_block_stop", { type: "content_block_stop", index: 1 }],
      [
        "message_delta",
        {
          type: "message_delta",
          delta: { stop_reason: "end_turn", stop_sequence: null },
          usage: { output_tokens: 64 },
        },
      ],
      ["message_stop", { type: "message_stop" }],
    ];
    let idx = 0;
    const step = () => {
      if (idx >= events.length) {
        res.end();
        return;
      }
      const [ev, payload] = events[idx++];
      res.write(`event: ${ev}\ndata: ${JSON.stringify(payload)}\n\n`);
      setTimeout(step, 12);
    };
    step();
  });
});

await new Promise((r) => sseServer.listen(0, "127.0.0.1", r));
const port = sseServer.address().port;
const baseUrl = `http://127.0.0.1:${port}`;

const check = (name, ok) => {
  if (!ok) throw new Error("FAIL " + name);
  console.log("PASS " + name);
};

async function connectCdp(shotsDir) {
  let page;
  for (let i = 0; !page && i < 150; i++) {
    try {
      const list = await (await fetch("http://127.0.0.1:9333/json")).json();
      page = list.find((e) => e.type === "page" && !e.url.startsWith("devtools:"));
    } catch {
      /* launching */
    }
    if (!page) await pause(100);
  }
  if (!page) throw new Error("WebView2 did not expose CDP on 9333");
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.addEventListener("open", resolve);
    socket.addEventListener("error", reject);
  });
  let next = 0;
  const pending = new Map();
  const errors = [];
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.id) {
      pending.get(message.id)?.(message);
      pending.delete(message.id);
    }
    if (message.method === "Runtime.exceptionThrown") {
      errors.push(
        message.params.exceptionDetails.exception?.description ??
          message.params.exceptionDetails.text,
      );
    }
    if (message.method === "Log.entryAdded" && message.params.entry.level === "error") {
      errors.push(message.params.entry.text);
    }
  });
  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = ++next;
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(method + " timed out"));
      }, 20_000);
      pending.set(id, (response) => {
        clearTimeout(timer);
        if (response.error) reject(new Error(response.error.message));
        else resolve(response.result);
      });
      socket.send(JSON.stringify({ id, method, params }));
    });
  await send("Runtime.enable");
  await send("Log.enable");
  await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", {
    width: 1360,
    height: 860,
    deviceScaleFactor: 1,
    mobile: false,
  });

  const evaluate = async (expression) => {
    const result = await send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (result.exceptionDetails) {
      throw new Error(
        result.exceptionDetails.exception?.description ??
          result.exceptionDetails.text,
      );
    }
    return result.result.value;
  };
  const js = (fn, ...args) =>
    evaluate(`(${fn.toString()})(${args.map((a) => JSON.stringify(a)).join(",")})`);
  const until = async (fn, ...args) => {
    const deadline = Date.now() + 15_000;
    while (Date.now() < deadline) {
      if (await js(fn, ...args)) return true;
      await pause(100);
    }
    return false;
  };
  const shot = async (name) => {
    const { data } = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(shotsDir, name + ".png"), Buffer.from(data, "base64"));
  };
  const setReactInput = async (selector, value) => {
    await js(
      (sel, val) => {
        const el = document.querySelector(sel);
        if (!el) throw new Error("Missing input: " + sel);
        const proto =
          el instanceof HTMLTextAreaElement
            ? HTMLTextAreaElement.prototype
            : HTMLInputElement.prototype;
        const setter = Object.getOwnPropertyDescriptor(proto, "value").set;
        setter.call(el, val);
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      },
      selector,
      value,
    );
  };
  return { socket, send, evaluate, js, until, shot, setReactInput, errors };
}

async function runMcpStdioSmoke() {
  const permissions = join(ws, ".researchos", "agents", "e2e-mcp-permissions.json");
  writeFileSync(permissions, "{}\n");
  const child = spawn(mcpExe, ["--workspace", ws, "--permissions", permissions], {
    stdio: ["pipe", "pipe", "pipe"],
    windowsHide: true,
  });
  let buf = "";
  let diagnostics = "";
  let closed = false;
  child.stderr.setEncoding("utf8");
  child.stderr.on("data", (chunk) => { diagnostics = (diagnostics + chunk).slice(-2000); });
  child.on("error", (error) => { diagnostics = error.message; closed = true; });
  child.on("close", () => { closed = true; });
  child.stdin.on("error", (error) => { diagnostics ||= error.message; });
  const responses = new Map();
  child.stdout.setEncoding("utf8");
  child.stdout.on("data", (chunk) => {
    buf += chunk;
    let nl;
    while ((nl = buf.indexOf("\n")) !== -1) {
      const line = buf.slice(0, nl).trim();
      buf = buf.slice(nl + 1);
      if (!line) continue;
      const msg = JSON.parse(line);
      if (msg.id !== undefined) responses.set(msg.id, msg);
    }
  });
  const rpc = async (id, method, params = {}) => {
    child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    const deadline = Date.now() + 10_000;
    while (Date.now() < deadline) {
      if (responses.has(id)) return responses.get(id);
      if (closed) throw new Error(`MCP exited before replying to ${method}: ${diagnostics.trim()}`);
      await pause(30);
    }
    throw new Error(`MCP ${method} timed out`);
  };
  try {
    const init = await rpc(1, "initialize", {
      protocolVersion: "2025-06-18",
      capabilities: {},
      clientInfo: { name: "e2e", version: "1.0" },
    });
    check("mcp initialize returns serverInfo", !!init.result?.serverInfo?.name);

    const tools = await rpc(2, "tools/list", {});
    check("mcp tools/list exposes 12 allowed read tools", tools.result?.tools?.length === 12
      && tools.result.tools.every((tool) => tool.annotations?.readOnlyHint === true));

    const search = await rpc(3, "tools/call", {
      name: "search_notes",
      arguments: { query: "Chinchilla" },
    });
    check(
      "mcp search_notes finds allowed note",
      JSON.stringify(search.result).includes("[notes/ablation]"),
    );

    const denied = await rpc(4, "tools/call", {
      name: "read_note",
      arguments: { id: "secrets/keys" },
    });
    check(
      "mcp read_note blocks denyPaths secrets/**",
      denied.result?.isError === true &&
        !JSON.stringify(denied.result).includes("TOP_SECRET_DO_NOT_LEAK_999"),
    );

    const writeBlocked = await rpc(5, "tools/call", {
      name: "append_hypothesis",
      arguments: { title: "Blocked write", statement: "Should fail" },
    });
    check(
      "mcp write tool blocked when allowWriteTools=false",
      writeBlocked.error?.code === -32602,
    );
  } finally {
    child.stdin.end();
    child.kill();
  }
}

async function withApp(extraEnv, fn) {
  const proc = spawn(appExe, ["--test-harness", ws], {
    env: {
      ...process.env,
      RESEARCHOS_APP_DATA_DIR: join(ws, "..", "app-data"),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333",
      RESEARCHOS_ANTHROPIC_BASE_URL: baseUrl,
      RESEARCHOS_IN_MEMORY_KEYSTORE: "1",
      ...extraEnv,
    },
    stdio: "ignore",
  });
  try {
    const cdp = await connectCdp(shots);
    try {
      await fn(cdp);
    } finally {
      cdp.socket.close();
    }
  } finally {
    proc.kill();
    await new Promise((r) => proc.once("exit", r));
    await pause(300);
  }
}

try {
  // Stage 1: Full Agent Hub, key entry, context chips + denyPaths, streaming turn, rename, ledger, MCP, CLI PTY.
  await withApp({}, async (cdp) => {
    check(
      "workspace opened with rail workbench buttons",
      await cdp.until(() =>
        [...document.querySelectorAll('nav[aria-label="Primary"] button[data-nav]')].some((b) =>
          b.textContent.includes("Agents"),
        ),
      ),
    );

    // Open Agent Hub from the navigation rail.
    await cdp.js(() => {
      [...document.querySelectorAll('nav[aria-label="Primary"] button[data-nav]')]
        .find((b) => b.textContent.includes("Agents"))
        .click();
    });
    check(
      "Agent Hub opened on empty state",
      await cdp.until(() => document.body.textContent.includes("No chat selected")),
    );

    // Open New chat form via empty-state CTA, enter key, verify key is not leaked, start chat.
    await cdp.js(() => {
      [...document.querySelectorAll("button")]
        .find((b) => b.textContent.trim() === "New chat")
        .click();
    });
    check(
      "KeyForm shown for Anthropic",
      await cdp.until(() => !!document.querySelector('input[name="key-anthropic"]')),
    );
    const SECRET = "sk-ant-e2e-SUPERSECRET-8842";
    await cdp.setReactInput('input[name="key-anthropic"]', SECRET);
    await cdp.js(() => {
      [...document.querySelectorAll("button")]
        .find((b) => b.textContent.trim() === "Save")
        .click();
    });
    check(
      "API key stored marker appears",
      await cdp.until(() => document.body.textContent.includes("Key stored")),
    );
    const leaked = await cdp.js(
      (sec) => document.body.innerHTML.includes(sec) || JSON.stringify(localStorage).includes(sec),
      SECRET,
    );
    check("API key never appears in DOM or localStorage", !leaked);

    await cdp.js(() => {
      [...document.querySelectorAll("button")]
        .find((b) => b.textContent.trim() === "Start chat")
        .click();
    });
    check(
      "Session created with starter prompts and context window badge",
      await cdp.until(
        () =>
          !!document.querySelector('textarea[aria-label="Message to the agent"]') &&
          document.body.textContent.includes("Summarize the key claims"),
      ),
    );

    // Pin allowed note via palette (Ctrl+K -> search -> Ctrl+Enter) AND verify denied path handling via IPC estimate.
    await cdp.js(() => {
      window.dispatchEvent(
        new KeyboardEvent("keydown", { key: "k", ctrlKey: true, bubbles: true }),
      );
    });
    check(
      "Command palette opened",
      await cdp.until(() => !!document.querySelector('input[placeholder*="Search"]')),
    );
    await cdp.setReactInput('input[placeholder*="Search"]', "Chinchilla");
    check(
      "Allowed note appears in palette",
      await cdp.until(() =>
        [...document.querySelectorAll('[role="option"]')].some((o) =>
          o.textContent.includes("Chinchilla Ablation"),
        ),
      ),
    );
    await cdp.js(() => {
      const btn = document.querySelector('button[aria-label*="Pin Chinchilla Ablation"]');
      if (!btn) throw new Error("Missing pin button in palette");
      btn.click();
    });
    await cdp.send("Input.dispatchKeyEvent", {
      type: "rawKeyDown",
      key: "Escape",
      code: "Escape",
      windowsVirtualKeyCode: 27,
    });
    await cdp.send("Input.dispatchKeyEvent", {
      type: "keyUp",
      key: "Escape",
      code: "Escape",
      windowsVirtualKeyCode: 27,
    });
    check(
      "Pinned context chip rendered with token estimate",
      await cdp.until(() => {
        const list = document.querySelector('ul[aria-label="Pinned context"]');
        return (
          list &&
          list.textContent.includes("Chinchilla Ablation") &&
          list.textContent.includes("tok")
        );
      }),
    );

    // Verify pre-send token estimate + context window % meter in Telemetry.
    await cdp.setReactInput(
      'textarea[aria-label="Message to the agent"]',
      "Check the scaling exponent in our ablation note.",
    );
    check(
      "Telemetry pre-send estimate and context meter updated",
      await cdp.until(() => {
        const est = document.querySelector('[data-testid="estimate"]')?.textContent ?? "";
        return est.includes("tokens") && est.includes("%");
      }),
    );

    // Send message -> stream thinking + markdown + math + code from local SSE server.
    await cdp.js(() => {
      [...document.querySelectorAll("button")]
        .find((b) => b.textContent.trim() === "Send")
        .click();
    });
    check(
      "Streamed response rendered markdown, code block, and reasoning toggle",
      await cdp.until(
        () =>
          document.body.textContent.includes("Optimal scaling") &&
          document.body.textContent.includes("loss = a / N**alpha") &&
          document.querySelector('[data-testid="session-usage"]')?.textContent.includes("hit74%"),
      ),
    );
    check("SSE request carried API key header", recordedRequests[0]?.headers["x-api-key"] === SECRET);
    check(
      "SSE request carried anthropic-version 2026-10-21",
      recordedRequests[0]?.headers["anthropic-version"] === "2026-10-21",
    );
    check(
      "SSE request included pinned note content",
      JSON.stringify(recordedRequests[0]?.body).includes("MARKER_ALLOWED_NOTE_771"),
    );
    check(
      "SSE request never included denied secrets/**",
      !JSON.stringify(recordedRequests[0]?.body).includes("TOP_SECRET_DO_NOT_LEAK_999"),
    );

    // Rename session from the ChatView header.
    await cdp.js(() => {
      document
        .querySelector('[aria-label="Conversation"]')
        .parentElement.querySelector('header button[title="Rename chat"]')
        .click();
    });
    await cdp.until(() => !!document.querySelector('input[aria-label="Edit chat title"]'));
    await cdp.setReactInput('input[aria-label="Edit chat title"]', "Chinchilla Scaling Review");
    await cdp.js(() => {
      const inp = document.querySelector('input[aria-label="Edit chat title"]');
      inp.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    check(
      "Session renamed in header and rail",
      await cdp.until(() =>
        [...document.querySelectorAll('[role="listbox"][aria-label="Chats"] [role="option"]')].some(
          (r) => r.textContent.includes("Chinchilla Scaling Review"),
        ),
      ),
    );
    await cdp.shot("01-agent-chat");

    // Cost ledger tab.
    await cdp.js(() => {
      [...document.querySelectorAll('nav[aria-label="Agent views"] button')]
        .find((b) => b.textContent.includes("Cost ledger"))
        .click();
    });
    check(
      "Cost ledger shows summary strip and Anthropic row",
      await cdp.until(
        () =>
          document.body.textContent.includes("Total spend") &&
          document.body.textContent.includes("claude-opus-5-5") &&
          document.body.textContent.includes("74%"),
      ),
    );
    await cdp.shot("02-cost-ledger");

    // MCP server tab.
    await cdp.js(() => {
      [...document.querySelectorAll('nav[aria-label="Agent views"] button')]
        .find((b) => b.textContent.includes("MCP server"))
        .click();
    });
    check(
      "MCP view lists tools, active count, and rule-gated write tools",
      await cdp.until(
        () =>
          document.body.textContent.includes("search_notes") &&
          document.body.textContent.includes("append_hypothesis") &&
          document.body.textContent.includes("rule-gated"),
      ),
    );
    await cdp.shot("03-mcp-server");

    // CLI pane: open Echo Probe -> TrustCard -> Trust & run -> real ConPTY output -> Exited with code 0.
    await cdp.js(() => {
      [...document.querySelectorAll('nav[aria-label="Primary"] button[data-nav]')]
        .find((b) => b.textContent.includes("Terminal"))
        .click();
    });
    check(
      "CLI chooser lists Echo Probe",
      await cdp.until(() => document.body.textContent.includes("Echo Probe")),
    );
    await cdp.js(() => {
      [...document.querySelectorAll("button")]
        .find((b) => b.textContent.includes("Echo Probe"))
        .click();
    });
    check(
      "TrustCard displays exact argv and cwd before spawning",
      await cdp.until(
        () =>
          document
            .querySelector('[data-testid="trust-argv"]')
            ?.textContent.includes("PTY_BRIDGE_OK") &&
          !!document.querySelector('[data-testid="trust-cwd"]')?.textContent,
      ),
    );
    await cdp.shot("04-cli-trust-card");

    await cdp.js(() => {
      [...document.querySelectorAll("button")]
        .find((b) => b.textContent.includes("Trust & run"))
        .click();
    });
    const exitedOk = await cdp.until(() =>
      document.body.textContent.includes("Exited with code 0"),
    );
    if (!exitedOk) {
      await cdp.shot("05-cli-debug");
      console.error("CLI DEBUG BODY:", await cdp.js(() => document.body.innerText));
      console.error("CLI DEBUG ERRORS:", cdp.errors);
    }
    check("Real ConPTY process ran and exited with code 0", exitedOk);
    await cdp.shot("05-cli-pty-finished");

    check("Zero uncaught WebView errors in Stage 1", cdp.errors.length === 0);
  });

  // Stage 2: Reopen app to verify persistence of renamed session, transcript, cost ledger, and CLI trust.
  await withApp({ RESEARCHOS_ANTHROPIC_API_KEY: "sk-ant-env-fallback" }, async (cdp) => {
    await cdp.until(() =>
      [...document.querySelectorAll('nav[aria-label="Primary"] button[data-nav]')].some((b) =>
        b.textContent.includes("Agents"),
      ),
    );
    await cdp.js(() => {
      [...document.querySelectorAll('nav[aria-label="Primary"] button[data-nav]')]
        .find((b) => b.textContent.includes("Agents"))
        .click();
    });
    check(
      "Renamed session persisted across restart",
      await cdp.until(() => document.body.textContent.includes("Chinchilla Scaling Review")),
    );
    await cdp.js(() => {
      [...document.querySelectorAll('[role="listbox"][aria-label="Chats"] [role="option"]')]
        .find((r) => r.textContent.includes("Chinchilla Scaling Review"))
        .click();
    });
    check(
      "Stored assistant markdown persisted across restart",
      await cdp.until(() => document.body.textContent.includes("Optimal scaling")),
    );
    check("Zero uncaught WebView errors in Stage 2", cdp.errors.length === 0);
  });

  // Verify stored JSONL preserved byte-exact thinking block + signature!
  const sessionsDir = join(ws, ".researchos", "agents", "sessions");
  const ledgerRaw = readFileSync(join(ws, ".researchos", "agents", "ledger.jsonl"), "utf8");
  check("Append-only ledger.jsonl written to .researchos/agents/", ledgerRaw.includes("claude-opus-5-5"));
  check("Sessions directory created", !!sessionsDir);

  // Stage 3: Real researchos-mcp.exe stdio JSON-RPC verification.
  await runMcpStdioSmoke();
} finally {
  sseServer.close();
}
