#!/usr/bin/env bash
# spirv-repro-check.sh の回帰テスト（spec TASK-99 のポインタ。親 Issue #388 の 3/6）。
# 偽のコンパイラ・偽の検証器（一時ディレクトリに作る小さなシェルスクリプト）と合成の入力だけで、終了コード・標準出力・
# 標準エラーの文言を確かめる。偽のコマンドは絶対パスで渡し、本物のコマンド名を PATH から引かない
# （PATH の先頭に、呼ばれたら印を残す番兵を置いて確かめる）。cargo もネットワークも使わず、リポジトリのファイルを変更しない。
# 呼び出し元: `make test-spirv-repro-check`（直接実行も可。CI の `test-hooks` ジョブも呼ぶ）。
# 前提: python3（無ければ失敗にし、skip しない）。
#
# 判定は「終了コード + 標準出力・標準エラーの部分一致」で行う。終了コードだけでは別の理由で落ちても気付けず、
# 検査が素通りする退行（fail-open）を見逃すため。期待値を緩めない。現行の道具と食い違ったらテストでなく道具側の挙動として直す。
# 途中で止めず、最後に件数を出す。bash 3.2 互換（mapfile・連想配列・空配列の "${arr[@]}" を使わない）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"
reject_args "$(basename "$0")" "$@"

require_cmd python3

TOOL="${DIR}/spirv-repro-check.sh"
# 作業ディレクトリは他者に差し替えられない領域に 0700 で作る（本体の一時ディレクトリの確認が祖先の権限も見る）。
umask 077
work="$(private_test_dir test-spirv-repro-check)"
trap 'rm -rf "${work:?}"' EXIT
OUT_F="${work}/stdout.txt"
ERR_F="${work}/stderr.txt"
LOG_F="${work}/args.log"
HIT_F="${work}/sentinel-hit"
HOME_MARK="home-marker-q7x"
mkdir -p "${work}/tmp" "${work}/fake" "${work}/sentinel" "${work}/in"
for n in glslangValidator spirv-val; do
  printf '#!/bin/sh\ntouch "%s"\nexit 1\n' "${HIT_F}" >"${work}/sentinel/${n}"
  chmod +x "${work}/sentinel/${n}"
done
passed=0
failed=0
rc=0
seen_rcs=""

report_ok() {
  passed=$((passed + 1))
  echo "ok: $1"
}

report_fail() {
  failed=$((failed + 1))
  echo "FAIL: $1: $2" >&2
  echo "--- stderr ---" >&2
  sed 's/^/    /' "${ERR_F}" >&2 || true
}

# 偽のコンパイラを作る: mk_glslang <名前>（本体は標準入力。共通の前置きが --version の分岐と引数の記録・解析を持つ）。
mk_glslang() {
  {
    cat <<'EOF'
#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "fake-glslang 0.0-test"
  echo "GLSLANG-SECOND-LINE-MARK"
  exit 0
fi
echo "$*" >>"${FAKE_LOG}"
out=""
in=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    *) in="$1"; shift ;;
  esac
done
EOF
    cat
  } >"${work}/fake/$1"
  chmod +x "${work}/fake/$1"
}

# 偽の検証器を作る: mk_val <名前>（本体は標準入力）。
mk_val() {
  {
    cat <<'EOF'
#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "fake-spirv-val 0.0-test"
  echo "VAL-SECOND-LINE-MARK"
  exit 0
fi
EOF
    cat
  } >"${work}/fake/$1"
  chmod +x "${work}/fake/$1"
}

# 入力の中身から決まる同じバイト列（毎回同じ）
mk_glslang g_same <<'EOF'
printf 'SPV:%s\n' "$(cat "$in")" >"$out"
EOF
# 自分の出力のパス（毎回違う）を中身に書く
mk_glslang g_path <<'EOF'
printf 'SPV:%s\n' "$out" >"$out"
EOF
# 中身に flaky を含む入力だけ毎回違う出力にする
mk_glslang g_partial <<'EOF'
case "$(cat "$in")" in
  *flaky*) printf 'SPV:%s\n' "$out" >"$out" ;;
  *) printf 'SPV:%s\n' "$(cat "$in")" >"$out" ;;
