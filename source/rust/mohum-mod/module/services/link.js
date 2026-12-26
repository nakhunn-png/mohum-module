// Navigator 가 켜지면 상주 프로그램 mohum(스캐너·네비)을 시작하고, 패널과 잇는다.
// 패널의 스위치는 storage 의 ui.off·ui.scanOff·ui.navOff 에 남는다. 지금 상태는 메시지 'state', 단추는 메시지 'cmd' 로 오간다.
import { messages, notifications, sidecars, storage } from '@dho/sdk';

let handle = null, last = { side: 'starting' };
const tell = (v) => { last = { ...last, ...v }; void messages.publish('state', last).catch(() => {}); };
const pick = (v) => ({ off: v['ui.off'] === true, scanOff: v['ui.scanOff'] !== false, navOff: v['ui.navOff'] === true });

let sw = { off: false, scanOff: true, navOff: false };
try { sw = pick((await storage.getSnapshot()).values); } catch { /* 못 읽으면 네비만 켠다 */ }
const scanOff = () => storage.batch({ operations: [{ kind: 'set', key: 'ui.scanOff', value: true }] }).catch(() => {});
// 스캐너는 렉이 있어 패널이 열려 있는 동안만 켠다 (2026-12-27 사용자). Navigator 를 켠 직후에는 늘 꺼져 있다
if (!sw.scanOff) { sw.scanOff = true; await scanOff(); }
// 패널이 닫혔나: 패널은 닫히면서 'bye' 를 보내고, 못 보낸 때를 위해 열려 있는지 3초마다 물어본다
let seen = 0, wait = null;
const ask = () => void messages.publish('ping', {}).catch(() => {});
const closed = () => {
  if (sw.off || sw.scanOff) return;
  sw = { ...sw, scanOff: true };
  push();
  void scanOff();
  void notifications.show({ title: '스캐너를 껐어요', body: '모험냥이 창을 닫으면 스캐너는 꺼져요. 네비는 그대로예요.', level: 'info', dedupeKey: 'scan-closed', durationMs: 6000 }).catch(() => {});
};
const bye = () => { const t = Date.now(); clearTimeout(wait); ask(); wait = setTimeout(() => { if (seen <= t) closed(); }, 1000); };
const beat = setInterval(() => {
  if (sw.off || sw.scanOff) { seen = Date.now(); return; }
  if (Date.now() - seen > 10000) closed(); else ask();
}, 3000);
const push = () => { void handle?.send({ kind: 'set', ...sw }).catch(() => {}); };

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
    if (sw.scanOff && !n.scanOff) seen = Date.now(); // 방금 패널에서 켰다
    if (JSON.stringify(n) === JSON.stringify(sw)) return;
    sw = n;
    push();
  }));
  stops.push(await messages.subscribe('cmd', ({ payload }) => {
    if (payload?.kind === 'bye') return bye();
    seen = Date.now() + 1;
    if (payload?.kind === 'hello') tell({});
    else if (['open', 'rescan', 'pick'].includes(payload?.kind)) void handle?.send(payload).catch(() => {});
  }));
} catch { /* 아래에서 시작은 한다 */ }

try {
  handle = await sidecars.startResident('mohum', { input: sw }, onEvent);
  push();
} catch (error) {
  tell({ side: 'stopped', code: error?.code ?? 'sdk.failed' });
}

addEventListener('dho-service-stop', () => { clearInterval(beat); clearTimeout(wait); for (const f of stops) f(); void handle?.stop(); }, { once: true });
