#!/usr/bin/env bash
# gl-windows-clippy.sh の回帰テスト（TASK-2584・TASK-2129・TASK-234 のポインタ）。
#
# PATH の先頭に置く偽の cargo・rustup で引数・終了コード・前提の不足を確かめ、次に一時 workspace（本体と lib.sh と
# `crates/` の写し）で実物の cargo を通し、Windows でだけコンパイルされる子・欄・モジュールに違反を足す陽性対照を通す。
# 呼び出し元: `make test-gl-windows-clippy`（直接実行も可）、CI の `verify` ジョブ。
# 要るもの: bash・cargo・rustup と x86_64-pc-windows-msvc の target（未導入は失敗にし、skip しない。target は導入しない）。
#   ネットワーク不要（実物の cargo は CARGO_NET_OFFLINE=true で流す）・リポジトリのファイルは変更しない。
#
# 判定は「終了コード + 標準出力 + 標準エラーの部分一致」（先頭が `!` の語は含まれないこと）。
# 途中で止めず、最後に件数を出す。失敗が 1 件でもあれば終了コード 1。bash 3.2 互換。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"
reject_args "$(basename "$0")" "$@"
require_cmd cargo
require_cmd rustup

TOOL="${DIR}/gl-windows-clippy.sh"
tmp_base="${TMPDIR:-/tmp}"
work="$(mktemp -d "${tmp_base%/}/test-gl-windows-clippy.XXXXXX")"
trap 'rm -rf "${work:?}"' EXIT
OUT_F="${work}/stdout.txt"
ERR_F="${work}/stderr.txt"
LOG_F="${work}/fake.log"
passed=0
failed=0
rc=0

mkdir "${work}/bin"
# 偽の cargo。引数と作業ディレクトリを記録し、FAKE_CARGO_RC で終わる。FAKE_CARGO_FAIL_ON を引数に含む呼び出しは 101。
cat >"${work}/bin/cargo" <<'EOF'
#!/usr/bin/env bash
echo "ARGS: $*" >>"${FAKE_LOG}"
echo "PWD: ${PWD}" >>"${FAKE_LOG}"
if [ -n "${FAKE_CARGO_FAIL_ON:-}" ]; then
  case "$*" in *"${FAKE_CARGO_FAIL_ON}"*) exit 101 ;; esac
fi
exit "${FAKE_CARGO_RC:-0}"
EOF
# 偽の rustup。FAKE_TARGETS（空白区切り）を導入済みの target として 1 行ずつ出す。
cat >"${work}/bin/rustup" <<'EOF'
#!/usr/bin/env bash
[ "$*" = "target list --installed" ] || exit 9
for t in ${FAKE_TARGETS}; do echo "${t}"; done
EOF
chmod +x "${work}/bin/cargo" "${work}/bin/rustup"

# run_fake <導入済みの target> <cargo の終了コード> <args...>
run_fake() {
  local targets="$1" cargo_rc="$2"
  shift 2
  : >"${LOG_F}"
  rc=0
  PATH="${work}/bin:${PATH}" FAKE_CARGO_FAIL_ON="${FAKE_CARGO_FAIL_ON:-}" FAKE_LOG="${LOG_F}" FAKE_TARGETS="${targets}" FAKE_CARGO_RC="${cargo_rc}" \
    "${TOOL}" "$@" >"${OUT_F}" 2>"${ERR_F}" || rc=$?
}

# expect <name> <終了コード> <語>...
expect() {
  local name="$1" want_rc="$2" word ok=1
  shift 2
  if [ "${rc}" -ne "${want_rc}" ]; then
    echo "FAIL ${name}: exit ${rc}, expected ${want_rc}" >&2
    ok=0
  fi
  for word in "$@"; do
    case "${word}" in
      '!'*)
        if grep -q -F -e "${word#!}" -- "${OUT_F}" "${ERR_F}"; then
          echo "FAIL ${name}: unexpected text: ${word#!}" >&2
          ok=0
        fi
        ;;
      *)
        if ! grep -q -F -e "${word}" -- "${OUT_F}" "${ERR_F}"; then
          echo "FAIL ${name}: missing text: ${word}" >&2
          ok=0
        fi
        ;;
    esac
  done
  record "${name}" "${ok}"
}

record() {
  local name="$1" ok="$2"
  if [ "${ok}" -eq 1 ]; then
    passed=$((passed + 1))
  else
    failed=$((failed + 1))
    echo "FAIL ${name}" >&2
  fi
}

# expect_log <name> <1 行の期待>...: 偽の cargo の記録が、渡した行とちょうど一致する。
expect_log() {
  local name="$1" ok=0
  shift
  if [ "$#" -eq 0 ]; then : >"${work}/want.txt"; else printf '%s\n' "$@" >"${work}/want.txt"; fi
  if cmp -s "${work}/want.txt" "${LOG_F}"; then ok=1; fi
  record "${name}" "${ok}"
}

WINDOWS="x86_64-pc-windows-msvc"
ARGS="ARGS: clippy -p fandhe-silicon-contract --target ${WINDOWS} --all-targets --no-default-features --features backend-gl -- -D warnings"
CORE_ARGS="ARGS: clippy -p fandhe-silicon-core --target ${WINDOWS} --all-targets --no-default-features --features ext-interop -- -D warnings"
DX12_ARGS="ARGS: clippy -p fandhe-silicon-contract --target ${WINDOWS} --all-targets --no-default-features --features contract-core,cpu-isa,cpu-ops,backend-dx12-compute -- -D warnings"

