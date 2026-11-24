#!/usr/bin/env bash
# metal-session.sh の回帰テスト（spec TASK-19・TASK-28 のポインタ）。
# macOS のコマンド（uname・date・pmset・sysctl・caffeinate・xcode-select・cargo）は、一時ディレクトリに置く
# 偽のコマンドを PATH の先頭に入れて差し替えるので、Linux の CI で全部流れる。
# 偽のデータは example と分かる形（ホスト名・ユーザー名・プロセス名に見える文字列は、出力に現れないことの確認用）。
# 呼び出し元: `make test-metal-session`（直接実行も可。CI の `deny` ジョブと `test-hooks` ジョブ〔macOS を含む〕も呼ぶ。
# macOS では /bin/bash で直接実行する step もある。本体はこのテストを動かしている bash で起動する）。
#
# 判定は「終了コード + 標準出力・標準エラーの部分一致（先頭が ! の語は含まれないこと）」で行う。
# 終了コードだけでは別の理由で落ちても気付けず、検査が素通りする退行（fail-open）を見逃すため。
# 期待値を緩めない。途中で止めず、最後に件数を出す。リポジトリのファイルは変更しない。
# bash 3.2 互換（mapfile・連想配列・空配列の "${arr[@]}" を使わない）。
# 偽のコマンドの本文と、展開させない合成の引数（`$(...)` の形）を単引用符で書くため。
# shellcheck disable=SC2016
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"
reject_args "$(basename "$0")" "$@"

require_cmd python3
require_cmd git

MS="${DIR}/metal-session.sh"
SETTING_RS="${ROOT_DIR}/crates/core/src/test_frame/setting.rs"
COMBINATION_RS="${ROOT_DIR}/crates/core/src/test_frame/combination.rs"
GATE_RS="${ROOT_DIR}/crates/core/src/parity/gemm_gate.rs"

work="$(mktemp -d "${TMPDIR:-/tmp}/test-metal-session.XXXXXX")"
trap 'rm -rf "${work:?}"' EXIT
OUT_F="${work}/stdout.txt"
ERR_F="${work}/stderr.txt"
bin="${work}/bin"
fix="${work}/fix"
mkdir -p "${bin}" "${fix}"
passed=0
failed=0
rc=0

# 呼び出し側の環境の値を引き継がない（実機の CI 環境に同名の変数がありうる）。
unset DEVELOPER_DIR FANDHE_SILICON_TEST_MACHINE_COMBINATION FANDHE_SILICON_TEST_PERMISSIONS FANDHE_SILICON_GEMM_GATE_CELL MTL_DEBUG_LAYER MTL_SHADER_VALIDATION

# ---- 偽のコマンド ----

mkfake() {
  printf '#!/bin/sh\n%s\n' "$2" >"${bin}/$1"
  chmod +x "${bin}/$1"
}

export FAKE_FIX="${fix}"
export FAKE_REC="${work}/child.txt"
export FAKE_LOG="${work}/calls.log"
mkfake uname 'echo "${FAKE_UNAME:-Darwin}"'
mkfake date 'echo "date $*" >>"$FAKE_LOG"
[ -z "${FAKE_DATE_FAIL:-}" ] || exit 1
echo "${FAKE_DATE:-2000-01-01T00:00:00Z}"'
mkfake pmset 'echo "pmset $*" >>"$FAKE_LOG"
case "$*" in
  "-g") f=pmset_g ;;
  "-g batt") f=pmset_batt ;;
  "-g therm") f=pmset_therm ;;
  *) exit 2 ;;
esac
[ -f "$FAKE_FIX/$f" ] || exit 1
cat "$FAKE_FIX/$f"'
mkfake sysctl 'echo "sysctl $*" >>"$FAKE_LOG"
[ "$*" = "-n vm.loadavg" ] || exit 2
[ -f "$FAKE_FIX/loadavg" ] || exit 1
cat "$FAKE_FIX/loadavg"'
mkfake xcode-select 'echo "xcode-select $*" >>"$FAKE_LOG"; exit 0'
mkfake caffeinate 'echo "caffeinate $*" >>"$FAKE_LOG"
shift
exec "$@"'
mkfake cargo '{
  printf "COMB=%s\n" "${FANDHE_SILICON_TEST_MACHINE_COMBINATION-UNSET}"
  printf "PERM=%s\n" "${FANDHE_SILICON_TEST_PERMISSIONS-UNSET}"
  printf "DEV=%s\n" "${DEVELOPER_DIR-UNSET}"
  printf "GATE=%s\n" "${FANDHE_SILICON_GEMM_GATE_CELL-UNSET}"
  printf "DBG=%s\n" "${MTL_DEBUG_LAYER-UNSET}"
  printf "SHV=%s\n" "${MTL_SHADER_VALIDATION-UNSET}"
  printf "ARGC=%s\n" "$#"
  for a in "$@"; do printf "ARG=%s\n" "$a"; done
} >"$FAKE_REC"
exit "${FAKE_CARGO_RC:-0}"'
PATH="${bin}:${PATH}"
export PATH

# ---- 土台 ----

pass() {
  passed=$((passed + 1))
  echo "ok: $1"
}

fail() {
  failed=$((failed + 1))
  echo "FAIL: $1: $2" >&2
  echo "--- stderr ---" >&2
  sed 's/^/    /' "${ERR_F}" >&2 || true
}

# ms <引数...>: 本体を実行し rc・標準出力・標準エラーを控える。
ms() {
  rc=0
  "${BASH}" "${MS}" "$@" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
}

# expect <名前> <期待コード> [語...]: 先頭が ! の語は標準出力・標準エラーのどちらにも無いこと。
expect() {
  local name="$1" want="$2" s
  shift 2
  if [ "${rc}" -ne "${want}" ]; then
    fail "${name}" "expected exit ${want}, got ${rc}"
    return 0
  fi
  for s in "$@"; do
    case "${s}" in
      '!'*)
        if grep -qF -e "${s#!}" "${ERR_F}" "${OUT_F}"; then
          fail "${name}" "output must not contain: ${s#!}"
          return 0
        fi
        ;;
      *)
        if ! grep -qF -e "${s}" "${ERR_F}" "${OUT_F}"; then
          fail "${name}" "output lacks: ${s}"
          return 0
        fi
        ;;
    esac
  done
  pass "${name}"
}

# pj <名前> <python の式>: 標準出力の JSON を d として式が真になること。式は合成の固定文字列。
pj() {
  if python3 -I -c 'import json, sys
d = json.load(open(sys.argv[1]))
sys.exit(0 if eval(sys.argv[2]) else 1)' "${OUT_F}" "$2" 2>/dev/null; then
    pass "$1"
  else
    fail "$1" "json check failed: $2"
  fi
}

# truthy <名前> <シェルの条件を表す終了コード>: 条件を直接渡せないので、呼び出し側が [ ] の結果を渡す。
check() {
  if [ "$2" -eq 0 ]; then pass "$1"; else fail "$1" "condition false"; fi
}

sparse() {
  python3 -I -c 'import sys
f = open(sys.argv[1], "wb")
f.truncate(int(sys.argv[2]))
f.close()' "$1" "$2"
}

# ---- probe ----

