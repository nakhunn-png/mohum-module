// 패널과 service 를 가짜 SDK 로 브라우저에서 본다: http://127.0.0.1:8796/ (가짜 상주 프로그램은 window.side). 20분 뒤 스스로 꺼진다
const http = require("http"), fs = require("fs"), path = require("path"), R = path.join(__dirname, "../module");
const SDK = `const W = window, subs = [], ch = {}; W.store = {}; W.sent = [];
export const storage = { getSnapshot: async () => ({ values: { ...W.store } }), get: async (k) => W.store[k] ?? null, subscribe: async (f) => { subs.push(f); return () => {}; }, batch: async ({ operations }) => { for (const o of operations) W.store[o.key] = o.value; for (const f of subs) f({ values: { ...W.store } }); } };
export const telemetry = { subscribe: async (f) => { W.tele = f; return () => { W.tele = null; }; } };   // window.tele({ position: { quality: "live", value: { x, y } }, heading: … })
export const notifications = { show: async (n) => { (W.toasts ??= []).push(n); return {}; } };
export const messages = { publish: async (c, payload) => { for (const f of ch[c] ?? []) f({ payload: structuredClone(payload) }); }, subscribe: async (c, f) => { (ch[c] ??= []).push(f); return () => {}; } };
export const sidecars = { startResident: async (id, o, on) => { W.input = o.input; W.side = (s) => on({ kind: 'message', data: s }); W.st = (state, code) => on({ kind: 'state', state, reason: code ? { code } : null }); setTimeout(() => W.st('running'), 0); return { send: async (m) => { W.sent.push(m); }, stop: async () => {} }; } };`;
http.createServer((q, s) => { const u = q.url.split("?")[0]; const put = (t, b) => { s.writeHead(200, { "Content-Type": t, "Cache-Control": "no-store" }); s.end(b); };
  if (u === "/sdk.js") return put("text/javascript;charset=utf-8", SDK);
  if (u === "/") return put("text/html;charset=utf-8", `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><link rel="stylesheet" href="/surfaces/panel/main.css"><script type="importmap">{"imports":{"@dho/sdk":"/sdk.js"}}</script><body>${fs.readFileSync(path.join(R, "surfaces/panel/index.html"), "utf8")}<script type="module" src="/services/link.js"></script><script type="module" src="/surfaces/panel/main.js"></script>`);
  const f = path.join(R, u); if (!f.startsWith(R) || !fs.existsSync(f)) { s.writeHead(404); return s.end(); }
  put(u.endsWith(".js") ? "text/javascript;charset=utf-8" : u.endsWith(".css") ? "text/css;charset=utf-8" : "image/png", fs.readFileSync(f)); }).listen(8796, "127.0.0.1");
setTimeout(() => process.exit(0), 20 * 60e3); console.log("켜짐");
