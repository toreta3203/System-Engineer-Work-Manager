# Engineering Work Manager

시스템 엔지니어 업무용 **통합 검색 + 업무 관리** 프로그램입니다.
Obsidian에 쌓인 기술 문서·작업 절차·명령어를 한 곳에서 찾고, 이후 Excel(일정·장비·시리얼)까지 넓혀 갑니다.

- 언어: Rust (Cargo workspace)
- 실행: Mac mini 서버 1대, 접속은 Tailscale(HTTPS)로만. 사용자 1명(로그인 없음)
- 원본: Obsidian vault 1개, Excel 파일 → 모두 OneDrive 동기화 폴더. **원본은 읽기만 합니다.**
- 검색 DB: Mac mini 내장 SSD의 `search.db` (SQLite FTS5 trigram). 지워도 원본에서 다시 만들 수 있습니다.
- 화면: 웹(PC 브라우저) + 아이폰 PWA(홈 화면에 추가)

설계 문서: 요구사항 및 아키텍처 v0.3 (Claude 문서)

## 1차 버전에 들어 있는 것

| 메뉴 | 상태 | 내용 |
|---|---|---|
| 대시보드 | ✅ | 시작 화면. 문서·명령어 수, 최근 바뀐 문서, 색인 상태 |
| 통합 검색 | ✅ | 입력하는 대로 결과 갱신, 문서/명령어 탭, 검색어 강조 |
| 기술 문서 | ✅ | 폴더·태그로 보기, 문서 보기(코드 복사 버튼), Obsidian에서 열기, 명령어 모아보기 |
| 설정 | ✅ | 원본 폴더 상태, 색인 상태·경고, 다시 색인, 플러그인 상태 |
| 장비 / 작업 일정 / 장애 이력 | 2차 | Excel 양식이 정해지면 연결 (메뉴에 "2차"로 표시) |
| 작성 기능 | 1차 다음 | 기술 문서 작성, 고객사 추가 등 ("작성" 플러그인) |

### 검색 방법

| 입력 | 뜻 |
|---|---|
| `grub2 mkconfig` | 두 단어가 모두 들어간 것 |
| `"link down"` | 붙어 있는 구절 |
| `tag:rhel` | 태그로 좁히기 |
| `kind:command` | 명령어만 (`doc`, `command`) |
| `customer:가나다전자`, `serial:CZ2026` | 문서 속성(Properties) 값으로 좁히기 |

한국어 부분 일치(예: `업데이` → 업데이트)도 됩니다. 1~2글자 검색어도 동작합니다.

## 구조

```
crates/
  core-api/          플러그인·어댑터가 의존하는 유일한 crate (버전 1.0)
  core/              코어 엔진: 설정, 검색 DB, 색인기, 플러그인 관리, 이벤트
  adapter-obsidian/  Obsidian 문서 → 공통 레코드 (문서 + 코드 블록=명령어)
  plugin-knowledge/  기술 문서 플러그인 (메뉴, 화면, 대시보드 카드)
  server/            웹 서버(axum) + 명령줄 도구 `ewm`
samples/vault/       테스트용 샘플 vault (가짜 데이터)
samples/templates/   임시 작업문서 양식
deploy/macos/        Mac mini 설치 스크립트, launchd 설정
```

- 플러그인은 `core-api`만 보고, HTML을 모른 채 화면 조각(`PageView`, `Card`)만 돌려줍니다.
- 코어 API는 기능 추가만 하면 마이너 버전(1.0→1.1), 바꾸거나 지우면 메이저 버전(2.0)을 올립니다.
  플러그인은 `requires_api`로 필요한 버전을 밝히고, 맞지 않으면 켜지지 않습니다.
- 플러그인 하나가 오류를 내도 나머지는 계속 동작합니다.

## 로컬에서 실행해 보기

```bash
cp config.example.toml config.toml   # 샘플 vault를 봅니다
cargo run -- reindex                 # 색인
cargo run -- search "grub2"          # 터미널 검색
cargo run -- serve                   # http://127.0.0.1:8080
cargo test                           # 테스트
```

## Mac mini 설치

1. Rust 설치 (한 번): `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`
2. 저장소 받기: `git clone https://github.com/toreta3203/System-Engineer-Work-Manager.git && cd System-Engineer-Work-Manager`
3. 설치: `./deploy/macos/install.sh`
   - `~/ewm/bin/ewm` 설치, `~/ewm/config.toml` 생성, 로그인 시 자동 실행(launchd) 등록
4. `~/ewm/config.toml` 의 `path` 를 실제 OneDrive vault 경로로 바꾸고 재시작
   - 예: `~/Library/CloudStorage/OneDrive-개인/Obsidian/Engineering`
   - OneDrive 앱에서 vault 폴더를 **"항상 이 장치에 유지"** 로 설정 (파일이 실제로 내려받아져 있어야 색인됩니다)
   - macOS가 "OneDrive 폴더 접근 허용"을 물으면 허용하세요. 계속 거부되면 `~/ewm/bin/ewm` 에 전체 디스크 접근 권한을 주세요.
   - 재시작: `launchctl kickstart -k gui/$(id -u)/local.ewm.server`
5. Tailscale HTTPS: `tailscale serve --bg 8080` → `https://<Mac mini 이름>.<tailnet>.ts.net`
6. 아이폰: Safari로 위 주소 접속 → 공유 → **홈 화면에 추가**

업데이트: `git pull && ./deploy/macos/install.sh` (설정 파일은 유지됩니다)

## 설정 (`config.toml`)

`config.example.toml` 에 설명이 있습니다. 주요 항목:

- `data_dir`: 검색 DB 위치 (OneDrive 밖)
- `[[sources]]`: 원본. `adapter = "obsidian"`, `path`, `options.vault_name`(Obsidian 앱의 vault 이름)
- `index.rescan_seconds`: 원본을 다시 훑는 주기 (바뀐 파일만 다시 읽음)
- `plugins.disabled`: 끌 플러그인 ID

## 보류 사항

- **Excel 양식, 작업문서(Obsidian) 양식**: 아직 없음. 정해지면 어댑터 설정만 맞추면 됩니다.
  지금은 `samples/` 의 임시 양식과 가짜 데이터로 테스트합니다.
- 아이폰에서 원본 작성(Excel·작업문서): 보류. "작성" 플러그인에서 다시 검토합니다.
