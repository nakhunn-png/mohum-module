// Navigator 가 켜지면 상주 프로그램 mohum(스캐너·네비)을 시작하고, 패널과 잇는다.
// 패널의 스위치는 storage 의 ui.off·ui.scanOff·ui.navOff·ui.questOff·ui.questSendOff·ui.questHudOff 에 남는다. 지금 상태는 메시지 'state', 단추는 메시지 'cmd' 로 오간다.
import { messages, notifications, sidecars, storage, telemetry } from '@dho/sdk';

let handle = null, last = { side: 'starting' };
const tell = (v) => { last = { ...last, ...v }; void messages.publish('state', last).catch(() => {}); };
const pick = (v) => ({ off: v['ui.off'] === true, scanOff: v['ui.scanOff'] !== false, navOff: v['ui.navOff'] === true,
  questOff: v['ui.questOff'] === true, questSendOff: v['ui.questSendOff'] === true, questHudOff: v['ui.questHudOff'] === true });

let sw = { off: false, scanOff: true, navOff: false, questOff: false, questSendOff: false, questHudOff: false };
try { sw = pick((await storage.getSnapshot()).values); } catch { /* 못 읽으면 처음 값대로 */ }
const scanOff = () => storage.batch({ operations: [{ kind: 'set', key: 'ui.scanOff', value: true }] }).catch(() => {});
// 스캐너는 렉이 있어 패널이 열려 있는 동안만 켠다 (2026-12-27 사용자). Navigator 를 켠 직후에는 늘 꺼져 있다
if (!sw.scanOff) { sw.scanOff = true; await scanOff(); }
// 패널이 닫혔나: 패널은 닫히면서 'bye' 를 보낸다. 받으면 읽기를 그 자리에서 멈추고(paused), 1초 안에 다른 패널이 답하지 않으면 스위치도 끈다 (2026-12-27 사용자: 닫으면 즉시).
// 'bye' 를 못 보낸 때를 위해 1초마다 물어, 2.5초 답이 없으면 멈추고 5초면 끈다. 멈춘 사이에 답이 오면(창으로 분리 등) 다시 읽는다
let seen = 0, wait = null, paused = false, no = 0, need = 0;
const ask = () => void messages.publish('ping', { n: ++no }).catch(() => {});
const pause = (v) => { if (paused !== v) { paused = v; push(); } };
const closed = () => {
  if (sw.off || sw.scanOff) return;
  sw = { ...sw, scanOff: true };
  paused = false;
  push();
  void scanOff();
  void notifications.show({ title: '고속 스캔을 껐어요', body: '모험냥이 창을 닫으면 꺼져요. 퀘스트와 네비는 그대로예요.', level: 'info', presentation: 'banner', durationMs: 5000 }).catch(() => {});
};
const bye = () => { if (sw.off || sw.scanOff) return; const t = Date.now(); clearTimeout(wait); need = no + 1; pause(true); ask(); wait = setTimeout(() => { if (seen <= t) closed(); }, 1000); };
const beat = setInterval(() => {
  if (sw.off || sw.scanOff) { seen = Date.now(); return; }
  const t = Date.now() - seen;
  if (t > 5000) return closed();
  if (t > 2500) pause(true);
  ask();
}, 1000);
// ask = 방금 고속 스캔을 켰다: 등록할 캐릭터부터 고른다 (2027-01-01 사용자)
const push = (ask = false) => { void handle?.send({ kind: 'set', ...sw, scanOff: sw.scanOff || paused, ask }).catch(() => {}); };

// Navigator 를 켤 때마다 한 번 모험웹을 연다. 꺼 둔 채 시작했으면 처음 켤 때 (2026-12-31 사용자)
let opened = false;
const openOnce = () => { if (opened || sw.off || !handle) return; opened = true; void handle.send({ kind: 'open' }).catch(() => { opened = false; }); };

const onEvent = (e) => {
  if (e.kind === 'state') {
    tell({ side: e.state, code: e.reason?.code ?? null });
    if (e.state === 'running') push(); // 다시 켜지면 처음 값으로 돌아가 있다
  } else if (e.kind === 'message' && e.data?.kind === 'state') tell({ s: e.data });
  // 캐릭터별 기록: 저장은 상주 프로그램이 한다 (src/book.rs)
  else if (e.kind === 'message' && e.data?.kind === 'book') tell({ book: e.data });
  // 모험웹에서 「스캐너 끄기」를 눌렀다
  else if (e.kind === 'message' && e.data?.kind === 'scan-off') void scanOff();
};

const stops = [];
try {
  stops.push(await storage.subscribe((s) => {
    const n = pick(s.values);
    const lit = sw.scanOff && !n.scanOff; // 방금 패널에서 켰다
    if (lit) seen = Date.now();
    if (JSON.stringify(n) === JSON.stringify(sw)) return;
    sw = n;
    paused = false;
    push(lit);
    openOnce();
  }));
  stops.push(await messages.subscribe('cmd', ({ payload }) => {
    if (payload?.kind === 'bye') return bye();
    if (payload?.kind === 'here' && payload.n < need) return; // 닫힌 패널이 닫히기 전에 보낸 답
    seen = Date.now() + 1;
    pause(false);
    if (payload?.kind === 'hello') tell({});
    else if (['open', 'cast', 'dpi', 'pick', 'nav', 'nav-take'].includes(payload?.kind)) void handle?.send(payload).catch(() => {});
  }));
} catch { /* 아래에서 시작은 한다 */ }

try {
  handle = await sidecars.startResident('mohum', { input: sw }, onEvent);
  push();
  openOnce();
} catch (error) {
  tell({ side: 'stopped', code: error?.code ?? 'sdk.failed' });
}

// Navigator 가 읽은 배 좌표·방향을 상주 프로그램에 넘긴다 (2027-01-02 사용자: 시세 모듈 1.5.5 의 pipe.js 와 같은 방법).
// 바뀌면 바로(0.2초에 한 번까지), 그대로여도 1초마다 보낸다. 1초 넘게 못 읽으면 좌표 없이 한 번 보낸다 → 상주 프로그램이 직접 읽는다
const NAVI_MIN_MS = 200, NAVI_KEEP_MS = 1000, NAVI_BLINK_MS = 1000;
let navi = null, naviSent = null, naviAt = 0, naviGone = 0;
const pushNavi = () => {
  const t = Date.now();
  if (navi && naviGone && t - naviGone > NAVI_BLINK_MS) navi = null;
  const text = JSON.stringify(navi);
  if (!navi && !naviSent) return;
  if (navi && t - naviAt < (text === naviSent ? NAVI_KEEP_MS : NAVI_MIN_MS)) return;
  naviSent = navi && text; naviAt = t;
  void handle?.send({ kind: 'navi', ...navi }).catch(() => {});
};
try {
  stops.push(await telemetry.subscribe((s) => {
    const p = s.position, h = s.heading, live = p?.quality === 'live' && p.value;
    naviGone = live ? 0 : naviGone || Date.now();
    if (live) navi = { x: p.value.x, y: p.value.y, hd: h?.quality === 'live' && h.value ? h.value.degrees : null };
    pushNavi();
  }));
} catch { /* 좌표를 못 받으면 상주 프로그램이 전처럼 직접 읽는다 */ }
const naviPoll = setInterval(pushNavi, NAVI_MIN_MS);

addEventListener('dho-service-stop', () => { clearInterval(beat); clearInterval(naviPoll); clearTimeout(wait); for (const f of stops) f(); void handle?.stop(); }, { once: true });
