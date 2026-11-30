// Runs against the packaged WebView2 app, including the bundled PDF.js worker.
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [ws, shots, stage, other] = process.argv.slice(2);
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let page;
for (let i = 0; !page && i < 120; i++) {
  try {
    page = (await (await fetch("http://127.0.0.1:9333/json")).json()).find(
      (entry) => entry.type === "page" && !entry.url.startsWith("devtools:"),
    );
  } catch {
    /* WebView is still launching. */
  }
  if (!page) await pause(100);
}
if (!page) throw new Error("WebView did not start");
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
  if (message.method === "Runtime.exceptionThrown")
    errors.push(
      message.params.exceptionDetails.exception?.description ??
        message.params.exceptionDetails.text,
    );
  if (
    message.method === "Log.entryAdded" &&
    message.params.entry.level === "error"
  )
    errors.push(message.params.entry.text);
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
const evaluate = async (expression) => {
  const result = await send("Runtime.evaluate", {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  if (result.exceptionDetails)
    throw new Error(
      result.exceptionDetails.exception?.description ??
        result.exceptionDetails.text,
    );
  return result.result.value;
};
const js = (fn, ...args) =>
  evaluate(
    "(" +
      fn.toString() +
      ")(" +
      args.map((a) => JSON.stringify(a)).join(",") +
      ")",
  );
const until = async (fn, ...args) => {
  const deadline = Date.now() + 15_000;
  while (Date.now() < deadline) {
    if (await js(fn, ...args)) return true;
    await pause(100);
  }
  return false;
};
const check = (name, ok) => {
  if (!ok) throw new Error("FAIL " + name);
  console.log("PASS " + name);
};
const key = async (key, code, modifiers = 0, windowsVirtualKeyCode) => {
  for (const type of ["rawKeyDown", "keyUp"])
    await send("Input.dispatchKeyEvent", {
      type,
      key,
      code,
      modifiers,
      windowsVirtualKeyCode,
    });
};
const shot = async (name) => {
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(shots, name + ".png"), Buffer.from(data, "base64"));
};
const click = async (text, selector = "button") => {
  if (
    !(await until(
      (text, selector) =>
        [...document.querySelectorAll(selector)].some(
          (element) => element.textContent.trim() === text && !element.disabled,
        ),
      text,
      selector,
    ))
  ) {
    throw new Error("Missing or disabled control: " + text);
  }
  await js(
    (text, selector) => {
      const matches = [...document.querySelectorAll(selector)].filter(
        (element) => element.textContent.trim() === text,
      );
      const button = matches.find((element) => !element.disabled);
      if (!button) throw new Error("Missing control: " + text);
      button.click();
    },
    text,
    selector,
  );
};
const fill = (label, text) =>
  js(
    (label, text) => {
      const element = document.querySelector('[aria-label="' + label + '"]');
      if (!element) throw new Error("Missing input: " + label);
      const prototype =
        element instanceof HTMLTextAreaElement
          ? HTMLTextAreaElement.prototype
          : HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(prototype, "value").set.call(
        element,
        text,
      );
      element.dispatchEvent(new Event("input", { bubbles: true }));
    },
    label,
    text,
  );
const invoke = (name, args) =>
  js((name, args) => window.__TAURI_INTERNALS__.invoke(name, args), name, args);
const paperReady = (key, pdfStatus = null) =>
  until(async (key, pdfStatus) => {
    try {
      const paper = await window.__TAURI_INTERNALS__.invoke("paper_detail", {
        key,
      });
      return pdfStatus === null || paper.pdfStatus === pdfStatus;
    } catch {
      return false;
    }
  }, key, pdfStatus);
const command = async (text, match = text) => {
  await key("k", "KeyK", 2, 75);
  if (
    !(await until(() =>
      Boolean(document.querySelector('[role="dialog"] input[role="combobox"]')),
    ))
  )
    throw new Error("Palette did not open");
  await send("Input.insertText", { text });
  if (
    !(await until(
      (match) =>
        [...document.querySelectorAll('#palette-list [role="option"]')].some(
          (row) => row.textContent.includes(match),
        ),
      match,
    ))
  )
    throw new Error("Palette cannot find " + match);
  await js(
    (match) =>
      [...document.querySelectorAll('#palette-list [role="option"]')]
        .find((row) => row.textContent.includes(match))
        .click(),
    match,
  );
  if (
    !(await until(
      () => !document.querySelector('[role="dialog"][aria-label="Command palette"]'),
    ))
  ) {
    throw new Error("Palette was not dismissed");
  }
};
try {
  await send("Runtime.enable");
  await send("Log.enable");
  await send("Page.enable");
  await send("Page.bringToFront");
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  check(
    "workspace ready",
    await until(() =>
      document.body?.textContent.includes("Literature fixture"),
    ),
  );
  check("PDF text indexed", await paperReady("atlas2024", "indexed"));
  const report = join(ws, "notes/reader-report.md");
  if (stage === "reopen") {
    const text = readFileSync(report, "utf8");
    check(
      "persisted deep link in note",
      /\[\[@atlas2024#p2\.[a-f0-9-]+\]\]/.test(text),
    );
    await command("Literature report");
    check(
      "note and embed loaded after restart",
      await until(() =>
        document.querySelector(".cm-embed table")?.textContent.includes("9001"),
      ),
    );
    await js(() => {
      const link = [...document.querySelectorAll(".cm-wikilink")].find((node) =>
        node.textContent.includes("@atlas2024#p2."),
      );
      if (!link) throw new Error("Highlight wikilink was not decorated");
      const area = link.getBoundingClientRect();
      link.dispatchEvent(
        new MouseEvent("mousedown", {
          bubbles: true,
          cancelable: true,
          ctrlKey: true,
          button: 0,
          clientX: area.x + 10,
          clientY: area.y + area.height / 2,
        }),
      );
    });
    check(
      "deep link reopened exact PDF highlight",
      await until(
        () =>
          document.querySelector('[aria-label="PDF page number"]')?.value ===
            "2" && Boolean(document.querySelector("[data-highlight-id]")),
      ),
    );
    await shot("p4-reopened-highlight");
    const asset = await invoke("paper_pdf_open", { key: "atlas2024" });
    mkdirSync(join(other, ".researchos"), { recursive: true });
    writeFileSync(
      join(other, ".researchos/workspace.toml"),
      'version = 1\nname = "Other fixture"\nkind = "research"\n',
    );
    await invoke("workspace_open", { root: other });
    check(
      "workspace switch invalidates the previous PDF handles",
      await js(async (handle) => {
        try {
          await window.__TAURI_INTERNALS__.invoke("paper_pdf_range", {
            handle,
            offset: 0,
            length: 5,
          });
          return false;
        } catch (error) {
          return error.code === "notFound";
        }
      }, asset.handle),
    );
  } else {
    await command("Import paper");
    check(
      "library import exposes arXiv, DOI, BibTeX and PDF",
      await until(
        () =>
          Boolean(document.querySelector('[aria-label="Identifier source"]')) &&
          document.body.textContent.includes("Choose BibTeX") &&
          document.body.textContent.includes("Choose PDF"),
      ),
    );
    writeFileSync(
      join(ws, "library/watched.bib"),
      "@article{watched2026,title={Watched Literature Paper},year={2026}}\n",
    );
    check("watcher indexed a new bibliography", await paperReady("watched2026"));
    await command("Watched Literature Paper");
    check(
      "new bibliography is searchable without restarting",
      await until(() =>
        [...document.querySelectorAll("h2")].some(
          (h) => h.textContent === "Watched Literature Paper",
        ),
      ),
    );
    await command("quasiparticle", "Atlas of Methods");
    check(
      "palette opened PDF-only search hit",
      await until(() =>
        document
          .querySelector(".textLayer")
          ?.textContent.includes("Atlas introduction"),
      ),
    );
    await click("Find", '[aria-label="Paper tools"] button');
    await fill("Find PDF text", "quasiparticle");
    check(
      "reader located matching page",
      await until(() =>
        [...document.querySelectorAll("button")].some(
          (e) =>
            e.textContent.includes("Page 2") &&
            e.textContent.includes("Quasiparticle"),
        ),
      ),
    );
    await js(() =>
      [...document.querySelectorAll("button")]
        .find(
          (e) =>
            e.textContent.includes("Page 2") &&
            e.textContent.includes("Quasiparticle"),
        )
        .click(),
    );
    check(
      "page two displayed",
      await until(() =>
        document
          .querySelector(".textLayer")
          ?.textContent.includes("Quasiparticle"),
      ),
    );
    await js(() => {
      const span = [...document.querySelectorAll(".textLayer span")].find(
        (node) => node.textContent.includes("Quasiparticle"),
      );
      const range = document.createRange();
      range.selectNodeContents(span);
      const selection = getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
    });
    check(
      "PDF text selection can be anchored",
      await until(() =>
        [...document.querySelectorAll("button")].some(
          (e) => e.textContent === "Save highlight" && !e.disabled,
        ),
      ),
    );
    await click("Save highlight");
    check(
      "highlight persisted and overlaid",
      await until(
        () =>
          Boolean(document.querySelector("[data-highlight-id]")) &&
          document
            .querySelector("blockquote")
            ?.textContent.includes("Quasiparticle"),
      ),
    );
    await shot("p4-reader");
    const highlights = await invoke("paper_highlights", { key: "atlas2024" });
    const id = highlights.items[0].highlight.id;

    await click("Relationships", '[aria-label="Paper tools"] button');
    await fill("Target cite key", "metrics2024");
    await js(() => {
      const select = document.querySelector('[aria-label="Relationship type"]');
      select.value = "extends";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await click("Add relationship");
    check(
      "typed relation saved",
      await until(() =>
        [...document.querySelectorAll("button")].some(
          (e) => e.textContent === "Remove",
        ),
      ),
    );
    await click("Citation neighbors");
    check(
      "citation canvas rendered",
      await until(() =>
        Boolean(document.querySelector('[aria-label="Paper citation graph"]')),
      ),
    );
    await click("Relationships list");
    check(
      "directed edge appears in local graph",
      await until(() =>
        document
          .querySelector('[aria-label="Citation relationships"]')
          ?.textContent.includes("extends →"),
      ),
    );
    await shot("p4-citations");
    await click("@metrics2024", '[aria-label="Citation relationships"] button');
    check(
      "citation edge opens target paper",
      await until(() =>
        [...document.querySelectorAll("h2")].some(
          (h) => h.textContent === "Metrics and Measures",
        ),
      ),
    );

    await command("Literature report");
    check(
      "live SOTA preview loaded",
      await until(() =>
        [...document.querySelectorAll(".cm-embed table")].some((table) =>
          table.textContent.includes("Speed & throughput"),
        ),
      ),
    );
    await click("Open matrix", ".cm-embed button");
    check(
      "large matrix paged and virtualized",
      await until(() => {
        const matrix = document.querySelector('[aria-label="SOTA results"]');
        const displayed = matrix?.querySelectorAll('[role="row"]').length;
        return (
          matrix?.getAttribute("aria-rowcount") === "1203" &&
          displayed > 1 &&
          displayed < 80
        );
      }),
    );
    await js(() =>
      document
        .querySelector('[aria-label="atlas2024, Speed & throughput, 5"]')
        .click(),
    );
    await js(() => {
      const field = document.querySelector("#sota-cell-value");
      Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        "value",
      ).set.call(field, "9001");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Save cell");
    check(
      "typed metric saved and live embed refreshed",
      await until(() =>
        document.querySelector(".cm-embed table")?.textContent.includes("9001"),
      ),
    );
    await click("Export LaTeX");
    check(
      "LaTeX export escapes labels",
      await until(() =>
        document
          .querySelector('[aria-label="LaTeX matrix export"]')
          ?.value.includes("Speed " + String.fromCharCode(92) + "& throughput"),
      ),
    );
    await shot("p4-sota");

    const original = readFileSync(report, "utf8");
    const end = await js(() =>
      document
        .querySelector(".cm-line:last-child")
        .getBoundingClientRect()
        .toJSON(),
    );
    for (const type of ["mousePressed", "mouseReleased"])
      await send("Input.dispatchMouseEvent", {
        type,
        x: end.x + 4,
        y: end.y + end.height / 2,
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
    const link = "[[@atlas2024#p2." + id + "]]";
    await send("Input.insertText", { text: link });
    for (let i = 0; i < 60 && !readFileSync(report, "utf8").includes(link); i++)
      await pause(100);
    check(
      "typing after the embed preserves exact Markdown bytes",
      readFileSync(report, "utf8") === original + "\n" + link,
    );
    copyFileSync(
      join(ws, "library/pdf/atlas2024.pdf"),
      join(ws, "library/pdf/watched2026.pdf"),
    );
    check("watcher indexed a new managed PDF", await paperReady("watched2026", "indexed"));
    await command("Watched Literature Paper");
    check(
      "reader displays the newly indexed PDF",
      await until(() =>
        document.querySelector(".textLayer")?.textContent.includes("Atlas introduction"),
      ),
    );
  }
  check("no uncaught WebView errors", errors.length === 0);
} catch (error) {
  console.error(error.message, errors);
  console.error(
    await js(() => document.body?.innerText ?? "(document still loading)"),
  );
  await shot("p4-failure-" + stage).catch(() => {});
  process.exitCode = 1;
} finally {
  socket.close();
}
