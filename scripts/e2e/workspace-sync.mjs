// Test desktop-to-desktop sync with a local Git remote and synthetic workspace files.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const scripts = dirname(fileURLToPath(import.meta.url));
const executable = resolve(scripts, "../../target/release/all-in-one.exe");
assert.ok(existsSync(executable), "Build the release app before running the sync pilot");
const root = mkdtempSync(join(tmpdir(), "ros-sync-pilot-"));
const remote = join(root, "workspace.git");
const pc = join(root, "pc");
const laptop = join(root, "laptop");
const pdf = "library/pdf/atlas2024.pdf";
const note = "notes/study.md";
const reviews = ".researchos/srs/reviews.jsonl";
const cache = ".researchos/cache/index.db";
const preferences = ".researchos/workspace.toml";
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
console.log("Pilot: " + root);

function run(program, args, cwd, expected = 0) {
  const result = spawnSync(program, args, { cwd, encoding: "utf8", windowsHide: true });
  if (result.error) throw result.error;
  assert.equal(result.status, expected, result.stderr || result.stdout);
  return result.stdout.trim();
}

function git(cwd, ...args) {
  return run("git", args, cwd);
}

function commit(cwd, message, ...files) {
  git(cwd, "add", "--", ...files);
  git(cwd, "-c", "user.name=ResearchOS Sync Pilot", "-c", "user.email=sync-pilot@example.invalid", "commit", "-m", message);
}

function write(cwd, relative, contents) {
  const path = join(cwd, relative);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, contents);
}

function localPreferences(cwd) {
  write(cwd, preferences, 'version = 1\nname = "ResearchOS Sync Pilot"\nkind = "research"\n');
}

function pass(message) {
  console.log("PASS " + message);
}

async function inApp(workspace, port, test) {
  const child = spawn(executable, ["--test-harness", workspace], {
    env: {
      ...process.env,
      RESEARCHOS_APP_DATA_DIR: join(root, "app-data", String(port)),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
    stdio: "ignore",
    windowsHide: true,
  });
  let socket;
  try {
    let page;
    for (let i = 0; i < 120 && !page; i++) {
      try {
        const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
        page = pages.find((item) => item.type === "page" && !item.url.startsWith("devtools:"));
      } catch {
        // WebView2 is still starting.
      }
      if (!page) await pause(100);
    }
    assert.ok(page, "WebView2 did not start");
    socket = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((ok, fail) => {
      socket.addEventListener("open", ok, { once: true });
      socket.addEventListener("error", fail, { once: true });
    });
    let id = 0;
    await test(async (command, args = {}) => {
      const current = ++id;
      const result = await new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          socket.removeEventListener("message", receive);
          reject(new Error(command + " timed out"));
        }, 12_000);
        function receive(event) {
          const message = JSON.parse(event.data);
          if (message.id !== current) return;
          clearTimeout(timer);
          socket.removeEventListener("message", receive);
          if (message.error || message.result.exceptionDetails) {
            reject(new Error(JSON.stringify(message.error ?? message.result.exceptionDetails)));
          } else {
            resolve(message.result.result.value);
          }
        }
        socket.addEventListener("message", receive);
        socket.send(JSON.stringify({
          id: current,
          method: "Runtime.evaluate",
          params: {
            expression: `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`,
            awaitPromise: true,
            returnByValue: true,
          },
        }));
      });
      return result;
    });
  } finally {
    socket?.close();
    if (child.exitCode === null) {
      const exited = new Promise((resolve) => child.once("exit", resolve));
      child.kill();
      await exited;
    }
  }
}

async function until(description, check) {
  for (let i = 0; i < 100; i++) {
    try {
      const result = await check();
      if (result) return result;
    } catch (error) {
      if (i === 99) throw error;
    }
    await pause(100);
  }
  assert.fail(description);
}

