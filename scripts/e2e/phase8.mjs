// Phase 8 E2E (planner + filing) over CDP against the real WebView2.
// Usage (via run-planner.ps1): node phase8.mjs <workspaceA> <workspaceB> <tempRoot> <lockedinFixture>
// Everything is driven through real UI input (mouse, Enter key events, palette) and verified ON DISK.
// Direct `invoke` is used only where the UI needs a native OS dialog or OS drag-drop; those checks say so.
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [wsA, wsB, tmp, fixture] = process.argv.slice(2);
const inboxDir = join(tmp, "inbox");
const shots = join(tmp, "shots");
const droppedSource = join(tmp, "external", "dropped-capture.txt");
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let page;
for (let i = 0; i < 150 && !page; i++) {
  try {
    const list = await (await fetch("http://127.0.0.1:9333/json")).json();
    page = list.find((entry) => entry.type === "page" && !entry.url.startsWith("devtools:"));
  } catch {
    // The WebView is still launching.
  }
  if (!page) await delay(100);
}
if (!page) throw new Error("WebView did not start");
const socket = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  socket.addEventListener("open", resolve);
  socket.addEventListener("error", reject);
});
const pending = new Map();
const errors = [];
let sequence = 0;
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  if (message.id) pending.get(message.id)?.(message);
  if (message.method === "Runtime.exceptionThrown") {
    errors.push(message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text);
  }
});
const send = (method, params = {}) => new Promise((resolve, reject) => {
  const id = ++sequence;
  const timer = setTimeout(() => {
    pending.delete(id);
    reject(new Error(`${method} timed out`));
  }, 20_000);
  pending.set(id, (message) => {
    clearTimeout(timer);
    pending.delete(id);
    if (message.error) reject(new Error(message.error.message));
    else resolve(message.result);
  });
  socket.send(JSON.stringify({ id, method, params }));
});
async function js(fn, ...args) {
  const value = await send("Runtime.evaluate", {
    expression: `(${fn.toString()})(...${JSON.stringify(args)})`,
    returnByValue: true,
    awaitPromise: true,
  });
  if (value.exceptionDetails) throw new Error(value.exceptionDetails.exception?.description ?? value.exceptionDetails.text);
  return value.result.value;
}
const invoke = (name, args = {}) => js((name, args) => window.__TAURI_INTERNALS__.invoke(name, args), name, args);
const pass = (name) => console.log("PASS " + name);

/** Poll an in-page predicate until it is truthy. */
async function wait(name, fn, ...args) {
  for (let i = 0; i < 150; i++) {
    let ok = false;
    try {
      ok = await js(fn, ...args);
    } catch {
      // The page may be navigating; retry.
    }
    if (ok) return pass(name);
    await delay(100);
  }
  throw new Error("FAIL " + name);
}
/** Poll a Node-side (disk) predicate until it is truthy. */
async function waitDisk(name, fn, ms = 15_000) {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    let ok = false;
    try {
      ok = await fn();
    } catch {
      // File not there yet.
    }
    if (ok) return pass(name);
    await delay(100);
  }
  throw new Error("FAIL " + name);
}
const check = (name, ok, detail = "") => {
  if (!ok) throw new Error(`FAIL ${name} ${detail}`);
  pass(name);
};

async function key(k, code, windowsVirtualKeyCode, modifiers = 0) {
  for (const type of ["rawKeyDown", "keyUp"]) {
    await send("Input.dispatchKeyEvent", { type, key: k, code, windowsVirtualKeyCode, modifiers });
  }
}
const ENTER = () => key("Enter", "Enter", 13);
const text = (value) => send("Input.insertText", { text: value });