esac
EOF
mk_glslang g_fail <<'EOF'
exit 3
EOF
mk_glslang g_noout <<'EOF'
exit 0
EOF
mk_val v_clean <<'EOF'
exit 0
EOF
mk_val v_two <<'EOF'
echo "error one"
echo "error two" >&2
exit 1
EOF
mk_val v_silent_fail <<'EOF'
exit 1
EOF
: >"${work}/fake/not_executable"
chmod 600 "${work}/fake/not_executable"

for n in a b c zeta alpha mid; do
  printf 'synthetic-%s\n' "${n}" >"${work}/in/${n}.glsl"
done
# 中身で挙動を変える入力
printf 'synthetic-flaky\n' >"${work}/in/flaky.glsl"
G_SAME="${work}/fake/g_same"
V_CLEAN="${work}/fake/v_clean"

# run_tool <引数...>: 番兵つきの PATH・目印の HOME・専用の TMPDIR で流す。
run_tool() {
  : >"${LOG_F}"
  rc=0
  env TMPDIR="${work}/tmp" HOME="${work}/${HOME_MARK}" FAKE_LOG="${LOG_F}" PATH="${work}/sentinel:${PATH}" \
    "${TOOL}" "$@" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
  seen_rcs="${seen_rcs} ${rc}"
}

# judge <名前> <期待コード> [語...]: o:<語> は標準出力に、e:<語> は標準エラーに含まれること。!<語> はどちらにも含まれないこと。
# どのケースでも作業ディレクトリのパス（入力・一時ディレクトリ・HOME を含む）が出力に出ず、一時ディレクトリが残らないことも確かめる。
judge() {
  local name="$1" want="$2" s
  shift 2
  if [ "${rc}" -ne "${want}" ]; then
    report_fail "${name}" "expected exit ${want}, got ${rc}"
    return 0
  fi
  if grep -qF -e "${work}" -e "${HOME_MARK}" "${ERR_F}" "${OUT_F}"; then
    report_fail "${name}" "output must not contain paths or the HOME value"
    return 0
  fi
  if [ -n "$(ls -A "${work}/tmp")" ]; then
    report_fail "${name}" "temporary directory was left behind"
    return 0
  fi
  for s in "$@"; do
    case "${s}" in
      '!'*)
        if grep -qF -e "${s#!}" "${ERR_F}" "${OUT_F}"; then
          report_fail "${name}" "output must not contain: ${s#!}"
          return 0
        fi
        ;;
      o:*)
        if ! grep -qF -e "${s#o:}" "${OUT_F}"; then
          report_fail "${name}" "stdout lacks: ${s#o:}"
          return 0
        fi
        ;;
      e:*)
        if ! grep -qF -e "${s#e:}" "${ERR_F}"; then
          report_fail "${name}" "stderr lacks: ${s#e:}"
          return 0
        fi
        ;;
    esac
  done
  report_ok "${name}"
}

# 追加の確かめ: check <名前> <真偽を返すコマンド...>
check() {
  local name="$1"
  shift
  if "$@"; then
    report_ok "${name}"
  else
    report_fail "${name}" "check failed"
  fi
}

# ---- 1. 再現する（偽の検証器は報告なし） ----

run_tool --glslang "${G_SAME}" --spirv-val "${V_CLEAN}" a="${work}/in/a.glsl" b="${work}/in/b.glsl" c="${work}/in/c.glsl"
judge "repro: three inputs match and are clean" 0 \
  "o:reproduction matched=3 total=3 label=ok" \
  "o:spirv_val clean=3 total=3 label=ok" \
  "o:glslang_version=fake-glslang 0.0-test" \
  "o:spirv_val_version=fake-spirv-val 0.0-test" \
  "!GLSLANG-SECOND-LINE-MARK" "!VAL-SECOND-LINE-MARK"
check "repro: every op line is same=true with 64-hex hashes and zero findings" \
  test "$(grep -cE '^op=[a-z0-9_-]+ sha256_1=[0-9a-f]{64} sha256_2=[0-9a-f]{64} same=true spirv_val_findings=0$' "${OUT_F}")" = 3
check "repro: the glslang version line comes first" \
  test "$(sed -n 1p "${OUT_F}")" = "glslang_version=fake-glslang 0.0-test"

# ---- 2. 毎回違う出力は不一致（陽性対照） ----

