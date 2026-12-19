#!/bin/sh
# 화면 동작 시험 (macOS). 서버가 떠 있어야 한다. 사용: tools/uitest/run.sh [http://127.0.0.1:8080]
set -e
BASE=${1:-http://127.0.0.1:8080}
DIR=$(cd "$(dirname "$0")" && pwd)
mkdir -p "${TMPDIR:-/tmp}/ewm-uitest-bin"
BIN=${TMPDIR:-/tmp}/ewm-uitest-bin/uitest
[ "$BIN" -nt "$DIR/uitest.swift" ] || swiftc -O "$DIR/uitest.swift" -o "$BIN"
"$BIN" "$BASE/a/doc-new" "$DIR/combo.test.js"

# 선택지 관리·할 일: 설정과 파일이 바뀌므로 빈 data 폴더로 띄운 시험용 서버에서만 돌린다 (포트 8099)
if [ -x "${EWM_BIN:-}" ]; then
  if curl -s -o /dev/null http://127.0.0.1:8099/; then echo "포트 8099 를 이미 쓰고 있습니다. 시험용 서버를 띄울 수 없습니다."; exit 1; fi
  T=$(mktemp -d)
  mkdir -p "$T/vault" "$T/data" "$T/todo"; echo "# 시험" > "$T/vault/a.md"
  printf 'data_dir = "%s/data"\n[server]\nbind = "127.0.0.1"\nport = 8099\n[index]\nrescan_seconds = 30\n[[sources]]\nid = "vault"\nadapter = "obsidian"\npath = "%s/vault"\n[[sources]]\nid = "todo"\nadapter = "todo"\npath = "%s/todo"\n' "$T" "$T" "$T" > "$T/config.toml"
  "$EWM_BIN" --config "$T/config.toml" serve >"$T/log" 2>&1 &
  PID=$!
  trap 'kill $PID 2>/dev/null; rm -rf "$T"' EXIT
  for i in 1 2 3 4 5 6 7 8 9 10; do curl -sf http://127.0.0.1:8099/ >/dev/null && break; sleep 0.5; done
  "$BIN" "http://127.0.0.1:8099/settings" "$DIR/choices.test.js"
  "$BIN" "http://127.0.0.1:8099/p/todo" "$DIR/todo.test.js"
  for v in "product=KCB&version=차세대 구축" "product=우리은행&version=망분리" "product=&version=공통 점검"; do
    curl -s -o /dev/null -H "Origin: http://127.0.0.1:8099" --data-urlencode "op=add" --data-urlencode "field=project" --data "$(echo "$v" | sed 's/ /%20/g')" http://127.0.0.1:8099/settings/choices
  done
  "$BIN" "http://127.0.0.1:8099/a/work-new" "$DIR/project.test.js"
  "$BIN" "http://127.0.0.1:8099/a/work-new" "$DIR/worklog.test.js"
  "$BIN" "http://127.0.0.1:8099/a/work-new" "$DIR/picker.test.js"
  "$BIN" "http://127.0.0.1:8099/a/work-new" "$DIR/staysave.test.js"
  UITEST_WIDTH=390 "$BIN" "http://127.0.0.1:8099/a/work-new" "$DIR/mobileform.test.js"
  UITEST_WIDTH=375 "$BIN" "http://127.0.0.1:8099/a/work-new" "$DIR/mobileform.test.js"
  UITEST_WIDTH=375 "$BIN" "http://127.0.0.1:8099/p/workdocs" "$DIR/tabbar.test.js"
  UITEST_WIDTH=375 "$BIN" "http://127.0.0.1:8099/a/doc-new" "$DIR/docnew-mobile.test.js"
  # 작업 문서 보기: 계획서 세 섹션과 진행 내용·특이 사항이 있는 문서를 만들어 본다
  curl -s -o /dev/null -H "Origin: http://127.0.0.1:8099" --data-urlencode "title=보기 시험" --data-urlencode "prop_work_date=2026-12-19" \
    --data-urlencode "sec_1=준비 하나" --data-urlencode "sec_2=단계 하나
단계 둘" --data-urlencode "sec_3=확인 하나" --data-urlencode "sec_4=- 09:00 시작" --data-urlencode "sec_5=메모" http://127.0.0.1:8099/a/work-new
  U=$(curl -s "http://127.0.0.1:8099/search?q=%EB%B3%B4%EA%B8%B0%20%EC%8B%9C%ED%97%98" | grep -o '/p/doc?uid=[^"]*' | head -1 | sed 's/&amp;/\&/g')
  "$BIN" "http://127.0.0.1:8099$U" "$DIR/docview-plan.test.js"
  # 기술 문서 상태: 상태 없는 예전 문서(a.md) + 새로 쓴 '작성 중' 문서
  curl -s -o /dev/null -H "Origin: http://127.0.0.1:8099" --data-urlencode "title=상태 시험" --data-urlencode "prop_status=작성 중" http://127.0.0.1:8099/a/doc-new
  "$BIN" "http://127.0.0.1:8099/p/docs" "$DIR/docstatus.test.js"
else
  echo "(선택지 관리 시험은 EWM_BIN=target/debug/ewm 을 주면 시험용 서버로 돌립니다)"
fi