write_probe_fixtures() {
  rm -f "${fix}"/*
  cat >"${fix}/pmset_g" <<'EOF'
System-wide power settings:
Currently in use:
  standby              1
  hibernatemode        0
  powermode            0
  lowpowermode         0
  displaysleep         10
  sleep                0 (sleep prevented by powerd, example-daemon)
  disksleep            10
  womp                 1
  note                 Hostname example-host.example.invalid user example-user
EOF
  cat >"${fix}/pmset_batt" <<'EOF'
Now drawing from 'AC Power'
  -InternalBattery-0 (id=0)	100%; charged; 0:00 remaining present: true example-serial-0001
EOF
  cat >"${fix}/pmset_therm" <<'EOF'
Note: No thermal warning level has been recorded
Note: No performance warning level has been recorded
Note: No CPU power status has been recorded
EOF
  echo "{ 1.50 2.25 3 }" >"${fix}/loadavg"
}

write_probe_fixtures
: >"${FAKE_LOG}"
ms probe
expect "probe: exits 0" 0 '!value(s) unavailable'
pj "probe: values from fixed input" 'd == {
  "utc": "2000-01-01T00:00:00Z", "power_source": "ac", "low_power_mode": False,
  "thermal_warning": False, "loadavg": [1.5, 2.25, 3.0],
  "reference": {"sleep_minutes": 0, "display_sleep_minutes": 10, "disk_sleep_minutes": 10},
  "unavailable": [],
  "not_probed": ["resident_process_stopped", "gui_login_state"]}'
expect "probe: noise from commands not echoed" 0 '!example-host' '!example-user' '!example-daemon' '!example-serial' '!invalid'
bad_calls=0
while IFS= read -r line; do
  case "${line}" in
    "pmset -g" | "pmset -g batt" | "pmset -g therm" | "sysctl -n vm.loadavg" | "date -u +%Y-%m-%dT%H:%M:%SZ") ;;
    *) bad_calls=1 ;;
  esac
done <"${FAKE_LOG}"
check "probe: only read-only queries issued" "${bad_calls}"
check "probe: never calls xcode-select" "$(grep -c '^xcode-select' "${FAKE_LOG}" | sed 's/^[1-9].*/1/')"

FAKE_DATE="2024-02-29T23:59:59Z" ms probe
pj "probe: time comes from date" 'd["utc"] == "2024-02-29T23:59:59Z"'

sed 's/lowpowermode         0/lowpowermode         1/' "${fix}/pmset_g" >"${work}/g.tmp"
mv "${work}/g.tmp" "${fix}/pmset_g"
ms probe
expect "probe: low power mode on exits 0" 0
pj "probe: low power mode on" 'd["low_power_mode"] is True and d["unavailable"] == []'

sed 's/lowpowermode         1/lowpowermode         2/' "${fix}/pmset_g" >"${work}/g.tmp"
mv "${work}/g.tmp" "${fix}/pmset_g"
ms probe
expect "probe: out-of-range low power value exits 1" 1 "1 value(s) unavailable"
pj "probe: out-of-range low power value is unavailable" 'd["low_power_mode"] is None and d["unavailable"] == ["low_power_mode"]'

sed 's/lowpowermode         2/lowpowermode         0/' "${fix}/pmset_g" >"${work}/g.tmp"
mv "${work}/g.tmp" "${fix}/pmset_g"
echo "Now drawing from 'Battery Power'" >"${fix}/pmset_batt"
ms probe
expect "probe: battery power exits 0" 0
pj "probe: battery power" 'd["power_source"] == "battery"'
echo "Now drawing from 'Example Power'" >"${fix}/pmset_batt"
ms probe
expect "probe: unknown power source exits 1" 1
pj "probe: unknown power source is unavailable" 'd["power_source"] is None and d["unavailable"] == ["power_source"]'

echo "Note: something else example-host" >"${fix}/pmset_therm"
ms probe
expect "probe: therm without the none note exits 1" 1 "2 value(s) unavailable" '!example-host'
pj "probe: therm without the none note is unavailable" 'd["thermal_warning"] is None and d["unavailable"] == ["power_source", "thermal_warning"]'

echo "{ 1.0 abc 3.0 }" >"${fix}/loadavg"
ms probe
expect "probe: malformed load average exits 1" 1
pj "probe: malformed load average is unavailable" 'd["loadavg"] is None and "loadavg" in d["unavailable"]'
echo "{ 1.0 2.0 }" >"${fix}/loadavg"
ms probe
pj "probe: short load average is unavailable" 'd["loadavg"] is None'

# 負荷平均の桁の境界は、ほかの値を正常に戻して負荷平均だけで終了コードが決まる形で確かめる。
write_probe_fixtures
echo "{ 0.0001 1 1 }" >"${fix}/loadavg"
ms probe
expect "probe: four fraction digits exits 1" 1 "1 value(s) unavailable"
pj "probe: four fraction digits is unavailable" 'd["loadavg"] is None and d["unavailable"] == ["loadavg"]'
echo "{ 1234567 1 1 }" >"${fix}/loadavg"
ms probe
expect "probe: seven integer digits exits 1" 1 "1 value(s) unavailable"
pj "probe: seven integer digits is unavailable" 'd["loadavg"] is None and d["unavailable"] == ["loadavg"]'
echo "{ 999999.999 0.000 1 }" >"${fix}/loadavg"
ms probe
expect "probe: boundary load average exits 0" 0 '!value(s) unavailable'
pj "probe: boundary load average is kept" 'd["loadavg"] == [999999.999, 0.0, 1.0] and d["unavailable"] == []'

rm -f "${fix}/pmset_g"
ms probe
expect "probe: pmset failure exits 1" 1
pj "probe: pmset failure marks its values unavailable" 'd["low_power_mode"] is None and d["reference"] == {"sleep_minutes": None, "display_sleep_minutes": None, "disk_sleep_minutes": None}'

write_probe_fixtures
FAKE_DATE="2000-13-01T00:00:00Z" ms probe
expect "probe: impossible date exits 1" 1
pj "probe: impossible date is unavailable" 'd["utc"] is None and d["unavailable"] == ["utc"]'
FAKE_DATE="not-a-time example-host" ms probe
expect "probe: malformed date exits 1 and is not echoed" 1 '!example-host' '!not-a-time'
FAKE_DATE_FAIL=1 ms probe
expect "probe: date failure exits 1" 1
pj "probe: date failure is unavailable" 'd["utc"] is None and d["unavailable"] == ["utc"]'

rm -f "${fix}"/*
FAKE_DATE_FAIL=1 ms probe
expect "probe: all commands failing exits 1" 1 "8 value(s) unavailable"
pj "probe: all values null and listed" 'len(d["unavailable"]) == 8 and d["utc"] is None and d["power_source"] is None and d["loadavg"] is None and all(v is None for v in d["reference"].values())'

write_probe_fixtures
FAKE_UNAME=Linux ms probe
expect "probe: non-macOS fails" 2 "macOS only" '!{'
check "probe: non-macOS prints no JSON" "$([ ! -s "${OUT_F}" ] && echo 0 || echo 1)"
ms probe extra
expect "probe: extra argument is misuse" 2 "usage:"

# ---- run ----

devdir="${work}/dev"
mkdir "${devdir}"
devdir2="${work}/dev2"
mkdir "${devdir2}"
: >"${FAKE_LOG}"

rm -f "${FAKE_REC}"
ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo test -p example
expect "run: child exit 0" 0
check "run: env reaches child" "$(printf 'COMB=metal-mac-mini\nPERM=UNSET\nDEV=%s\nGATE=UNSET\nDBG=UNSET\nSHV=UNSET\nARGC=3\nARG=test\nARG=-p\nARG=example\n' "${devdir}" | cmp -s - "${FAKE_REC}" && echo 0 || echo 1)"

rm -f "${FAKE_REC}"
FANDHE_SILICON_TEST_PERMISSIONS=caller-granted ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo test
expect "run: caller's permissions not passed on" 0
check "run: permissions stay unset without the option" "$(grep -qx 'PERM=UNSET' "${FAKE_REC}" && echo 0 || echo 1)"

rm -f "${FAKE_REC}"
ms run --combination metal-mac-mini --permissions fault-injection,exclusive-gpu --developer-dir "${devdir}" -- cargo test
expect "run: permissions passed when given" 0
check "run: permissions value reaches child" "$(grep -qx 'PERM=fault-injection,exclusive-gpu' "${FAKE_REC}" && echo 0 || echo 1)"

rm -f "${FAKE_REC}"
FANDHE_SILICON_TEST_MACHINE_COMBINATION=metal-mac-mini ms run --developer-dir "${devdir}" -- cargo test
expect "run: no default combination even if the caller's env has one" 2 "--combination is required"
check "run: child not started without combination" "$([ ! -e "${FAKE_REC}" ] && echo 0 || echo 1)"

rm -f "${FAKE_REC}"
FANDHE_SILICON_TEST_MACHINE_COMBINATION=caller-value ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo test
check "run: option overrides caller's combination" "$(grep -qx 'COMB=metal-mac-mini' "${FAKE_REC}" && echo 0 || echo 1)"

rm -f "${FAKE_REC}"
DEVELOPER_DIR="${devdir}" ms run --combination metal-mac-mini -- cargo test
expect "run: developer dir from caller's env" 0
check "run: env developer dir reaches child" "$(grep -qx "DEV=${devdir}" "${FAKE_REC}" && echo 0 || echo 1)"

rm -f "${FAKE_REC}"
DEVELOPER_DIR="${devdir}" ms run --combination metal-mac-mini --developer-dir "${devdir2}" -- cargo test
check "run: option overrides env developer dir" "$(grep -qx "DEV=${devdir2}" "${FAKE_REC}" && echo 0 || echo 1)"

rm -f "${FAKE_REC}"
ms run --combination metal-mac-mini -- cargo test
expect "run: developer dir required" 2 "developer directory is required"
check "run: child not started without developer dir" "$([ ! -e "${FAKE_REC}" ] && echo 0 || echo 1)"

rm -f "${FAKE_REC}"
ms run --combination metal-mac-mini --developer-dir "${work}/no-such-dir" -- cargo test
expect "run: missing developer dir" 2 "does not exist"
check "run: child not started with missing developer dir" "$([ ! -e "${FAKE_REC}" ] && echo 0 || echo 1)"

: >"${work}/plain-file"
ms run --combination metal-mac-mini --developer-dir "${work}/plain-file" -- cargo test
expect "run: developer dir that is a file" 2 "does not exist"
ms run --combination metal-mac-mini --developer-dir "relative/dir" -- cargo test
expect "run: relative developer dir" 2 "absolute"
ms run --combination metal-mac-mini --developer-dir "" -- cargo test
expect "run: empty developer dir option falls through to required" 2 "developer directory is required"

check "run: never calls xcode-select" "$(grep -c '^xcode-select' "${FAKE_LOG}" | sed 's/^[1-9].*/1/')"

for c in 'Metal-Mac' 'metal_mac' 'metal mac' 'a;b' 'a$(b)' ''; do
  ms run --combination "${c}" --developer-dir "${devdir}" -- cargo test
  expect "run: bad combination '${c}'" 2 "error:"
done
ms run --combination "$(python3 -I -c "print('a' * 65)")" --developer-dir "${devdir}" -- cargo test
expect "run: combination over 64 bytes" 2 "too long"

for p in '' ',a' 'a,' 'a,,b' 'A' 'a b' 'a;b' 'a$(b)'; do
  ms run --combination metal-mac-mini --permissions "${p}" --developer-dir "${devdir}" -- cargo test
  expect "run: bad permissions '${p}'" 2 "error:"
done
many="$(python3 -I -c "print(','.join('p%d' % i for i in range(17)))")"
ms run --combination metal-mac-mini --permissions "${many}" --developer-dir "${devdir}" -- cargo test
expect "run: 17 permission names" 2 "too many"
ms run --combination metal-mac-mini --permissions "$(python3 -I -c "print('a' * 65)")" --developer-dir "${devdir}" -- cargo test
expect "run: permission name over 64 bytes" 2 "too long"

rm -f "${FAKE_REC}"
FAKE_CARGO_RC=7 ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo test
expect "run: child exit code propagates" 7
FAKE_CARGO_RC=1 ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo test
expect "run: child exit code 1 propagates" 1

rm -f "${FAKE_REC}" "${work}/pwned"
ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo 'a b' ';' "\$(touch ${work}/pwned)" '' '*' '--flag' "it's"
expect "run: odd arguments accepted" 0
check "run: odd arguments arrive as single arguments" "$(printf 'COMB=metal-mac-mini\nPERM=UNSET\nDEV=%s\nGATE=UNSET\nDBG=UNSET\nSHV=UNSET\nARGC=7\nARG=a b\nARG=;\nARG=$(touch %s)\nARG=\nARG=*\nARG=--flag\nARG=it'"'"'s\n' "${devdir}" "${work}/pwned" | cmp -s - "${FAKE_REC}" && echo 0 || echo 1)"
check "run: nothing was evaluated" "$([ ! -e "${work}/pwned" ] && echo 0 || echo 1)"

# スリープの抑止は既定で入り、--no-caffeinate で外す。
: >"${FAKE_LOG}"
rm -f "${FAKE_REC}"
ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo test x
expect "run: runs under caffeinate by default" 0
check "run: caffeinate -i wraps the command by default" "$(grep -qx 'caffeinate -i cargo test x' "${FAKE_LOG}" && [ -e "${FAKE_REC}" ] && echo 0 || echo 1)"
: >"${FAKE_LOG}"
rm -f "${FAKE_REC}"
ms run --combination metal-mac-mini --developer-dir "${devdir}" --no-caffeinate -- cargo test x
expect "run: --no-caffeinate runs the command" 0
check "run: caffeinate not called with --no-caffeinate" "$([ ! -s "${FAKE_LOG}" ] && [ -e "${FAKE_REC}" ] && echo 0 || echo 1)"
ms run --combination metal-mac-mini --developer-dir "${devdir}" --caffeinate -- cargo test
expect "run: the old --caffeinate option is misuse" 2 "usage:"
FAKE_CARGO_RC=9 ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo test
expect "run: exit code propagates through caffeinate" 9
# caffeinate が PATH に無い環境（dirname と偽の cargo だけを置いた PATH）。
bin_nocaf="${work}/bin-nocaf"
mkdir "${bin_nocaf}"
ln -s "$(command -v dirname)" "${bin_nocaf}/dirname"
cp "${bin}/cargo" "${bin_nocaf}/cargo"
rm -f "${FAKE_REC}"
PATH="${bin_nocaf}" ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo test
expect "run: missing caffeinate refuses to start" 2 "caffeinate not found"
check "run: child not started without caffeinate" "$([ ! -e "${FAKE_REC}" ] && echo 0 || echo 1)"
PATH="${bin_nocaf}" ms run --combination metal-mac-mini --developer-dir "${devdir}" --no-caffeinate -- cargo test
expect "run: --no-caffeinate starts without caffeinate" 0
check "run: child started without caffeinate" "$([ -e "${FAKE_REC}" ] && echo 0 || echo 1)"

ms run --combination metal-mac-mini --developer-dir "${devdir}" -- no-such-command-example
expect "run: command not found" 2 "command not found"
ms run --combination metal-mac-mini --developer-dir "${devdir}" --
expect "run: no command after --" 2 "usage:"
ms run --combination metal-mac-mini --developer-dir "${devdir}" cargo test
expect "run: missing --" 2 "usage:"
ms run --combination
expect "run: option without value" 2 "usage:"
ms run --no-such-option -- cargo
expect "run: unknown option" 2 "usage:"

# ---- redact / scan ----

# 語の一覧は「語 TAB 印」。印は作り物（実物の語彙は機材の側の一覧が持つ）。
words="${work}/words.txt"
printf 'example-host\t<example-machine>\nexample-user\t<example-person>\na.b*c\t<example-path>\n(x|y)\t<example-pair>\n' >"${words}"
log="${work}/log.txt"
printf 'line1 example-host connected\naXbbc is not a.b*c\nuser=example-user (x|y) x y\nEXAMPLE-HOST stays\n' >"${log}"
before="$(cksum <"${log}")"
red="${work}/red.txt"

ms redact "${words}" "${log}" "${red}"
expect "redact: replaces words" 0 "ok: replaced 4 occurrence(s)" '!example-host' '!example-user' '!a.b*c' '!(x|y)' '!<example'
check "redact: each word gets its own mark" "$(grep -qF 'line1 <example-machine> connected' "${red}" && grep -qF 'is not <example-path>' "${red}" && grep -qF 'user=<example-person> <example-pair> x y' "${red}" && echo 0 || echo 1)"
check "redact: listed words are gone from output" "$(grep -qF -e 'example-host' -e 'example-user' -e 'a.b*c' -e '(x|y)' "${red}" && echo 1 || echo 0)"
check "redact: words are fixed strings, not regexes" "$(grep -qF -e 'aXbbc' "${red}" && echo 0 || echo 1)"
check "redact: matching is case sensitive" "$(grep -qF 'EXAMPLE-HOST stays' "${red}" && echo 0 || echo 1)"
check "redact: input is not modified" "$([ "$(cksum <"${log}")" = "${before}" ] && echo 0 || echo 1)"
check "redact: output mode is 600" "$(python3 -I -c 'import os, stat, sys
sys.exit(0 if stat.S_IMODE(os.stat(sys.argv[1]).st_mode) == 0o600 else 1)' "${red}" && echo 0 || echo 1)"

ms scan "${words}" "${red}"
expect "scan: passes after redaction" 0 "ok: no listed word or IP address/UUID-shaped value remains in 1 file(s)"

ms scan "${words}" "${log}"
expect "scan: finds remaining words" 1 "input 1: 4 residual occurrence(s) on line(s) 1, 2, 3" "FAILED: 4 residual occurrence(s)" '!example-host' '!example-user' '!a.b*c' '!(x|y)' '!<example'
ms scan "${words}" "${red}" "${log}"
expect "scan: reports the file index of the dirty one" 1 "input 2:" '!input 1:'
printf 'aXbbc only\n' >"${work}/regexonly.txt"
ms scan "${words}" "${work}/regexonly.txt"
expect "scan: regex characters in words are literal" 0 "ok:"
printf 'EXAMPLE-HOST only\n' >"${work}/upper.txt"
ms scan "${words}" "${work}/upper.txt"
expect "scan: case sensitive" 0 "ok:"
printf 'bin\000ary example-user bytes\n' >"${work}/bin.dat"
ms scan "${words}" "${work}/bin.dat"
expect "scan: also searches binary files" 1 "input 1: 1 residual occurrence(s) on line(s) 1"

# 件数と先頭の行番号は、多数の行に同じ語があっても正しい（行番号は上限まで）。
python3 -I -c 'import sys
open(sys.argv[1], "w").write("example-host\n" * 5000)
open(sys.argv[2], "w").write("example-host example-host\nplain\n" * 25)' "${work}/many.txt" "${work}/many2.txt"
ms scan "${words}" "${work}/many.txt"
expect "scan: many matching lines" 1 "input 1: 5000 residual occurrence(s) on line(s) 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20" "FAILED: 5000 residual occurrence(s)" '!, 21'
ms scan "${words}" "${work}/many2.txt"
expect "scan: several matches per line counted once per line" 1 "input 1: 50 residual occurrence(s) on line(s) 1, 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23, 25, 27, 29, 31, 33, 35, 37, 39" '!, 41'

ms redact "${words}" "${log}" "${red}"
expect "redact: existing output is not overwritten" 2 "output already exists"
check "redact: existing output kept" "$(grep -qF 'user=<example-person>' "${red}" && echo 0 || echo 1)"
ms redact "${words}" "${log}" "${log}"
expect "redact: output equal to input is refused" 2 "output already exists"
check "redact: input kept when output equals input" "$([ "$(cksum <"${log}")" = "${before}" ] && echo 0 || echo 1)"
ln -s "${work}/dangling-target" "${work}/link-out"
ms redact "${words}" "${log}" "${work}/link-out"
expect "redact: output symlink is refused" 2 "output already exists"
check "redact: symlink target not created" "$([ ! -e "${work}/dangling-target" ] && echo 0 || echo 1)"
ms redact "${words}" "${log}" "${work}/no-such-dir/out.txt"
expect "redact: output directory must exist" 2 "output directory does not exist"

printf 'ab\t<m-a>\nabc\t<m-b>\n' >"${work}/w-overlap.txt"
printf 'abcd\n' >"${work}/in-overlap.txt"
ms redact "${work}/w-overlap.txt" "${work}/in-overlap.txt" "${work}/out-overlap.txt"
check "redact: longest word wins" "$([ "$(cat "${work}/out-overlap.txt")" = "<m-b>d" ] && echo 0 || echo 1)"

printf 'b\t<m-x>\n>c\t<m-y>\n' >"${work}/w-edge.txt"
printf 'bc\n' >"${work}/in-edge.txt"
ms redact "${work}/w-edge.txt" "${work}/in-edge.txt" "${work}/out-edge.txt"
expect "redact: a word formed at the mark boundary is refused" 1 "would remain" '!>c' '!<m-'
check "redact: no output when a word would remain" "$([ ! -e "${work}/out-edge.txt" ] && echo 0 || echo 1)"

printf 'example-host\t<example-machine>\r\nexample-user\t<example-person>\r\n' >"${work}/w-crlf.txt"
ms redact "${work}/w-crlf.txt" "${log}" "${work}/out-crlf.txt"
expect "redact: CRLF word list" 0 "ok: replaced 2 occurrence(s)"

printf 'example-host\t<example-machine>\n\n\nexample-user\t<example-machine>\n\n' >"${work}/w-blank.txt"
ms redact "${work}/w-blank.txt" "${log}" "${work}/out-blank.txt"
expect "redact: blank lines in the list are skipped, marks may repeat" 0 "ok: replaced 2 occurrence(s)"
check "redact: two words with the same mark" "$(grep -qF 'user=<example-machine>' "${work}/out-blank.txt" && echo 0 || echo 1)"

# 語の一覧の形の拒否
: >"${work}/w-empty.txt"
ms redact "${work}/w-empty.txt" "${log}" "${work}/o1.txt"
expect "words: empty list refused" 2 "no words"
printf '\n\n\n' >"${work}/w-nl.txt"
ms redact "${work}/w-nl.txt" "${log}" "${work}/o2.txt"
expect "words: newline-only list refused" 2 "no words"
ms scan "${work}/w-empty.txt" "${log}"
expect "words: empty list refused by scan" 2 "no words"
check "words: refused list leaves no output" "$([ ! -e "${work}/o1.txt" ] && [ ! -e "${work}/o2.txt" ] && echo 0 || echo 1)"
printf 'example-host\n' >"${work}/w-nomark.txt"
ms scan "${work}/w-nomark.txt" "${log}"
expect "words: line without a mark refused by scan" 2 "without a mark" '!example-host'
ms redact "${work}/w-nomark.txt" "${log}" "${work}/o7.txt"
expect "words: line without a mark refused by redact" 2 "without a mark" '!example-host'
check "words: no default mark is used" "$([ ! -e "${work}/o7.txt" ] && echo 0 || echo 1)"
printf 'example-host\t<example-machine>\nexample-user\n' >"${work}/w-nomark2.txt"
ms scan "${work}/w-nomark2.txt" "${log}"
expect "words: one line without a mark refuses the whole list" 2 "without a mark"
for m in 'x' '<>' '<a b>' '<a_b>' '<a>x' ' <a>' '<a>	<b>' '<a.b>'; do
  printf 'example-host\t%s\n' "${m}" >"${work}/w-badmark.txt"
  ms scan "${work}/w-badmark.txt" "${log}"
  expect "words: malformed mark '${m}'" 2 "malformed mark" '!example-host'
done
printf '\t<a>\n' >"${work}/w-noword.txt"
ms scan "${work}/w-noword.txt" "${log}"
expect "words: empty word refused" 2 "empty or whitespace-only word"
printf '  \t<a>\n' >"${work}/w-ws.txt"
ms scan "${work}/w-ws.txt" "${log}"
expect "words: whitespace-only word refused" 2 "empty or whitespace-only word"
printf 'example-host\t<example-machine>\nexample-host\t<example-machine>\n' >"${work}/w-dup1.txt"
ms scan "${work}/w-dup1.txt" "${log}"
expect "words: duplicate word with the same mark refused" 2 "duplicate word" '!example-host'
printf 'example-host\t<example-machine>\nexample-host\t<example-other>\n' >"${work}/w-dup2.txt"
ms scan "${work}/w-dup2.txt" "${log}"
expect "words: duplicate word with another mark refused" 2 "duplicate word" '!example-host'
printf 'example\t<example-machine>\n' >"${work}/w-mark.txt"
ms scan "${work}/w-mark.txt" "${log}"
expect "words: a word inside a mark refused" 2 "replacement mark" '!example' '!<example'
printf 'example-host\t<example-machine>\nm\t<a-b>\n' >"${work}/w-mark2.txt"
ms redact "${work}/w-mark2.txt" "${log}" "${work}/o8.txt"
expect "words: a word inside another word's mark refused" 2 "replacement mark"
check "words: refused lists leave no output" "$([ ! -e "${work}/o8.txt" ] && echo 0 || echo 1)"
ms scan "${work}/no-such-words.txt" "${log}"
expect "words: missing file" 2 "not found"
ms scan "${work}" "${log}"
expect "words: directory" 2 "not a regular file"
printf '\377\t<a>\n' >"${work}/w-bad.txt"
ms scan "${work}/w-bad.txt" "${log}"
expect "words: invalid UTF-8" 2 "not UTF-8"
printf '\357\273\277example-host\t<example-machine>\n' >"${work}/w-bom.txt"
ms scan "${work}/w-bom.txt" "${log}"
expect "words: BOM" 2 "BOM"
sparse "${work}/w-big.txt" 1048577
ms scan "${work}/w-big.txt" "${log}"
expect "words: over size limit" 2 "too large"

# git の作業ツリーの中の一覧と出力先の拒否。
gitq() {
  git -c user.name=example -c user.email=example -c commit.gpgsign=false "$@"
}
repo_a="${work}/repo-a"
gitq init -q "${repo_a}"
mkdir "${repo_a}/sub"
for f in tracked untracked ignored; do
  cp "${words}" "${repo_a}/${f}.txt"
done
cp "${words}" "${repo_a}/sub/nested.txt"
printf 'ignored.txt\n' >"${repo_a}/.gitignore"
gitq -C "${repo_a}" add tracked.txt .gitignore
gitq -C "${repo_a}" commit -q -m example
for f in tracked untracked ignored sub/nested; do
  ms scan "${repo_a}/${f}.txt" "${log}"
  expect "words: ${f} file inside a git work tree refused" 2 "outside any git work tree"
done
ln -s "${repo_a}/tracked.txt" "${work}/w-link.txt"
ms scan "${work}/w-link.txt" "${log}"
expect "words: symlink into a git work tree refused" 2 "outside any git work tree"
gitq -C "${repo_a}" worktree add -q "${work}/repo-wt" -b example-branch
ms scan "${work}/repo-wt/tracked.txt" "${log}"
expect "words: file in another worktree refused" 2 "outside any git work tree"
cp "${words}" "${repo_a}/.git/words.txt"
ms scan "${repo_a}/.git/words.txt" "${log}"
expect "words: file inside the .git directory refused" 2 "outside any git work tree"
mkdir "${work}/fake-repo"
: >"${work}/fake-repo/.git"
cp "${words}" "${work}/fake-repo/words.txt"
ms scan "${work}/fake-repo/words.txt" "${log}"
expect "words: ancestor with a .git entry refused even when git cannot tell" 2 "outside any git work tree"
ms scan "${ROOT_DIR}/README.md" "${log}"
expect "words: file inside this repository refused" 2 "outside any git work tree"
ms redact "${words}" "${log}" "${repo_a}/out.txt"
expect "redact: output inside a git work tree refused" 2 "output must be outside any git work tree"
check "redact: nothing written inside the work tree" "$([ ! -e "${repo_a}/out.txt" ] && echo 0 || echo 1)"
ms redact "${words}" "${log}" "${work}/repo-wt/out.txt"
expect "redact: output inside another worktree refused" 2 "output must be outside any git work tree"
ms redact "${words}" "${log}" "${work}/fake-repo/out.txt"
expect "redact: output below a .git entry refused" 2 "output must be outside any git work tree"
ms scan "${words}" "${red}"
expect "words: file outside any work tree accepted" 0 "ok:"

# 入力の拒否
ms scan "${words}" "${work}/no-such-input.txt"
expect "input: missing" 2 "not found"
ms scan "${words}" "${work}"
expect "input: directory" 1 "not a regular file" "FAILED: 1 violation(s)"
mkfifo "${work}/fifo"
ms scan "${words}" "${work}/fifo"
expect "input: fifo" 1 "not a regular file"
ms redact "${words}" "${work}/bin.dat" "${work}/o3.txt"
expect "input: redact refuses binary" 1 "not text"
printf '\377\n' >"${work}/in-bad.txt"
ms redact "${words}" "${work}/in-bad.txt" "${work}/o4.txt"
expect "input: redact refuses invalid UTF-8" 1 "not text"
sparse "${work}/in-big.txt" $((64 * 1024 * 1024 + 1))
ms redact "${words}" "${work}/in-big.txt" "${work}/o5.txt"
expect "input: redact over size limit" 1 "too large"
ms scan "${words}" "${work}/in-big.txt"
expect "input: scan over size limit" 1 "too large"
check "input: refused inputs leave no output" "$([ ! -e "${work}/o3.txt" ] && [ ! -e "${work}/o4.txt" ] && [ ! -e "${work}/o5.txt" ] && echo 0 || echo 1)"

# ---- 印の英大文字 ----

# 機材の別名は英大文字を含む（印は英字の大小・数字・ハイフンだけで作る）。
printf 'example-host\t<Node-A2>\nexample-user\t<example-person>\n' >"${work}/w-upper.txt"
ms redact "${work}/w-upper.txt" "${log}" "${work}/out-upper.txt"
expect "marks: a mark with upper-case letters is accepted" 0 "ok: replaced 2 occurrence(s)" '!Node-A2'
check "marks: the upper-case mark is written as given" "$(grep -qF 'line1 <Node-A2> connected' "${work}/out-upper.txt" && echo 0 || echo 1)"
ms scan "${work}/w-upper.txt" "${work}/out-upper.txt"
expect "marks: scan passes on output with an upper-case mark" 0 "ok:"
for m in '<<a>>' '<a>>' '<a-B_c>' '<A B>' '<Ä>'; do
  printf 'example-host\t%s\n' "${m}" >"${work}/w-badmark2.txt"
  ms scan "${work}/w-badmark2.txt" "${log}"
  expect "marks: malformed mark '${m}' stays refused" 2 "malformed mark" '!example-host'
done
printf 'example-host\t<00000000-0000-4000-8000-0000000000ab>\n' >"${work}/w-uuidmark.txt"
ms scan "${work}/w-uuidmark.txt" "${log}"
expect "marks: a mark shaped like a UUID is refused" 2 "mark with the shape" '!example-host'

# ---- 形で拾う値（IPv4・IPv6・UUID）----

# 値は文書用の予約済みの範囲と作り物の UUID。リテラルを避けるため、DOT と COL と FW（全角の点）を
# 実行時に置き換える。表の「拾う」行は種類ごとの行番号が出力に出ること、「拾わない」行は止まらないことを固定する。
shapes="${work}/shapes.txt"
passfile="${work}/passes.txt"
exp="${work}/shapes-expected.txt"
python3 -I - "${shapes}" "${passfile}" "${exp}" <<'PY'
import sys

HIT = [
    ("ipv4", "peer 192DOT0DOT2DOT7 up"),
    ("ipv4", "peer 198DOT51DOT100DOT9COL8080 up"),
    ("ipv4", "see 203DOT0DOT113DOT5."),
    ("ipv4", "version 1DOT2DOT3DOT4"),
    ("ipv4", "build 1DOT2DOT3DOT4DOT5"),
    ("ipv4", "port by dot 192DOT0DOT2DOT7DOT8080"),
    ("ipv4", "glued x1DOT192DOT0DOT2DOT7"),
    ("ipv4", "zero padded 010DOT000DOT002DOT007"),
    ("ipv4", "over range 256DOT1DOT1DOT1"),
    ("ipv4", "long digits 1234DOT5DOT6DOT7"),
    ("ipv6", "addr 2001COLdb8COLCOL1"),
    ("ipv6", "addr 2001COLdb8COL0COL0COL0COL0COL0COL1"),
    ("ipv6", "lo COLCOL1"),
    ("ipv6", "[2001COLdb8COLCOL1]COL443"),
    ("ipv6", "link fe80COLCOL1%en0"),
    ("ipv6", "eui 00COL11COL22COL33COL44COL55COL66COL77"),
    ("ipv6", "id aCOLCOLb"),
    ("ipv6", "addrCOL2001COLdb8COLCOL1"),
    ("ipv6", "IPv6COL2001COLdb8COLCOL1"),
    ("ipv6", "peer 2001COLdb8COLCOL1COL refused"),
    ("ipv6", "peer COL 2001COLdb8COLCOL1COL"),
    ("ipv6", "lo COLCOLa"),
    ("ipv6", "lo COLCOLdead end"),
    ("ipv6", "lo xCOLCOLdead end"),
    ("ipv6", "lo 1COLCOL"),
    ("ipv6", "lo COLCOL1ab"),
    ("ipv6", "lo xCOLCOL1"),
    ("ipv6", "lo COLCOLffffCOLc000COL201"),
    ("ipv6", "lo fe80COLCOL1"),
    ("ipv6", "lo 2001COLdb8COLCOL1COL"),
    ("ipv6", "lo IPv6COL COLCOL1"),
    ("uuid", "gpu 00000000-0000-4000-8000-0000000000ab"),
    ("uuid", "GPU-AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE"),
    ("uuid", "hex 0x00000000-0000-4000-8000-0000000000ab"),
    ("uuid", "tail 00000000-0000-4000-8000-0000000000ab0"),
    ("uuid", "head 000000000-0000-4000-8000-0000000000ab"),
    ("uuid", "head x00000000-0000-4000-8000-0000000000ab"),
]
MISS = [
    "three parts 1DOT2DOT3 and two 12DOT34",
    "names aDOTbDOTcDOTd and 1DOTDOT2DOT3DOT4 and 1 DOT2DOT3DOT4",
    "fullwidth 192FWFW0FW2FW7 and 2001FWdb8FWFW1",
    "t 12COL34COL56 and 23COL59COL59",
    "mac 00COL11COL22COL33COL44COL55",
    "path stdCOLCOLfmtCOLCOLDisplay and FooCOLCOLBar",
    "colons COLCOLCOL and COLCOL and a COL b",
    "keyCOL value and a COL b",
    "sha 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "uuid without hyphens 0123456789abcdef0123456789abcdef",
    "short uuid 00000000-0000-4000-8000 and 0000000-0000-4000-8000-0000000000ab",
    "plain text only",
    "rust <T as Trait>::from and >::fmt and >::drop",
    "rust <alloc::vec::Vec<T> as core::ops::drop::Drop>::drop",
    "rust Foo::<T>::bar",
    "rust use std::{fmt, io};",
    "rust use alloc::{vec, string};",
]


def fx(t):
    return t.replace("DOT", ".").replace("COL", ":").replace("FW", "．")


lines = [t for _, t in HIT] + MISS
with open(sys.argv[1], "w", encoding="utf-8") as f:
    f.write(fx("\n".join(lines)) + "\n")
with open(sys.argv[2], "w", encoding="utf-8") as f:
    f.write(fx("\n".join(MISS)) + "\n")
out = []
for kind in ("ipv4", "ipv6", "uuid"):
    ln = [i + 1 for i, (k, _) in enumerate(HIT) if k == kind]
    out.append("input 1: %d %s-shaped value(s) on line(s) %s" % (len(ln), kind, ", ".join(map(str, ln[:20]))))
out.append("FAILED: %d residual occurrence(s)" % len(HIT))
open(sys.argv[3], "w").write("\n".join(out) + "\n")
PY
shapes2="${work}/shapes2.txt"
passfile2="${work}/passes2.txt"
exp2="${work}/shapes2-expected.txt"
python3 -I - "${shapes2}" "${passfile2}" "${exp2}" <<'PY'
import sys

HIT = [
    "label ends in hex: srcCOL2001COLdb8COL0COL0COL0COL0COL0COL1",
    "label ends in hex: deviceCOL2001COLdb8COL0COL0COL0COL0COL0COL1",
    "label with ::: srcCOL2001COLdb8COL1COL2COL3COL4COL5COLCOL1",
    "label with ::: srcCOL2001COLdb8COL1COL2COL3COL4COLCOL1",
    "nine groups aCOLbCOLcCOLdCOLeCOLfCOL1COL2COL3",
    "nine two-digit groups 00COL11COL22COL33COL44COL55COL66COL77COL88",
    "two compressions 1COLCOL2COLCOL3",
    "unconnected path cafeCOLCOLbeefCOLCOLdead",
    "peer=2001COLdb8COLCOL1COL refused",
    "peer=2001COLdb8COL0COL0COL0COL0COL0COL1COL refused",
    "peerCOL 2001COLdb8COLCOL1COL refused",
]
MISS = [
    "seven groups 1COL2COL3COL4COL5COL6COL7",
    "t 12COL34COL56 and mac 00COL11COL22COL33COL44COL55",
    "core::fmt::Debug and std::fmt::Display and alloc::collections::btree::map::Entry",
    "core::ops::deref::Deref and <T as core::fmt::Debug>::fmt and >::drop",
    "rust xfade::bad::eg(x)",
    "use std::{fmt, io}; Foo::<T>::bar",
    "src: value and device: ok",
]


def fx(t):
    return t.replace("COL", ":")


with open(sys.argv[1], "w") as f:
    f.write(fx("\n".join(HIT + MISS)) + "\n")
with open(sys.argv[2], "w") as f:
    f.write(fx("\n".join(MISS)) + "\n")
ln = list(range(1, len(HIT) + 1))
open(sys.argv[3], "w").write(
    "input 1: %d ipv6-shaped value(s) on line(s) %s\nFAILED: %d residual occurrence(s)\n"
    % (len(HIT), ", ".join(map(str, ln)), len(HIT))
)
PY
ms scan "${words}" "${shapes2}"
expect "shapes: hex-ending labels, nine groups and separator colons are stopped" 1 "$(sed -n 1p "${exp2}")" "$(sed -n 2p "${exp2}")" '!ipv4' '!uuid' '!2001'
ms scan "${words}" "${passfile2}"
expect "shapes: Rust paths, short groupings and labels pass" 0 "ok: no listed word"
ms scan "${words}" "${shapes}"
expect "shapes: each kind reports its own lines" 1 "$(sed -n 1p "${exp}")" "$(sed -n 2p "${exp}")" "$(sed -n 3p "${exp}")" "$(sed -n 4p "${exp}")" '!word' '!192' '!2001' '!fe80' '!0000'
ms scan "${words}" "${shapes}" "${log}"
expect "shapes: file index of the shaped file" 1 "input 2: 4 residual occurrence(s) on line(s) 1, 2, 3" '!input 2: 4 ipv4' "input 1: 10 ipv4-shaped"
ms scan "${words}" "${passfile}"
expect "shapes: look-alikes and unsupported spellings pass" 0 "ok: no listed word or IP address/UUID-shaped value remains in 1 file(s)"

# 形の検出は語の一覧の検索と併せて数える。
python3 -I - "${work}/mixed.txt" <<'PY'
import sys

open(sys.argv[1], "w").write("example-host at 192DOT0DOT2DOT7\n".replace("DOT", "."))
PY
ms scan "${words}" "${work}/mixed.txt"
expect "shapes: words and shapes are both reported" 1 "input 1: 1 residual occurrence(s) on line(s) 1" "input 1: 1 ipv4-shaped value(s) on line(s) 1" "FAILED: 2 residual occurrence(s)" '!example-host' '!192'

# redact は語の置き換えのあと、scan と同じ判定で拾った形を決まった印（IPv4・IPv6 は <ip>、UUID は <uuid>）に置き換える。
ms redact "${words}" "${work}/mixed.txt" "${work}/mixed-out.txt"
expect "redact shapes: words and a shape on one line" 0 "ok: replaced 1 occurrence(s)" "replaced 1 ipv4-shaped value(s) on line(s) 1" '!192' '!<ip>' '!<example'
check "redact shapes: the word and the shape are replaced" "$([ "$(cat "${work}/mixed-out.txt")" = "<example-machine> at <ip>" ] && echo 0 || echo 1)"
ms scan "${words}" "${work}/mixed-out.txt"
expect "redact shapes: scan passes on the output" 0 "ok:"

# 各形が決まった印に置き換わる（期待の出力の完全一致）。値は実行時に組み立てる。
python3 -I - "${work}/rs-in.txt" "${work}/rs-want.txt" <<'PY'
import sys

CASES = [
    ("peer 192DOT0DOT2DOT7 up", "peer <ip> up"),
    ("peer 198DOT51DOT100DOT9COL8080 up", "peer <ip>:8080 up"),
    ("version 1DOT2DOT3DOT4 build 1DOT2DOT3DOT4DOT5", "version <ip> build <ip>"),
    ("port by dot 192DOT0DOT2DOT7DOT8080", "port by dot <ip>"),
    ("zero padded 010DOT000DOT002DOT007", "zero padded <ip>"),
    ("addr 2001COLdb8COLCOL1", "addr <ip>"),
    ("[2001COLdb8COLCOL1]COL443", "[<ip>]:443"),
    ("link fe80COLCOL1%en0", "link <ip>"),
    ("lo COLCOL1", "lo <ip>"),
    ("addrCOL2001COLdb8COLCOL1", "addr:<ip>"),
    ("peer 2001COLdb8COLCOL1COL refused", "peer <ip>: refused"),
    ("eui 00COL11COL22COL33COL44COL55COL66COL77", "eui <ip>"),
    ("gpu 00000000-0000-4000-8000-0000000000ab", "gpu <uuid>"),
    ("GPU-AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE", "GPU-<uuid>"),
    ("hex 0x00000000-0000-4000-8000-0000000000ab", "hex 0x<uuid>"),
    ("tail 00000000-0000-4000-8000-0000000000ab0", "tail <uuid>"),
    ("a 192DOT0DOT2DOT7 b 2001COLdb8COLCOL1 c 00000000-0000-4000-8000-0000000000ab", "a <ip> b <ip> c <uuid>"),
    ("192DOT0DOT2DOT7 192DOT0DOT2DOT8 192DOT0DOT2DOT9", "<ip> <ip> <ip>"),
    ("example-host at 192DOT0DOT2DOT7 and 00000000-0000-4000-8000-0000000000ab", "<example-machine> at <ip> and <uuid>"),
    ("mapped COLCOLffffCOL192DOT0DOT2DOT7 end", "mapped <ip> end"),
    ("over range 256DOT1DOT1DOT1", "over range <ip>"),
    ("label ends in hex IPv6COL2001COLdb8COLCOL1", "label ends in hex IPv<ip>"),
    ("leading zero 0192DOT0DOT2DOT7 end", "leading zero <ip> end"),
    ("glued x1DOT192DOT0DOT2DOT7 end", "glued x<ip> end"),
    ("five parts 1DOT2DOT3DOT4DOT5DOT6 end", "five parts <ip> end"),
    ("sentence ends 203DOT0DOT113DOT5.", "sentence ends <ip>."),
    ("between words word192DOT0DOT2DOT7word", "between words word<ip>word"),
    ("colon port stays 198DOT51DOT100DOT9COL8080", "colon port stays <ip>:8080"),
    ("time 12COL34COL56 at 192DOT0DOT2DOT7 ok", "time 12COL34COL56 at <ip> ok"),
    ("path stdCOLCOLfmt then 192DOT0DOT2DOT7", "path stdCOLCOLfmt then <ip>"),
    ("head 000000000-0000-4000-8000-0000000000ab end", "head <uuid> end"),
    ("tail 00000000-0000-4000-8000-0000000000abcdef end", "tail <uuid> end"),
    ("joined 00000000-0000-4000-8000-0000000000ab-11111111-2222-4333-8444-555555555555 end", "joined <uuid> end"),
    ("label GPU-00000000-0000-4000-8000-0000000000ab-", "label GPU-<uuid>-"),
    ("zone fe80COLCOL1%25en0 up", "zone <ip> up"),
    ("zone fe80COLCOL1%eth0.5-a up", "zone <ip> up"),
    ("zone fe80COLCOL1%en0.", "zone <ip>."),
    ("no zone name fe80COLCOL1% up", "no zone name <ip>% up"),
    ("label ends in hex srcCOL2001COLdb8COL0COL0COL0COL0COL0COL1", "label ends in hex sr<ip>"),
]


def fx(t):
    return t.replace("DOT", ".").replace("COL", ":")


open(sys.argv[1], "w").write("\n".join(fx(i) for i, _ in CASES) + "\n")
open(sys.argv[2], "w").write("\n".join(fx(o) for _, o in CASES) + "\n")
PY
ms redact "${words}" "${work}/rs-in.txt" "${work}/rs-out.txt"
expect "redact shapes: each form becomes its mark" 0 "ok: replaced 1 occurrence(s)" "ipv4-shaped value(s)" "ipv6-shaped value(s)" "uuid-shaped value(s)" '!192' '!2001' '!fe80' '!0000' '!AAAA' '!<ip>' '!<uuid>'
check "redact shapes: output matches the expected text exactly" "$(cmp -s "${work}/rs-want.txt" "${work}/rs-out.txt" && echo 0 || echo 1)"
ms scan "${words}" "${work}/rs-out.txt"
expect "redact shapes: scan passes on the output of every form" 0 "ok:"

# 語の一覧の側で予約の印を使える。語が予約の印の中に含まれる一覧は拒否する。
printf 'example-host\t<ip>\n' >"${work}/w-resv.txt"
ms redact "${work}/w-resv.txt" "${log}" "${work}/out-resv.txt"
expect "redact shapes: a list may use the reserved mark" 0 "ok: replaced 1 occurrence(s)"
check "redact shapes: the reserved mark from the list is written" "$(grep -qF 'line1 <ip> connected' "${work}/out-resv.txt" && echo 0 || echo 1)"
printf 'example-host\t<example-machine>\nuuid\t<example-word>\n' >"${work}/w-resv2.txt"
ms redact "${work}/w-resv2.txt" "${log}" "${work}/out-resv2.txt"
expect "redact shapes: a word inside the reserved uuid mark is refused" 2 "occurs in a replacement mark" '!example-host'
printf 'ip\t<example-word>\n' >"${work}/w-resv3.txt"
ms scan "${work}/w-resv3.txt" "${log}"
expect "redact shapes: a word inside the reserved ip mark is refused by scan" 2 "occurs in a replacement mark"
# 一覧に書けない語（予約の印や一覧の印の中に現れる語）は、置き換えも検索もされない。
for w in i p u d ip id ui uid uu uuid; do
  printf '%s\t<example-word>\n' "${w}" >"${work}/w-resv4.txt"
  ms redact "${work}/w-resv4.txt" "${log}" "${work}/out-resv4.txt"
  expect "redact shapes: the word '${w}' cannot be listed (redact)" 2 "occurs in a replacement mark"
  ms scan "${work}/w-resv4.txt" "${log}"
  expect "redact shapes: the word '${w}' cannot be listed (scan)" 2 "occurs in a replacement mark"
done
check "redact shapes: no output for the refused list" "$([ ! -e "${work}/out-resv2.txt" ] && echo 0 || echo 1)"

# 語の置き換えが先。形が語の一部と重なっても、残りの形だけが置き換わる。
printf '192DOT0DOT2\t<example-net>\ndb8\t<example-db>\n' | sed -e 's/DOT/./g' >"${work}/w-overlap2.txt"
python3 -I - "${work}/in-overlap2.txt" <<'PY'
import sys

open(sys.argv[1], "w").write("192DOT0DOT2DOT7 and 2001COLdb8COLCOL1\n".replace("DOT", ".").replace("COL", ":"))
PY
ms redact "${work}/w-overlap2.txt" "${work}/in-overlap2.txt" "${work}/out-overlap2.txt"
expect "redact shapes: words are replaced first, then what is left of a shape" 0 "ok: replaced 2 occurrence(s)" "replaced 1 ipv6-shaped value(s) on line(s) 1" '!192' '!2001'
check "redact shapes: overlap with a word leaves the rest as text" "$([ "$(cat "${work}/out-overlap2.txt")" = "<example-net>.7 and 2001:<example-db><ip>" ] && echo 0 || echo 1)"
ms scan "${work}/w-overlap2.txt" "${work}/out-overlap2.txt"
expect "redact shapes: scan passes after the overlap case" 0 "ok:"

# 前の確かめで固定した「拾う形」は、redact のあと scan を通る。種類ごとの件数と行番号は scan と同じ。
ms redact "${words}" "${shapes}" "${work}/shapes-out.txt"
expect "redact shapes: every hit form is replaced and counted per kind" 0 "$(sed -n 1p "${exp}" | sed 's/^input 1: /replaced /')" "$(sed -n 2p "${exp}" | sed 's/^input 1: /replaced /')" "$(sed -n 3p "${exp}" | sed 's/^input 1: /replaced /')" '!192' '!2001' '!fe80' '!0000' '!<ip>' '!<uuid>'
ms scan "${words}" "${work}/shapes-out.txt"
expect "redact shapes: scan passes on the output of the hit forms" 0 "ok:"
ms redact "${words}" "${shapes2}" "${work}/shapes2-out.txt"
expect "redact shapes: hex-ending labels and nine groups are replaced" 0 "replaced 11 ipv6-shaped value(s) on line(s) 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11" '!ipv4' '!uuid' '!2001'
ms scan "${words}" "${work}/shapes2-out.txt"
expect "redact shapes: scan passes on the output of the label forms" 0 "ok:"

# 拾わない形は置き換わらない（出力は入力と同じ）。
for f in passfile passfile2; do
  src="${work}/passes.txt"
  [ "${f}" = passfile ] || src="${work}/passes2.txt"
  ms redact "${words}" "${src}" "${work}/${f}-out.txt"
  expect "redact shapes: look-alikes are not replaced (${f})" 0 "ok: replaced 0 occurrence(s)" '!-shaped'
  check "redact shapes: look-alike text is unchanged (${f})" "$(cmp -s "${src}" "${work}/${f}-out.txt" && echo 0 || echo 1)"
done

# 置き換えの結果で別の形が現れたら（前後の文字が印に変わって判定が変わる）、書かずに 1 で終わる。
python3 -I - "${work}/in-reveal.txt" <<'PY'
import sys

open(sys.argv[1], "w").write("1DOT7DOT2DOT2deadCOLCOL\n".replace("DOT", ".").replace("COL", ":"))
PY
ms redact "${words}" "${work}/in-reveal.txt" "${work}/out-reveal.txt"
expect "redact shapes: a shape revealed by the replacement is refused" 1 "1 ipv6-shaped value(s) would remain on line(s) 1" "a shaped value would remain after replacement (1 occurrence(s))" "FAILED: 1 violation(s)" '!dead' '!<ip>'
check "redact shapes: nothing is written for the refused case" "$([ ! -e "${work}/out-reveal.txt" ] && echo 0 || echo 1)"
# 置き換えの後に別の形が現れて書けないときは、その並びを語の一覧に印つきで足してやり直すと通る。
python3 -I - "${work}/w-reveal.txt" <<'PY'
import sys

open(sys.argv[1], "w").write("example-host\t<example-machine>\n1DOT7DOT2DOT2deadCOLCOL\t<example-sequence>\n".replace("DOT", ".").replace("COL", ":"))
PY
ms redact "${work}/w-reveal.txt" "${work}/in-reveal.txt" "${work}/out-reveal.txt"
expect "redact shapes: adding the revealed sequence to the list lets the rerun pass" 0 "ok: replaced 1 occurrence(s)" '!would remain' '!dead'
check "redact shapes: the added sequence became its mark" "$([ "$(cat "${work}/out-reveal.txt")" = "<example-sequence>" ] && echo 0 || echo 1)"
ms scan "${work}/w-reveal.txt" "${work}/out-reveal.txt"
expect "redact shapes: scan passes after the rerun with the sequence in the list" 0 "ok:"
ms redact "${words}" "${work}/mixed.txt" "${work}/mixed-out.txt"
expect "redact shapes: existing output is still not overwritten" 2 "output already exists"

# 多数の行・大きな入力でも結果が正しい（行番号は上限まで。数え方は線形）。
python3 -I - "${work}/ipmany.txt" "${work}/big.txt" "${work}/big-expected.txt" <<'PY'
import sys

open(sys.argv[1], "w").write("x 198DOT51DOT100DOT1 y\n".replace("DOT", ".") * 5000)
# 詰め物の各行は、形の検出が拾わない見かけだけの値（時刻・6 組の MAC・3 つ組の版・キーと値）で、
# `::` を含まない。形の値は最後の 1 行の IPv4 だけで、行番号は詰め物の行数 + 1。
chunk = ("ts 12COL34COL56 mac 00COL11COL22COL33COL44COL55 v 1DOT2DOT3 key: value " + "ab" * 20 + "\n").replace("DOT", ".").replace("COL", ":")
n = (60 * 1024 * 1024) // len(chunk)
with open(sys.argv[2], "w") as f:
    f.write(chunk * n)
    f.write("last 198DOT51DOT100DOT7\n".replace("DOT", "."))
open(sys.argv[3], "w").write("input 1: 1 ipv4-shaped value(s) on line(s) %d\n" % (n + 1))
PY
ms scan "${words}" "${work}/ipmany.txt"
expect "shapes: many shaped lines" 1 "input 1: 5000 ipv4-shaped value(s) on line(s) 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20" "FAILED: 5000 residual occurrence(s)" '!, 21'
ms scan "${words}" "${work}/big.txt"
expect "shapes: 60 MiB input finds exactly the one shaped value on its line" 1 "$(cat "${work}/big-expected.txt")" "FAILED: 1 residual occurrence(s)" '!ipv6' '!uuid'
ms redact "${words}" "${work}/big.txt" "${work}/big-out.txt"
expect "redact shapes: 60 MiB input replaces exactly the one shaped value on its line" 0 "$(sed 's/^input 1: /replaced /' "${work}/big-expected.txt")" '!ipv6' '!uuid' '!198'
tail_rc=0
python3 -I - "${work}/big.txt" "${work}/big-out.txt" <<'PY' || tail_rc=$?
import sys

a = open(sys.argv[1], "rb").read()
b = open(sys.argv[2], "rb").read()
tail_a = "last 198DOT51DOT100DOT7\n".replace("DOT", ".").encode()
tail_b = b"last <ip>\n"
ok = a.endswith(tail_a) and b.endswith(tail_b) and a[: -len(tail_a)] == b[: -len(tail_b)]
sys.exit(0 if ok else 1)
PY
check "redact shapes: 60 MiB output differs from the input only at the shaped value" "${tail_rc}"

# 形で拾える値を語の一覧に載せても、語の置き換えが先に働いて同じ印の流れで通る。
python3 -I - "${work}/flow.txt" "${work}/flow-words.txt" <<'PY'
import sys

v = "192DOT0DOT2DOT7".replace("DOT", ".")
open(sys.argv[1], "w").write("example-host at %s\n" % v)
open(sys.argv[2], "w").write("example-host\t<example-machine>\n%s\t<example-address>\n" % v)
PY
ms scan "${work}/flow-words.txt" "${work}/flow.txt"
expect "flow: scan stops while the value is not in the list" 1 "FAILED:"
ms redact "${work}/flow-words.txt" "${work}/flow.txt" "${work}/flow-out.txt"
expect "flow: redact with the value added replaces it" 0 "ok: replaced 2 occurrence(s)" '!-shaped' '!192'
check "flow: the value became the mark" "$([ "$(cat "${work}/flow-out.txt")" = "<example-machine> at <example-address>" ] && echo 0 || echo 1)"
ms scan "${work}/flow-words.txt" "${work}/flow-out.txt"
expect "flow: scan passes after the rerun" 0 "ok:"

# 形で拾えない値（全角の点で区切った形など）は置き換わらず、scan も通る。語の一覧に印つきで足して
# redact をやり直すと置き換わり、一覧を付けた scan が検出する。
python3 -I - "${work}/flow2.txt" "${work}/flow2-words.txt" <<'PY'
import sys

v = "192FW0FW2FW7".replace("FW", "．")
open(sys.argv[1], "w").write("example-host at %s\n" % v)
open(sys.argv[2], "w").write("example-host\t<example-machine>\n%s\t<example-address>\n" % v)
PY
ms redact "${words}" "${work}/flow2.txt" "${work}/flow2-out0.txt"
expect "flow: a value the shapes cannot catch is not replaced" 0 "ok: replaced 1 occurrence(s)" '!-shaped'
ms scan "${words}" "${work}/flow2-out0.txt"
expect "flow: scan also passes while that value is left in the output" 0 "ok:"
ms scan "${work}/flow2-words.txt" "${work}/flow2-out0.txt"
expect "flow: scan with the value in the list finds the leftover" 1 "input 1: 1 residual occurrence(s) on line(s) 1" '!192'
ms redact "${work}/flow2-words.txt" "${work}/flow2.txt" "${work}/flow2-out.txt"
expect "flow: redact with the value added replaces it" 0 "ok: replaced 2 occurrence(s)" '!-shaped' '!192'
check "flow: the uncatchable value became its mark" "$([ "$(cat "${work}/flow2-out.txt")" = "<example-machine> at <example-address>" ] && echo 0 || echo 1)"
ms scan "${work}/flow2-words.txt" "${work}/flow2-out.txt"
expect "flow: scan passes after the rerun with the value in the list" 0 "ok:"

# 長い 1 行（16 MiB）とコロン・ドットだらけの入力で、結果が正しい（後戻りで止まらない）。
python3 -I - "${work}" <<'PY'
import os
import sys

d = sys.argv[1]
n = 16 * 1024 * 1024
open(os.path.join(d, "long-colon-a.txt"), "w").write("a:" * (n // 2) + "\n")
open(os.path.join(d, "long-colons.txt"), "w").write(":" * n + "\n")
open(os.path.join(d, "long-hex.txt"), "w").write("a" * n + "\n")
open(os.path.join(d, "long-dots.txt"), "w").write("1." * (n // 2) + "\n")
open(os.path.join(d, "long-dotnum.txt"), "w").write("9" * n + "." * 3 + "\n")
open(os.path.join(d, "long-dash.txt"), "w").write("0000000-" * (n // 8) + "\n")
PY
for f in long-colons long-hex long-dotnum long-dash; do
  ms scan "${words}" "${work}/${f}.txt"
  expect "perf: 16 MiB line ${f} is not shaped" 0 "ok:"
done
ms scan "${words}" "${work}/long-colon-a.txt"
expect "perf: 16 MiB line of hex groups is stopped once, as one value" 1 "input 1: 1 ipv6-shaped value(s) on line(s) 1" "FAILED: 1 residual occurrence(s)"
ms scan "${words}" "${work}/long-dots.txt"
expect "perf: 16 MiB line of dotted numbers is stopped once per line" 1 "ipv4-shaped value(s) on line(s) 1" '!, 2'

# redact も同じ入力で結果が正しく、後戻りで止まらない。拾わない形の長い行は入力と同じまま出る。
for f in long-colons long-hex long-dotnum long-dash; do
  ms redact "${words}" "${work}/${f}.txt" "${work}/${f}-out.txt"
  expect "perf: redact of 16 MiB line ${f} replaces nothing" 0 "ok: replaced 0 occurrence(s)" '!-shaped'
  check "perf: redact of 16 MiB line ${f} leaves it unchanged" "$(cmp -s "${work}/${f}.txt" "${work}/${f}-out.txt" && echo 0 || echo 1)"
  rm -f "${work}/${f}-out.txt"
done
ms redact "${words}" "${work}/long-colon-a.txt" "${work}/long-colon-a-out.txt"
expect "perf: redact of a 16 MiB line of hex groups replaces it once" 0 "replaced 1 ipv6-shaped value(s) on line(s) 1" '!ipv4' '!uuid'
check "perf: the 16 MiB hex groups became one mark" "$([ "$(cat "${work}/long-colon-a-out.txt")" = "<ip>:" ] && echo 0 || echo 1)"
ms redact "${words}" "${work}/long-dots.txt" "${work}/long-dots-out.txt"
expect "perf: redact of a 16 MiB line of dotted numbers replaces the whole run once" 0 "replaced 1 ipv4-shaped value(s) on line(s) 1" '!, 2'
dots_rc=0
python3 -I - "${work}/long-dots-out.txt" <<'PY' || dots_rc=$?
import sys

n = 16 * 1024 * 1024
sys.exit(0 if open(sys.argv[1]).read() == "<ip>.\n" else 1)
PY
check "perf: the 16 MiB dotted numbers became one mark and the sentence dot" "${dots_rc}"
ms scan "${words}" "${work}/long-dots-out.txt"
expect "perf: scan passes on the redacted dotted numbers" 0 "ok:"
rm -f "${work}/long-dots-out.txt" "${work}/big-out.txt"

# 誤用
ms redact "${words}" "${log}"
expect "misuse: redact with 2 arguments" 2 "usage:"
ms redact "${words}" "${log}" "${work}/o6.txt" extra
expect "misuse: redact with 4 arguments" 2 "usage:"
ms scan "${words}"
expect "misuse: scan without files" 2 "usage:"
ms
expect "misuse: no subcommand" 2 "usage:"
ms no-such-subcommand
expect "misuse: unknown subcommand" 2 "usage:"

# ---- 検証レイヤーと門のセルの指定 ----

rm -f "${FAKE_REC}"
ms run --combination metal-mac-mini --validation-layer --gate-cell g6-sq512-f32 --developer-dir "${devdir}" -- cargo test
expect "run: validation layer and gate cell given" 0
check "run: validation layer variables reach child" "$(grep -qx 'DBG=1' "${FAKE_REC}" && grep -qx 'SHV=1' "${FAKE_REC}" && echo 0 || echo 1)"
check "run: gate cell reaches child" "$(grep -qx 'GATE=g6-sq512-f32' "${FAKE_REC}" && echo 0 || echo 1)"

rm -f "${FAKE_REC}"
FANDHE_SILICON_GEMM_GATE_CELL=caller-cell MTL_DEBUG_LAYER=1 MTL_SHADER_VALIDATION=1 ms run --combination metal-mac-mini --developer-dir "${devdir}" -- cargo test
expect "run: caller's validation and cell not passed on" 0
check "run: validation layer stays unset without the option" "$(grep -qx 'DBG=UNSET' "${FAKE_REC}" && grep -qx 'SHV=UNSET' "${FAKE_REC}" && echo 0 || echo 1)"
check "run: gate cell stays unset without the option" "$(grep -qx 'GATE=UNSET' "${FAKE_REC}" && echo 0 || echo 1)"

for g in '' 'A' 'a b' 'a;b' 'a$(b)' 'g1_sq512'; do
  rm -f "${FAKE_REC}"
  ms run --combination metal-mac-mini --gate-cell "${g}" --developer-dir "${devdir}" -- cargo test
  expect "run: bad gate cell '${g}'" 2 "error:"
  check "run: child not started with bad gate cell '${g}'" "$([ ! -e "${FAKE_REC}" ] && echo 0 || echo 1)"
done
ms run --combination metal-mac-mini --gate-cell "$(python3 -I -c "print('a' * 65)")" --developer-dir "${devdir}" -- cargo test
expect "run: gate cell over 64 bytes" 2 "too long"

# ---- pinned-build ----

# abs_under_and_gone <パス> <親>: 絶対パスでなければ 1。
abs_under_and_gone() {
  case "$1" in
    /*) under_and_gone "$1" "$2" ;;
    *) echo 1 ;;
  esac
}

# under_and_gone <パス> <親>: パスが親の下にあり、いま存在しなければ 0（`$(...)` の外に置く。bash 3.2 は
# `$(...)` の中の case のパターンの `)` を読み違える）。
under_and_gone() {
  case "$1" in
    "$2"/*)
      if [ -e "$1" ]; then echo 1; else echo 0; fi
      ;;
    *) echo 1 ;;
  esac
}


# 一時のリポジトリ（本体と lib.sh の写し・空の measure/Cargo.toml）で流す。本物のリポジトリは触らない。
pb="${work}/pb"
pbrepo="${pb}/repo"
pbbin="${work}/pbbin"
mkdir -p "${pbrepo}/scripts" "${pbrepo}/measure" "${pbbin}"
cp "${MS}" "${DIR}/lib.sh" "${pbrepo}/scripts/"
: >"${pbrepo}/measure/Cargo.toml"
echo v1 >"${pbrepo}/marker.txt"
git -C "${pbrepo}" init -q
git -C "${pbrepo}" add -A
git -C "${pbrepo}" -c user.name=example -c user.email=example@example.invalid commit -q -m init
MSP="${pbrepo}/scripts/metal-session.sh"
PB_REC="${work}/pb-cargo.txt"
PB_RC="${work}/pb-rc"
# 偽の cargo: 引数・作業ディレクトリ・環境（名前と値の全部）と、CARGO_HOME が空のディレクトリかを控える。
# `env -i` で環境が絞られるので、控えの置き場と終了コードの置き場は、この場で埋め込む。
cat >"${pbbin}/cargo.tmpl" <<'TMPL'
#!/bin/sh
{
  echo "CWD=$(pwd)"
  echo "MARKER=$(cat marker.txt 2>/dev/null || echo MISSING)"
  for a in "$@"; do echo "ARG=$a"; done
  env | sort | sed "s/^/ENV:/"
  if [ -d "$CARGO_HOME" ] && [ -z "$(ls -A "$CARGO_HOME")" ]; then echo "HOME_EMPTY=yes"; else echo "HOME_EMPTY=no"; fi
} >"__REC__"
if [ -e "__HOLD__" ]; then
  echo $$ >"__PID__"
  exec sleep 30
fi
exit "$(cat "__RC__" 2>/dev/null || echo 0)"
TMPL
PB_HOLD="${work}/pb-hold"
PB_PID="${work}/pb-pid"
sed -e "s|__REC__|${PB_REC}|" -e "s|__RC__|${PB_RC}|" -e "s|__HOLD__|${PB_HOLD}|" -e "s|__PID__|${PB_PID}|" "${pbbin}/cargo.tmpl" >"${pbbin}/cargo"
rm -f "${pbbin}/cargo.tmpl"
chmod +x "${pbbin}/cargo"

# msp <引数...>: 一時のリポジトリの本体を、偽の cargo を先頭にした PATH で流す。
msp() {
  rc=0
  PATH="${pbbin}:${PATH}" "${BASH}" "${MSP}" "$@" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
}

pbt="${work}/pb-target"
rm -f "${PB_REC}"
RUSTFLAGS='-C opt-level=1' CARGO_ENCODED_RUSTFLAGS='x' CARGO_BUILD_RUSTFLAGS='y' CARGO_PROFILE_RELEASE_LTO=true \
  CARGO_TARGET_DIR="${work}/other-target" CARGO_INCREMENTAL=1 RUSTC_WRAPPER=example-wrapper \
  msp pinned-build --target-dir "${pbt}"
expect "pinned-build: exits 0 when the checks pass" 0
check "pinned-build: cargo gets the fixed command" "$(grep -qx 'ARG=build' "${PB_REC}" && grep -qx 'ARG=--locked' "${PB_REC}" && grep -qx 'ARG=--release' "${PB_REC}" && grep -qx 'ARG=--manifest-path' "${PB_REC}" && grep -qx 'ARG=measure/Cargo.toml' "${PB_REC}" && grep -qx 'ARG=-p' "${PB_REC}" && grep -qx 'ARG=measure-clock-resolution' "${PB_REC}" && grep -qx 'ARG=--bins' "${PB_REC}" && grep -qx "ARG=${pbt}" "${PB_REC}" && echo 0 || echo 1)"
check "pinned-build: no --config is passed" "$(grep -q 'ARG=--config' "${PB_REC}" && echo 1 || echo 0)"
first_cwd="$(sed -n 's/^CWD=//p' "${PB_REC}")"
first_home="$(sed -n 's/^ENV:CARGO_HOME=//p' "${PB_REC}")"
check "pinned-build: cargo runs in the extracted tree next to CARGO_HOME, not in the original" "$([ "${first_cwd}" = "$(dirname "${first_home}")/src" ] && [ "${first_cwd}" != "$(cd "${pbrepo}" && pwd -P)" ] && echo 0 || echo 1)"
check "pinned-build: the extracted tree holds the committed files" "$(grep -qx 'MARKER=v1' "${PB_REC}" && echo 0 || echo 1)"
check "pinned-build: the pin is the 40-digit HEAD commit" "$(grep -qx "ENV:CLOCK_RESOLUTION_PINNED_BUILD=$(git -C "${pbrepo}" rev-parse HEAD)" "${PB_REC}" && git -C "${pbrepo}" rev-parse HEAD | grep -Eqx '[0-9a-f]{40}' && echo 0 || echo 1)"
check "pinned-build: CARGO_HOME is an empty directory" "$(grep -qx 'HOME_EMPTY=yes' "${PB_REC}" && grep -q '^ENV:CARGO_HOME=' "${PB_REC}" && echo 0 || echo 1)"
check "pinned-build: the caller's cargo and rustc variables are not passed" "$(grep -E '^ENV:(RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_BUILD_RUSTFLAGS|CARGO_PROFILE_RELEASE_LTO|CARGO_TARGET_DIR|CARGO_INCREMENTAL|RUSTC_WRAPPER)=' "${PB_REC}" >/dev/null && echo 1 || echo 0)"
check "pinned-build: only the narrowed variables reach cargo" "$(grep '^ENV:' "${PB_REC}" | sed 's/=.*//' | grep -vE '^ENV:(PATH|HOME|CARGO_HOME|CLOCK_RESOLUTION_PINNED_BUILD|RUSTUP_HOME|PWD|SHLVL|_|OLDPWD)$' >/dev/null && echo 1 || echo 0)"
cargo_home_used="$(sed -n 's/^ENV:CARGO_HOME=//p' "${PB_REC}")"
check "pinned-build: the temporary CARGO_HOME is removed afterwards" "$([ -n "${cargo_home_used}" ] && [ ! -e "${cargo_home_used}" ] && echo 0 || echo 1)"

# RUSTUP_HOME は設定されているときだけ渡す。
rm -f "${PB_REC}"
RUSTUP_HOME="${work}/example-rustup" msp pinned-build --target-dir "${pbt}"
expect "pinned-build: exits 0 with RUSTUP_HOME set" 0
check "pinned-build: RUSTUP_HOME is passed when set" "$(grep -qx "ENV:RUSTUP_HOME=${work}/example-rustup" "${PB_REC}" && echo 0 || echo 1)"
rm -f "${PB_REC}"
env -u RUSTUP_HOME PATH="${pbbin}:${PATH}" "${BASH}" "${MSP}" pinned-build --target-dir "${pbt}" >"${OUT_F}" 2>"${ERR_F}" </dev/null && rc=0 || rc=$?
expect "pinned-build: exits 0 without RUSTUP_HOME" 0
check "pinned-build: RUSTUP_HOME is not invented" "$(grep -q '^ENV:RUSTUP_HOME=' "${PB_REC}" && echo 1 || echo 0)"

# cargo の終了コードをそのまま返す。
rm -f "${PB_REC}"
echo 7 >"${PB_RC}"
msp pinned-build --target-dir "${pbt}"
rm -f "${PB_RC}"
expect "pinned-build: returns the cargo exit code" 7

# 空のディレクトリは使える。
mkdir -p "${work}/pb-empty-target"
rm -f "${PB_REC}"
msp pinned-build --target-dir "${work}/pb-empty-target"
expect "pinned-build: an empty target directory is accepted" 0

# 出力先の条件・引数の誤用。何もビルドしない。
mkdir -p "${work}/pb-full-target"
: >"${work}/pb-full-target/file"
: >"${work}/pb-file-target"
for bad in "${work}/pb-full-target" "${work}/pb-file-target" ''; do
  rm -f "${PB_REC}"
  msp pinned-build --target-dir "${bad}"
  expect "pinned-build: refuses target '${bad##*/}'" 2 "error:"
  check "pinned-build: nothing is built for target '${bad##*/}'" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
done
for bad_args in "" "--target-dir" "--other x" "--target-dir x y" "x"; do
  rm -f "${PB_REC}"
  # shellcheck disable=SC2086 # 合成の固定の語を分割して渡す
  msp pinned-build ${bad_args}
  expect "pinned-build: usage error for '${bad_args}'" 2 "usage:"
  check "pinned-build: nothing is built for usage error '${bad_args}'" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
done

# 作業ツリーが clean でないとき（未追跡のファイル・変更）。
: >"${pbrepo}/untracked.txt"
rm -f "${PB_REC}"
msp pinned-build --target-dir "${pbt}"
expect "pinned-build: an untracked file is refused" 2 "work tree is not clean"
check "pinned-build: nothing is built with an untracked file" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
rm -f "${pbrepo}/untracked.txt"
echo changed >"${pbrepo}/measure/Cargo.toml"
msp pinned-build --target-dir "${pbt}"
expect "pinned-build: a modified file is refused" 2 "work tree is not clean"
: >"${pbrepo}/measure/Cargo.toml"
msp pinned-build --target-dir "${pbt}"
expect "pinned-build: a clean tree is accepted again" 0

# 取り出した木のルートの設定ファイル（追跡されていれば取り出される）。
for cfg in ".cargo/config" ".cargo/config.toml"; do
  mkdir -p "${pbrepo}/.cargo"
  : >"${pbrepo}/${cfg}"
  rm -f "${PB_REC}"
  git -C "${pbrepo}" add -f -A
  git -C "${pbrepo}" -c user.name=example -c user.email=example@example.invalid commit -q -m cfg
  msp pinned-build --target-dir "${pbt}"
  expect "pinned-build: a tracked ${cfg} is extracted and refused" 2 "cargo config file"
  check "pinned-build: nothing is built with a tracked ${cfg}" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
  git -C "${pbrepo}" rm -q -f "${cfg}"
  git -C "${pbrepo}" -c user.name=example -c user.email=example@example.invalid commit -q -m uncfg
done
# 取り出した側の祖先（TMPDIR の物理パスの祖先）の設定ファイル。
mkdir -p "${work}/pb-anc/base/tmp"
for cfg in "${work}/pb-anc/base/.cargo/config.toml" "${work}/pb-anc/.cargo/config"; do
  mkdir -p "$(dirname "${cfg}")"
  : >"${cfg}"
  rm -f "${PB_REC}"
  TMPDIR="${work}/pb-anc/base/tmp" msp pinned-build --target-dir "${pbt}"
  expect "pinned-build: a cargo config at ${cfg#"${work}"/} (ancestor of the build directory) is refused" 2 "cargo config file"
  check "pinned-build: nothing is built with a cargo config at ${cfg#"${work}"/}" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
  rm -f "${cfg}"
done
TMPDIR="${work}/pb-anc/base/tmp" msp pinned-build --target-dir "${pbt}"
expect "pinned-build: accepted again once the config files are gone" 0
# 元の作業ツリーの祖先の設定ファイルは、cargo の作業ディレクトリ（取り出した側）の祖先ではないので、止めない。
mkdir -p "${pb}/.cargo"
: >"${pb}/.cargo/config.toml"
msp pinned-build --target-dir "${pbt}"
expect "pinned-build: a config above the original work tree does not matter (cargo never reads it)" 0
rm -f "${pb}/.cargo/config.toml"


# 出力先: シンボリックリンクは拒否する。相対パスは物理パスの絶対パスにして渡す。
mkdir -p "${work}/pb-link-real"
ln -s "${work}/pb-link-real" "${work}/pb-link-target"
rm -f "${PB_REC}"
msp pinned-build --target-dir "${work}/pb-link-target"
expect "pinned-build: a symbolic link target is refused" 2 "--target-dir must not exist"
check "pinned-build: nothing is built for a symbolic link target" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
rm -f "${PB_REC}"
(cd "${work}" && PATH="${pbbin}:${PATH}" "${BASH}" "${MSP}" pinned-build --target-dir pb-relative-target >"${OUT_F}" 2>"${ERR_F}" </dev/null) && rc=0 || rc=$?
expect "pinned-build: a relative target is accepted" 0
check "pinned-build: a relative target is passed as an absolute physical path" "$(grep -qx "ARG=$(cd "${work}" && pwd -P)/pb-relative-target" "${PB_REC}" && echo 0 || echo 1)"

# TMPDIR がシンボリックリンクを通るとき、取り出した側の物理パスの祖先の設定ファイルで止まる。
mkdir -p "${work}/phys-tmp/.cargo" "${work}/phys-tmp/real"
ln -s "${work}/phys-tmp/real" "${work}/logic-tmp"
: >"${work}/phys-tmp/.cargo/config.toml"
rm -f "${PB_REC}"
TMPDIR="${work}/logic-tmp" msp pinned-build --target-dir "${pbt}"
expect "pinned-build: a config at a physical ancestor of TMPDIR is refused through a symbolic link" 2 "cargo config file"
check "pinned-build: nothing is built through the TMPDIR link" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
rm -f "${work}/phys-tmp/.cargo/config.toml"
TMPDIR="${work}/logic-tmp" msp pinned-build --target-dir "${pbt}"
expect "pinned-build: accepted through the TMPDIR link without a config" 0
link_home="$(sed -n 's/^ENV:CARGO_HOME=//p' "${PB_REC}")"
check "pinned-build: CARGO_HOME is a physical path under the linked TMPDIR" "$(under_and_gone "${link_home}" "$(cd "${work}/phys-tmp/real" && pwd -P)")"

# リポジトリへのパスがシンボリックリンクを通っても動く（取り出しはそのリポジトリの SHA）。
phys="${work}/phys"
mkdir -p "${phys}/repo/scripts" "${phys}/repo/measure"
cp "${MS}" "${DIR}/lib.sh" "${phys}/repo/scripts/"
: >"${phys}/repo/measure/Cargo.toml"
echo v1 >"${phys}/repo/marker.txt"
git -C "${phys}/repo" init -q
git -C "${phys}/repo" add -A
git -C "${phys}/repo" -c user.name=example -c user.email=example@example.invalid commit -q -m init
ln -s "${phys}/repo" "${work}/logic-repo"
rm -f "${PB_REC}"
rc=0
PATH="${pbbin}:${PATH}" "${BASH}" "${work}/logic-repo/scripts/metal-session.sh" pinned-build --target-dir "${pbt}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "pinned-build: accepted through a symbolic link to the repository" 0
check "pinned-build: the pin is the HEAD of the linked repository" "$(grep -qx "ENV:CLOCK_RESOLUTION_PINNED_BUILD=$(git -C "${phys}/repo" rev-parse HEAD)" "${PB_REC}" && echo 0 || echo 1)"

# TMPDIR に空白や単引用符が入っても、一時の CARGO_HOME は作られて消える。
odd_tmp="${work}/tmp dir with 'quote"
mkdir -p "${odd_tmp}"
rm -f "${PB_REC}"
TMPDIR="${odd_tmp}" msp pinned-build --target-dir "${pbt}"
expect "pinned-build: TMPDIR with a space and a quote works" 0
odd_home="$(sed -n 's/^ENV:CARGO_HOME=//p' "${PB_REC}")"
check "pinned-build: the temporary CARGO_HOME lived under that TMPDIR and is removed" "$(under_and_gone "${odd_home}" "$(cd "${odd_tmp}" && pwd -P)")"
check "pinned-build: nothing is left in that TMPDIR" "$([ -z "$(ls -A -- "${odd_tmp}")" ] && echo 0 || echo 1)"

# 中断: cargo は前景で流れる。端末の INT は cargo にも同じグループで届き、cargo が終わってから 130 で終わる。
# スクリプトだけに TERM が来たときは、cargo の終了を待ってから 143 で終わる（終わるときに子孫は残らない）。
# どちらも一時の CARGO_HOME が消える。INT は背景起動では無視されて始まるので、python で起動して送る。
sig_run() {
  # sig_run <TERM|INT> <グループに送るか 0|1>: 結果を「終了コード script_alive_after_signal」で標準出力へ出す。
  PATH="${pbbin}:${PATH}" python3 -I - "$1" "$2" "${BASH}" "${MSP}" "${pbt}" "${PB_PID}" <<'PY'
import os, signal, subprocess, sys, time
sig, group, bash, ms, target, pidfile = sys.argv[1:7]
null = subprocess.DEVNULL
cmd = [bash, ms, "pinned-build", "--target-dir", target]
p = subprocess.Popen(cmd, stdin=null, stdout=null, stderr=null, start_new_session=True)
deadline = time.time() + 30
while time.time() < deadline and not (os.path.exists(pidfile) and os.path.getsize(pidfile) > 0):
    time.sleep(0.05)
cargo_pid = int(open(pidfile).read().strip())
signum = getattr(signal, "SIG" + sig)
if group == "1":
    os.killpg(p.pid, signum)
else:
    os.kill(p.pid, signum)
time.sleep(0.5)
alive = p.poll() is None
if alive:
    # スクリプトだけに送ったときは、cargo が終わるまでスクリプトは待っている。cargo を止めると終わる。
    os.kill(cargo_pid, signal.SIGKILL)
try:
    rc = p.wait(timeout=30)
except subprocess.TimeoutExpired:
    p.kill()
    rc = -1
print(rc, int(alive))
PY
}

for sig in TERM INT; do
  case "${sig}" in
    TERM) want=143; group=0 ;;
    INT) want=130; group=1 ;;
  esac
  rm -f "${PB_REC}" "${PB_PID}"
  : >"${PB_HOLD}"
  got="$(sig_run "${sig}" "${group}")"
  rm -f "${PB_HOLD}"
  cargo_pid="$(cat "${PB_PID}" 2>/dev/null || echo 0)"
  held_home="$(sed -n 's/^ENV:CARGO_HOME=//p' "${PB_REC}")"
  sleep 0.3
  check "pinned-build: ${sig} ends with ${want}" "$([ "${got%% *}" = "${want}" ] && echo 0 || echo 1)"
  check "pinned-build: ${sig} removes the temporary CARGO_HOME" "$([ -n "${held_home}" ] && [ ! -e "${held_home}" ] && echo 0 || echo 1)"
  check "pinned-build: no cargo is left after ${sig}" "$(! kill -0 "${cargo_pid}" 2>/dev/null && echo 0 || echo 1)"
  if [ "${group}" = "0" ]; then
    # スクリプトだけに送ったときは、cargo が動いている間は終わらない（cargo の終了を待ってから 143 で終わる）。
    check "pinned-build: ${sig} to the script alone waits for cargo to finish" "$([ "${got#* }" = "1" ] && echo 0 || echo 1)"
  fi
done

# TMPDIR が相対パスでも、一時の CARGO_HOME は絶対パスで Cargo に渡り、消える。
mkdir -p "${work}/pb-reltmp"
rm -f "${PB_REC}"
(cd "${work}" && TMPDIR=pb-reltmp PATH="${pbbin}:${PATH}" "${BASH}" "${MSP}" pinned-build --target-dir "${pbt}" >"${OUT_F}" 2>"${ERR_F}" </dev/null) && rc=0 || rc=$?
expect "pinned-build: a relative TMPDIR works" 0
rel_home="$(sed -n 's/^ENV:CARGO_HOME=//p' "${PB_REC}")"
check "pinned-build: CARGO_HOME is an absolute path under the relative TMPDIR" "$(abs_under_and_gone "${rel_home}" "$(cd "${work}/pb-reltmp" && pwd -P)")"
check "pinned-build: nothing is left in the relative TMPDIR" "$([ -z "$(ls -A -- "${work}/pb-reltmp")" ] && echo 0 || echo 1)"

# 出力先: 末尾のスラッシュの付いたシンボリックリンク・読めないディレクトリ。
rm -f "${PB_REC}"
msp pinned-build --target-dir "${work}/pb-link-target/"
expect "pinned-build: a symbolic link target with a trailing slash is refused" 2 "--target-dir must not exist"
check "pinned-build: nothing is built for a trailing-slash link" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
mkdir -p "${work}/pb-unreadable"
: >"${work}/pb-unreadable/f"
chmod 000 "${work}/pb-unreadable"
if ls -A -- "${work}/pb-unreadable" >/dev/null 2>&1; then
  # root など、権限が効かない環境では、この検査の前提が成り立たない。
  echo "skipped: directory permissions are not enforced in this environment" >&2
else
  rm -f "${PB_REC}"
  msp pinned-build --target-dir "${work}/pb-unreadable"
  expect "pinned-build: an unreadable target directory is refused" 2 "cannot be listed"
  check "pinned-build: nothing is built for an unreadable target" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
fi
chmod 755 "${work}/pb-unreadable"

# 利用者の git の設定（status.showUntrackedFiles=no）があっても、未追跡のファイルで止まる。
git -C "${pbrepo}" config status.showUntrackedFiles no
: >"${pbrepo}/untracked-hidden.txt"
rm -f "${PB_REC}"
msp pinned-build --target-dir "${pbt}"
expect "pinned-build: an untracked file stops it even with showUntrackedFiles=no" 2 "work tree is not clean"
check "pinned-build: nothing is built with a hidden untracked file" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
rm -f "${pbrepo}/untracked-hidden.txt"
git -C "${pbrepo}" config --unset status.showUntrackedFiles

# git の環境変数で別のリポジトリを指しても、検証とビルドの対象はスクリプトのリポジトリのまま。
pbother="${work}/pb-other"
mkdir -p "${pbother}"
git -C "${pbother}" init -q
echo other >"${pbother}/other.txt"
git -C "${pbother}" add -A
git -C "${pbother}" -c user.name=example -c user.email=example@example.invalid commit -q -m other
rm -f "${PB_REC}"
GIT_DIR="${pbother}/.git" GIT_WORK_TREE="${pbother}" msp pinned-build --target-dir "${pbt}"
expect "pinned-build: GIT_DIR and GIT_WORK_TREE do not redirect the checks" 0
check "pinned-build: the pin is this repository's HEAD, not the other one's" "$(grep -qx "ENV:CLOCK_RESOLUTION_PINNED_BUILD=$(git -C "${pbrepo}" rev-parse HEAD)" "${PB_REC}" && echo 0 || echo 1)"
: >"${pbrepo}/untracked-env.txt"
rm -f "${PB_REC}"
GIT_DIR="${pbother}/.git" GIT_WORK_TREE="${pbother}" GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=status.showUntrackedFiles GIT_CONFIG_VALUE_0=no \
  GIT_INDEX_FILE="${pbother}/.git/index" GIT_CEILING_DIRECTORIES="${work}" msp pinned-build --target-dir "${pbt}"
expect "pinned-build: git environment variables do not hide an untracked file" 2 "work tree is not clean"
check "pinned-build: nothing is built with a hidden untracked file (env)" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
rm -f "${pbrepo}/untracked-env.txt"

# git の作業ツリーのルートが、スクリプトのリポジトリのルートと違えば止まる（上位のリポジトリの中の部分木）。
outer="${work}/pb-outer"
mkdir -p "${outer}/sub/scripts" "${outer}/sub/measure"
cp "${MS}" "${DIR}/lib.sh" "${outer}/sub/scripts/"
: >"${outer}/sub/measure/Cargo.toml"
git -C "${outer}" init -q
git -C "${outer}" add -A
git -C "${outer}" -c user.name=example -c user.email=example@example.invalid commit -q -m outer
rm -f "${PB_REC}"
rc=0
PATH="${pbbin}:${PATH}" "${BASH}" "${outer}/sub/scripts/metal-session.sh" pinned-build --target-dir "${pbt}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "pinned-build: a git root different from the repository root is refused" 2 "differs from the repository root"
check "pinned-build: nothing is built under another git root" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"

# 名前が改行だけの項目のある出力先は、空でないとして拒む。
mkdir -p "${work}/pb-newline-target"
nl=$'\n'
: >"${work}/pb-newline-target/${nl}"
check "pinned-build: the newline-only name exists in the fixture" "$([ -e "${work}/pb-newline-target/${nl}" ] && echo 0 || echo 1)"
rm -f "${PB_REC}"
msp pinned-build --target-dir "${work}/pb-newline-target"
expect "pinned-build: a target holding a newline-only name is refused" 2 "--target-dir must not exist"
check "pinned-build: nothing is built for a newline-only name" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"

# CDPATH を設定した相対の TMPDIR でも、作った場所・cargo に渡す場所・消す場所が一致する。
mkdir -p "${work}/pb-decoy/pb-cdtmp" "${work}/pb-cdtmp"
rm -f "${PB_REC}"
(cd "${work}" && CDPATH="${work}/pb-decoy" TMPDIR=pb-cdtmp PATH="${pbbin}:${PATH}" "${BASH}" "${MSP}" pinned-build --target-dir "${pbt}" >"${OUT_F}" 2>"${ERR_F}" </dev/null) && rc=0 || rc=$?
expect "pinned-build: a relative TMPDIR with CDPATH works" 0
cd_home="$(sed -n 's/^ENV:CARGO_HOME=//p' "${PB_REC}")"
check "pinned-build: CARGO_HOME is under the cwd-relative TMPDIR, not under CDPATH" "$(abs_under_and_gone "${cd_home}" "$(cd "${work}/pb-cdtmp" && pwd -P)")"
check "pinned-build: nothing is left in either directory" "$([ -z "$(ls -A -- "${work}/pb-cdtmp")" ] && [ -z "$(ls -A -- "${work}/pb-decoy/pb-cdtmp")" ] && echo 0 || echo 1)"

# 偽の git: 環境変数 PB_GIT_HOOK で、決まった git の呼び出しの直後に、状況を作る。
#   rewrite: 元の作業ツリーの `rev-parse --verify HEAD` の直後に、元の作業ツリーを書き換えて commit する。
#   movesrc: 取り出した側（`.../src`）の `status` の直後に、取り出した側を動かす。
pbgitbin="${work}/pbgitbin"
mkdir -p "${pbgitbin}"
real_git="$(command -v git)"
cat >"${pbgitbin}/git.tmpl" <<'TMPL'
#!/bin/sh
case "${PB_GIT_HOOK:-}" in
  lstreefail)
    case "$*" in
      *ls-tree*) exit 1 ;;
    esac
    ;;
  envlog)
    echo "${GIT_ATTR_NOSYSTEM-unset} ${GIT_CONFIG_NOSYSTEM-unset}" >>"__ENVLOG__"
    ;;
esac
"__GIT__" "$@"
rc=$?
case "${PB_GIT_HOOK:-}" in
  rewrite)
    case "$*" in
      *"rev-parse --verify HEAD"*)
        echo v2 >"$2/marker.txt"
        "__GIT__" -C "$2" -c user.name=example -c user.email=example@example.invalid commit -q -am v2
        ;;
    esac
    ;;
  movesrc)
    case "$*" in
      *"status --porcelain"*)
        case "$2" in
          */src) mv "$2" "$2.gone" ;;
        esac
        ;;
    esac
    ;;
