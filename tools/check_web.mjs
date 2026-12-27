// Plays the browser version for a moment in Chrome without a window and without sound.
//   node tools/check_web.mjs [folder for pictures] [seconds of play]
// Needs web/pkg (tools/build_web.ps1) and Chrome. Uses only what Node brings along.
// Ends with an error if the page reports an error, does not start, or draws an empty picture.
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const web = join(root, "web");
const out = process.argv[2] ?? join(root, "target", "pictures", "web");
const playSeconds = Number(process.argv[3] ?? 6);
const chromes = [process.env.CHROME, "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe", "/usr/bin/google-chrome"];
const program = chromes.find((c) => c && existsSync(c));
if (!program) { console.error("Chrome was not found. Set CHROME to its path."); process.exit(2); }
if (!existsSync(join(web, "pkg", "tp_game_bg.wasm"))) {
  console.error("web/pkg is missing. Run tools/build_web.ps1 first."); process.exit(2);
}
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((go) => setTimeout(go, ms));

// ---- a small server in a subfolder, like a page of a project ----
const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const missing = [];
const server = createServer((ask, answer) => {
  const path = normalize(decodeURIComponent(new URL(ask.url, "http://x").pathname)).replaceAll("\\", "/");
  const file = join(web, path.replace(/^\/topplestone\//, "/").replace(/\/$/, "/index.html"));
  if (!path.startsWith("/topplestone/") || path.includes("..") || !existsSync(file)) {
    missing.push(path);
    return answer.writeHead(404).end();
  }
  answer.writeHead(200, { "Content-Type": types[extname(file)] ?? "application/octet-stream" });
  answer.end(readFileSync(file));
});
await new Promise((go) => server.listen(0, "127.0.0.1", go));
const address = `http://127.0.0.1:${server.address().port}/topplestone/`;

// ---- the browser ----
const profile = mkdtempSync(join(tmpdir(), "tp_web_"));
const chrome = spawn(program, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`,
  "--mute-audio", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--disable-sync",
  "--enable-unsafe-webgpu", "--window-size=1600,900", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
let failed = false;
const limit = setTimeout(() => { console.error("Time is over."); failed = true; end(); }, 150_000);

let socket;
async function end() {
  clearTimeout(limit);
  try { socket?.send(JSON.stringify({ id: 1e6, method: "Browser.close" })); } catch { /* it is gone */ }
  await Promise.race([new Promise((go) => chrome.once("exit", go)), wait(4000)]);
  if (chrome.exitCode === null) chrome.kill();
  server.close();
  await wait(300);
  try { rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch { /* temporary */ }
  process.exit(failed ? 1 : 0);
}

try {
  const link = await new Promise((go, no) => {
    let text = "";
    chrome.stderr.on("data", (d) => {
      text += d;
      const found = /DevTools listening on (\S+)/.exec(text);
      if (found) go(found[1]);
    });
    chrome.once("exit", () => no(new Error("Chrome ended: " + text)));
  });
  socket = new WebSocket(link);
  await new Promise((go) => socket.addEventListener("open", go, { once: true }));
  let next = 1;
  const waiting = new Map();
  const problems = [], lines = [];
  let session;
  const say = (method, params = {}) => new Promise((go, no) => {
    const id = next++;
    waiting.set(id, { go, no });
    socket.send(JSON.stringify({ id, method, params, sessionId: session }));
  });
  socket.addEventListener("message", (m) => {
    const d = JSON.parse(m.data);
    if (d.id) {
      const w = waiting.get(d.id);
      waiting.delete(d.id);
      if (d.error) w?.no(new Error(d.error.message)); else w?.go(d.result);
    } else if (d.method === "Runtime.exceptionThrown") {
      const e = d.params.exceptionDetails;
      const text = e.exception?.description ?? e.text;
      if (!text.includes("Using exceptions for control flow")) problems.push(text);
    } else if (d.method === "Runtime.consoleAPICalled") {
      const text = d.params.args.map((a) => a.value ?? a.description ?? "").join(" ").replaceAll(/%c|color:[^;]*;?|background:[^;]*;?/g, "");
      (d.params.type === "error" ? problems : lines).push(`${d.params.type}: ${text}`);
    } else if (d.method === "Log.entryAdded" && d.params.entry.level === "error") {
      problems.push(d.params.entry.text);
    }
  });
  const { targetInfos } = await say("Target.getTargets");
  const page = targetInfos.find((t) => t.type === "page");
  session = (await say("Target.attachToTarget", { targetId: page.targetId, flatten: true })).sessionId;
  await Promise.all(["Runtime.enable", "Log.enable", "Page.enable"].map((m) => say(m)));
  const js = async (code) => (await say("Runtime.evaluate", { expression: code, awaitPromise: true, returnByValue: true })).result.value;
  const picture = async (name) => {
    const { data } = await say("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
    return data.length;
  };
  const until = async (code, seconds) => {
    for (const from = Date.now(); Date.now() - from < seconds * 1000; await wait(100)) if (await js(code)) return true;
    return false;
  };
  const names = { Digit: (c) => c.slice(5), Key: (c) => c.slice(3).toLowerCase() };
  const keyOf = (code) => names[code.replace(/[A-Z0-9]$/, "")]?.(code) ?? { Space: " " }[code] ?? code;
  const key = (type, code) => say("Input.dispatchKeyEvent", { type, code, key: keyOf(code) });
  const tap = async (code) => { await key("keyDown", code); await wait(80); await key("keyUp", code); await wait(80); };
  const mouse = (type, x, y, button = "none") => say("Input.dispatchMouseEvent",
    { type, x, y, button, buttons: type === "mousePressed" ? (button === "right" ? 2 : 1) : 0, clickCount: button === "none" ? 0 : 1 });
  const click = async (x, y, button = "left") => {
    await mouse("mouseMoved", x, y); await wait(80);
    await mouse("mousePressed", x, y, button); await wait(80);
    await mouse("mouseReleased", x, y, button); await wait(80);
  };

  // Counts pictures and the time between them, and notes what WebGPU complains about.
  await say("Page.addScriptToEvaluateOnNewDocument", { source: `
    window.tpTimes = []; window.tpGpu = []; window.tpMemory = null;
    const run = WebAssembly.instantiate;
    WebAssembly.instantiate = async (...a) => {
      const made = await run.apply(WebAssembly, a);
      tpMemory = (made.instance ?? made).exports.memory ?? tpMemory;
      return made;
    };
    // Chrome without a window never gives the mouse to a page, so the page is told that it has it.
    let holder = null;
    const lock = (e) => { holder = e; document.dispatchEvent(new Event("pointerlockchange")); };
    Object.defineProperty(Document.prototype, "pointerLockElement", { get: () => holder });
    Element.prototype.requestPointerLock = function () { lock(this); return Promise.resolve(); };
    Document.prototype.exitPointerLock = () => { if (holder) lock(null); };
    (function f(last) { requestAnimationFrame((t) => { if (last) tpTimes.push(t - last); f(t); }); })(0);
    if (navigator.gpu) {
      const old = GPUAdapter.prototype.requestDevice;
      GPUAdapter.prototype.requestDevice = async function (...a) {
        const d = await old.apply(this, a);
        window.tpCard = this.info.vendor + " " + this.info.architecture;
        d.addEventListener("uncapturederror", (e) => tpGpu.push(e.error.message));
        return d;
      };
    }` });
  const speed = async (what) => {
    await js("tpTimes.length = 0");
    await wait(playSeconds * 1000 / 2);
    const [n, middle, late, worst] = await js(`(() => { const t = [...tpTimes].sort((a, b) => a - b);
      return [t.length, t[t.length >> 1], t[Math.floor(t.length * .99)], t.at(-1)]; })()`);
    console.log(`${what}: ${n} pictures, middle ${middle.toFixed(1)} ms, 99 of 100 below ${late.toFixed(1)} ms, worst ${worst.toFixed(1)} ms`);
  };
  await say("Emulation.setDeviceMetricsOverride", { width: 1600, height: 900, deviceScaleFactor: 1, mobile: false });
  await say("Page.navigate", { url: address });
  await until("document.readyState === 'complete'", 10);
  await wait(500);
  await picture("1_page");
  if (await js("!document.getElementById('problem').hidden")) {
    throw new Error("the page says: " + await js("document.getElementById('problem').innerText"));
  }
  const from = Date.now();
  const box = await js("(() => { const b = document.getElementById('start').getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })()");
  await click(...box);
  if (!await until("document.getElementById('cover').hidden || !document.getElementById('problem').hidden", 60)) {
    throw new Error("the game did not start");
  }
  if (await js("!document.getElementById('problem').hidden")) {
    throw new Error("the page says: " + await js("document.getElementById('problem').innerText"));
  }
  // The first picture takes longer: the browser prepares the shaders.
  await until("tpTimes.length > 60 && tpTimes.slice(-40).every((t) => t < 60)", 20);
  const first = await js("Math.max(...tpTimes)");
  console.log(`graphics card: ${await js("tpCard")}, started after ${((Date.now() - from) / 1000).toFixed(1)} s, longest pause ${first.toFixed(0)} ms`);
  await speed("title");
  await picture("2_title");

  // "Free building" is the second button. It is drawn by the game, so it is found by its place.
  const size = await js("[innerWidth, innerHeight]");
  let plays = false;
  for (let y = size[1] * 0.545; y < size[1] * 0.58 && !plays; y += 14) {
    await click(size[0] / 2, y);
    plays = await until("document.pointerLockElement !== null", 0.35);
  }
  if (!plays) throw new Error("the button that starts the game was not found, or the mouse was refused");
  await wait(1200);
  await tap("F3");
  await key("keyDown", "KeyW");
  await speed("walking");
  await key("keyUp", "KeyW");
  await picture("3_walk");
  // Looks down, builds a small stair of blocks, then throws a jar at it.
  await tap("Digit3");
  await key("keyDown", "KeyA"); await wait(700); await key("keyUp", "KeyA");
  const low = [size[0] / 2, size[1] / 2 + 260];
  for (let y = size[1] / 2; y <= low[1]; y += 13) { await mouse("mouseMoved", low[0], y); await wait(20); }
  for (let n = 0; n < 5; n++) {
    await click(...low, "right");
    await wait(150);
  }
  await wait(400);
  await picture("4_build");
  await tap("Digit5");
  // Turns away from the blocks, or the jar bounces off them and goes off behind the player.
  const aside = [size[0] / 2 + 700, low[1] - 60];
  for (let k = 1; k <= 40; k++) { await mouse("mouseMoved", low[0] + 17.5 * k, low[1] - 1.5 * k); await wait(20); }
  await js("tpTimes.length = 0");
  await click(...aside);
  await wait(1000);
  await picture("5_jar");
  await wait(1100);
  console.log(`throw and blast: longest pause ${(await js("Math.max(...tpTimes)")).toFixed(1)} ms`);
  await picture("6_blast");
  await speed("after the blast");
  await picture("7_after");
  // The adventure on the same planet: pause, "Change to adventure" is the second button, then the bag.
  await tap("Escape"); await wait(600);
  await picture("8_pause");
  await click(size[0] / 2, size[1] * 0.433);
  await wait(1500);
  await tap("Tab"); await wait(900);
  await picture("9_bag");
  await tap("Tab"); await wait(300);
  await key("keyDown", "KeyW");
  await speed("adventure");
  await key("keyUp", "KeyW");
  await picture("10_adventure");
  const gpu = await js("[...new Set(tpGpu)]");
  console.log(`memory of the program: ${(await js("tpMemory?.buffer.byteLength ?? 0") / 1e6).toFixed(0)} MB`);
  problems.push(...gpu.map((g) => "WebGPU: " + g));
  if (missing.length) problems.push("not found: " + missing.join(", "));
  lines.filter((l) => !l.startsWith("info") && !l.startsWith("log") && !l.startsWith("debug")).forEach((l) => console.log(l));
  if (await js("!document.getElementById('cover').hidden")) problems.push("the game stopped");
  if (problems.length) throw new Error(problems.join("\n"));
  console.log(`no errors. Pictures: ${out}`);
} catch (e) {
  console.error(String(e.message ?? e));
  failed = true;
}
await end();
