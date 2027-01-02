#!/usr/bin/env bash
# gl-target-check.sh の回帰テスト（TASK-2583 のポインタ）。
#
# PATH の先頭に置く偽の cargo で判定・引数・環境変数・出力を確かめ、次に一時 workspace（本体と lib.sh と
# `crates/` の写し）で実物の cargo による全行の検査と、子の `cfg` を 1 行外す陽性対照 2 つを通す。
# 呼び出し元: `make test-gl-target-check`（直接実行も可）、CI の `verify` ジョブ。
# 要るもの: bash・cargo と x86_64-unknown-linux-gnu・x86_64-pc-windows-msvc の target（未導入は失敗にし、
#   skip しない。target は導入しない）。依存が取得済みならネットワーク不要・リポジトリのファイルは変更しない。
#
# 判定は「終了コード + 標準出力 + 標準エラーの部分一致」（先頭が `!` の語は含まれないこと）。
# 途中で止めず、最後に件数を出す。失敗が 1 件でもあれば終了コード 1。bash 3.2 互換。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"
reject_args "$(basename "$0")" "$@"
require_cmd cargo

TOOL="${DIR}/gl-target-check.sh"
# 末尾の `/` を除く（`//` が入ると、偽の cargo が畳んだパスと `work` の確かめが一致しない）。
tmp_base="${TMPDIR:-/tmp}"
work="$(mktemp -d "${tmp_base%/}/test-gl-target-check.XXXXXX")"
trap 'rm -rf "${work:?}"' EXIT
OUT_F="${work}/stdout.txt"
ERR_F="${work}/stderr.txt"
LOG_F="${work}/fake.log"
passed=0
failed=0
rc=0

# 本体の一時ディレクトリを `work` の下に置き、出力の一時パスの確かめが効くようにする。
mkdir "${work}/bin" "${work}/nocargo" "${work}/tmp"

# 偽の cargo。--target・Cargo.toml の feature・src/lib.rs の経路から出力を決め、FAKE_MODE で 1 行だけ変える。
cat >"${work}/bin/cargo" <<'EOF'
#!/usr/bin/env bash
if [ "$1" = fetch ]; then
  echo "FETCH: $*" >>"${FAKE_LOG}"
  if [ "${FAKE_MODE:-good}" = fetch-fails ]; then
    echo "error: failed to download \`fake v0.0.0\`" >&2
    echo "error: failed to read \`${FAKE_ROOT}/Cargo.toml\`" >&2
    exit 101
  fi
  exit 0
fi
echo "ARGS: $*" >>"${FAKE_LOG}"
for v in RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS \
  CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS \
  CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR CARGO_BUILD_TARGET; do
  echo "ENV ${v}=${!v-unset}" >>"${FAKE_LOG}"
done
manifest=""
target=""
prev=""
for a in "$@"; do
  [ "${prev}" = "--manifest-path" ] && manifest="${a}"
  [ "${prev}" = "--target" ] && target="${a}"
  prev="${a}"
done
crate="$(cd "$(dirname "${manifest}")" && pwd)"
if ! cmp -s "${crate}/Cargo.lock" "${FAKE_LOCK}"; then
  echo "error: Cargo.lock missing or differs from the repository one" >&2
  exit 101
fi
grep '^fandhe-silicon-contract = ' "${manifest}" | sed 's/^/MANIFEST: /' >>"${FAKE_LOG}"
feature="$(sed -n 's/^fandhe-silicon-contract = .*features = \["\([^"]*\)"\].*/\1/p' "${manifest}")"
path="$(sed -n 's/^pub use fandhe_silicon_contract::\(.*\);$/\1/p' "${crate}/src/lib.rs")"
case "${target}" in
  x86_64-unknown-linux-gnu) os=linux ;;
  x86_64-pc-windows-msvc) os=windows ;;
  *) os=unknown ;;
esac
mode="${FAKE_MODE:-good}"
row="${os}:${feature}:${path}"

finish_error() {
  echo "error: could not compile \`gl-target-probe\` (lib) due to 1 previous error" >&2
  exit 101
}
private() { echo "error[E0603]: module \`$1\` is private" >&2; }
unresolved() { echo "error[E0432]: unresolved import \`$1\`" >&2; }