esac
exit "$rc"
TMPL
PB_ENVLOG="${work}/pb-git-env.log"
sed -e "s|__GIT__|${real_git}|g" -e "s|__ENVLOG__|${PB_ENVLOG}|g" "${pbgitbin}/git.tmpl" >"${pbgitbin}/git"
rm -f "${pbgitbin}/git.tmpl"
chmod +x "${pbgitbin}/git"

# `cd` に失敗したら cargo を呼ばない。
rm -f "${PB_REC}"
rc=0
PB_GIT_HOOK=movesrc PATH="${pbgitbin}:${pbbin}:${PATH}" "${BASH}" "${MSP}" pinned-build --target-dir "${pbt}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "pinned-build: a failing cd is a failure" 2 "cannot enter the extracted source"
check "pinned-build: cargo is not called when cd fails" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"

# 木に `.gitattributes` があれば、取り出しが属性に左右されないよう、止める。
echo '* text eol=crlf' >"${pbrepo}/.gitattributes"
git -C "${pbrepo}" add -A 2>/dev/null
git -C "${pbrepo}" -c user.name=example -c user.email=example@example.invalid commit -q -m attrs
rm -f "${PB_REC}"
msp pinned-build --target-dir "${pbt}"
expect "pinned-build: a tree with .gitattributes is refused" 2 ".gitattributes"
check "pinned-build: nothing is built for a tree with .gitattributes" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
git -C "${pbrepo}" rm -q -f .gitattributes
git -C "${pbrepo}" -c user.name=example -c user.email=example@example.invalid commit -q -m noattrs

