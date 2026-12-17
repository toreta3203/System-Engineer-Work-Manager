#!/bin/sh
# 화면 동작 시험 (macOS). 서버가 떠 있어야 한다. 사용: tools/uitest/run.sh [http://127.0.0.1:8080]
set -e
BASE=${1:-http://127.0.0.1:8080}
DIR=$(cd "$(dirname "$0")" && pwd)
mkdir -p "${TMPDIR:-/tmp}/ewm-uitest-bin"
BIN=${TMPDIR:-/tmp}/ewm-uitest-bin/uitest
[ "$BIN" -nt "$DIR/uitest.swift" ] || swiftc -O "$DIR/uitest.swift" -o "$BIN"
"$BIN" "$BASE/a/doc-new" "$DIR/combo.test.js"