run_tool --glslang "${work}/fake/g_path" --spirv-val "${V_CLEAN}" a="${work}/in/a.glsl" b="${work}/in/b.glsl"
judge "differs: output embedding its own directory is not reproduced" 1 \
  "o:same=false" "o:reproduction matched=0 total=2 label=ng" "!same=true"

# ---- 3. 一部だけ不一致 ----

run_tool --glslang "${work}/fake/g_partial" --spirv-val "${V_CLEAN}" a="${work}/in/a.glsl" flaky="${work}/in/flaky.glsl" b="${work}/in/b.glsl"
judge "partial: one of three differs" 1 "o:reproduction matched=2 total=3 label=ng" \
  "o:op=flaky " "o:spirv_val clean=3 total=3 label=ok"
check "partial: only the flaky op is same=false" \
  test "$(grep -c 'same=false' "${OUT_F}")" = 1 -a "$(grep '^op=flaky ' "${OUT_F}" | grep -c 'same=false')" = 1

# ---- 4. spirv-val の報告の件数 ----

run_tool --glslang "${G_SAME}" --spirv-val "${work}/fake/v_two" a="${work}/in/a.glsl"
judge "val: two report lines make two findings" 1 \
  "o:spirv_val_findings=2" "o:spirv_val clean=0 total=1 label=ng" "o:reproduction matched=1 total=1 label=ok"
run_tool --glslang "${G_SAME}" --spirv-val "${work}/fake/v_silent_fail" a="${work}/in/a.glsl"
judge "val: silent non-zero exit counts as one finding" 1 \
  "o:spirv_val_findings=1" "o:spirv_val clean=0 total=1 label=ng"

# ---- 5. コンパイラへ渡す引数 ----

run_tool --glslang "${G_SAME}" --spirv-val "${V_CLEAN}" a="${work}/in/a.glsl"
judge "args: single input run" 0 "o:reproduction matched=1 total=1 label=ok"
args_ok() {
  local line dir prefix seen="" n=0
  prefix="-V --target-env vulkan1.3 -o ${work}/tmp/"
  while IFS= read -r line; do
    n=$((n + 1))
    case "${line}" in
      "${prefix}"*"/a.spv ${work}/in/a.glsl") ;;
      *) return 1 ;;
    esac
    case "${line}" in
      *" -g"* | *" -O"* | *" -I"* | *" -D"*) return 1 ;;
    esac
    dir="${line#"${prefix}"}"
    dir="${dir%%/a.spv *}"
    case " ${seen} " in
      *" ${dir} "*) return 1 ;;
    esac
    seen="${seen} ${dir}"
    [ ! -e "${work}/tmp/${dir}" ] || return 1
  done <"${LOG_F}"
  [ "${n}" = 2 ]
}
check "args: exact two-call argument lists with distinct, removed directories" args_ok

# ---- 6. コンパイルの失敗 ----

for g in g_fail g_noout; do
  run_tool --glslang "${work}/fake/${g}" --spirv-val "${V_CLEAN}" a="${work}/in/a.glsl"
  judge "compile: ${g} stops with exit 2" 2 "e:error: compile failed (op=a run=1)" "!reproduction" "!spirv_val clean"
done

# ---- 7. コマンドが見つからない・実行できない ----

run_tool --glslang "${work}/fake/none" --spirv-val "${V_CLEAN}" a="${work}/in/a.glsl"
judge "command: glslang path missing" 2 "e:error: glslang command not found" "!reproduction"
run_tool --glslang "${work}/fake/not_executable" --spirv-val "${V_CLEAN}" a="${work}/in/a.glsl"
judge "command: glslang not executable" 2 "e:error: glslang command not found" "!reproduction"
run_tool --glslang "${G_SAME}" --spirv-val "${work}/fake/none" a="${work}/in/a.glsl"
judge "command: spirv-val path missing" 2 "e:error: spirv-val command not found" "!reproduction"
run_tool --glslang "${G_SAME}" --spirv-val "${work}/fake/not_executable" a="${work}/in/a.glsl"
judge "command: spirv-val not executable" 2 "e:error: spirv-val command not found" "!reproduction"

# ---- 8. 誤用 ----