/** Centre of the first visible element matching `sel` (and exact text/aria-label `label`), scrolled into view. */
const centre = (sel, label, nth) => js((sel, label, nth) => {
  const all = [...document.querySelectorAll(sel)].filter((el) => {
    if (label == null) return true;
    return (el.getAttribute("aria-label") ?? el.textContent).trim() === label || el.textContent.trim() === label;
  });
  const el = all[nth ?? 0];
  if (!el) return null;
  el.scrollIntoView({ block: "center", inline: "center" });
  const r = el.getBoundingClientRect();
  if (r.width === 0 || r.height === 0) return null;
  return [r.left + r.width / 2, r.top + r.height / 2];
}, sel, label ?? null, nth ?? null);
async function point(sel, label, nth) {
  for (let i = 0; i < 100; i++) {
    const p = await centre(sel, label, nth);
    if (p) return p;
    await delay(100);
  }
  throw new Error(`FAIL missing ${sel}${label ? ` "${label}"` : ""}`);
}
async function mouseClick([x, y], count = 1) {
  await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  for (let i = 1; i <= count; i++) {
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: i });
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: i });
  }
}
const click = async (sel, label, count = 1, nth) => mouseClick(await point(sel, label, nth), count);
/** Close every pane (Ctrl+W) so the next area opens full width: the week grid needs >= 900 px. */
async function clearPanes() {
  for (let i = 0; i < 14; i++) {
    const single = await js(() => /(^|\s)1 pane\b/.test(document.body.innerText));
    await key("w", "KeyW", 87, 2);
    await delay(60);
    if (single) return;
  }
  throw new Error("FAIL panes did not close");
}
const nav = async (id) => {
  await clearPanes();
  await click(`[data-testid="nav-${id}"]`);
  await delay(150);
};
/** Focus an input found by selector (and select its content) so `text()` replaces it. */
async function focusInput(sel, nth = 0) {
  await point(sel, undefined, nth);
  await js((sel, nth) => {
    const el = document.querySelectorAll(sel)[nth];
    el.focus();
    if (el.select) el.select();
  }, sel, nth);
}
/** Focus the input inside the `<label>` of a form whose text starts with `start`. */
async function focusField(formSel, start) {
  await point(formSel);
  await js((formSel, start) => {
    const label = [...document.querySelectorAll(`${formSel} label`)].find((l) => l.textContent.trim().startsWith(start));
    const el = label.querySelector("input,select,textarea");
    el.focus();
    if (el.select) el.select();
  }, formSel, start);
}
/** Click the action button of a toast whose message contains `message`. */
async function clickToast(message, label = "Undo") {
  for (let i = 0; i < 100; i++) {
    const p = await js((message, label) => {
      const toast = [...document.querySelectorAll('[role="status"] .pointer-events-auto')].find((t) => t.textContent.includes(message));
      const button = toast && [...toast.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
      if (!button) return null;
      const r = button.getBoundingClientRect();
      return [r.left + r.width / 2, r.top + r.height / 2];
    }, message, label);
    if (p) return mouseClick(p);
    await delay(100);
  }
  throw new Error(`FAIL no "${label}" toast for "${message}"`);
}
const bodyHas = (...needles) => js((needles) => needles.every((n) => document.body.innerText.includes(n)), needles);
const shot = async (name) => {
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(shots, name + ".png"), Buffer.from(data, "base64"));
};

const read = (path) => readFileSync(path, "utf8");
const walk = (dir, base = dir) => readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
  const full = join(dir, entry.name);
  return entry.isDirectory() ? walk(full, base) : [full.slice(base.length + 1).replaceAll("\\", "/")];
});
const inboxFiles = () => (existsSync(inboxDir) ? walk(inboxDir).filter((f) => !f.startsWith(".researchos/")) : []);
const inboxHolding = (needle) => inboxFiles().find((f) => read(join(inboxDir, f)).includes(needle));
const rowCount = (testid) => js((testid) => document.querySelectorAll(`[data-testid="${testid}"]`).length, testid);
const ready = () => wait("app shell is ready", () => Boolean(document.querySelector('[data-testid="nav-today"]')));

