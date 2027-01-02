// 패널: 스캐너·네비의 지금 상태와 켜고 끄기. 읽기는 services/link.js 가 켜 둔 상주 프로그램이 한다.
import { messages, storage } from '@dho/sdk';

import { showDex, setDex } from './dex.js';
import { drawPick, openPick, picking } from './pick.js';
const $ = (id) => document.getElementById(id);
$('cat').src = new URL('../../assets/icon.png', import.meta.url).href;
const SW = { on: 'ui.off', scanOn: 'ui.scanOff', navOn: 'ui.navOff', questOn: 'ui.questOff', sendOn: 'ui.questSendOff', hudOn: 'ui.questHudOff' };
const SUB = ['sendOn', 'hudOn']; // 퀘스트 스캐너 안의 스위치. 전체를 끄고 켜도 그대로 둔다
let tab = 'main';
let sw = { on: true, scanOn: false, navOn: true, questOn: true, sendOn: true, hudOn: true }, now = { side: 'starting' };

const num = (n) => Number(n).toLocaleString('ko-KR');
const ST = {
  none: ['wait', '게임을 찾지 못했어요. 게임을 켜 주세요'],
  back: ['wait', '게임 창을 누르면 읽을 준비가 돼요'],
  shot: ['wait', '게임 화면이 안 보여요. 게임을 창 모드로 바꿔 주세요'],
  look: ['wait', '발견물 목록, 세계지도, 메모리얼을 열어 주세요'],
  cats: ['', '분류를 하나 골라 열어 주세요'],
  row: ['', '목록에서 발견물을 하나 클릭해 주세요'],
  read: ['', '발견물을 잘 읽고 있어요'],
  map: ['', '세계지도를 읽고 있어요'],
  memo: ['', '메모리얼 앨범을 읽고 있어요'],
};

const line = (s) => {
  if (!sw.on) return ['wait', '모듈이 꺼져 있어요'];
  if (now.side === 'backoff' || now.side === 'starting') return ['wait', now.side === 'starting' ? '준비하고 있어요' : '다시 켜고 있어요'];
  if (now.side === 'stopped') return ['ask', `읽는 프로그램이 멈췄어요. Navigator를 다시 켜 주세요 (${now.code ?? '원인 모름'})`];
  if (!s) return ['wait', '준비하고 있어요'];
  if (!s.linked) return ['ask', '모험웹과 이어 줄 자리를 열지 못했어요. PC를 다시 켜 주세요'];
  if (!sw.scanOn) return ['wait', '고속 스캔은 읽을 때만 켜 주세요'];
  if (s.exe) return ['wait', '모험냥이 스캐너 프로그램이 켜져 있어 여기서는 쉬어요'];
  if (now.book?.need) return ['ask', '등록할 캐릭터를 골라 주세요'];
  return ST[s.scan.st] ?? ST.look;
};

// 읽은 수 카드. all 을 아직 모르면 막대 없이 읽은 수만
const card = (e, n, all, unit, say) => {
  const has = n > 0 || all > 0;
  e.querySelector('.how').hidden = has;
  e.querySelector('.got').hidden = !has;
  if (!has) return;
  e.querySelector('.n b').textContent = num(n);
  e.querySelector('.n small').textContent = all ? ` / ${num(all)}${unit}` : unit;
  e.querySelector('.bar').hidden = !all;
  e.querySelector('.bar b').style.width = all ? `${Math.min(100, (n / all) * 100)}%` : '0';
  e.querySelector('.say').textContent = say;
};