if [ "${mode}" = no-target ] || { [ "${mode}" = no-windows-target ] && [ "${os}" = windows ]; }; then
  echo "error[E0463]: can't find crate for \`std\`" >&2
  echo "  = note: the \`${target}\` target may not be installed" >&2
  exit 101
fi
base=fandhe_silicon_contract::backend_gl
case "${mode}/${row}" in
  linux-wgl-passes/linux:backend-gl:backend_gl::wgl) exit 0 ;;
  wrong-code/linux:backend-gl:backend_gl::egl) unresolved egl; finish_error ;;
  wrong-ident/windows:backend-gl:backend_gl::egl) unresolved "${base}::wgl"; finish_error ;;
  short-ident/windows:backend-gl:backend_gl::egl) unresolved "${base}"; finish_error ;;
  two-errors/linux:backend-gl:backend_gl::gl)
    private gl
    echo "error[E0425]: cannot find value \`x\` in this scope" >&2
    finish_error ;;
  no-code/windows:contract-core:backend_gl) finish_error ;;
  pass-row-fails/windows:backend-gl:backend_gl)
    echo "error[E0425]: cannot find value \`boom\` in this scope" >&2
    finish_error ;;
  path-leak/windows:backend-gl:backend_gl)
    echo "error: failed to parse manifest at \`${crate}/Cargo.toml\`" >&2
    echo "error: failed to read \`${FAKE_ROOT}/crates/contract/Cargo.toml\`" >&2
    finish_error ;;
esac
case "${row}" in
  linux:backend-gl:backend_gl | windows:backend-gl:backend_gl) exit 0 ;;
  linux:backend-gl:backend_gl::egl | linux:backend-gl:backend_gl::gl | \
    windows:backend-gl:backend_gl::wgl | windows:backend-gl:backend_gl::gl)
    private "${path#backend_gl::}" ;;
  linux:backend-gl:backend_gl::wgl | windows:backend-gl:backend_gl::egl)
    unresolved "fandhe_silicon_contract::${path}" ;;
  linux:contract-core:backend_gl | windows:contract-core:backend_gl) unresolved "${base}" ;;
  windows:backend-dx12-compute:backend_dx12_compute) exit 0 ;;
  linux:backend-dx12-compute:backend_dx12_compute | windows:contract-core:backend_dx12_compute)
    unresolved "fandhe_silicon_contract::${path}" ;;
  *) echo "error: fake cargo: unexpected input: ${row}" >&2 ;;
esac
finish_error
EOF
chmod +x "${work}/bin/cargo"

# run_tool <本体> <args...>: 一時の領域を `work` の下にして流す。
run_tool() {
  local tool="$1"
  shift
  rc=0
  TMPDIR="${work}/tmp" "${tool}" "$@" >"${OUT_F}" 2>"${ERR_F}" || rc=$?
}

