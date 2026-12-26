// 발견물 도감 · 아틀라스(해역·육지조사) 도감. 이름은 dexdata.js (tools/mkdex.js 가 만든다), 가진 것은 상주 프로그램이 저장한 것 (src/book.rs)
import { DISC, CATS, PLACE, REGION } from './dexdata.js';
const el = document.getElementById('dex'), num = (n) => n.toLocaleString('ko-KR');
let tab = 'main', dex = null, who = '';
const at = { disc: { g: null, f: -1 }, atlas: { g: null, f: -1 } }; // 펼친 분류·지역, 골라 보기 (-1 = 전체)
const T = {
  disc: { all: DISC.map((_, i) => i), groups: CATS.map((c, k) => [c, DISC.flatMap((d, i) => (d[1] === k ? [i] : []))]), name: (i) => DISC[i][2], st: (i) => ((parseInt(dex?.v?.[DISC[i][0] >> 2] ?? '0', 16) >> (DISC[i][0] & 3)) & 1 ? 2 : 0), f: [[2, '발견'], [0, '미발견']], unit: '발견', none: '아직 읽은 발견물이 없어요. 게임에서 발견물 목록을 열고 마우스 휠을 내려 주세요.' },
  atlas: { all: PLACE.map((_, i) => i), groups: REGION, name: (i) => PLACE[i], st: (i) => +(dex?.a?.[i] ?? 0) || 0, f: [[0, '조사 전'], [1, '조사 중'], [2, '완료']], unit: '곳 조사 완료', tight: true, none: '아직 읽은 곳이 없어요. 게임에서 M 키로 세계지도를 열고 마우스 휠을 내려 주세요.' },
};
for (const [, l] of T.disc.groups) l.sort((a, b) => T.disc.name(a).localeCompare(T.disc.name(b), 'ko'));
const mk = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; if (tag === 'button') e.type = 'button'; return e; };
const bar = (n, all) => { const e = mk('div', 'bar'), b = mk('b'); b.style.width = `${(n / all) * 100}%`; e.append(b); return e; };
const draw = () => {
  const t = T[tab], s = at[tab], g = s.g === null ? null : t.groups[s.g], l = g ? g[1] : t.all, done = (x) => x.filter((i) => t.st(i) === 2).length, n = done(l), top = el.querySelector('.dxL')?.scrollTop ?? 0;
  const h = mk('div', 'dx1');
  if (g) { const b = mk('button', 'back', '← 목록'); b.onclick = () => { s.g = null; s.f = -1; draw(); el.querySelector('.dxL').scrollTop = 0; }; h.append(b, mk('span', '', g[0])); }
  h.append(mk('b', '', num(n)), mk('span', '', `/ ${num(l.length)}${g ? '' : (t.tight ? '' : ' ') + t.unit}`));
  if (!g && who) h.append(mk('span', 'who', who));
  const body = mk('ul', `dxL${g ? '' : ' dxG'}`), out = [h, bar(n, l.length)];
  if (g) {
    const f = mk('div', 'dxS');
    for (const [v, name] of [[-1, '전체'], ...t.f]) { const b = mk('button', '', `${name} ${num(v < 0 ? l.length : l.filter((i) => t.st(i) === v).length)}`); b.setAttribute('aria-pressed', String(s.f === v)); b.onclick = () => { s.f = v; draw(); el.querySelector('.dxL').scrollTop = 0; }; f.append(b); }
    const rows = l.filter((i) => s.f < 0 || t.st(i) === s.f);
    for (const i of rows) { const r = mk('li', `dxR s${t.st(i)}`); r.append(mk('span', '', t.name(i)), mk('em', '', t.f.find((x) => x[0] === t.st(i))[1])); body.append(r); }
    if (!rows.length) body.append(mk('li', 'dxN', '여기에는 없어요.'));
    out.push(f);
  } else {
    if (!n && !(tab === 'atlas' && t.all.some((i) => t.st(i)))) out.push(mk('p', 'dxN', t.none));
    t.groups.forEach(([name, x], k) => { const li = mk('li'), b = mk('button'), r = mk('span', '', name), c = done(x); r.append(mk('small', '', `${num(c)}/${num(x.length)}`)); b.append(r, bar(c, x.length)); b.onclick = () => { s.g = k; s.f = -1; draw(); el.querySelector('.dxL').scrollTop = 0; }; li.append(b); body.append(li); });
  }
  el.className = `dex ${tab}`;
  el.replaceChildren(...out, body);
  body.scrollTop = top;
};
export const showDex = (t) => { tab = t; el.hidden = t === 'main'; document.querySelector('.panel').classList.toggle('open', t !== 'main'); if (t !== 'main') { at[t].g = null; at[t].f = -1; el.replaceChildren(); draw(); } };
export const setDex = (b) => { const d = b?.dex ?? null, n = b?.names[b.i] ?? ''; if (n === who && JSON.stringify(d) === JSON.stringify(dex)) return; [dex, who] = [d, n]; if (tab !== 'main') draw(); };