const draw = () => {
  const bk = now.book;
  setDex(bk);
  drawPick(bk, sw.on && sw.scanOn && now.side === 'running' && !now.s?.exe);
  $('pick').hidden = tab !== 'main' || !picking();
  $('main').hidden = tab !== 'main' || picking();
  $('first').hidden = !bk || bk.met;
  document.querySelector('.panel').classList.toggle('new', !!bk && !bk.met);
  $('foot').textContent = sw.on && sw.scanOn ? '이 창을 닫으면 고속 스캔은 꺼져요' : '화면만 읽고 게임은 조작하지 않아요';
  $('foot').classList.toggle('say', sw.on && sw.scanOn);
  $('chg').hidden = !bk;
  if (bk) { $('chg').querySelector('b').textContent = bk.need ? '캐릭터 고르기' : bk.names[bk.i]; $('chg').querySelector('span').textContent = bk.need ? '' : ' 바꾸기'; }
  for (const id of Object.keys(SW)) {
    $(id).checked = sw[id];
    if (!SUB.includes(id)) $(id).closest('.sw').querySelector('span').textContent = sw[id] ? '켜짐' : '꺼짐';
  }
  const s = now.side === 'running' ? now.s : null, c = s?.scan, [cls, text] = line(s);
  $('now').className = `now ${cls}`;
  $('now').textContent = text;
  const scan = sw.on && sw.scanOn && !s?.exe, nav = sw.on && sw.navOn, ask = scan && bk?.need;
  $('two').classList.toggle('rest', !scan);
  $('d').classList.toggle('at', scan && ['cats', 'row', 'read'].includes(c?.st));
  $('m').classList.toggle('at', scan && c?.st === 'map');
  card($('d'), c?.r ?? 0, c?.t ?? 0, '개', ask ? '캐릭터를 고르면 읽기 시작해요' : bk?.left ? '모험웹을 열면 등록돼요' : c?.t && c.r >= c.t ? '모두 읽었어요' : '계속 휠을 내려 주세요');
  card($('m'), c?.g ?? 0, c?.gn ?? 0, '지역', bk?.left ? '모험웹을 열면 등록돼요' : c?.gn && c.g >= c.gn ? '모두 읽었어요' : '남은 지역은 게임 화면에 표시해 드려요');
  $('a').classList.toggle('at', scan && c?.st === 'memo');
  card($('a'), c?.m ?? 0, 0, '개 앨범', `다 모은 앨범 ${num(c?.mf ?? 0)}개${bk?.left ? '. 모험웹을 열면 등록돼요' : ''}`);
  $('go').disabled = !s;
  const quest = sw.on && sw.questOn && !s?.questExe, q = s?.quest;
  $('quest').classList.toggle('rest', !quest);
  $('qN').textContent = num(q?.n ?? 0);
  $('qS').textContent = !sw.on || !sw.questOn ? '퀘스트 스캐너가 꺼져 있어요'
    : s?.questExe ? '퀘스트 스캐너 프로그램이 켜져 있어 여기서는 쉬어요'
    : q?.sea ? '바다에서는 쉬어요'
    : (sw.sendOn && q?.sent) || '퀘스트 창을 열면 읽어요';
  $('again').disabled = !nav || !s || !!s.navBusy;
  $('navNo').textContent = !nav || !s ? '' : s.navBusy ? '다른 네비를 확인하는 중' : s.navReads ? '이 모듈 네비가 작동합니다' : '';
  const unsure = nav && !!s?.navUnsure && !s.navBusy;
  $('take').hidden = !unsure;
  const ship = nav && !s?.other ? s?.ship : null;
  $('nav').classList.toggle('rest', !nav);
  $('nav').classList.toggle('sea', !!ship);
  if (ship) $('ship').style.transform = `rotate(${ship.hd ?? 0}deg)`;
  const [t, p] = !nav ? ['네비가 꺼져 있어요', '켜면 모험웹 지도에 내 배가 보여요']
    : ship ? [`${num(ship.x)} , ${num(ship.y)}`, '모험웹 지도에 내 배가 보여요']
    : unsure ? ['시세 모듈이 읽는지 알 수 없어요', '시세 모듈을 꺼 두었으면 「여기서 읽기」를 눌러 주세요']
    : s?.other === '시세 모듈' ? ['시세모듈 네비게이션 기능이 대신해주고 있어요', '여기서는 쉬어요. 그 네비를 끄면 새로고침을 눌러 주세요']
    : s?.other ? [`${s.other}${/[가-힣]$/.test(s.other) && (s.other.charCodeAt(s.other.length - 1) - 0xac00) % 28 ? '이' : '가'} 배 위치를 읽고 있어요`, '여기서는 쉬어요. 그 네비를 끄면 새로고침을 눌러 주세요']
    : ['바다로 나가면 배를 표시해요', '측량 좌표가 화면에 보여야 해요'];
  $('navT').textContent = t;
  $('navS').textContent = p;
};