# run_fake <mode> <args...>: 偽の cargo を PATH の先頭に入れて本体を流す。
run_fake() {
  local mode="$1"
  shift
  : >"${LOG_F}"
  PATH="${work}/bin:${PATH}" FAKE_LOG="${LOG_F}" FAKE_MODE="${mode}" FAKE_LOCK="${ROOT_DIR}/Cargo.lock" \
    FAKE_ROOT="${ROOT_DIR}" run_tool "${TOOL}" "$@"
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

# expect <name> <終了コード> <語>...: 出力に一時ディレクトリの絶対パスが無いことも毎回確かめる。
expect() {
  local name="$1" want_rc="$2" word ok=1
  shift 2
  if [ "${rc}" -ne "${want_rc}" ]; then
    echo "FAIL ${name}: exit ${rc}, expected ${want_rc}" >&2
    ok=0
  fi
  if grep -q -F -e "${work}" -- "${OUT_F}" "${ERR_F}"; then
    echo "FAIL ${name}: output contains a temp path" >&2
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

# expect_count <name> <ファイル> <本数> <grep の引数>...: 一致する行の本数が期待と同じ。
expect_count() {
  local name="$1" file="$2" want="$3" got ok=1
  shift 3
  got="$(grep -c "$@" -- "${file}" || :)"
  if [ "${got}" != "${want}" ]; then
    echo "FAIL ${name}: ${got} line(s), expected ${want}" >&2
    ok=0
  fi
  record "${name}" "${ok}"
}

# expect_results <name> <ok の本数> <ng の本数>
expect_results() {
  expect_count "$1-ok-count" "${OUT_F}" "$2" 'result=ok$'
  expect_count "$1-ng-count" "${OUT_F}" "$3" 'result=ng$'
}

L="target=x86_64-unknown-linux-gnu"
W="target=x86_64-pc-windows-msvc"
R_LINUX_MODULE="record: probe=linux_module ${L} features=backend-gl path=backend_gl expect=pass code=-"
R_LINUX_EGL="record: probe=linux_egl ${L} features=backend-gl path=backend_gl::egl expect=fail code=E0603"
R_LINUX_GL="record: probe=linux_gl ${L} features=backend-gl path=backend_gl::gl expect=fail code=E0603"
R_LINUX_WGL="record: probe=linux_wgl ${L} features=backend-gl path=backend_gl::wgl expect=fail code=E0432"
R_LINUX_OFF="record: probe=linux_off ${L} features=contract-core path=backend_gl expect=fail code=E0432"
R_WINDOWS_MODULE="record: probe=windows_module ${W} features=backend-gl path=backend_gl expect=pass code=-"
R_WINDOWS_WGL="record: probe=windows_wgl ${W} features=backend-gl path=backend_gl::wgl expect=fail code=E0603"
R_WINDOWS_GL="record: probe=windows_gl ${W} features=backend-gl path=backend_gl::gl expect=fail code=E0603"
R_WINDOWS_EGL="record: probe=windows_egl ${W} features=backend-gl path=backend_gl::egl expect=fail code=E0432"
R_WINDOWS_OFF="record: probe=windows_off ${W} features=contract-core path=backend_gl expect=fail code=E0432"
R_LINUX_DX12="record: probe=linux_dx12_compute ${L} features=backend-dx12-compute path=backend_dx12_compute expect=fail code=E0432"
R_WINDOWS_DX12="record: probe=windows_dx12_compute ${W} features=backend-dx12-compute path=backend_dx12_compute expect=pass code=-"
R_WINDOWS_DX12_OFF="record: probe=windows_dx12_compute_off ${W} features=contract-core path=backend_dx12_compute expect=fail code=E0432"
NO_ROOT="!${ROOT_DIR}"

# 1. 偽の cargo: 全行 ok と呼び出しの引数。
run_fake good
expect "good" 0 \
  "${R_LINUX_MODULE} result=ok" "${R_LINUX_EGL} result=ok" "${R_LINUX_GL} result=ok" \
  "${R_LINUX_WGL} result=ok" "${R_LINUX_OFF} result=ok" "${R_WINDOWS_MODULE} result=ok" \
  "${R_WINDOWS_WGL} result=ok" "${R_WINDOWS_GL} result=ok" "${R_WINDOWS_EGL} result=ok" \
  "${R_WINDOWS_OFF} result=ok" "${R_LINUX_DX12} result=ok" "${R_WINDOWS_DX12} result=ok" \
  "${R_WINDOWS_DX12_OFF} result=ok" "gl-target-check: all probes passed" "!result=ng" "${NO_ROOT}"
expect_results "good" 13 0
expect_count "args-calls" "${LOG_F}" 13 '^ARGS: '
expect_count "args-check" "${LOG_F}" 13 '^ARGS: check '
expect_count "args-offline" "${LOG_F}" 13 -e '^ARGS: .* --offline '
expect_count "args-manifest" "${LOG_F}" 13 -e '^ARGS: .* --manifest-path '
expect_count "args-linux" "${LOG_F}" 6 -e '^ARGS: .* --target x86_64-unknown-linux-gnu '
expect_count "args-windows" "${LOG_F}" 7 -e '^ARGS: .* --target x86_64-pc-windows-msvc '
expect_count "args-target-dir" "${LOG_F}" 13 -e '^ARGS: .* --target-dir .*/target/gl-target-check$'
expect_count "manifest-no-default" "${LOG_F}" 13 -e '^MANIFEST: .*default-features = false'
expect_count "args-fetch-calls" "${LOG_F}" 1 '^FETCH: '
expect_count "args-fetch" "${LOG_F}" 1 \
  -e '^FETCH: fetch .*--locked .* --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc$'
first="$(head -n 1 "${LOG_F}")"
ok=0
case "${first}" in 'FETCH: '*) ok=1 ;; esac
record "fetch-before-check" "${ok}"

# 2. 偽の cargo: 1 行だけ期待から外れる場面。
# one_ng <mode> <ng になる record 行> <追加の語>...
one_ng() {
  local mode="$1" line="$2"
  shift 2
  run_fake "${mode}"
  expect "${mode}" 1 "${line} result=ng" "1 probe(s) failed" "!all probes passed" "${NO_ROOT}" "$@"
  expect_results "${mode}" 12 1
}
one_ng linux-wgl-passes "${R_LINUX_WGL}"
one_ng wrong-code "${R_LINUX_EGL}"
one_ng wrong-ident "${R_WINDOWS_EGL}"
one_ng short-ident "${R_WINDOWS_EGL}"
one_ng two-errors "${R_LINUX_GL}"
one_ng no-code "${R_WINDOWS_OFF}"
one_ng pass-row-fails "${R_WINDOWS_MODULE}" "error[E0425]: cannot find value \`boom\`"
# 一時パスとリポジトリのパスを含む `error` の行は出さない。
one_ng path-leak "${R_WINDOWS_MODULE}" "error: could not compile" "!failed to parse manifest" "!failed to read"
# TMPDIR の末尾が `/` でも同じ。`//` を畳む mktemp でも効くよう、テンプレートの親の部分をそのまま返す。
mkdir "${work}/shim"
cat >"${work}/shim/mktemp" <<'EOF'
#!/usr/bin/env bash
out="$("${REAL_MKTEMP}" "$@")" || exit 1
printf '%s/%s\n' "${2%/*}" "${out##*/}"
EOF
chmod +x "${work}/shim/mktemp"
real_mktemp="$(command -v mktemp)"
: >"${LOG_F}"
rc=0
REAL_MKTEMP="${real_mktemp}" TMPDIR="${work}/tmp/" PATH="${work}/shim:${work}/bin:${PATH}" FAKE_LOG="${LOG_F}" FAKE_MODE=path-leak \
  FAKE_LOCK="${ROOT_DIR}/Cargo.lock" FAKE_ROOT="${ROOT_DIR}" "${TOOL}" >"${OUT_F}" 2>"${ERR_F}" || rc=$?
expect "path-leak-slash" 1 "${R_WINDOWS_MODULE} result=ng" "1 probe(s) failed" \
  "!failed to parse manifest" "!failed to read" "${NO_ROOT}"

# 3. 偽の cargo: 前提の不足・誤用。
run_fake fetch-fails
expect "fetch-fails" 2 "cargo fetch --locked failed" "failed to download" "!failed to read" "!record:" \
  "!all probes passed" "${NO_ROOT}"
expect_count "fetch-fails-no-check" "${LOG_F}" 0 '^ARGS: '
run_fake no-target
expect "no-target" 2 "target is not installed" "!record:" "!all probes passed" "${NO_ROOT}"
run_fake no-windows-target
expect "no-windows-target" 2 "the x86_64-pc-windows-msvc target is not installed" \
  "!record: probe=windows_" "!all probes passed" "${NO_ROOT}"
expect_results "no-windows-target" 6 0
run_fake good --bogus
expect "unknown-arg" 2 "usage:" "!record:" "${NO_ROOT}"
expect_count "unknown-arg-no-cargo" "${LOG_F}" 0 '^ARGS: '

# 4. 環境の RUSTFLAGS 系・出力先・target は cargo に渡らない。
: >"${LOG_F}"
RUSTFLAGS=zz-sentinel-1 CARGO_ENCODED_RUSTFLAGS=zz-sentinel-2 CARGO_BUILD_RUSTFLAGS=zz-sentinel-3 \
  CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS=zz-sentinel-4 \
  CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=zz-sentinel-5 \
  CARGO_TARGET_DIR=zz-sentinel-6 CARGO_BUILD_TARGET_DIR=zz-sentinel-7 CARGO_BUILD_TARGET=zz-sentinel-8 \
  PATH="${work}/bin:${PATH}" FAKE_LOG="${LOG_F}" FAKE_MODE=good FAKE_LOCK="${ROOT_DIR}/Cargo.lock" \
  FAKE_ROOT="${ROOT_DIR}" run_tool "${TOOL}"
expect "env-unset" 0 "all probes passed" "${NO_ROOT}"
for v in RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS \
  CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS \
  CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR CARGO_BUILD_TARGET; do
  expect_count "env-unset-${v}" "${LOG_F}" 13 -x -e "ENV ${v}=unset"
done
expect_count "env-no-sentinel" "${LOG_F}" 0 -F -e zz-sentinel

# 5. cargo の無い PATH。
ln -s "$(command -v bash)" "${work}/nocargo/bash"
for t in dirname basename env cat grep mkdir mktemp rm cp; do
  p="$(command -v "${t}")"
  ln -s "${p}" "${work}/nocargo/${t}"
done
rc=0
TMPDIR="${work}/tmp" PATH="${work}/nocargo" "$(command -v bash)" "${TOOL}" >"${OUT_F}" 2>"${ERR_F}" || rc=$?
expect "no-cargo" 2 "required command not found" "!record:" "${NO_ROOT}"

# 6. Cargo.toml の path に埋められないリポジトリのパス。
Q="${work}/q\"uote"
mkdir -p "${Q}/scripts"
cp "${TOOL}" "${DIR}/lib.sh" "${Q}/scripts/"
run_fake_q() {
  : >"${LOG_F}"
  PATH="${work}/bin:${PATH}" FAKE_LOG="${LOG_F}" run_tool "${Q}/scripts/gl-target-check.sh"
}
run_fake_q
expect "quoted-path" 2 "cannot be embedded" "!record:" "${NO_ROOT}"
expect_count "quoted-path-no-cargo" "${LOG_F}" 0 '^ARGS: '

# ここまでの全実行で、本体の一時ディレクトリが残っていない。
left=0
[ -z "$(ls -A "${work}/tmp")" ] && left=1
record "temp-removed" "${left}"

# 7. 実物: 写しの workspace で実物の cargo を通す。
S="${work}/ws"
mkdir -p "${S}/scripts"
cp "${ROOT_DIR}/Cargo.toml" "${ROOT_DIR}/Cargo.lock" "${ROOT_DIR}/rust-toolchain.toml" "${S}/"
cp -R "${ROOT_DIR}/crates" "${S}/crates"
cp "${TOOL}" "${DIR}/lib.sh" "${S}/scripts/"
REAL="${S}/scripts/gl-target-check.sh"
GL_SRC="crates/contract/src/backend_gl.rs"

run_tool "${REAL}"
expect "real-all-ok" 0 "gl-target-check: all probes passed" "!result=ng"
expect_results "real-all-ok" 13 0

# 陽性対照: 写しの `cfg` を 1 行外すと、もう片方の target でその子が現れる行だけが ng になる。
# positive_control <name> <外す行> <ng になる record 行>
positive_control() {
  local name="$1" gate="$2" line="$3" n ok=1
  cp "${ROOT_DIR}/${GL_SRC}" "${S}/${GL_SRC}"
  n="$(grep -c -F -x -e "${gate}" -- "${S}/${GL_SRC}" || :)"
  [ "${n}" = 1 ] || ok=0
  record "${name}-gate-line" "${ok}"
  grep -v -F -x -e "${gate}" -- "${ROOT_DIR}/${GL_SRC}" >"${S}/${GL_SRC}" || :
  run_tool "${REAL}"
  expect "${name}" 1 "${line} result=ng" "1 probe(s) failed" "!all probes passed"
  expect_results "${name}" 12 1
}
positive_control real-egl-ungated '#[cfg(not(target_os = "windows"))]' "${R_WINDOWS_EGL}"
positive_control real-wgl-ungated '#[cfg(any(target_os = "windows", test))]' "${R_LINUX_WGL}"

echo "test-gl-target-check: ${passed} passed, ${failed} failed"
if [ "${failed}" -ne 0 ]; then
  exit 1
fi
