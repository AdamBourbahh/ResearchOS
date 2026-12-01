import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [workspace, artifacts, stage] = process.argv.slice(2);
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let page;
for (let i = 0; i < 120 && !page; i++) {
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
  }, 15_000);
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
  });
  if (value.exceptionDetails) throw new Error(value.exceptionDetails.exception?.description);
  return value.result.value;
}
async function wait(name, fn, ...args) {
  for (let i = 0; i < 150; i++) {
    if (await js(fn, ...args)) {
      console.log("PASS " + name);
      return;
    }
    await delay(100);
  }
  throw new Error("FAIL " + name);
}
async function key(key, code, windowsVirtualKeyCode, modifiers = 0) {
  for (const type of ["rawKeyDown", "keyUp"]) {
    await send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode, modifiers });
  }
}
async function button(label, role = "button") {
  await js((label, role) => {
    const selector = role === "button" ? "button" : `[role="${role}"]`;
    const matching = [...document.querySelectorAll(selector)].find((element) =>
      (element.getAttribute("aria-label") ?? element.textContent.trim()) === label,
    );
    if (!matching) throw new Error("Missing control " + label);
    matching.click();
  }, label, role);
}
async function shot(name) {
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(artifacts, name + ".png"), Buffer.from(data, "base64"));
}
try {
  await send("Runtime.enable");
  await send("Page.enable");
  await send("Page.bringToFront");
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await wait("workspace ready", () => document.body?.textContent.includes("Study fixture"));
  await key("k", "KeyK", 75, 2);
  await wait("command palette opens", () => Boolean(document.querySelector('[role="dialog"] input[role="combobox"]')));
  await send("Input.insertText", { text: "Open study review" });
  await wait("study command is registered", () =>
    [...document.querySelectorAll('#palette-list [role="option"]')].some((row) => row.textContent.includes("Open study review")),
  );
  await js(() => [...document.querySelectorAll('#palette-list [role="option"]')].find((row) => row.textContent.includes("Open study review")).click());
  if (stage === "first") {
    await wait("two note directives are indexed", () => document.body.textContent.includes("2 due / 2 cards"));
    await wait("recall answer stays hidden", () => {
      const card = document.querySelector('[aria-label="Study card"]');
      return card?.textContent.includes("What is inertial mass?") && !card.textContent.includes("Resistance to acceleration.");
    });
    await button("Show answer");
    await wait("recall answer reveals", () => document.querySelector('[aria-label="Answer"]')?.textContent.includes("Resistance to acceleration."));
    await shot("review");
    await key("4", "Digit4", 52);
    await wait("keyboard rating advances to the derivation", () =>
      document.body.textContent.includes("1 due / 2 cards") && document.querySelector('[aria-label="Study card"]')?.textContent.includes("Derive the law of motion"),
    );
    await button("Show answer");
    await key("3", "Digit3", 51);
    await wait("both ratings saved", () => document.body.textContent.includes("0 due / 2 cards") && document.body.textContent.includes("You’re caught up"));
    const log = readFileSync(join(workspace, ".researchos/srs/reviews.jsonl"), "utf8").trim().split("\n").map(JSON.parse);
    if (log.map((record) => record.rating).join(",") !== "easy,good") throw new Error("Unexpected review log");
    console.log("PASS append-only log stores both ratings");
  } else {
    await wait("schedule persists after restart", () => document.body.textContent.includes("0 due / 2 cards"));
    await button("Concepts", "radio");
    await wait("course lists concepts in prerequisite order", () =>
      document.querySelector('[aria-label="Concepts in prerequisite order"] button')?.textContent.includes("Inertial mass"),
    );
    await wait("large course limits the rendered concept list", () =>
      document.querySelectorAll('[aria-label="Concepts in prerequisite order"] button').length === 60
      && document.body.textContent.includes("1–60 of 67"),
    );
    await button("Law of motion");
    await wait("dependent concept link navigates across pages", () =>
      document.body.textContent.includes("61–67 of 67"),
    );
    await wait("derivation mastery and pending prerequisite appear", () => {
      const selected = document.querySelector('[aria-label="Selected concept"]')?.textContent;
      return selected?.includes("Derived") && selected.includes("Inertial mass") && selected.includes("Pending");
    });
    await shot("concepts");
    await button("Open source note");
    await wait("concept opens its source note", () => document.querySelector(".cm-content")?.textContent.includes("Mechanics review"));
    await button("Export", "radio");
    await wait("all three export actions render", () =>
      ["Reproducibility capsule", "LaTeX study sheet", "BibTeX bibliography"].every((name) =>
        document.querySelector(`[aria-label="Save ${name}"]`),
      ),
    );
  }
  if (errors.length) throw new Error(errors.join("\n"));
  console.log("PASS no uncaught WebView errors");
} catch (error) {
  console.error(error.message);
  console.error(await js(() => document.body?.innerText));
  await shot("failure-" + stage).catch(() => undefined);
  process.exitCode = 1;
} finally {
  socket.close();
}
