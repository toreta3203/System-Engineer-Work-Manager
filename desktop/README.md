# EWM 업무 관리 — 윈도우 데스크톱 프로그램

Mac mini 서버(Tailscale 주소)의 화면을 띄우는 얇은 프로그램입니다. 데이터는 서버에만 있습니다.

- 처음 실행하면 서버 주소를 묻습니다 (기본값 `https://shhas-mac-mini.tailbdb021.ts.net/`). 트레이 메뉴 '서버 주소 변경'에서 다시 바꿀 수 있습니다.
- 창을 닫으면 트레이로 숨습니다. 완전히 끄려면 트레이 메뉴 '종료'.
- `Ctrl+Alt+Space`: 창을 열고 검색창에 커서를 둡니다.
- 트레이 메뉴: 열기 / 검색 / 새 기술 문서 / 할 일 / 서버 주소 변경 / Windows 시작 시 자동 실행 / 종료.
- 창 크기·위치를 기억하고, 두 번 실행해도 창은 하나만 뜹니다.
- 서버 밖 링크(`obsidian://` 등)는 윈도우 기본 앱으로 엽니다.
- 서버에 연결할 수 없으면 안내 화면을 보이고 15초마다 다시 시도합니다.

## 빌드

GitHub Actions `desktop-windows` (desktop/ 변경 시 또는 수동 실행) 가 NSIS 설치 파일(.exe)을 만들어 Artifacts 로 올립니다.
코드 서명은 하지 않으므로 설치할 때 SmartScreen 경고가 뜰 수 있습니다.

직접 빌드 (Windows): `cargo install tauri-cli --version "^2" --locked` 후 `desktop` 폴더에서 `cargo tauri build --bundles nsis`.
