// Real WebView2/native IPC acceptance. Run through run-lab.ps1 after the release build.
import { writeFileSync, appendFileSync, readFileSync } from "node:fs";
const [out, ws, rowArg] = process.argv.slice(2),
  rows = Number(rowArg);
const targets = await (await fetch("http://127.0.0.1:9333/json")).json();
const page = targets.find((t) => t.type === "page");
const sock = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => sock.addEventListener("open", r));
let id = 0,
  failures = 0;
const pending = new Map(),
  errors = [];
sock.addEventListener("message", (m) => {
  const d = JSON.parse(m.data);
  if (d.id && pending.has(d.id)) {
    pending.get(d.id)(d);
    pending.delete(d.id);
  }
  if (d.method === "Runtime.exceptionThrown")
    errors.push(
      d.params.exceptionDetails.exception?.description ??
        d.params.exceptionDetails.text,
    );
});
const send = (method, params = {}) =>
  new Promise((resolve, reject) => {
    const i = ++id;
    const timer = setTimeout(() => {
      pending.delete(i);
      reject(new Error(`CDP timeout: ${method}`));
    }, 30000);
    pending.set(i, (d) => {
      clearTimeout(timer);
      resolve(d);
    });
    sock.send(JSON.stringify({ id: i, method, params }));
  });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const js = async (expression) => {
  const r = await send("Runtime.evaluate", {
    expression,
    returnByValue: true,
    awaitPromise: true,
  });
  if (r.result.exceptionDetails)
    throw new Error(
      r.result.exceptionDetails.exception?.description ??
        r.result.exceptionDetails.text,
    );
  return r.result.result?.value;
};
const check = (name, ok, detail = "") => {
  console.log(`${ok ? "PASS" : "FAIL"} ${name} ${detail}`);
  if (!ok) failures++;
};
const until = async (expression, ms = 15000) => {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (await js(expression)) return true;
    await sleep(100);
  }
  return false;
};
const shot = async (name) => {
  const r = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(`${out}/${name}.png`, Buffer.from(r.result.data, "base64"));
};
const key = async (k, code, modifiers = 0, vk) => {
  for (const type of ["rawKeyDown", "keyUp"])
    await send("Input.dispatchKeyEvent", {
      type,
      key: k,
      code,
      modifiers,
      windowsVirtualKeyCode: vk,
    });
};
const invoke = (cmd, args) =>
  `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)},${JSON.stringify(args)})`;