# 出力先の最後の要素が `.`・`..` の指定は、シンボリックリンクを通っても拒む（リンク先に何も書かれない）。
mkdir -p "${work}/pb-dot-real"
ln -s "${work}/pb-dot-real" "${work}/pb-dot-link"
for dot in "${work}/pb-dot-link/." "${work}/pb-dot-link/./" "${work}/pb-dot-real/." "${work}/pb-dot-real/.." ".." "."; do
  rm -f "${PB_REC}"
  msp pinned-build --target-dir "${dot}"
  expect "pinned-build: target '${dot##*/}' ending with . or .. is refused" 2 "must not end with"
  check "pinned-build: nothing is built for target '${dot##*/}'" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
done
check "pinned-build: the linked directory stays empty" "$([ -z "$(ls -A -- "${work}/pb-dot-real")" ] && echo 0 || echo 1)"

# 確認（`HEAD` の読み取り）の後に元の作業ツリーが書き換わっても（commit が進んでも）、ビルドされる木は埋め込む SHA の木。
before_sha="$(git -C "${pbrepo}" rev-parse HEAD)"
rm -f "${PB_REC}"
rc=0
PB_GIT_HOOK=rewrite PATH="${pbgitbin}:${pbbin}:${PATH}" "${BASH}" "${MSP}" pinned-build --target-dir "${pbt}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "pinned-build: still builds when the original work tree is rewritten after the HEAD check" 0
check "pinned-build: the original HEAD really moved" "$([ "$(git -C "${pbrepo}" rev-parse HEAD)" != "${before_sha}" ] && echo 0 || echo 1)"
check "pinned-build: the pin is the SHA that was checked" "$(grep -qx "ENV:CLOCK_RESOLUTION_PINNED_BUILD=${before_sha}" "${PB_REC}" && echo 0 || echo 1)"
check "pinned-build: the built tree is the checked SHA's tree, not the rewritten one" "$(grep -qx 'MARKER=v1' "${PB_REC}" && echo 0 || echo 1)"

