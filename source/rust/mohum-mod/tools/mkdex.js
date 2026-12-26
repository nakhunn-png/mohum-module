// 패널 도감의 이름 자료를 만든다: mohum-scan/src/disc.tsv + mohum/data/atlas.json → module/surfaces/panel/dexdata.js. 사용: node tools/mkdex.js
const fs = require("fs"), path = require("path"), R = path.join(__dirname, "../../..");
// 분류 차례는 모험웹 app.js 의 CATS 와 같게
const CATS = /CATS: (\[[^\]]+\])/.exec(["app.js", "core.js"].map((f) => fs.readFileSync(path.join(R, "mohum", f), "utf8")).join("\n"))[1].match(/"[^"]+"/g).map((x) => JSON.parse(x));
const D = fs.readFileSync(path.join(R, "rust-3.54/mohum-scan/src/disc.tsv"), "utf8").trim().split(/\r?\n/).map((l) => l.split("\t")).map(([i, c, n]) => { if (!CATS.includes(c)) throw Error(c); return [+i, CATS.indexOf(c), n]; });
const A = JSON.parse(fs.readFileSync(path.join(R, "mohum/data/atlas.json"), "utf8"));
fs.writeFileSync(path.join(__dirname, "../module/surfaces/panel/dexdata.js"), `// tools/mkdex.js 가 만든 파일. 직접 고치지 않는다\nexport const CATS = ${JSON.stringify(CATS.map((c) => (c === "항구-마을" ? "항구-도시" : c)))};\nexport const DISC = ${JSON.stringify(D)};\nexport const PLACE = ${JSON.stringify(A.p.map((x) => x[0]))};\nexport const REGION = ${JSON.stringify(A.r)};\n`);
console.log("발견물", D.length, "분류", CATS.length, "해역·육지", A.p.length, "지역", A.r.length);
