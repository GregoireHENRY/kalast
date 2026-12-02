// Run a Python script in kalast's page, in a headless Chrome of its own, and
// print what the script printed: raw Chrome DevTools Protocol, nothing to install.
//
//   node run_in_page.mjs <page url, e.g. http://127.0.0.1:8777/> <script.py> [--timeout 600] [--file path=local ...]
//   node run_in_page.mjs <page url> --page-file examples/moon/equator.py [--argv "gpu"]
//
// With `--page-file` the script is one of the page's own files (an example), run under its own path.
//
//   node run_in_page.mjs <page url> --direct examples/sphere/tpm.py --seconds 25
//
// With `--direct` the page is opened on that file as a visitor opens it (`#path`): what it prints in the first
// `--seconds` is shown, for a script that drives the app and has no end. Exit status 1 if it printed a traceback.
// `--play` then presses P, which sets a held simulation going, waits as long again, and says how far the
// simulation's iteration went meanwhile (read from the engine).
//
// The script, and each `--file` (a path in the page's files = a local file), go
// into the page's storage as files of the visitor's (`kalast:file:<path>`), which
// the page restores as it opens; the address then names a wrapper script, which
// the page runs as `kalast file.py` runs one. The wrapper executes the script as
// `__main__`, prints its traceback if it raises, and a last line this program
// waits for. What Python prints reaches the browser's console (python.js), read
// here. Exit status: 0 the script ended without an exception, 1 it raised, 2 the
// page or the browser failed, 3 the time ran out.

import { spawn } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const args = process.argv.slice(2);
const base = args.shift();
let script = null;
let pageFile = null;
let direct = null;
let seconds = 20;
let play = false;
let argv = [];
let timeout = 600;
const files = [];
let quiet = false;
for (let i = 0; i < args.length; i++) {
  if (args[i] === "--timeout") timeout = Number(args[++i]);
  else if (args[i] === "--file") {
    const [path, local] = args[++i].split("=");
    files.push([path, local]);
  } else if (args[i] === "--quiet") quiet = true;
  else if (args[i] === "--page-file") pageFile = args[++i];
  else if (args[i] === "--direct") direct = args[++i];
  else if (args[i] === "--seconds") seconds = Number(args[++i]);
  else if (args[i] === "--play") play = true;
  else if (args[i] === "--argv") argv = args[++i].split(" ").filter(Boolean);
  else if (!script) script = args[i];
}
if (!base || (!script && !pageFile && !direct)) {
  console.error("usage: node run_in_page.mjs <page url> <script.py> [--timeout s] [--file path=local ...]");
  process.exit(2);
}

const CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const port = 9400 + Math.floor(Math.random() * 400);
// Chrome's profile for these runs, kept between them so that Python and its packages are fetched once.
const profile = join(tmpdir(), "kalast_page_chrome_profile");
mkdirSync(profile, { recursive: true });
const chrome = spawn(CHROME, [
  "--headless=new",
  `--remote-debugging-port=${port}`,
  `--user-data-dir=${profile}`,
  "--no-first-run",
  "--no-default-browser-check",
  "--enable-unsafe-webgpu",
  "--enable-features=WebGPU",
  "--use-angle=metal",
  "--ignore-gpu-blocklist",
  "--window-size=1400,900",
  "about:blank",
], { stdio: ["ignore", "ignore", "ignore"] });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let status = 2;
const finish = async (code) => {
  status = code;
  try { chrome.kill("SIGTERM"); } catch {}
  await sleep(300);
  process.exit(status);
};
process.on("SIGINT", () => finish(2));

async function target() {
  for (let i = 0; i < 100; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
      const page = list.find((t) => t.type === "page");
      if (page) return page.webSocketDebuggerUrl;
    } catch {}
    await sleep(100);
  }
  throw new Error("Chrome did not start");
}

const ws = new WebSocket(await target());
await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
let next = 0;
const waiting = new Map();
const listeners = [];
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id !== undefined && waiting.has(msg.id)) {
    const { resolve, reject } = waiting.get(msg.id);
    waiting.delete(msg.id);
    if (msg.error) reject(new Error(msg.error.message)); else resolve(msg.result);
  } else if (msg.method) for (const l of listeners) l(msg);
};
const send = (method, params = {}) => new Promise((resolve, reject) => {
  const id = ++next;
  waiting.set(id, { resolve, reject });
  ws.send(JSON.stringify({ id, method, params }));
});
const evaluate = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
};

