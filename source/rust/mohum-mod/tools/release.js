// 만든 모듈을 모험웹 설치 페이지에 넣는다: node tools/release.js <dho-module> <한 줄 설명>  → mohum/module/latest.json 만 (2026-12-29부터 파일은 사이트에 두지 않는다. 같은 파일을 공개 저장소 mohum-module 의 assets/module/ 과 릴리즈 v<버전> 에 먼저 올린다)
const fs = require("fs"), path = require("path"), D = path.join(__dirname, "../../../mohum/module"), [f, note = ""] = process.argv.slice(2), b = fs.readFileSync(f), file = path.basename(f), version = /-(\d+\.\d+\.\d+)\.dho-module$/.exec(file)[1];
fs.mkdirSync(D, { recursive: true });
const d = new Date(), date = [d.getFullYear(), d.getMonth() + 1, d.getDate()].map((n) => String(n).padStart(2, "0")).join("-");
fs.writeFileSync(path.join(D, "latest.json"), JSON.stringify({ version, file, sha256: require("crypto").createHash("sha256").update(b).digest("hex"), size: b.length, date, note, cdn: "https://cdn.jsdelivr.net/gh/nakhunn-png/mohum-module@main/assets/module/" + file, gh: `https://github.com/nakhunn-png/mohum-module/releases/download/v${version}/${file}` }, null, 2) + "\n");
console.log(version, b.length);
