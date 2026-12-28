//! 기록(탭으로 나눈 글 파일)과 정리표(HTML). 이 PC의 프로그램 옆에만 저장하고 어디에도 보내지 않는다
use super::read::{BOXES, Reader};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

/// 한 줄: 시각, 칸, 의뢰소, 이름, 번호(퀘스트 번호들)
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub time: String,
    pub of: String,
    pub office: String,
    pub name: String,
    pub ids: String,
}

pub struct Book {
    dir: PathBuf,
    pub lines: Vec<Line>,
}

const FILE: &str = "퀘스트 기록.tsv";
const PAGE: &str = "퀘스트 알선서 정리.html";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

impl Book {
    pub fn open(dir: PathBuf) -> Self {
        let s = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
        let lines = s
            .trim_start_matches('\u{feff}')
            .lines()
            .filter_map(|l| match l.split('\t').collect::<Vec<_>>()[..] {
                [time, of, office, name, ids] if BOXES.contains(&of) => Some(Line { time: time.into(), of: of.into(), office: office.into(), name: name.into(), ids: ids.into() }),
                _ => None,
            })
            .collect();
        Book { dir, lines }
    }

    /// 서로 다른 퀘스트 수
    pub fn quests(&self) -> usize {
        self.lines.iter().map(|l| (&l.name, &l.ids)).collect::<std::collections::BTreeSet<_>>().len()
    }

    pub fn page(&self) -> PathBuf {
        self.dir.join(PAGE)
    }

    pub fn add(&mut self, l: Line, rd: &Reader) -> std::io::Result<()> {
        let f = self.dir.join(FILE);
        let new = !f.exists();
        let mut w = std::fs::OpenOptions::new().create(true).append(true).open(f)?;
        if new {
            write!(w, "\u{feff}시각\t알선서 칸\t의뢰소\t퀘스트\t번호\r\n")?;
        }
        write!(w, "{}\t{}\t{}\t{}\t{}\r\n", l.time, l.of, l.office, l.name, l.ids)?;
        self.lines.push(l);
        self.draw(rd)
    }

    /// 정리표를 새로 쓴다
    pub fn draw(&self, rd: &Reader) -> std::io::Result<()> {
        std::fs::write(self.page(), self.html(rd))
    }

    fn html(&self, rd: &Reader) -> String {
        // 퀘스트 → 칸 → 본 횟수
        let mut q: BTreeMap<(&str, &str), (BTreeMap<&str, usize>, &str)> = BTreeMap::new();
        for l in &self.lines {
            let e = q.entry((&l.name, &l.ids)).or_insert_with(|| (BTreeMap::new(), &l.office));
            *e.0.entry(&l.of).or_default() += 1;
        }
        let row = |(name, ids): (&str, &str), (of, office): &(BTreeMap<&str, usize>, &str), here: &str| {
            let r = rd.quests.iter().find(|r| ids.split(',').next() == Some(r.id));
            let calc = r.map_or("", |r| r.calc);
            let (c, say) = if of.len() > 1 {
                ("two", format!("여러 칸에서 나옴: {}", of.iter().map(|(b, n)| format!("{b} {n}번")).collect::<Vec<_>>().join(", ")))
            } else if ids.contains(',') {
                ("two", "이름이 같은 퀘스트가 있음".into())
            } else if calc == here {
                ("ok", "같음".into())
            } else {
                ("no", format!("다름 (모험웹: {})", if calc.is_empty() { "없음" } else { calc }))
            };
            format!(
                "<tr class={c}><td>{}<td>{}<td>{}<td>{}<td>{}</tr>",
                esc(name), esc(office), esc(r.map_or("", |r| r.to)), of.get(here).copied().unwrap_or(0), esc(&say)
            )
        };
        let head = "<tr><th>퀘스트<th>의뢰소<th>가는 곳<th>본 횟수<th>모험웹과 견주기</tr>";
        let mut diff = String::new();
        for (k, v) in &q {
            let b = v.0.iter().max_by_key(|x| x.1).map_or("", |x| x.0);
            let r = row(*k, v, b);
            if !r.starts_with("<tr class=ok") {
                diff += &r.replacen("<td>", &format!("<td><b>{b}</b> · "), 1);
            }
        }
        let mut body = String::new();
        for b in BOXES {
            let l: Vec<String> = q.iter().filter(|(_, v)| v.0.contains_key(b)).map(|(k, v)| row(*k, v, b)).collect();
            if !l.is_empty() {
                body += &format!("<h2>{b} <small>{}개</small></h2><table>{head}{}</table>", l.len(), l.concat());
            }
        }
        if q.is_empty() {
            body = "<p>아직 기록이 없어요. 게임에서 목적지별 알선서로 퀘스트를 뽑고, 왼쪽 두루마리를 하나씩 눌러 보세요.</p>".into();
        }
        let top = if diff.is_empty() { String::new() } else { format!("<h2>살펴볼 것</h2><table>{head}{diff}</table>") };
        format!(
            "<!doctype html><html lang=ko><meta charset=utf-8><meta http-equiv=refresh content=5><title>퀘스트 알선서 정리</title><style>\
             body{{font:15px/1.5 'Malgun Gothic',sans-serif;background:#10202d;color:#fff4dc;max-width:1100px;margin:24px auto;padding:0 16px}}\
             h1{{font-size:22px}}h2{{font-size:18px;color:#f2c14e;margin:28px 0 8px}}small{{color:#a9b8c2;font-weight:400}}\
             table{{width:100%;border-collapse:collapse}}th,td{{text-align:left;padding:6px 10px;border-bottom:1px solid #2b4152}}th{{color:#a9b8c2;font-weight:400}}\
             .no td:last-child{{color:#ff8a7a;font-weight:700}}.two td:last-child{{color:#ffd166}}.ok td:last-child{{color:#7bd88f}}</style>\
             <h1>퀘스트 알선서 정리 <small>퀘스트 {}개</small></h1>{top}{body}</html>",
            q.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_and_sorts() {
        let dir = std::env::temp_dir().join(format!("mohum-quest-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rd = Reader::new();
        let mut b = Book::open(dir.clone());
        let l = |of: &str, name: &str, ids: &str| Line { time: "2026-12-27 22:00".into(), of: of.into(), office: "마르세이유 모험가조합".into(), name: name.into(), ids: ids.into() };
        b.add(l("인도", "공작 목장 계획", "q3756"), &rd).unwrap();
        b.add(l("아랍", "고대 이집트의 건축기술", "q4766"), &rd).unwrap();
        let again = Book::open(dir.clone());
        assert_eq!(again.lines, b.lines);
        assert_eq!(again.quests(), 2);
        let h = std::fs::read_to_string(b.page()).unwrap();
        if let Ok(out) = std::env::var("QUEST_OUT") {
            std::fs::write(out, &h).unwrap();
        }
        assert!(h.contains("<h2>인도 <small>1개") && h.contains("다름 (모험웹: 북아프리카)") && h.matches("공작 목장 계획").count() == 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
