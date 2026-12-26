// 만든 모듈을 모험웹 설치 페이지에 넣는다: node tools/release.js <dho-module> <한 줄 설명>  → mohum/module/latest.json 과 파일 (옛 파일은 지운다)
const fs = require("fs"), path = require("path"), D = path.join(__dirname, "../../../mohum/module"), [f, note = ""] = process.argv.slice(2), b = fs.readFileSync(f), file = path.basename(f), version = /-(\d+\.\d+\.\d+)\.dho-module$/.exec(file)[1];
fs.mkdirSync(D, { recursive: true });
for (const x of fs.readdirSync(D)) if (/^mohum-.*\.dho-module$/.test(x)) fs.unlinkSync(path.join(D, x));
fs.copyFileSync(f, path.join(D, file));
const d = new Date(), date = [d.getFullYear(), d.getMonth() + 1, d.getDate()].map((n) => String(n).padStart(2, "0")).join("-");
fs.writeFileSync(path.join(D, "latest.json"), JSON.stringify({ version, file, sha256: require("crypto").createHash("sha256").update(b).digest("hex"), size: b.length, date, note }, null, 2) + "\n");
console.log(version, b.length);