try {
  await send("Runtime.enable");
  await send("Page.enable");
  await send("Page.bringToFront");
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await ready();

  // ---- Setup: register workspace B (native folder picker needed in the UI), then reload so the UI sees both.
  const b = await invoke("workspace_open", { root: wsB });
  const a = await invoke("workspace_open", { root: wsA });
  const known = await invoke("workspace_list");
  check("workspace B registered via invoke workspace_open (UI needs a native folder picker)",
    b.config.name === "Planner B" && a.config.name === "Planner A" && ["Planner A", "Planner B"].every((n) => known.some((w) => w.name === n)));
  await send("Page.reload", { ignoreCache: true });
  await delay(500);
  await ready();
  const current = await invoke("workspace_current");
  check("workspace A is the active workspace again", current?.config.name === "Planner A");

  // ---- 1. Quick add from the palette.
  await key("k", "KeyK", 75, 2);
  await wait("palette opens", () => Boolean(document.querySelector('[role="dialog"] input[role="combobox"]')));
  await text("+ Practice 2 fri 18:00 #math");
  await wait("quick add previews the parsed task", () => document.querySelector('[aria-label="Parsed task"]')?.textContent.includes("Practice 2"));
  await ENTER();
  const tasksDir = join(wsA, "planner/tasks");
  const quickFile = () => readdirSync(tasksDir).filter((f) => f.endsWith(".md") && f !== "a-homework.md")
    .map((f) => join(tasksDir, f)).find((f) => /^dueTime:/m.test(read(f)));
  await waitDisk("palette quick add writes planner/tasks/*.md with type/due/dueTime", () => {
    const file = quickFile();
    const body = file && read(file);
    return body && /^type: task$/m.test(body) && /^due: \d{4}-\d{2}-\d{2}$/m.test(body) && /^dueTime: ['"]?18:00/m.test(body);
  });
  const quickBody = read(quickFile());
  const dueDate = quickBody.match(/^due: (\d{4})-(\d{2})-(\d{2})$/m);
  check("quick add resolved 'fri' to a Friday", new Date(+dueDate[1], +dueDate[2] - 1, +dueDate[3]).getDay() === 5, dueDate[0]);
  const quickTitle = quickBody.match(/^title: "?(.+?)"?\s*$/m)[1];
  await wait("palette closes after quick add", () => !document.querySelector('[role="dialog"] input[role="combobox"]'));

  // ---- 2. Tasks pane: complete, then Undo.
  await nav("tasks");
  await click(`button[aria-label="Complete ${quickTitle}"]`);
  await waitDisk("completing the task writes status: done", () => /^status: done$/m.test(read(quickFile())));
  await clickToast("Completed", "Undo");
  await waitDisk("Undo from the toast restores status: open", () => /^status: open$/m.test(read(quickFile())));

  // ---- 3. Schedule: create a block in the dialog, drag it to Wednesday one hour later.
  await nav("schedule");
  await click("button", "New block");
  await wait("block dialog opens", () => Boolean(document.querySelector('[role="dialog"][aria-label="New block"]')));
  await focusInput('[role="dialog"][aria-label="New block"] input');
  await text("E2E block");
  await click('[role="dialog"][aria-label="New block"] button[type="submit"]');
  const scheduleFile = join(wsA, "planner/schedule.yaml");
  const blockOf = (title) => read(scheduleFile).split(/\n(?=- )/).find((chunk) => chunk.includes(title)) ?? "";
  await waitDisk("creating a block writes planner/schedule.yaml (Mon 09:00-10:00)", () => {
    const chunk = blockOf("E2E block");
    return /^\s+day: 1$/m.test(chunk) && /start: ['"]?09:00/.test(chunk) && /end: ['"]?10:00/.test(chunk);
  });
  await wait("block shows in the week grid", () => [...document.querySelectorAll("[data-block]")].some((el) => el.getAttribute("aria-label").startsWith("E2E block")));
  const grid = await js(() => {
    const el = [...document.querySelectorAll("[data-block]")].find((e) => e.getAttribute("aria-label").startsWith("E2E block"));
    el.scrollIntoView({ block: "center" });
    const r = el.getBoundingClientRect();
    const cols = [...document.querySelectorAll("[data-day]")].map((c) => c.getBoundingClientRect());
    return { x: r.left + r.width / 2, y: r.top + r.height / 2, colW: cols[1].left - cols[0].left };
  });
  const toX = grid.x + 2 * grid.colW;
  const toY = grid.y + 54; // 60 min at 0.9 px/min
  await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: grid.x, y: grid.y });
  await send("Input.dispatchMouseEvent", { type: "mousePressed", x: grid.x, y: grid.y, button: "left", buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 12; i++) {
    await send("Input.dispatchMouseEvent", {
      type: "mouseMoved", x: grid.x + ((toX - grid.x) * i) / 12, y: grid.y + ((toY - grid.y) * i) / 12, button: "left", buttons: 1,
    });
    await delay(15);
  }
  await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: toX, y: toY, button: "left", buttons: 0, clickCount: 1 });
  await waitDisk("dragging the block updates schedule.yaml (Wed 10:00-11:00)", () => {
    const chunk = blockOf("E2E block");
    return /^\s+day: 3$/m.test(chunk) && /start: ['"]?10:00/.test(chunk) && /end: ['"]?11:00/.test(chunk);
  });

  // ---- 4. Focus: smallest preset, start, stop after >= 1 minute so the partial session is logged.
  await nav("focus");
  await click("button", "15m");
  await wait("15m preset is selected", () => [...document.querySelectorAll("button")].some((b) => b.textContent.trim() === "15m" && b.getAttribute("aria-pressed") === "true"));
  await click("button", "Start");
  await wait("focus timer is running", () => /^14:\d\d$/.test(document.querySelector('[data-testid="clock"]')?.textContent.trim() ?? ""));
  await delay(62_000); // stopping logs only whole focused minutes
  await click("button", "Stop");
  const focusLog = join(wsA, ".researchos/focus.jsonl");
  await waitDisk("stopping a focus session appends a line to .researchos/focus.jsonl", () => {
    const lines = read(focusLog).trim().split("\n");
    const session = JSON.parse(lines.at(-1));
    return lines.length === 1 && session.minutes >= 1 && session.completed === false;
  });

  // ---- 5. Grades: add a subject and a grade; check the average and needed-grade calculator.
  await nav("grades");
  await click("button", "Add subjects");
  await focusInput('input[aria-label="New subject name"]');
  await text("Physics");
  await ENTER();
  await click("button", "Save subjects");
  await wait("subject appears in the grades list", () => [...document.querySelectorAll('nav[aria-label="Subjects"] button')].some((b) => b.textContent.includes("Physics")));
  await click("button", "Add grade");
  await wait("grade form opens", () => Boolean(document.querySelector('form[aria-label="New grade"]')));
  await focusField('form[aria-label="New grade"]', "Title");
  await text("Midterm");
  await focusField('form[aria-label="New grade"]', "Score");
  await text("6");
  await focusField('form[aria-label="New grade"]', "Weight");
  await text("40");
  await click('form[aria-label="New grade"] button[type="submit"]');
  await waitDisk("adding a grade writes planner/grades.yaml", () => {
    const body = read(join(wsA, "planner/grades.yaml"));
    return body.includes("Midterm") && /score: 6\b/.test(body) && /weight: 40\b/.test(body);
  });
  await wait("average renders in the summary", () => /Average\s*6/.test(document.querySelector('dl[aria-label="Summary"]')?.textContent ?? ""));
  await wait("needed-grade calculator renders targets with text", () => {
    const rows = [...document.querySelectorAll('[aria-label="Needed grade"] li[data-target]')];
    return rows.length >= 3 && rows.some((r) => r.textContent.includes("on the remaining weight")) && rows.every((r) => r.textContent.trim().length > 6);
  });

  // ---- 6. Cross-workspace Today.
  await nav("today");
  await wait("Today lists tasks and the class from workspace A and workspace B", () =>
    ["A homework", "B homework", "B class"].every((t) => document.body.innerText.includes(t)));
  await wait("Today marks items with both workspace names", () => ["Planner A", "Planner B"].every((n) => document.body.innerText.includes(n)));
  const today = await invoke("planner_today");
  check("planner_today buckets tasks from both workspaces (invoke cross-check)",
    new Set(today.tasks.flatMap((bucket) => bucket.tasks.map((t) => t.workspace))).size === 2 && today.skipped.length === 0);

  // ---- 7. Locked-In import (native file picker => invoke), then the UI.
  const dry = await invoke("planner_import_lockedin", { workspace: null, path: fixture, dryRun: true });
  check("Locked-In dry run reports data (invoke: file picker is native)",
    dry.dryRun === true && dry.tasks === 2 && dry.subjects === 1 && dry.grades === 1 && dry.blocks === 1 && dry.sessions === 1, JSON.stringify(dry));
  check("dry run wrote nothing", !readdirSync(tasksDir).some((f) => read(join(tasksDir, f)).includes("Entrega 1")));
  const real = await invoke("planner_import_lockedin", { workspace: null, path: fixture, dryRun: false });
  check("Locked-In real import adds the data (invoke)", real.dryRun === false && real.tasks === 2 && real.subjects === 1 && real.grades === 1, JSON.stringify(real));
  check("imported task is on disk", readdirSync(tasksDir).some((f) => read(join(tasksDir, f)).includes("Entrega 1")));
  const again = await invoke("planner_import_lockedin", { workspace: null, path: fixture, dryRun: false });
  check("second Locked-In import reports 0 new (idempotent)",
    [again.subjects, again.tasks, again.checklistItems, again.blocks, again.grades, again.sessions].every((n) => n === 0) && again.skipped.length > 0, JSON.stringify(again));
  await nav("tasks");
  await wait("Tasks pane shows imported task 'Entrega 1'", () => document.body.innerText.includes("Entrega 1"));
  await nav("grades");
  await wait("Grades pane lists imported subject 'Programación'", () => [...document.querySelectorAll('nav[aria-label="Subjects"] button')].some((b) => b.textContent.includes("Programación")));
  await mouseClick(await js(() => { const b = [...document.querySelectorAll('nav[aria-label="Subjects"] button')].find((x) => x.textContent.includes('Programación')); const r = b.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; }));
  await wait("imported grade 'Parcial' renders", () => document.body.innerText.includes("Parcial") || document.body.innerText.includes("Midterm"));
  await shot("grades");

  // ---- 8. Files pane.
  await nav("files");
  await wait("files pane lists the workspace root", () => Boolean(document.querySelector('[data-testid="files-pane"] [data-testid="file-row"][data-path="docs"]')));
  const row = (path) => `[data-testid="file-row"][data-path="${path}"]`;
  await click(row("docs"), undefined, 2); // double click opens the folder
  await wait("docs folder shows its files", () => Boolean(document.querySelector('[data-testid="file-row"][data-path="docs/old.txt"]')));
  await click(row("docs/old.txt"));
  await click('[data-testid="files-rename"]');
  await focusInput('[data-testid="name-dialog-input"]');
  await text("renamed.txt");
  await click('[data-testid="name-dialog-submit"]');
  await waitDisk("rename: docs/old.txt becomes docs/renamed.txt on disk", () => existsSync(join(wsA, "docs/renamed.txt")) && !existsSync(join(wsA, "docs/old.txt")));
  await clickToast("Renamed", "Undo");
  await waitDisk("Undo of the rename restores docs/old.txt", () => existsSync(join(wsA, "docs/old.txt")) && !existsSync(join(wsA, "docs/renamed.txt")));
  await wait("list shows the restored name", () => Boolean(document.querySelector('[data-testid="file-row"][data-path="docs/old.txt"]')));

  await click(row("docs/report.txt"));
  await click('[data-testid="files-move"]');
  await focusInput('[data-testid="folder-picker-filter"]');
  await click('[role="dialog"] nav[aria-label="Destination path"] button', undefined, 1, 0); // up to the workspace root
  await wait("folder picker lists archive", () => [...document.querySelectorAll('[role="dialog"] [role="listbox"][aria-label="Folders"] [role="option"]')].some((o) => o.textContent.includes("archive")));
  await focusInput('[data-testid="folder-picker-filter"]');
  await text("archive");
  await ENTER();
  await waitDisk("move: docs/report.txt lands in archive/ on disk", () => existsSync(join(wsA, "archive/report.txt")) && !existsSync(join(wsA, "docs/report.txt")));
  await clickToast("Moved", "Undo");
  await waitDisk("Undo of the move returns report.txt to docs/", () => existsSync(join(wsA, "docs/report.txt")) && !existsSync(join(wsA, "archive/report.txt")));

  await click('[data-testid="files-crumb"]', undefined, 1, 0);
  await wait("back at the workspace root", () => Boolean(document.querySelector('[data-testid="file-row"][data-path="data"]')));
  await click(row("data"), undefined, 2);
  await wait("data folder shows the csv", () => Boolean(document.querySelector('[data-testid="file-row"][data-path="data/table.csv"]')));
  await click(row("data/table.csv"));
  await click('[data-testid="files-tags"]');
  await wait("tags dialog opens", () => Boolean(document.querySelector('[role="dialog"][aria-label="Tags"] input')));
  await focusInput('[role="dialog"][aria-label="Tags"] input');
  await text("e2e-tag");
  await ENTER();
  await wait("tag chip is staged", () => document.querySelector('[role="dialog"][aria-label="Tags"]')?.textContent.includes("#e2e-tag"));
  await click('[data-testid="tags-dialog-save"]');
  await waitDisk("tags are saved to .researchos/file-tags.json", () => {
    const tags = JSON.parse(read(join(wsA, ".researchos/file-tags.json")));
    return JSON.stringify(tags["data/table.csv"] ?? tags).includes("e2e-tag");
  });

  await click('[data-testid="files-crumb"]', undefined, 1, 0);
  await wait("root again before trashing", () => Boolean(document.querySelector('[data-testid="file-row"][data-path="docs"]')));
  await click(row("docs"), undefined, 2);
  await wait("docs folder lists old.txt", () => Boolean(document.querySelector('[data-testid="file-row"][data-path="docs/old.txt"]')));
  await click(row("docs/old.txt"));
  await click('[data-testid="files-trash"]');
  await waitDisk("trash: docs/old.txt is gone from disk (Recycle Bin)", () => !existsSync(join(wsA, "docs/old.txt")));
  await wait("trashed file leaves the list", () => !document.querySelector('[data-testid="file-row"][data-path="docs/old.txt"]'));

  // ---- 9. Inbox.
  await clearPanes();
  await key("g", "KeyG", 71);
  await key("i", "KeyI", 73);
  await wait("chord g i opens the Inbox", () => Boolean(document.querySelector('[data-testid="inbox-pane"]')));
  await click('[data-testid="inbox-capture-input"]');
  await text("E2E inbox thought about baselines");
  await ENTER();
  await wait("captured text is listed", () => document.querySelector('[data-testid="inbox-list"]')?.textContent.includes("E2E inbox thought about baselines"));
  await waitDisk("captured text exists as a file in the Inbox dir", () => inboxHolding("E2E inbox thought about baselines"));
  await click('[data-testid="inbox-capture-input"]');
  await text("https://example.com/e2e-paper");
  await click('[data-testid="inbox-capture-submit"]');
  await wait("captured link is listed", () => document.querySelectorAll('[data-testid="inbox-row"]').length === 2);
  await waitDisk("captured URL exists as a file in the Inbox dir", () => inboxHolding("https://example.com/e2e-paper"));
  check("Inbox dir is the isolated one", inboxFiles().length >= 2 && existsSync(inboxDir));
  const captured = await invoke("inbox_capture", { capture: { type: "files", paths: [droppedSource] } });
  check("file capture lands in the Inbox (invoke: OS drag-drop cannot be synthesized)",
    captured.length === 1 && captured[0].name === "dropped-capture.txt" && inboxFiles().some((f) => f.endsWith("dropped-capture.txt")), JSON.stringify(captured));
  await nav("files");
  await nav("inbox");
  await wait("inbox lists the captured file", () => document.querySelectorAll('[data-testid="inbox-row"]').length === 3);
  const textRowPath = await js(() => [...document.querySelectorAll('[data-testid="inbox-row"]')].find((r) => r.textContent.includes("E2E inbox thought"))?.getAttribute("data-path"));
  const fileRow = '[data-testid="inbox-row"][data-path$="dropped-capture.txt"]';
  await click(fileRow);
  await click('[data-testid="inbox-file-to"]');
  await wait("File to dialog opens on workspace A", () =>
    document.querySelector('[data-testid="file-to-workspace"]')?.selectedOptions[0]?.textContent === "Planner A");
  await focusInput('[data-testid="file-to-folder"]');
  await text("archive");
  await click('[data-testid="file-to-tags"] input');
  await text("from-inbox");
  await ENTER();
  await wait("filing tag is staged", () => document.querySelector('[data-testid="file-to-tags"]')?.textContent.includes("#from-inbox"));
  await click('[data-testid="file-to-submit"]');
  await waitDisk("File to… puts the file into workspace A archive/", () => existsSync(join(wsA, "archive/dropped-capture.txt")));
  await waitDisk("filed item is gone from the Inbox dir", () => !inboxFiles().some((f) => f.endsWith("dropped-capture.txt")));
  await waitDisk("filing tags are written to file-tags.json", () =>
    JSON.stringify(JSON.parse(read(join(wsA, ".researchos/file-tags.json")))["archive/dropped-capture.txt"] ?? null).includes("from-inbox"));
  await wait("filed item leaves the Inbox list", () => document.querySelectorAll('[data-testid="inbox-row"]').length === 2);
  await click(`[data-testid="inbox-row"][data-path="${textRowPath}"]`);
  await key("Delete", "Delete", 46);
  await wait("Delete discards the selected item", () => document.querySelectorAll('[data-testid="inbox-row"]').length === 1
    && !document.querySelector('[data-testid="inbox-list"]').textContent.includes("E2E inbox thought"));
  await waitDisk("discarded item is gone from the Inbox dir", () => !inboxHolding("E2E inbox thought about baselines"));

  // ---- 10. Notifications.
  await nav("settings");
  await wait("notification form renders", () => Boolean(document.querySelector('form[aria-label="Notification settings"]')));
  const enableBox = 'form[aria-label="Notification settings"] input[type="checkbox"]';
  const isOn = () => js((sel) => document.querySelector(sel).checked, enableBox);
  // Notifications default to on, so turn them off first: the form is only dirty (savable) after a change.
  if (await isOn()) {
    await click(enableBox);
    await click("button", "Save settings");
    await waitDisk("disabling notifications persists (notify_settings_get)", async () => (await invoke("notify_settings_get")).enabled === false);
  }
  await click(enableBox);
  check("notifications checkbox is on", await isOn());
  await click("button", "Save settings");
  await wait("save confirms with a toast", () => document.body.innerText.includes("Notification settings saved"));
  await waitDisk("enabling notifications persists (notify_settings_get)", async () => (await invoke("notify_settings_get")).enabled === true);
  await click("button", "Send test notification");
  await wait("test notification shows a success toast", () => document.body.innerText.includes("Test notification sent"));
  await delay(800);
  check("no error toast after the test notification", await js(() => document.querySelectorAll('[role="status"] .bg-err').length === 0));

  if (errors.length) throw new Error(errors.join("\n"));
  pass("no uncaught WebView errors");
} catch (error) {
  console.error(error.message);
  console.error(await js(() => document.body?.innerText).catch(() => ""));
  await shot("failure").catch(() => undefined);
  process.exitCode = 1;
} finally {
  socket.close();
}