const read = (v) => { for (const [id, k] of Object.entries(SW)) sw[id] = id === 'scanOn' ? v[k] === false : v[k] !== true; draw(); };
// 전체를 끄면 셋 다 꺼지고, 전체를 켜면 네비와 퀘스트 스캐너만 켜진다(발견물 스캐너는 렉이 있어 쓸 때 켠다). 하나를 켜면 전체도 켜진다 (2026-12-27·28 사용자)
for (const id of Object.keys(SW)) {
  $(id).addEventListener('change', () => {
    const v = $(id).checked;
    const set = SUB.includes(id) ? { [id]: v } : id !== 'on' ? (v ? { [id]: true, on: true } : { [id]: false }) : v ? { on: true, navOn: true, questOn: true } : { on: false, scanOn: false, navOn: false, questOn: false };
    Object.assign(sw, set);
    draw();
    void storage.batch({ operations: Object.entries(set).map(([k, x]) => ({ kind: 'set', key: SW[k], value: !x })) }).catch(() => {});
  });
}
for (const b of document.querySelectorAll('[data-tab]')) b.addEventListener('click', () => {
  for (const x of document.querySelectorAll('[data-tab]')) x.setAttribute('aria-selected', String(x === b));
  tab = b.dataset.tab;
  showDex(tab);
  draw();
});
const cmd = (kind, more) => messages.publish('cmd', { kind, ...more }).catch(() => {});
$('go').addEventListener('click', () => void cmd('open'));
$('chg').addEventListener('click', () => { openPick(); draw(); });
document.addEventListener('pick', (e) => { if (e.detail) void cmd('pick', e.detail); draw(); });
for (const b of document.querySelectorAll('[data-dpi]')) b.addEventListener('click', () => void cmd('dpi', { n: +b.dataset.dpi }));
$('again').addEventListener('click', () => void cmd('nav'));
$('take').addEventListener('click', () => void cmd('nav-take'));
// 방송용 주소 복사 (2027-01-02 사용자): OBS 「브라우저」 소스에 붙여 넣는다. 복사가 막히면 주소를 글자로 보인다
$('cast').addEventListener('click', async () => {
  const u = now.s?.cast; if (!u) return;
  let ok = false; try { await navigator.clipboard.writeText(u); ok = true; } catch { /* 막힘 */ }
  $('castU').hidden = ok; $('castU').textContent = ok ? '' : u; $('cast').textContent = ok ? '복사했어요' : '방송용 주소';
  setTimeout(() => { $('cast').textContent = '방송용 주소 복사'; }, 2000);
});
// 창이 닫히면 스캐너를 끈다. 끄고 알리는 것은 service 가 한다 (services/link.js)
let gone = false;
addEventListener('pagehide', () => { gone = true; void cmd('bye'); }, { once: true });
try { await messages.subscribe('ping', ({ payload }) => { if (!gone) void cmd('here', { n: payload?.n }); }); } catch { /* 아래에서도 안 된다 */ }

draw();
try { read((await storage.getSnapshot()).values); } catch { /* 처음 값으로 보인다 */ }
try { await storage.subscribe((s) => read(s.values)); } catch { /* 이 화면에서 바꾼 것만 보인다 */ }
try {
  await messages.subscribe('state', ({ payload }) => { now = payload ?? now; draw(); });
  void cmd('hello');
} catch { /* 준비 중으로 남는다 */ }