git(root, "init", "--bare", "--initial-branch=main", remote);
run(process.execPath, [join(scripts, "phase4-fixture.mjs"), pc], root);
localPreferences(pc);
// Share only reviewed source files. This is the pilot's policy, local to its repository.
write(pc, ".gitignore", [
  "*",
  "!/.gitignore",
  "!/.gitattributes",
  "!/notes/",
  "!/notes/*.md",
  "!/library/",
  "!/library/*.bib",
  "!/library/pdf/",
  "!/library/pdf/*.pdf",
  "!/sota/",
  "!/sota/*.json",
  "!/.researchos/",
  "!/.researchos/srs/",
  "!/.researchos/srs/reviews.jsonl",
  "",
].join("\n"));
write(pc, ".gitattributes", "*.md text eol=lf\n*.jsonl text eol=lf\n*.pdf binary\n");
const prompt = "::recall [mass] What is mass?\nInertia.\n:::\n";
write(pc, note, "# Sync review\n\n" + prompt + "\nInitial notes from the PC.\n");
write(pc, ".researchos/agents/sessions/example.jsonl", "Local transcript fixture\n");
write(pc, ".env", "LOCAL_ONLY=fixture\n");
git(pc, "init", "--initial-branch=main");

await inApp(pc, 9356, async (invoke) => {
  const due = await until("The PC should index one due review", async () => {
    const queue = await invoke("study_queue");
    return queue.total === 1 && queue.next;
  });
  await invoke("study_review", {
    request: { id: due.card.id, revision: due.revision, lastReviewMs: due.lastReviewMs, rating: "good" },
  });
});
pass("ResearchOS saved a review on the PC");

commit(pc, "Seed the workspace", ".gitignore", ".gitattributes", "notes", "library", "sota", reviews);
const tracked = git(pc, "ls-files").split("\n");
for (const path of [preferences, cache, ".env", ".researchos/agents/sessions/example.jsonl"]) {
  assert.ok(!tracked.includes(path), `Local-only file was tracked: ${path}`);
}
git(pc, "remote", "add", "origin", remote);
git(pc, "push", "--set-upstream", "origin", "main");
git(root, "clone", remote, laptop);
assert.ok(!existsSync(join(laptop, cache)), "The clone should build its own cache");
assert.ok(!existsSync(join(laptop, preferences)), "Workspace preferences should stay local");
localPreferences(laptop);
const hash = (cwd) => createHash("sha256").update(readFileSync(join(cwd, pdf))).digest("hex");
assert.equal(hash(laptop), hash(pc));
pass("Notes, PDF bytes and review history transferred without local application data");

await inApp(laptop, 9357, async (invoke) => {
  const results = await until("The laptop should index the shared PDF", async () => {
    const matches = await invoke("paper_pdf_find", { key: "atlas2024", text: "quasiparticle" });
    return matches.length && matches;
  });
  assert.ok(results.some((match) => match.page === 2));
  const queue = await invoke("study_queue");
  assert.equal(queue.total, 1);
  assert.equal(queue.due, 0);
  assert.ok(queue.nextDueMs > Date.now());
});
pass("ResearchOS rebuilt its index and replayed the same review schedule on the laptop");

const baseline = readFileSync(join(laptop, note), "utf8");
write(laptop, note, baseline + "\nLaptop observation.\n");
commit(laptop, "Add a laptop observation", note);
git(laptop, "push");
git(pc, "pull", "--ff-only");
assert.match(readFileSync(join(pc, note), "utf8"), /Laptop observation\./);
pass("A laptop edit synced back to the PC");

// Fast-forward-only catches divergence before a conflict can modify a workspace file.
write(pc, note, baseline + "\nPC draft.\n");
commit(pc, "Edit offline on the PC", note);
write(laptop, note, baseline + "\nLaptop draft.\n");
commit(laptop, "Edit offline on the laptop", note);
git(laptop, "push");
git(pc, "fetch", "origin");
run("git", ["merge", "--ff-only", "origin/main"], pc, 128);
assert.match(readFileSync(join(pc, note), "utf8"), /PC draft\./);
assert.match(git(pc, "show", `origin/main:${note}`), /Laptop draft\./);
assert.equal(git(pc, "status", "--porcelain"), "");
pass("Divergent edits kept both drafts and required an explicit merge");

run("git", ["merge", "--no-commit", "origin/main"], pc, 1);
assert.equal(git(pc, "diff", "--name-only", "--diff-filter=U"), note);
write(pc, note, baseline + "\nLaptop observation.\n\nPC draft.\nLaptop draft.\n");
commit(pc, "Resolve the overlapping drafts", note);
git(pc, "push");
git(laptop, "pull", "--ff-only");
assert.equal(readFileSync(join(laptop, note), "utf8"), readFileSync(join(pc, note), "utf8"));
assert.equal(git(pc, "rev-parse", "HEAD"), git(laptop, "rev-parse", "HEAD"));
pass("The resolved note converged on both computers");
