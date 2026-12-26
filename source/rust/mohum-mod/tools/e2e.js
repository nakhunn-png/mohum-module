// 진짜 mohum-side.exe 와 모험웹(이 폴더의 mohum/)을 이어 본다. 웹이 닫힌 동안 읽어 둔 기록을 미리 넣어 두고 켠다. 외부 연결은 막는다.
// 사용: node tools/e2e.js <exe> → http://127.0.0.1:8792/ (단추 대신 /ctl?say=<JSON>, 지금 상태 /ctl). 10분 뒤 스스로 꺼진다
const { spawn } = require("child_process"), http = require("http"), fs = require("fs"), os = require("os"), path = require("path"), W = path.join(__dirname, "../../../mohum");
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mohum-e2e-"));
const hex = (l) => { const v = []; for (const i of l) v[i >> 2] = (v[i >> 2] || 0) | (1 << (i & 3)); return Array.from(v, (x) => (x || 0).toString(16)).join(""); };
const ids = [10, 100, 1000, 3941], a = "2".repeat(5) + "." + "1";
fs.writeFileSync(path.join(dir, "mohum-book.json"), JSON.stringify({ c: [{}, { n: "시험둘", named: true, v: hex(ids), a, pv: hex(ids), pa: a }], last: { i: 1, to: [] } }));
const p = spawn(process.argv[2], [], { env: { SystemRoot: process.env.SystemRoot, windir: process.env.windir, PATH: process.env.PATH, TEMP: dir, TMP: dir, DHO_SIDECAR_DATA_DIR: dir } });
const say = (o) => p.stdin.write(JSON.stringify(o) + "\n"); let buf = "", book = null; p.stdout.on("data", (d) => { buf += d; let i; while ((i = buf.indexOf("\n")) >= 0) { const l = JSON.parse(buf.slice(0, i)); buf = buf.slice(i + 1); if (l.data?.kind === "book") book = l.data; } });
say({ t: "hello", protocol: "ndjson-v1", navigatorVersion: "2.2.3", input: { scanOff: true, navOff: true } }); say({ t: "target", hud: null, survey: null, clients: [] });
const end = () => { say({ t: "stop" }); setTimeout(() => { fs.rmSync(dir, { recursive: true, force: true }); process.exit(0); }, 800); };
const TY = { html: "text/html;charset=utf-8", js: "text/javascript;charset=utf-8", css: "text/css;charset=utf-8", json: "application/json", png: "image/png", avif: "image/avif" };
http.createServer((q, s) => { const u = new URL(q.url, "http://x"); if (u.pathname === "/ctl") { if (u.searchParams.has("end")) end(); else if (u.searchParams.has("say")) say(JSON.parse(u.searchParams.get("say"))); const log = fs.readFileSync(path.join(dir, "mohum-log.txt"), "utf8"); s.writeHead(200, { "Content-Type": TY.json }); return s.end(JSON.stringify({ port: +/스캐너 자리 Some\((\d+)\)/.exec(log)?.[1], book })); }
  const f = path.join(W, u.pathname === "/" ? "index.html" : decodeURIComponent(u.pathname)); if (!f.startsWith(W) || !fs.existsSync(f)) { s.writeHead(404); return s.end(); }
  s.writeHead(200, { "Content-Type": TY[f.split(".").pop()] || "application/octet-stream", "Cache-Control": "no-store", "Content-Security-Policy": "connect-src 'self' http://127.0.0.1:*" }); fs.createReadStream(f).pipe(s); }).listen(8792, "127.0.0.1");
setTimeout(end, 10 * 60e3);
