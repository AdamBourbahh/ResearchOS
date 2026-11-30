// Phase 2 E2E over CDP against the real app.
import { writeFileSync, readFileSync } from "node:fs";
const [out, ws] = process.argv.slice(2);
const targets = await (await fetch("http://127.0.0.1:9333/json")).json();
const page = targets.find((t) => t.type === "page");
const sock = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => sock.addEventListener("open", r));
let id = 0; const pending = new Map(); const logs = [];
sock.addEventListener("message", (m) => {
  const d = JSON.parse(m.data);
  if (d.id && pending.has(d.id)) { pending.get(d.id)(d); pending.delete(d.id); }
  if (d.method === "Runtime.consoleAPICalled" && d.params.type !== "info") logs.push(d.params.type + ": " + d.params.args.map((a) => a.value ?? a.description).join(" "));
  if (d.method === "Runtime.exceptionThrown") logs.push("EXCEPTION: " + (d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text));
});
const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); sock.send(JSON.stringify({ id: i, method, params })); });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = async (n) => { const r = await send("Page.captureScreenshot", { format: "png" }); writeFileSync(`${out}/${n}.png`, Buffer.from(r.result.data, "base64")); };
const js = async (e) => { const r = await send("Runtime.evaluate", { expression: e, returnByValue: true, awaitPromise: true }); return r.result.result?.value ?? r.result.exceptionDetails?.text; };
const key = async (k, code, mods = 0, vk) => {
  await send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, modifiers: mods, windowsVirtualKeyCode: vk });
  await send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, modifiers: mods, windowsVirtualKeyCode: vk });
};
const check = (name, ok, extra = "") => console.log(`${ok ? "PASS" : "FAIL"} ${name} ${extra}`);
await send("Runtime.enable"); await send("Page.enable");
await sleep(1500);
for (let i = 0; i < 3 && (await js(`!!document.querySelector('[role=dialog]')`)); i++) { await key("Escape", "Escape", 0, 27); await sleep(200); }
const clickEditorEnd = async () => { const r = await js(`(() => { const ls = document.querySelectorAll('.cm-line'); const b = ls[ls.length-1].getBoundingClientRect(); return [b.right - 4, b.top + b.height/2]; })()`); for (const type of ['mousePressed','mouseReleased']) await send('Input.dispatchMouseEvent', { type, x: r[0], y: r[1], button: 'left', clickCount: 1 }); };

// open Attention via palette
await key("k", "KeyK", 2, 75); await sleep(250);
await send("Input.insertText", { text: "attention" }); await sleep(500);
await key("Enter", "Enter", 0, 13); await sleep(1500);
check("editor mounted", await js(`!!document.querySelector('.cm-editor')`));
check("katex rendered", (await js(`document.querySelectorAll('.katex').length`)) >= 2, await js(`document.querySelectorAll('.katex').length`));
await shot("p2-1-editor");

// backlinks panel
await key("B", "KeyB", 2 | 8, 66); await sleep(1200);
const bl = await js(`document.body.innerText`);
check("backlink from Transformer", /Transformer/.test(bl) && /Linked mentions/i.test(bl));
check("unlinked mention (Positional encoding / RNN)", /Unlinked mentions/i.test(bl) && /(Positional encoding|RNN)/.test(bl));
await shot("p2-2-backlinks");

// autosave: type at end of doc
await clickEditorEnd(); await sleep(150);
await key("End", "End", 2, 35); await sleep(100);
await send("Input.insertText", { text: "\nAutosave probe line." }); await sleep(1800);
const disk = readFileSync(`${ws}/notes/attention.md`, "utf8");
check("autosave wrote file", disk.includes("Autosave probe line."));

// completion
await send("Input.insertText", { text: "\n[[trans" }); await sleep(900);
const comp = await js(`[...document.querySelectorAll('.cm-tooltip-autocomplete li')].map(l => l.innerText).join(' | ')`);
check("wikilink completion", /Transformer/.test(comp ?? ""), comp);
await shot("p2-3-completion");
await key("Escape", "Escape", 0, 27);
await send("Input.insertText", { text: "\n[@vas" }); await sleep(900);
const pc = await js(`[...document.querySelectorAll('.cm-tooltip-autocomplete li')].map(l => l.innerText).join(' | ')`);
check("citation completion", /Vaswani/.test(pc ?? ""), pc);
await key("Escape", "Escape", 0, 27);

// graph
await key("G", "KeyG", 2 | 8, 71); await sleep(1800);
check("graph canvas", await js(`!!document.querySelector('canvas')`));
await shot("p2-4-graph");

// open Transformer for transclusion
await key("k", "KeyK", 2, 75); await sleep(250);
await send("Input.insertText", { text: "transformer" }); await sleep(500);
await key("Enter", "Enter", 0, 13); await sleep(1500);
const t = await js(`document.body.innerText`);
check("transclusion shows embedded Attention text", /Scaled dot-product attention/.test(t));
await shot("p2-5-transclusion");
// type after the transclusion in Transformer (embed widget path)
await js(`(() => { const eds = document.querySelectorAll('.cm-editor'); return eds.length })()`);
{ const r = await js(`(() => { const eds = document.querySelectorAll('.cm-editor'); const ed = eds[eds.length-1]; const ls = ed.querySelectorAll('.cm-line'); const b = ls[ls.length-1].getBoundingClientRect(); return [b.right - 4, b.top + b.height/2]; })()`); for (const type of ['mousePressed','mouseReleased']) await send('Input.dispatchMouseEvent', { type, x: r[0], y: r[1], button: 'left', clickCount: 1 }); }
await key("End", "End", 2, 35); await sleep(100);
await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" }); await send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 }); await sleep(100); await send("Input.insertText", { text: "Embed probe." }); await sleep(1800);
const tr = readFileSync(`${ws}/notes/transformer.md`, "utf8");
const trWant = "# Transformer\n\nStacks of [[Attention]] layers with residuals. Embeds the definition:\n\n![[attention]]\n\nRelated: [[Missing idea]].\n\nEmbed probe.";
check("transformer.md exact after typing", tr === trWant || tr === trWant + "\n", JSON.stringify(tr.slice(-80)));
const at = readFileSync(`${ws}/notes/attention.md`, "utf8");
const atWantPrefix = "---\ntitle: Attention\naliases: [self-attention]\ntags: [ml]\n---\n# Attention\n\nScaled dot-product attention: $\\mathrm{softmax}(QK^T/\\sqrt{d_k})V$ from [@vaswani2017].\n\n$$\nA = \\frac{QK^T}{\\sqrt{d_k}}\n$$\n\nSee [[Transformer]] and [[Positional encoding|positions]].\n";
check("attention.md original text preserved", at.startsWith(atWantPrefix), JSON.stringify(at.slice(150, 260)));
console.log("console:\n" + (logs.join("\n") || "(none)"));
sock.close();
