// 발견물 도감 · 아틀라스(해역·육지조사) 도감 · 메모리얼 도감. 이름은 dexdata.js (tools/mkdex.js 가 만든다), 가진 것은 상주 프로그램이 저장한 것 (src/book.rs)
import { DISC, CATS, PLACE, REGION, MEMO } from './dexdata.js';
import { query } from './find.js';
const el = document.getElementById('dex'), num = (n) => n.toLocaleString('ko-KR');
let tab = 'main', dex = null, who = '', q = null; // q = 찾는 중이면 이름이 맞는지 보는 함수
const at = { disc: { g: null, f: -1 }, atlas: { g: null, f: -1 }, memo: { g: null, f: -1 } }; // 펼친 분류·지역, 골라 보기 (-1 = 전체)
const ITEM = MEMO.flatMap(([id, , l]) => l.map((k) => [id, k])); // [앨범 번호, 물건 열쇠]. 이름이 같은 물건은 둘째부터 #2
const T = {
  disc: { all: DISC.map((_, i) => i), groups: CATS.map((c, k) => [c, DISC.flatMap((d, i) => (d[1] === k ? [i] : []))]), name: (i) => DISC[i][2], st: (i) => ((parseInt(dex?.v?.[DISC[i][0] >> 2] ?? '0', 16) >> (DISC[i][0] & 3)) & 1 ? 2 : 0), f: [[2, '발견'], [0, '미발견']], unit: '발견', none: '아직 읽은 발견물이 없어요. 게임에서 발견물 목록을 열고 마우스 휠을 내려 주세요.' },
  atlas: { all: PLACE.map((_, i) => i), groups: REGION, name: (i) => PLACE[i], st: (i) => +(dex?.a?.[i] ?? 0) || 0, f: [[0, '조사 전'], [1, '조사 중'], [2, '완료']], unit: '곳 조사 완료', tight: true, none: '아직 읽은 곳이 없어요. 게임에서 M 키로 세계지도를 열고 마우스 휠을 내려 주세요.' },
  memo: { all: ITEM.map((_, i) => i), groups: ((n) => MEMO.map(([, name, l]) => [name, l.map(() => n++)]))(0), name: (i) => ITEM[i][1].split('#')[0], st: (i) => (dex?.m?.[ITEM[i][0]]?.includes(ITEM[i][1]) ? 2 : 0), f: [[2, '모음'], [0, '못 모음']], unit: '개 모음', tight: true, none: '아직 읽은 앨범이 없어요. 게임에서 메모리얼 앨범을 열고 다음 장으로 넘겨 주세요.' },
};
for (const [, l] of T.disc.groups) l.sort((a, b) => T.disc.name(a).localeCompare(T.disc.name(b), 'ko'));
const mk = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; if (tag === 'button') e.type = 'button'; return e; };
const bar = (n, all) => { const e = mk('div', 'bar'), b = mk('b'); b.style.width = `${(n / all) * 100}%`; e.append(b); return e; };
// 검색칸은 한 번 만들어 그대로 둔다: 다시 만들면 한글을 치던 것이 끊긴다
const HINT = { disc: '분류나 발견물 이름으로 찾기', atlas: '지역이나 해역, 육지 이름으로 찾기', memo: '앨범이나 물건 이름으로 찾기' };
const find = mk('label', 'dxQ'), box = mk('input'), wipe = mk('button', '', '✕'), top1 = mk('div'), rest = mk('div', 'dxB');
find.innerHTML = '<svg viewBox="0 0 32 32" aria-hidden="true"><circle cx="13" cy="13" r="8.5"/><path d="M19.500 19.500L28 28"/></svg>';
Object.assign(box, { type: 'text', maxLength: 40, autocomplete: 'off', spellcheck: false });
wipe.setAttribute('aria-label', '지우기');
find.append(box, wipe);
const look = () => { q = query(box.value); at[tab].g = null; at[tab].f = -1; wipe.hidden = !box.value; draw(); const e = el.querySelector('.dxL'); if (e) e.scrollTop = 0; };
box.addEventListener('input', look);
wipe.addEventListener('click', (e) => { e.preventDefault(); box.value = ''; look(); box.focus(); });
// 이름이 맞는 분류는 분류로만 보인다 (2026-12-30 사용자). 「(NO.1)」이 붙은 것은 처음 나온 자리에 번호대로 (스캐너의 find::in_order 와 같다)
const cats = (t) => {
  const cut = (n) => { const m = /^(.*)\(NO\.\s*(\d+)\s*\)$/i.exec(n); return m ? [m[1].trim(), +m[2]] : [n, 0]; };
  const l = t.groups.flatMap(([n], k) => (q(n) ? [[k, ...cut(n)]] : []));
  return l.map(([k, n, no]) => [l.findIndex((x) => x[1] === n), no, k]).sort((a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2]).map((x) => x[2]);
};
// 이름이 맞는 것 [자리, 분류 이름]. 여러 지역에 겹치는 곳은 한 번만
const hits = (t) => { const seen = new Set(), o = []; for (const [name, x] of t.groups) for (const i of x) if (!seen.has(i) && q(t.name(i))) { seen.add(i); o.push([i, name]); } return o; };
const COUNT = { disc: (n) => `발견물 ${n}개`, atlas: (n) => `해역·육지 ${n}곳`, memo: (n) => `물건 ${n}개` };
const draw = () => {
  const t = T[tab], s = at[tab], g = s.g === null ? null : t.groups[s.g], l = g ? g[1] : t.all, done = (x) => x.filter((i) => t.st(i) === 2).length, n = done(l), top = el.querySelector('.dxL')?.scrollTop ?? 0;
  const go = (k) => { s.g = k; s.f = -1; draw(); el.querySelector('.dxL').scrollTop = 0; };
  const h = mk('div', 'dx1');
  // 찾은 분류를 펼쳤으면 찾던 것으로 돌아온다
  if (g) { const b = mk('button', 'back', '← 목록'); b.onclick = () => go(null); h.append(b, mk('span', '', g[0])); }
  h.append(mk('b', '', num(n)), mk('span', '', `/ ${num(l.length)}${g ? '' : (t.tight ? '' : ' ') + t.unit}`));
  if (!g && who) h.append(mk('span', 'who', who));
  const body = mk('ul', `dxL${g ? '' : ' dxG'}`), out = [];
  const row = (i, of) => { const r = mk('li', `dxR s${t.st(i)}`), name = mk('span', '', t.name(i)); if (of) name.append(mk('small', '', of)); r.append(name, mk('em', '', t.f.find((x) => x[0] === t.st(i))[1])); body.append(r); };
  const card = (k) => { const [name, x] = t.groups[k], li = mk('li'), b = mk('button'), r = mk('span', '', name), c = done(x); r.append(mk('small', '', `${num(c)}/${num(x.length)}`)); b.append(r, bar(c, x.length)); b.onclick = () => go(k); li.append(b); body.append(li); };
  if (g) {
    const f = mk('div', 'dxS');
    for (const [v, name] of [[-1, '전체'], ...t.f]) { const b = mk('button', '', `${name} ${num(v < 0 ? l.length : l.filter((i) => t.st(i) === v).length)}`); b.setAttribute('aria-pressed', String(s.f === v)); b.onclick = () => { s.f = v; draw(); el.querySelector('.dxL').scrollTop = 0; }; f.append(b); }
    const rows = l.filter((i) => s.f < 0 || t.st(i) === s.f);
    for (const i of rows) row(i);
    if (!rows.length) body.append(mk('li', 'dxN', '여기에는 없어요.'));
    out.push(f);
  } else if (q) {
    // 맞는 분류가 먼저, 그 아래에 이름이 맞는 것
    const c = cats(t), o = hits(t);
    c.forEach(card);
    if (o.length) body.append(mk('li', 'dxH', COUNT[tab](num(o.length))));
    for (const [i, of] of o) row(i, of);
    if (!c.length && !o.length) body.append(mk('li', 'dxN', '맞는 것이 없어요.'));
  } else {
    if (!n && !(tab === 'atlas' && t.all.some((i) => t.st(i)))) out.push(mk('p', 'dxN', t.none));
    t.groups.forEach((_, k) => card(k));
  }
  el.className = `dex ${tab}`;
  top1.replaceChildren(h, bar(n, l.length || 1));
  rest.replaceChildren(...out, body);
  if (find.parentNode !== el) el.replaceChildren(top1, find, rest);
  body.scrollTop = top;
};
export const showDex = (t) => { tab = t; el.hidden = t === 'main'; document.querySelector('.panel').classList.toggle('open', t !== 'main'); if (t !== 'main') { at[t].g = null; at[t].f = -1; box.value = ''; box.placeholder = HINT[t]; box.setAttribute('aria-label', HINT[t]); wipe.hidden = true; q = null; rest.replaceChildren(); draw(); } };
export const setDex = (b) => { const d = b?.dex ?? null, n = b?.names[b.i] ?? ''; if (n === who && JSON.stringify(d) === JSON.stringify(dex)) return; [dex, who] = [d, n]; if (tab !== 'main') draw(); };