# 取り出しと検証の git は、システムの属性ファイルを読まない（GIT_ATTR_NOSYSTEM=1。システムの設定も読まない）。
rm -f "${PB_REC}" "${PB_ENVLOG}"
rc=0
PB_GIT_HOOK=envlog PATH="${pbgitbin}:${pbbin}:${PATH}" "${BASH}" "${MSP}" pinned-build --target-dir "${pbt}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "pinned-build: runs with the git environment logged" 0
check "pinned-build: every git call ran with GIT_ATTR_NOSYSTEM=1 and GIT_CONFIG_NOSYSTEM=1" "$([ -s "${PB_ENVLOG}" ] && ! grep -qvx '1 1' "${PB_ENVLOG}" && echo 0 || echo 1)"

# `ls-tree` が失敗したら止まる（失敗を隠さない）。
rm -f "${PB_REC}"
rc=0
PB_GIT_HOOK=lstreefail PATH="${pbgitbin}:${pbbin}:${PATH}" "${BASH}" "${MSP}" pinned-build --target-dir "${pbt}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "pinned-build: a failing ls-tree stops it" 2 "cannot list the tree"
check "pinned-build: nothing is built when ls-tree fails" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"

# 非 ASCII のディレクトリの下の `.gitattributes` も見つける（引用符付きのパスに左右されない）。
mkdir -p "${pbrepo}/日本語"
echo '* -text' >"${pbrepo}/日本語/.gitattributes"
git -C "${pbrepo}" add -A 2>/dev/null
git -C "${pbrepo}" -c user.name=example -c user.email=example@example.invalid commit -q -m nonascii
rm -f "${PB_REC}"
msp pinned-build --target-dir "${pbt}"
expect "pinned-build: a .gitattributes under a non-ASCII directory is refused" 2 "the tree has a .gitattributes file"
check "pinned-build: nothing is built for the non-ASCII .gitattributes" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
git -C "${pbrepo}" rm -q -r -f 日本語
git -C "${pbrepo}" -c user.name=example -c user.email=example@example.invalid commit -q -m nonascii-removed