const command = async (text) => {
  await key("k", "KeyK", 2, 75);
  await sleep(200);
  await send("Input.insertText", { text });
  await sleep(500);
  await key("Enter", "Enter", 0, 13);
};
await send("Runtime.enable");
await send("Page.enable");
await send("Page.bringToFront");
await send("Emulation.setFocusEmulationEnabled", { enabled: true });
await send("Performance.enable");
try {
  await until(`!document.querySelector('[role=dialog]')`);
  check(
    "eight experiment sources indexed",
    await until(
      `(async()=>{const p=await ${invoke("lab_runs", { query: { text: "", offset: 0, limit: 50, hypothesis: null } })};return p.total===8;})()`,
    ),
  );
  const binary = await js(
    `(async()=>{const b=await ${invoke("lab_series", { request: { runIds: ["run-1.csv"], metric: "loss", maxPoints: 4096 } })};const v=new DataView(b);return {binary:b instanceof ArrayBuffer,magic:v.getUint32(0,false),bytes:b.byteLength};})()`,
  );
  check(
    "numeric IPC is ROS1 ArrayBuffer",
    binary.binary && binary.magic === 0x524f5331,
    `${binary.bytes} bytes`,
  );
  await command("Open experiment ledger");
  check(
    "ledger opens from palette",
    await until(`!!document.querySelector('[aria-label="Search runs"]')`),
  );
  for (let i = 1; i <= 8; i++) {
    const seed = `document.querySelector('[aria-label="Select Seed ${i}"]')`;
    if (!(await until(`!!${seed}`))) throw new Error(`Seed ${i} did not load`);
    await js(`${seed}.click()`);
    await sleep(70);
  }
  check(
    "eight million-row curves rendered",
    await until(
      `document.querySelectorAll('.lab-plot canvas').length>0 && document.body.innerText.includes('run-8.csv:') && !document.body.innerText.includes('Loading…')`,
      30000,
    ),
  );
  await shot("p3-1-eight-runs");
  const sources = await js(`document.body.innerText`);
  check(
    "legend reports source row count",
    sources.replace(/[.,\s]/g, "").includes(String(rows)),
  );
  // Exercise actual wheel input; measure renderer CPU separately from display refresh rate.
  const rect = await js(
    `(()=>{const r=document.querySelector('.u-over').getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};})()`,
  );
  const metric = async () => {
    const r = await send("Performance.getMetrics");
    return Object.fromEntries(r.result.metrics.map((m) => [m.name, m.value]));
  };
  const before = await metric();
  const sample = await js(
    `(async()=>{const times=[];let draws=0;const proto=CanvasRenderingContext2D.prototype,clear=proto.clearRect;proto.clearRect=function(...args){if(this.canvas.closest('.lab-plot'))draws++;return clear.apply(this,args);};let previous=performance.now();try{for(let i=0;i<120;i++){await new Promise(requestAnimationFrame);const now=performance.now();times.push(now-previous);previous=now;document.querySelector('.u-over').dispatchEvent(new WheelEvent('wheel',{deltaY:i%2?1:-1,clientX:${rect.x},clientY:${rect.y},bubbles:true,cancelable:true}));}await new Promise(requestAnimationFrame);return {times,draws};}finally{proto.clearRect=clear;}})()`,
  );
  const frameTimes = sample.times;
  const after = await metric();
  const avgCpu = ((after.TaskDuration - before.TaskDuration) * 1000) / 120;
  const sorted = frameTimes.slice(5).sort((a, b) => a - b);
  const median = sorted[Math.floor(sorted.length / 2)];
  const plotFps =
    (sample.draws * 1000) / frameTimes.reduce((sum, n) => sum + n, 0);
  console.log(
    `MEASURE chart pan/zoom: renderer CPU ${avgCpu.toFixed(2)} ms/frame; display median ${(1000 / median).toFixed(1)} FPS; actual chart redraws ${plotFps.toFixed(1)} FPS (${sample.draws} draws); 8 x ${rows} sources`,
  );
  check(
    "120 FPS renderer work budget",
    avgCpu < 1000 / 120,
    `${avgCpu.toFixed(2)} ms/frame (<8.33)`,
  );
  // Redraw count is capped by the display refresh rate and throttled when the window is
  // occluded, so it is reported only; the CPU budget above is the pass/fail criterion.
  console.log(`INFO plotted redraws ${plotFps.toFixed(1)} FPS (display-bound, not gated)`);
  await js(
    `[...document.querySelectorAll('button')].find(b=>b.textContent==='Reset view').click()`,
  );
  await sleep(1000);
  await js(
    `[...document.querySelectorAll('button')].find(b=>b.textContent==='Clear selection').click()`,
  );
  for (let i = 1; i <= 2; i++) {
    await js(
      `document.querySelector('[aria-label="Select Seed ${i}"]').click()`,
    );
    await sleep(100);
  }
  check(
    "run parameter diff rendered",
    await until(`document.body.innerText.includes('hyperparams.seed')`),
  );
  await js(
    `[...document.querySelectorAll('button')].find(b=>b.textContent==='Export LaTeX').click()`,
  );
  check(
    "LaTeX exported from selected runs",
    await until(
      `document.querySelector('[aria-label="LaTeX table"]')?.value.startsWith(String.fromCharCode(92)+'begin{tabular}')`,
    ),
  );
  await js(
    `(()=>{const s=document.querySelector('[aria-label="Confidence band"]');s.value='std';s.dispatchEvent(new Event('change',{bubbles:true}));})()`,
  );
  check(
    "Rust-computed band rendered",
    await until(
      `document.body.innerText.includes('band:') && !document.body.innerText.includes('Loading…')`,
      30000,
    ),
  );
  await shot("p3-2-band-diff-export");
  await command("Lab report");
  check(
    "live chart and hypothesis embeds",
    await until(
      `document.querySelectorAll('.cm-embed-lab').length===2 && document.querySelector('.cm-embed-lab canvas') && document.body.innerText.includes('Warmup reduces loss spikes')`,
    ),
  );
  await shot("p3-3-live-embeds");
  writeFileSync(
    `${ws}/hypotheses/H-01.md`,
    "---\nid: H-01\nstatement: Updated hypothesis evidence\nstatus: supported\n---\n\nEvidence changed.\n",
  );
  check(
    "hypothesis embed updates from file watcher",
    await until(
      `document.querySelector('.cm-embed-lab')?.textContent.includes('Updated hypothesis evidence')`,
    ),
  );
  appendFileSync(
    `${ws}/experiments/run-1.csv`,
    `${rows},${rows * 0.1},0.02,0.99\n`,
  );
  check(
    "chart embed updates from appended log",
    await until(
      // Scoped to the embeds: the ledger pane's legend shows the same text.
      `[...document.querySelectorAll('.cm-embed-lab')].some(e=>e.innerText.replace(/[.,\\s]/g,'').includes('/${rows + 1}points'))`,
      30000,
    ),
  );
  const report = readFileSync(`${ws}/notes/lab-report.md`, "utf8");
  const tail = await js(
    `(()=>{const lines=document.querySelectorAll('.cm-line');const r=lines[lines.length-1].getBoundingClientRect();return {x:r.left+8,y:r.top+r.height/2};})()`,
  );
  for (const type of ["mousePressed", "mouseReleased"])
    await send("Input.dispatchMouseEvent", {
      type,
      x: tail.x,
      y: tail.y,
      button: "left",
      clickCount: 1,
    });
  await key("End", "End", 2, 35);
  await send("Input.dispatchKeyEvent", {
    type: "keyDown",
    key: "Enter",
    code: "Enter",
    windowsVirtualKeyCode: 13,
    text: "\r",
  });
  await send("Input.dispatchKeyEvent", {
    type: "keyUp",
    key: "Enter",
    code: "Enter",
    windowsVirtualKeyCode: 13,
  });
  await send("Input.insertText", { text: "Live embed save probe." });
  for (
    let i = 0;
    i < 50 &&
    !readFileSync(`${ws}/notes/lab-report.md`, "utf8").includes(
      "Live embed save probe.",
    );
    i++
  )
    await sleep(100);
  check(
    "typing after live embeds preserves exact note bytes",
    readFileSync(`${ws}/notes/lab-report.md`, "utf8") ===
      report + "\nLive embed save probe.",
  );
  const created = await js(
    invoke("hypothesis_create", { statement: "A second testable claim" }),
  );
  check("hypothesis create persists a new id", created.id === "H-02");
  await command("Open hypothesis registry");
  check(
    "registry links evidence runs",
    await until(
      `document.body.innerText.includes('H-01') && document.body.innerText.includes('8 runs')`,
    ),
  );
  await shot("p3-4-registry");
  check(
    "no uncaught WebView exceptions",
    errors.length === 0,
    errors.join(" | "),
  );
} catch (e) {
  console.error(e);
  console.error("UI at failure:", await js("document.body.innerText"));
  await shot("p3-failure");
  failures++;
} finally {
  sock.close();
}
process.exitCode = failures ? 1 : 0;
