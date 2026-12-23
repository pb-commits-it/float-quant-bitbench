import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { spawn } from "node:child_process";

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".woff2": "font/woff2",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".wasm": "application/wasm",
  ".txt": "text/plain; charset=utf-8",
};

export async function startStaticServer(rootDir, extraRoutes = {}) {
  const absRoot = path.resolve(rootDir);
  const server = http.createServer((req, res) => {
    const urlPath = (req.url || "/").split("?")[0];
    if (urlPath in extraRoutes && fs.existsSync(extraRoutes[urlPath])) {
      const target = extraRoutes[urlPath];
      const ext = path.extname(target).toLowerCase();
      res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
      fs.createReadStream(target).on("error", () => res.destroy()).pipe(res);
      return;
    }
    const rel = urlPath === "/" ? "index.html" : urlPath.replace(/^\/+/, "");
    const full = path.resolve(absRoot, rel);
    if (!full.startsWith(absRoot + path.sep) && full !== absRoot) {
      res.writeHead(403);
      res.end("forbidden");
      return;
    }
    if (!fs.existsSync(full) || !fs.statSync(full).isFile()) {
      res.writeHead(404);
      res.end("not found");
      return;
    }
    const ext = path.extname(full).toLowerCase();
    res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
    fs.createReadStream(full).on("error", () => res.destroy()).pipe(res);
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  return { server, port, baseUrl: `http://127.0.0.1:${port}` };
}

function findChromeBin() {
  const candidates = [
    process.env.CHROME_BIN,
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ].filter(Boolean);
  for (const bin of candidates) {
    if (fs.existsSync(bin)) return bin;
  }
  throw new Error("No Chrome/Chromium binary found (set CHROME_BIN)");
}

async function openCdpSocket(url) {
  const ws = new WebSocket(url);
  await new Promise((res, rej) => {
    ws.addEventListener("open", res, { once: true });
    ws.addEventListener("error", rej, { once: true });
  });
  let nextId = 1;
  const pending = new Map();
  const listeners = new Map();

  ws.addEventListener("message", (ev) => {
    const msg = JSON.parse(ev.data.toString());
    if (msg.id && pending.has(msg.id)) {
      const { res, rej } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) rej(new Error(JSON.stringify(msg.error)));
      else res(msg.result);
    } else if (msg.method && listeners.has(msg.method)) {
      for (const fn of listeners.get(msg.method)) fn(msg.params);
    }
  });

  return {
    send(method, params = {}) {
      const id = nextId++;
      ws.send(JSON.stringify({ id, method, params }));
      return new Promise((res, rej) => pending.set(id, { res, rej }));
    },
    on(method, fn) {
      if (!listeners.has(method)) listeners.set(method, []);
      listeners.get(method).push(fn);
    },
    close() {
      ws.close();
    },
  };
}

export async function launchHeadlessChrome() {
  const bin = findChromeBin();
  const userData = fs.mkdtempSync("/tmp/fqb-cdp-");
  const needNoSandbox =
    process.env.CI === "true" ||
    process.env.CHROME_NO_SANDBOX === "1" ||
    fs.existsSync("/.dockerenv");
  const chromeArgs = [
    "--headless=new",
    ...(needNoSandbox ? ["--no-sandbox"] : []),
    "--disable-gpu",
    "--disable-dev-shm-usage",
    "--remote-debugging-port=0",
    `--user-data-dir=${userData}`,
    "about:blank",
  ];
  const chrome = spawn(bin, chromeArgs, {
    stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, TMPDIR: "/tmp" },
  });

  const wsUrl = await new Promise((resolve, reject) => {
    let buf = "";
    const t = setTimeout(() => reject(new Error("Chrome CDP timeout: " + buf)), 15000);
    chrome.stderr.on("data", (d) => {
      buf += d.toString();
      const m = buf.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (m) {
        clearTimeout(t);
        resolve(m[1]);
      }
    });
    chrome.on("exit", (code) => {
      clearTimeout(t);
      reject(new Error(`Chrome exited ${code}: ${buf}`));
    });
  });

  const browser = await openCdpSocket(wsUrl);
  const { targetId } = await browser.send("Target.createTarget", { url: "about:blank" });
  const page = await openCdpSocket(
    wsUrl.replace(/\/devtools\/browser\/.*/, `/devtools/page/${targetId}`)
  );

  async function evalJson(expression) {
    const r = await page.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (r.exceptionDetails) {
      throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text || "JS exception");
    }
    return r.result.value;
  }

  async function close() {
    page.close();
    browser.close();
    chrome.kill("SIGTERM");
    await new Promise((resolve) => {
      const t = setTimeout(() => { chrome.kill("SIGKILL"); resolve(); }, 2500);
      chrome.once("exit", () => { clearTimeout(t); resolve(); });
    });
    fs.rmSync(userData, { recursive: true, force: true, maxRetries: 5, retryDelay: 50 });
  }

  return { page, evalJson, close };
}