# 出力先の排他的な確保: 空と判定した後に、別の実行が先に印を作った状況を、偽の ls で作る。
pblsbin="${work}/pblsbin"
mkdir -p "${pblsbin}"
real_ls="$(command -v ls)"
cat >"${pblsbin}/ls.tmpl" <<'TMPL'
#!/bin/sh
"__LS__" "$@"
rc=$?
if [ -n "${PB_LS_HOOK:-}" ] && [ "$rc" = 0 ]; then
  for last; do :; done
  mkdir "$last/.pinned-build.lock" 2>/dev/null
fi
exit "$rc"
TMPL
sed -e "s|__LS__|${real_ls}|g" "${pblsbin}/ls.tmpl" >"${pblsbin}/ls"
rm -f "${pblsbin}/ls.tmpl"
chmod +x "${pblsbin}/ls"
mkdir -p "${work}/pb-race-target"
rm -f "${PB_REC}"
rc=0
PB_LS_HOOK=1 PATH="${pblsbin}:${pbbin}:${PATH}" "${BASH}" "${MSP}" pinned-build --target-dir "${work}/pb-race-target" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "pinned-build: the run that loses the race ends with 2 and writes nothing" 2 "held by another pinned-build"
check "pinned-build: cargo is not called by the run that loses the race" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
check "pinned-build: the winner's mark is left alone by the loser" "$([ -d "${work}/pb-race-target/.pinned-build.lock" ] && echo 0 || echo 1)"
rm -f "${PB_REC}"
msp pinned-build --target-dir "${work}/pb-race-target"
expect "pinned-build: a target that already holds a mark is refused" 2 "--target-dir must not exist"
check "pinned-build: cargo is not called for a target that holds a mark" "$([ ! -e "${PB_REC}" ] && echo 0 || echo 1)"
rm -rf "${work}/pb-race-target"

