# Engineering Work Manager

시스템 엔지니어 업무용 **통합 검색 + 업무 관리** 프로그램입니다.
Obsidian에 쌓인 기술 문서·작업 절차·명령어를 한 곳에서 찾고, 이후 Excel(일정·장비·시리얼)까지 넓혀 갑니다.

- 언어: Rust (Cargo workspace)
- 실행: Mac mini 서버 1대, 접속은 Tailscale(HTTPS)로만. 사용자 1명(로그인 없음)
- 원본: Obsidian vault 1개, Excel 파일 → 모두 OneDrive 동기화 폴더. **원본은 읽기만 합니다.**
- 검색 DB: Mac mini 내장 SSD의 `search.db` (SQLite FTS5 trigram). 지워도 원본에서 다시 만들 수 있습니다.
- 화면: 웹(PC 브라우저) + 아이폰 PWA(홈 화면에 추가)

설계 문서: 요구사항 및 아키텍처 v0.3 (Claude 문서)

## 들어 있는 기능

| 메뉴 | 내용 |
|---|---|
| 대시보드 | 시작 화면. 빠른 작성, 문서·명령어·장비 수, 다가오는 작업 일정, 최근 바뀐 문서, 최근 장애, 색인 상태 |
| 통합 검색 | 입력하는 대로 결과 갱신, 문서/명령어/장비/일정/장애 탭, 검색어 강조 |
| 기술 문서 | 폴더·태그로 보기, 문서 보기(코드 복사 버튼), Obsidian에서 열기, 명령어 모아보기, **새 문서 쓰기·고치기** |
| 장비 / 작업 일정 / 장애 이력 | Excel 표 보기, 고객사로 좁히기, **행 추가·고치기**, 같은 고객사의 문서·장비·일정·장애 함께 보기 |
| OneDrive 정리 | OneDrive 자동 분류: 현황, 승인 대기, 검토함, 전체 미리보기, 이력, 규칙(고객사·기술 분류·문서 유형·고정 폴더 추가·수정·삭제), 설정(수동/혼합/자동 승인, 주기) |
| 설정 | 원본 폴더 상태, 색인 상태·경고, 다시 색인, 플러그인 상태 |

### 작성(쓰기) 안전장치

- 원본에 쓰는 것은 코어의 쓰기 부품 하나뿐입니다. 원본 폴더 밖, 숨김 파일, `.md`/`.xlsx` 외 파일에는 쓰지 않습니다.
- 고치기 전에 원래 파일을 Mac mini의 `data_dir/backups/` 에 복사합니다 (OneDrive 밖).
- 편집하는 사이 다른 PC·Obsidian·Excel에서 바뀌었으면 덮어쓰지 않고 알려 줍니다 (내가 쓴 내용은 그대로 남음).
- Excel에서 파일을 열고 있으면(`~$` 잠금 파일) 저장하지 않고 알려 줍니다.
- 모든 쓰기는 `data_dir/write-log.jsonl` 에 기록됩니다.
- Excel은 앱 전용 폴더의 파일(장비.xlsx, 작업일정.xlsx, 장애이력.xlsx)에만 씁니다. 파일이 없으면 첫 저장 때 임시 양식으로 만듭니다.
  열 구성은 파일 1행(머리글)을 따르므로, 실제 양식이 정해지면 머리글만 바꾸면 됩니다.

### OneDrive 정리 안전장치

- 화면을 여는 것과 미리보기는 OneDrive 를 바꾸지 않습니다. 옮기기·폴더 만들기·규칙 저장은 버튼(POST)으로만 합니다.
- 덮어쓰지 않습니다: 같은 이름이 있으면 `_1`, `_2` 를 붙이고, 옮길 때도 운영체제가 목적지가 없는지 다시 확인합니다.
- 미리보기 때 파일 상태(폴더는 내부까지)를 기록해 두고, 그 사이 바뀐 항목은 옮기지 않습니다.
- 옮기기 전에 `data_dir/organizer/journal/` 에 기록하고, 중간에 끊기면 다음 실행 때(또는 현황 화면의 복구 버튼) 이어서 정리합니다.
- 검토 항목(규칙으로 정할 수 없는 것)은 어느 승인 방식에서도 옮기지 않습니다.
- 고정 폴더(EWM_Data, Obsidian, Pictures, Powershell, Rust, EOS …)와 분류 폴더는 옮기지 않습니다.
- 규칙 파일(`Powershell/OneDrive_Organizer_Rules.json`)은 Windows PowerShell 스크립트와 같이 씁니다. 고칠 때마다 `data_dir/organizer/rules-backups/` 에 백업하고,
  편집하는 사이 다른 곳에서 바뀌었으면 저장하지 않습니다. 저장 전에 지금 정리 대상의 분류가 어떻게 바뀌는지 보여 줍니다.
- 명령줄 도구: `onedrive-organizer --root <OneDrive> preview|apply|recover|init|migrate-rules`

### 검색 방법

| 입력 | 뜻 |
|---|---|
| `grub2 mkconfig` | 두 단어가 모두 들어간 것 |
| `"link down"` | 붙어 있는 구절 |
| `tag:rhel` | 태그로 좁히기 |
| `kind:command` | 명령어만 (`doc`, `command`) |
| `customer:가나다전자` | 고객사로 좁히기 (문서·장비·일정·장애 모두) |
| `vendor:HPE`, `고객사:가나다` | 문서 속성이나 Excel 열 값으로 좁히기 |

한국어 부분 일치(예: `업데이` → 업데이트)도 됩니다. 1~2글자 검색어도 동작합니다.

## 구조

```
crates/
  core-api/          플러그인·어댑터가 의존하는 유일한 crate (버전 1.0)
  core/              코어 엔진: 설정, 검색 DB, 색인기, 플러그인 관리, 이벤트
  adapter-obsidian/  Obsidian 문서 → 공통 레코드 (문서 + 코드 블록=명령어)
  adapter-excel/     Excel 표 → 공통 레코드 (장비, 작업 일정, 장애 이력) + 행 추가·고치기
  plugin-knowledge/  기술 문서 플러그인 (메뉴, 화면, 대시보드 카드)
  plugin-tables/     장비·작업 일정·장애 이력 플러그인
  plugin-authoring/  작성 플러그인 (기술 문서 새로 쓰기·고치기)
  organizer/         OneDrive 자동 분류 (규칙, 미리보기, 덮어쓰기 없는 이동, 복구, 승인 방식) + 명령줄 도구 `onedrive-organizer`
  plugin-organizer/  OneDrive 정리 플러그인 (화면, 규칙 편집)
  server/            웹 서버(axum) + 명령줄 도구 `ewm`
samples/vault/       테스트용 샘플 vault (가짜 데이터)
samples/excel/       테스트용 샘플 Excel (가짜 데이터)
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
- `[organizer]`: OneDrive 정리. `root`(회사 OneDrive 폴더), `rules`(규칙 파일, 기본 `root/Powershell/OneDrive_Organizer_Rules.json`), `state_dir`(기본 `data_dir/organizer`)

## 보류 사항

- **Excel 양식, 작업문서(Obsidian) 양식**: 아직 없음. 정해지면 어댑터 설정만 맞추면 됩니다.
  지금은 `samples/` 의 임시 양식과 가짜 데이터로 테스트합니다.
- 작업문서 속성 칸은 설정 `doc_properties` 로, Excel 파일·시트·제목 열은 Excel 원본 `options` 로 바꿀 수 있습니다 (`config.example.toml` 참고).
