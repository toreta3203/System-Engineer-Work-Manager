#!/bin/sh
# 화면 동작 시험 (macOS). 서버가 떠 있어야 한다. 사용: tools/uitest/run.sh [http://127.0.0.1:8080]
set -e
BASE=${1:-http://127.0.0.1:8080}
DIR=$(cd "$(dirname "$0")" && pwd)
mkdir -p "${TMPDIR:-/tmp}/ewm-uitest-bin"
BIN=${TMPDIR:-/tmp}/ewm-uitest-bin/uitest
[ "$BIN" -nt "$DIR/uitest.swift" ] || swiftc -O "$DIR/uitest.swift" -o "$BIN"
"$BIN" "$BASE/a/doc-new" "$DIR/combo.test.js"

# 선택지 관리: 설정이 바뀌므로 빈 data 폴더로 띄운 시험용 서버에서만 돌린다 (포트 8099)
if [ -x "${EWM_BIN:-}" ]; then
  T=$(mktemp -d)
  mkdir -p "$T/vault" "$T/data"; echo "# 시험" > "$T/vault/a.md"
  printf 'data_dir = "%s/data"\n[server]\nbind = "127.0.0.1"\nport = 8099\n[index]\nrescan_seconds = 30\n[[sources]]\nid = "vault"\nadapter = "obsidian"\npath = "%s/vault"\n' "$T" "$T" > "$T/config.toml"
  "$EWM_BIN" --config "$T/config.toml" serve >"$T/log" 2>&1 &
  PID=$!
  trap 'kill $PID 2>/dev/null; rm -rf "$T"' EXIT
  for i in 1 2 3 4 5 6 7 8 9 10; do curl -sf http://127.0.0.1:8099/ >/dev/null && break; sleep 0.5; done
  "$BIN" "http://127.0.0.1:8099/settings" "$DIR/choices.test.js"
else
  echo "(선택지 관리 시험은 EWM_BIN=target/debug/ewm 을 주면 시험용 서버로 돌립니다)"
fi
