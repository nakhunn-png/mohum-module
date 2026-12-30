# 모험냥이 스캐너·네비 모듈 소스

모듈(`com.tigernyang.mohum`)의 화면 파일과, 그 안에 든 `runtime/sidecars/mohum/mohum-side.exe`의 소스입니다. 라이선스 MIT.

## 하는 일
- Navigator가 알려 준 게임 창의 화면에서 발견물 목록, 세계지도의 조사 상태, 메모리얼 앨범, 측량 좌표, 퀘스트 창을 읽습니다.
- 목적지별 퀘스트 스캔 내역만 모험냥이 서버(Firebase)로 자동전송합니다. 패널에서 끌 수 있습니다 (`mohum-quest/src/net.rs`).
- 나머지는 `127.0.0.1`에서 브라우저에 열린 모험냥이(https://mohum-dho.web.app)로만 보냅니다.
- 캐릭터별 기록은 Navigator가 준 데이터 폴더의 `mohum-book.json`에 저장합니다.
- 게임 메모리 읽기나 키보드·마우스 입력은 하지 않습니다.

## 폴더
- `rust/mohum-mod/src`: 상주 프로그램 본체 (Navigator와 주고받기, 캐릭터별 기록)
- `rust/mohum-mod/module`: 모듈에 들어가는 manifest, service, 패널
- `rust/mohum-scan/src`: 발견물 목록·세계지도·메모리얼 앨범 읽기, 게임 위 안내, 모험냥이와 잇기
- `rust/mohum-quest/src`: 목적지별 알선과 퀘스트 창 읽기, 퀘스트 HUD, 자동전송
- `rust/mohum-nav/src`, `rust/crates/gamji/src/nav.rs`: 측량 좌표 읽기와 배 위치 보내기
- `rust/crates/recog`, `rust/crates/capture`: 글자 인식, 게임 창 찾기와 화면 복사
- `web/data/cities.json`: 빌드할 때 들어가는 도시 목록

게임 캡처를 여는 시험은 그림에 다른 유저의 이름이 보여 그림을 넣지 않았습니다. 그래서 그 시험은 실패합니다.

## 빌드 (Windows x86_64, Rust stable-gnu)
```
cd rust
cargo build --release -p mohum-mod
```
결과: `target/release/mohum-side.exe`. 이것을 `mohum-mod/module/runtime/sidecars/mohum/`에 넣고 DHO Navigator 모듈 제작 도구로 묶습니다.
