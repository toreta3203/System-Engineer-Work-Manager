#!/usr/bin/env bash
# Mac mini 설치 스크립트.
# 저장소 폴더에서 실행:  ./deploy/macos/install.sh
#
# 하는 일
#   1) 릴리스 빌드 (cargo build --release)
#   2) ~/ewm/bin/ewm 에 설치, ~/ewm/config.toml 이 없으면 예시로 만들기
#   3) launchd(LaunchAgent)에 등록해 로그인하면 자동 실행, 죽으면 다시 실행
# 원본(Obsidian, Excel) 파일은 읽기만 합니다. OneDrive 정리는 화면에서 승인한 항목(또는 직접 고른 자동 승인)만 옮깁니다.
set -euo pipefail

LABEL="local.ewm.server"
HOME_DIR="${EWM_HOME:-$HOME/ewm}"
REPO_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"

if ! command -v cargo >/dev/null 2>&1; then
  if [ -x "$HOME/.cargo/bin/cargo" ]; then
    export PATH="$HOME/.cargo/bin:$PATH"
  else
    echo "Rust가 없습니다. 먼저 설치하세요:"
    echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
    exit 1
  fi
fi

echo "==> 빌드 (처음에는 몇 분 걸립니다)"
(cd "$REPO_DIR" && cargo build --release)

echo "==> 설치: $HOME_DIR"
mkdir -p "$HOME_DIR/bin" "$HOME_DIR/data" "$HOME_DIR/logs"
install -m 755 "$REPO_DIR/target/release/ewm" "$HOME_DIR/bin/ewm"

if [ ! -f "$HOME_DIR/config.toml" ]; then
  sed -e "s|^data_dir = .*|data_dir = \"$HOME_DIR/data\"|" \
      -e "s|^path = \"samples/vault\"|path = \"$REPO_DIR/samples/vault\"|" \
      "$REPO_DIR/config.example.toml" > "$HOME_DIR/config.toml"
  echo "    설정 파일을 만들었습니다: $HOME_DIR/config.toml"
  echo "    지금은 샘플 vault를 봅니다. 실제 OneDrive vault 경로로 바꾼 뒤 다시 실행하세요."
else
  echo "    기존 설정 유지: $HOME_DIR/config.toml"
fi

echo "==> launchd 등록: $PLIST"
mkdir -p "$HOME/Library/LaunchAgents"
sed -e "s|__LABEL__|$LABEL|g" -e "s|__HOME__|$HOME_DIR|g" \
    "$REPO_DIR/deploy/macos/ewm.plist.template" > "$PLIST"
launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
launchctl bootstrap "gui/$(id -u)" "$PLIST"
launchctl kickstart -k "gui/$(id -u)/$LABEL"

sleep 2
if curl -fsS "http://127.0.0.1:8080/healthz" >/dev/null 2>&1; then
  echo "==> 실행 중: http://127.0.0.1:8080"
else
  echo "!! 서버 응답이 없습니다. 로그를 확인하세요: $HOME_DIR/logs/ewm.err.log"
fi

cat <<MSG

다음 단계 (한 번만):
  1) Tailscale로 HTTPS 열기 (tailnet 안에서만 보임, 인터넷 공개 아님)
       tailscale serve --bg 8080
     주소 확인:  tailscale serve status
  2) 아이폰 Safari에서 그 https 주소 접속 → 공유 → '홈 화면에 추가'

관리 명령:
  상태    launchctl print gui/$(id -u)/$LABEL | head -20
  재시작  launchctl kickstart -k gui/$(id -u)/$LABEL
  중지    launchctl bootout gui/$(id -u)/$LABEL
  로그    tail -f $HOME_DIR/logs/ewm.err.log
  재색인  $HOME_DIR/bin/ewm --config $HOME_DIR/config.toml reindex
MSG