# 1. 偽の cargo・rustup: 合格・失敗・前提の不足・誤用。
run_fake "x86_64-unknown-linux-gnu ${WINDOWS}" 0
expect "good" 0 "gl-windows-clippy: passed"
expect_log "good-args" "${ARGS}" "PWD: ${ROOT_DIR}" "${CORE_ARGS}" "PWD: ${ROOT_DIR}" "${DX12_ARGS}" "PWD: ${ROOT_DIR}"
run_fake "${WINDOWS}" 101
expect "clippy-fails" 1 "!gl-windows-clippy: passed"
# 2 組目だけの失敗も、終了コード 1 にする。
FAKE_CARGO_FAIL_ON="fandhe-silicon-core" run_fake "${WINDOWS}" 0
expect "core-clippy-fails" 1 "!gl-windows-clippy: passed"
expect_log "core-clippy-fails-args" "${ARGS}" "PWD: ${ROOT_DIR}" "${CORE_ARGS}" "PWD: ${ROOT_DIR}"
# 3 組目だけの失敗も、終了コード 1 にする。
FAKE_CARGO_FAIL_ON="backend-dx12-compute" run_fake "${WINDOWS}" 0
expect "dx12-clippy-fails" 1 "!gl-windows-clippy: passed"
expect_log "dx12-clippy-fails-args" "${ARGS}" "PWD: ${ROOT_DIR}" "${CORE_ARGS}" "PWD: ${ROOT_DIR}" "${DX12_ARGS}" "PWD: ${ROOT_DIR}"
run_fake "x86_64-unknown-linux-gnu" 0
expect "no-target" 2 "rustup target not installed: ${WINDOWS}" "!gl-windows-clippy: passed"
expect_log "no-target-no-cargo"
# 名前の一部が同じ target を、導入済みと読み違えない。
run_fake "${WINDOWS}-extra" 0
expect "similar-target" 2 "rustup target not installed: ${WINDOWS}"
run_fake "${WINDOWS}" 0 --bogus
expect "unknown-arg" 2 "usage:"
expect_log "unknown-arg-no-cargo"

# 2. 実物: 写しの workspace で実物の cargo を通す。
S="${work}/ws"
mkdir -p "${S}/scripts"
cp "${ROOT_DIR}/Cargo.toml" "${ROOT_DIR}/Cargo.lock" "${ROOT_DIR}/rust-toolchain.toml" "${S}/"
cp -R "${ROOT_DIR}/crates" "${S}/crates"
cp "${TOOL}" "${DIR}/lib.sh" "${S}/scripts/"
WGL_SRC="crates/contract/src/backend_gl/wgl.rs"

run_real() {
  rc=0
  env -u CARGO_TARGET_DIR -u CARGO_BUILD_TARGET_DIR CARGO_NET_OFFLINE=true \
    "${S}/scripts/gl-windows-clippy.sh" >"${OUT_F}" 2>"${ERR_F}" || rc=$?
}

run_real
expect "real-ok" 0 "gl-windows-clippy: passed"

# 陽性対照: Windows でだけコンパイルされる子に、使われない関数と lint の違反を足すと失敗する。
cat "${ROOT_DIR}/${WGL_SRC}" >"${S}/${WGL_SRC}"
printf '\nfn gl_windows_clippy_probe() {}\n' >>"${S}/${WGL_SRC}"
run_real
expect "real-dead-code" 1 "gl_windows_clippy_probe" "!gl-windows-clippy: passed"
cat "${ROOT_DIR}/${WGL_SRC}" >"${S}/${WGL_SRC}"
printf '\npub fn gl_windows_clippy_probe(v: &Vec<u8>) -> bool {\n    v.len() == 0\n}\n' >>"${S}/${WGL_SRC}"
run_real
expect "real-clippy-lint" 1 "len_zero" "!gl-windows-clippy: passed"
# 2 組目の陽性対照: 共通の crate の `#[cfg(windows)]` の欄に、無い型を足すと失敗する（1 組目は通る形に戻してから）。
cat "${ROOT_DIR}/${WGL_SRC}" >"${S}/${WGL_SRC}"
CORE_SRC="crates/core/src/interop.rs"
sed 's/OwnedHandle)>,$/OwnedHandle, GlWindowsClippyProbe)>,/' "${ROOT_DIR}/${CORE_SRC}" >"${S}/${CORE_SRC}"
run_real
expect "real-core-windows-field" 1 "GlWindowsClippyProbe" "!gl-windows-clippy: passed"
# 3 組目の陽性対照: DX12 の compute のモジュールに、使われない関数を足すと失敗する（前の 2 組は通る形に戻してから）。
cat "${ROOT_DIR}/${CORE_SRC}" >"${S}/${CORE_SRC}"
DX12_SRC="crates/contract/src/backend_dx12_compute.rs"
printf '\nfn dx12_windows_clippy_probe() {}\n' >>"${S}/${DX12_SRC}"
run_real
expect "real-dx12-dead-code" 1 "dx12_windows_clippy_probe" "!gl-windows-clippy: passed"

echo "test-gl-windows-clippy: ${passed} passed, ${failed} failed"
if [ "${failed}" -ne 0 ]; then
  exit 1
fi