# 出力先が無ければ作り、印は終わりに消える（失敗・中断した実行は出力先を空に戻す）。
rm -rf "${work}/pb-new-parent"
rm -f "${PB_REC}"
msp pinned-build --target-dir "${work}/pb-new-parent/out"
expect "pinned-build: a missing target (and its parent) is created" 0
check "pinned-build: the created target is an empty directory (the mark is removed)" "$([ -d "${work}/pb-new-parent/out" ] && [ -z "$(ls -A -- "${work}/pb-new-parent/out")" ] && echo 0 || echo 1)"
check "pinned-build: cargo gets the created target as an absolute path" "$(grep -qx "ARG=${work}/pb-new-parent/out" "${PB_REC}" || grep -qx "ARG=$(cd "${work}" && pwd -P)/pb-new-parent/out" "${PB_REC}" && echo 0 || echo 1)"
echo 9 >"${PB_RC}"
msp pinned-build --target-dir "${work}/pb-new-parent/out"
rm -f "${PB_RC}"
expect "pinned-build: a failing build returns its code" 9
check "pinned-build: a failing build leaves the target empty again" "$([ -z "$(ls -A -- "${work}/pb-new-parent/out")" ] && echo 0 || echo 1)"

# 使い方の一覧に出る。
ms
expect "usage: lists pinned-build" 2 "pinned-build --target-dir"