const WRAPPER = `import contextlib, io, sys, traceback
TARGET = ${JSON.stringify(pageFile ?? "scripts/_target.py")}
ARGV = ${JSON.stringify(argv)}
_buf = io.StringIO()
_ok = True
with contextlib.redirect_stdout(_buf), contextlib.redirect_stderr(_buf):
    try:
        _path = TARGET
        sys.argv = [_path] + ARGV
        _src = open(_path).read()
        exec(compile(_src, _path, "exec"), {"__name__": "__main__", "__file__": _path})
    except SystemExit as _e:
        _ok = _e.code in (None, 0)
        print("@@EXIT@@", _e.code)
    except BaseException:
        _ok = False
        traceback.print_exc()
for _line in _buf.getvalue().splitlines():
    sys.stdout.write("@@| " + _line + "\\n")
sys.stdout.write("@@DONE@@ ok\\n" if _ok else "@@DONE@@ raised\\n")
`;

let ended = null;
let traced = false;
const text = (a) => (a.value !== undefined ? String(a.value) : a.description ?? "");
listeners.push((msg) => {
  if (msg.method === "Runtime.consoleAPICalled") {
    const line = msg.params.args.map(text).join(" ");
    if (direct) {
      if (msg.params.type === "log") process.stdout.write(line === "" ? "\n" : line);
      else if (!quiet) console.log(`\n[${msg.params.type}] ${line}`);
      if (/Traceback \(most recent call last\)/.test(line)) traced = true;
      return;
    }
    if (line.startsWith("@@DONE@@")) ended = line.includes("ok") ? 0 : 1;
    else if (line.startsWith("@@| ")) console.log(line.slice(4));
    else if (line === "@@|") console.log("");
    else if (msg.params.type !== "log" && !quiet) console.log(`[${msg.params.type}] ${line}`);
  } else if (msg.method === "Runtime.exceptionThrown") {
    console.log(`[page exception] ${msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text}`);
  }
});

await send("Runtime.enable");
await send("Page.enable");
// The page's origin, for its storage: a path the server does not have.
await send("Page.navigate", { url: new URL("_storage_only_", base).href });
await sleep(500);
const put = { "scripts/_run.py": WRAPPER };
if (script) put["scripts/_target.py"] = readFileSync(script, "utf8");
for (const [path, local] of files) put[path] = readFileSync(local, "utf8");
await evaluate(`(() => {
  for (const k of Object.keys(localStorage)) if (k.startsWith("kalast:file:scripts/") || k.startsWith("kalast:gone:")) localStorage.removeItem(k);
  const files = ${JSON.stringify(put)};
  for (const [path, text] of Object.entries(files)) localStorage.setItem("kalast:file:" + path, text);
  return Object.keys(localStorage).length;
})()`);
await send("Page.navigate", { url: "about:blank" });
await sleep(200);
if (direct) {
  await send("Page.navigate", { url: new URL("#" + direct, base).href });
  await sleep(seconds * 1000);
  if (play) {
    const iteration = () => evaluate(`(async () => {
      const url = performance.getEntriesByType("resource").map((e) => e.name).find((n) => n.endsWith("kalast_web.js"));
      const k = await import(url);
      return [k.py_get("State", 0, "iteration"), k.py_get("State", 0, "is_paused")];
    })()`);
    const before = await iteration();
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 700, y: 400 });
    for (const type of ["keyDown", "keyUp"]) {
      await send("Input.dispatchKeyEvent", { type, key: "p", code: "KeyP", windowsVirtualKeyCode: 80, nativeVirtualKeyCode: 80, text: type === "keyDown" ? "p" : undefined });
    }
    await sleep(seconds * 1000);
    const after = await iteration();
    console.log(`\n[play] iteration ${before[0]} (paused ${before[1]}) -> ${after[0]} (paused ${after[1]})`);
  }
  const s = await evaluate(`document.getElementById("status")?.textContent ?? ""`).catch(() => "");
  if (s) console.log(`\n[page status] ${s}`);
  console.log("");
  await finish(traced || s ? 1 : 0);
}
await send("Page.navigate", { url: new URL("#scripts/_run.py", base).href });

const began = Date.now();
let gpuChecked = false;
while (ended === null) {
  await sleep(250);
  if (!gpuChecked && Date.now() - began > 4000) {
    gpuChecked = true;
    const s = await evaluate(`document.getElementById("status")?.textContent ?? ""`).catch(() => "");
    if (s && !/Starting/.test(s)) {
      console.log(`[page status] ${s}`);
      await finish(2);
    }
  }
  if (Date.now() - began > timeout * 1000) {
    console.log(`[timeout after ${timeout} s]`);
    await finish(3);
  }
}
await finish(ended);