mkdir -p "${work}/in/dir"
: >"${work}/in/unreadable.glsl"
chmod 000 "${work}/in/unreadable.glsl"
if [ -r "${work}/in/unreadable.glsl" ]; then
  echo "error: file permissions are not enforced here (running as root?); cannot test unreadable input" >&2
  exit 2
fi
misuse() { # <名前> <引数...>
  local name="$1"
  shift
  run_tool --glslang "${G_SAME}" --spirv-val "${V_CLEAN}" "$@"
  judge "misuse: ${name}" 2 "e:usage:" "!reproduction"
}
long_name="$(printf 'n%.0s' $(seq 1 65))"
misuse "no inputs"
misuse "duplicate name" a="${work}/in/a.glsl" a="${work}/in/b.glsl"
misuse "uppercase name" Bad="${work}/in/a.glsl"
misuse "empty name" ="${work}/in/a.glsl"
misuse "name too long" "${long_name}=${work}/in/a.glsl"
misuse "no equals sign" a
misuse "empty path" a=
misuse "missing path" a="${work}/in/none.glsl"
misuse "unreadable path" a="${work}/in/unreadable.glsl"
misuse "directory path" a="${work}/in/dir"
misuse "unknown option" --bogus a="${work}/in/a.glsl"
run_tool --glslang
judge "misuse: --glslang without value" 2 "e:usage:" "!reproduction"
run_tool --spirv-val
judge "misuse: --spirv-val without value" 2 "e:usage:" "!reproduction"
chmod 600 "${work}/in/unreadable.glsl"

# ---- 10. 入力の行の順 ----

run_tool --glslang "${G_SAME}" --spirv-val "${V_CLEAN}" zeta="${work}/in/zeta.glsl" alpha="${work}/in/alpha.glsl" mid="${work}/in/mid.glsl"
judge "order: run succeeds" 0 "o:reproduction matched=3 total=3 label=ok"
check "order: op lines follow the argument order" \
  test "$(grep '^op=' "${OUT_F}" | sed 's/^op=\([^ ]*\) .*/\1/' | tr '\n' ' ')" = "zeta alpha mid "

# ---- 12. 3 演算の名前（TASK-481） ----

for n in gemm topk elementwise; do printf 'synthetic-%s\n' "${n}" >"${work}/in/${n}.glsl"; done
run_tool --glslang "${G_SAME}" --spirv-val "${V_CLEAN}" gemm="${work}/in/gemm.glsl" topk="${work}/in/topk.glsl" elementwise="${work}/in/elementwise.glsl"
judge "ops: gemm, topk and elementwise names reproduce 3 of 3" 0 \
  "o:reproduction matched=3 total=3 label=ok" "o:spirv_val clean=3 total=3 label=ok"
check "ops: op lines follow the argument order" \
  test "$(grep '^op=' "${OUT_F}" | sed 's/^op=\([^ ]*\) .*/\1/' | tr '\n' ' ')" = "gemm topk elementwise "

# ---- 番兵: 本物のコマンド名を PATH から引いていない ----

check "sentinel: no real command name was looked up on PATH" test ! -e "${HIT_F}"

# ---- 11. 先頭の説明と実物の終了コードの一致 ----

header="$(sed -n '1,/^set -euo pipefail/p' "${TOOL}")"
header_usage_ok() {
  printf '%s\n' "${header}" | grep -q "使い方:" \
    && printf '%s\n' "${header}" | grep -qF -e "--glslang" \
    && printf '%s\n' "${header}" | grep -qF -e "--spirv-val"
}
header_codes_ok() {
  printf '%s\n' "${header}" | grep -qE "終了コード:[^/]*0 " \
    && printf '%s\n' "${header}" | grep -qE "/ 1 " \
    && printf '%s\n' "${header}" | grep -qE "^# +2 "
}
codes_observed() {
  local c
  for c in 0 1 2; do
    case " ${seen_rcs} " in
      *" ${c} "*) ;;
      *) return 1 ;;
    esac
  done
}
check "header: usage line names both command options" header_usage_ok
check "header: exit codes 0, 1 and 2 are described" header_codes_ok
check "header: exit codes 0, 1 and 2 were all observed" codes_observed

echo "test-spirv-repro-check: passed=${passed} failed=${failed}"
[ "${failed}" -eq 0 ]