# ---- 綴りの同期 ----

# 環境変数の名前と組み合わせの名前が、Rust 側（試験の枠）と本体で揃っていること。
# 文字列の存在だけを見る片方向の検査で、どちらかの改名でこのテストが落ちることが目的。
c_env="FANDHE_SILICON_TEST_MACHINE_COMBINATION"
p_env="FANDHE_SILICON_TEST_PERMISSIONS"
check "sync: combination env name matches setting.rs" "$(grep -qF "pub const COMBINATION_ENV: &str = \"${c_env}\";" "${SETTING_RS}" && grep -qF "COMBINATION_ENV=\"${c_env}\"" "${MS}" && echo 0 || echo 1)"
check "sync: permissions env name matches setting.rs" "$(grep -qF "pub const PERMISSIONS_ENV: &str = \"${p_env}\";" "${SETTING_RS}" && grep -qF "PERMISSIONS_ENV=\"${p_env}\"" "${MS}" && echo 0 || echo 1)"
check "sync: gate cell env name matches gemm_gate.rs" "$(grep -qF 'pub const GATE_CELL_ENV: &str = "FANDHE_SILICON_GEMM_GATE_CELL";' "${GATE_RS}" && grep -qF 'GATE_CELL_ENV="FANDHE_SILICON_GEMM_GATE_CELL"' "${MS}" && echo 0 || echo 1)"
check "sync: debug layer env name matches gemm_gate.rs" "$(grep -qF 'pub const DEBUG_LAYER_ENV: &str = "MTL_DEBUG_LAYER";' "${GATE_RS}" && grep -qF 'DEBUG_LAYER_ENV="MTL_DEBUG_LAYER"' "${MS}" && echo 0 || echo 1)"
check "sync: shader validation env name matches gemm_gate.rs" "$(grep -qF 'pub const SHADER_VALIDATION_ENV: &str = "MTL_SHADER_VALIDATION";' "${GATE_RS}" && grep -qF 'SHADER_VALIDATION_ENV="MTL_SHADER_VALIDATION"' "${MS}" && echo 0 || echo 1)"
check "sync: usage example name matches combination.rs" "$(grep -qF 'MachineCombination::MetalMacMini => "metal-mac-mini"' "${COMBINATION_RS}" && grep -qF 'example name: metal-mac-mini' "${MS}" && echo 0 || echo 1)"

echo "passed: ${passed}, failed: ${failed}"
if [ "${failed}" -ne 0 ]; then
  exit 1
fi
