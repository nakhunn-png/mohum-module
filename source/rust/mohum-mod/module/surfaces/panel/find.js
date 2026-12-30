// 도감 검색: 치는 중인 글자로도 찾는다. 한글을 자모로 풀어 「발겨」도 「발견」에 맞고, 띄어쓰기와 대소문자는 보지 않는다. 스캐너의 mohum-scan/src/find.rs 와 같은 방법이다
const CHO = [...'ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ'];
const JUNG = 'ㅏ ㅐ ㅑ ㅒ ㅓ ㅔ ㅕ ㅖ ㅗ ㅗㅏ ㅗㅐ ㅗㅣ ㅛ ㅜ ㅜㅓ ㅜㅔ ㅜㅣ ㅠ ㅡ ㅡㅣ ㅣ'.split(' ');
const JONG = ' ㄱ ㄲ ㄱㅅ ㄴ ㄴㅈ ㄴㅎ ㄷ ㄹ ㄹㄱ ㄹㅁ ㄹㅂ ㄹㅅ ㄹㅌ ㄹㅍ ㄹㅎ ㅁ ㅂ ㅂㅅ ㅅ ㅆ ㅇ ㅈ ㅊ ㅋ ㅌ ㅍ ㅎ'.split(' ');
const PAIR = new Map([...'ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ'].map((c, i) => [c, JUNG[i]]).concat([...'ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ'].map((c, i) => [c, JONG[i + 1]])));
// 글자마다 풀어 놓은 자모의 줄
const split = (s) => [...s.normalize('NFC').toLowerCase()].filter((c) => /\S/.test(c)).map((c) => {
  const k = c.charCodeAt(0) - 0xac00;
  return k >= 0 && k < 11172 ? CHO[Math.floor(k / 588)] + JUNG[Math.floor((k % 588) / 28)] + JONG[k % 28] : PAIR.get(c) ?? c;
});
const cache = new Map();
const parts = (n) => { let p = cache.get(n); if (!p) cache.set(n, (p = split(n))); return p; };
/** 찾는 말 → 이름이 맞는지 보는 함수. 띄어쓰기뿐이면 null */
export const query = (q) => {
  const k = split(q).join('');
  // 이름 안의 어느 글자에서든 시작해 이어지면 맞는다
  return k ? (name) => { const p = parts(name); for (let i = 0; i < p.length; i++) if (p.slice(i).join('').startsWith(k)) return true; return false; } : null;
};
