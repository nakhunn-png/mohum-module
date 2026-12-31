// 등록할 캐릭터 고르기 (2026-12-27 사용자: 모험웹에 뜨던 창을 모듈로). 고속 스캔을 켤 때마다 묻고, 고르기 전에는 읽지 않는다 (2027-01-01 사용자). 기록은 상주 프로그램(src/book.rs)이 한다
const $ = (id) => document.getElementById(id), COLOR = ['#ffd257', '#5fe0ff', '#ff8fc8', '#9dee7a'];
let book = null, open = null, later = false, asked = false; // open = { w, i, to, n: 고친 이름들, need, multi }
const links = (i) => (book.lk[i] ? book.lk.flatMap((x, k) => (x && k !== i ? [k] : [])) : []);
// 새로 물을 때는 고른 캐릭터에만 등록하는 것이 기본이다 (2026-12-31 사용자)
const fill = () => { const b = book; return { w: b.w, i: b.i, to: b.need ? [] : [...b.to], n: [...b.names], need: b.need, multi: b.multi }; };
const mk = (text, on, k, f) => {
  const e = document.createElement('button');
  e.type = 'button';
  e.textContent = text;
  e.setAttribute('aria-pressed', String(on));
  e.style.setProperty('--c', COLOR[k]);
  e.onclick = f;
  return e;
};
const paint = () => {
  $('pick').hidden = !open;
  if (!open) return;
  const o = open;
  $('pkS').textContent = !o.need ? '등록할 캐릭터 바꾸기' : o.multi ? '다른 게임 창이에요' : '고속 스캔이 켜졌어요';
  $('pkC').replaceChildren(...o.n.map((n, k) => mk(n || `${k + 1}번 캐릭`, k === o.i, k, () => { o.i = k; o.to = []; paint(); })));
  if ($('pkN').value !== o.n[o.i]) $('pkN').value = o.n[o.i];
  $('pkL').textContent = links(o.i).length ? '링크된 캐릭터에도 발견물을 같이 등록할까요?' : '다른 캐릭터에도 발견물을 같이 등록할까요?';
  $('pkO').replaceChildren(...o.n.flatMap((n, k) => (k === o.i ? [] : [mk(n || `${k + 1}번 캐릭`, o.to.includes(k), k, () => { o.to = o.to.includes(k) ? o.to.filter((x) => x !== k) : [...o.to, k].sort(); paint(); })])));
  $('pkH').textContent = !o.need && o.i !== book.i ? '바꾼 뒤에는 게임의 목록, 세계지도, 메모리얼을 다시 읽어 주세요.' : '';
  $('pkX').textContent = o.need ? '나중에' : '그대로 두기';
  $('pkY').textContent = o.to.length ? `${o.to.length + 1}개 캐릭터에 등록` : '등록하기';
};
const end = (d) => { open = null; document.dispatchEvent(new CustomEvent('pick', { detail: d })); };
$('pkN').addEventListener('input', () => { open.n[open.i] = $('pkN').value; $('pkC').children[open.i].textContent = $('pkN').value || `${open.i + 1}번 캐릭`; });
$('pkN').addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) $('pkY').click(); });
$('pkX').addEventListener('click', () => { later = true; end(null); });
$('pkY').addEventListener('click', () => { later = true; end({ w: open.w, i: open.i, to: open.to, n: open.n[open.i].trim() }); });
export const picking = () => !!open;
export const openPick = () => { open = fill(); paint(); };
export const drawPick = (b, on) => {
  if (!b || !on) { open = null; later = false; }
  else {
    book = b;
    if (b.ask && !asked) later = false; // 고르지 않은 채 게임으로 갔다
    asked = b.ask;
    if (!b.need) later = false;
    if (!open && b.need && !later) open = fill();
    else if (open?.need && !b.need) open = null;
    else if (open) Object.assign(open, { w: b.w, multi: b.multi, need: b.need });
  }
  paint();
};
