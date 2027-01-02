#!/usr/bin/env bash
# GL の背後実装のモジュールの target ごとの型検査（TASK-2583 のポインタ）。DX12 の compute のモジュールの条件も照らす
# （TASK-234 のポインタ）。
#
# Linux と Windows の 2 つの target で、行ごとに一時の crate を `cargo check` し、
# `use` できる経路・private の経路・解決できない経路が期待どおりかを照らす。型検査だけでリンクしない。
# 試験の表は `probe_table` の 1 か所。一時の crate は `mktemp -d` の下に作って終了時に消す。
# cargo の出力先は `target/gl-target-check` だけで、ソースは変更しない。
#
# 呼び出し元: `make gl-target-check`、CI の `verify` ジョブ。
# 要るもの: bash・cargo・env・cp・cat・grep・mkdir・mktemp と、2 つの target
#   （x86_64-unknown-linux-gnu・x86_64-pc-windows-msvc）。target は導入しない。
#   依存の取得（`cargo fetch --locked`）のため、取得済みでない環境ではネットワークが要る。
#
# 使い方: scripts/gl-target-check.sh（引数なし）
# 終了コード:
#   0: 全行 ok
#   1: どれかの行が ng（途中で止めず全行を流す）
#   2: 誤用・前提の不足（cargo が無い・target が未導入・埋め込めないリポジトリのパス・`cargo fetch --locked` の失敗）
# 出力: 行ごとに標準出力へ
#   `record: probe=<名前> target=<target> features=<feature> path=<経路> expect=<pass|fail> code=<コード|-> result=<ok|ng>`、
#   全行 ok なら最後に `gl-target-check: all probes passed`。ng の理由は標準エラー（cargo の `error` の行）。
#
# bash 3.2 互換（mapfile・連想配列を使わない）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

reject_args "$(basename "$0")" "$@"
require_cmd cargo || exit 2

LINUX="x86_64-unknown-linux-gnu"
WINDOWS="x86_64-pc-windows-msvc"
CRATE="fandhe_silicon_contract"

# 試験の表。列は `名前|target|feature|経路|期待|コード|識別子`。
probe_table() {
  cat <<TABLE
linux_module|${LINUX}|backend-gl|backend_gl|pass|-|-
linux_egl|${LINUX}|backend-gl|backend_gl::egl|fail|E0603|egl
linux_gl|${LINUX}|backend-gl|backend_gl::gl|fail|E0603|gl
linux_wgl|${LINUX}|backend-gl|backend_gl::wgl|fail|E0432|${CRATE}::backend_gl::wgl
linux_off|${LINUX}|contract-core|backend_gl|fail|E0432|${CRATE}::backend_gl
linux_dx12_compute|${LINUX}|backend-dx12-compute|backend_dx12_compute|fail|E0432|${CRATE}::backend_dx12_compute
windows_module|${WINDOWS}|backend-gl|backend_gl|pass|-|-
windows_wgl|${WINDOWS}|backend-gl|backend_gl::wgl|fail|E0603|wgl
windows_gl|${WINDOWS}|backend-gl|backend_gl::gl|fail|E0603|gl
windows_egl|${WINDOWS}|backend-gl|backend_gl::egl|fail|E0432|${CRATE}::backend_gl::egl
windows_off|${WINDOWS}|contract-core|backend_gl|fail|E0432|${CRATE}::backend_gl
windows_dx12_compute|${WINDOWS}|backend-dx12-compute|backend_dx12_compute|pass|-|-
windows_dx12_compute_off|${WINDOWS}|contract-core|backend_dx12_compute|fail|E0432|${CRATE}::backend_dx12_compute
TABLE
}

# 生成する Cargo.toml の path の文字列に埋めるので、壊す文字は先に断る。
case "${ROOT_DIR}" in
  *'"'* | *\\* | *$'\n'*)
    echo "error: the repository path contains a character that cannot be embedded in Cargo.toml" >&2
    exit 2
    ;;
esac

# 末尾の `/` を除く（`//` が入ると、出力の一時パスの除外が一致しない）。
tmp_base="${TMPDIR:-/tmp}"
work="$(mktemp -d "${tmp_base%/}/gl-target-check.XXXXXX")"
trap 'rm -rf "${work:?}"' EXIT

# toolchain を rust-toolchain.toml にそろえる。
cd "${ROOT_DIR}"
probe_table >"${work}/table"

# 片方の target でだけ要る依存は、ほかの検査では取得されないことがある。2 つの target の依存を先に取得し、下の check は --offline で流す。
if ! cargo fetch --color never --locked --manifest-path "${ROOT_DIR}/Cargo.toml" \
  --target "${LINUX}" --target "${WINDOWS}" >"${work}/fetch.out" 2>&1; then
  echo "error: cargo fetch --locked failed" >&2
  grep '^error' "${work}/fetch.out" | grep -v -F -e "${work}" -e "${ROOT_DIR}" >&2 || :
  exit 2
fi

failures=0
while IFS='|' read -r name target feature path expect code ident; do
  crate="${work}/${name}"
  mkdir -p "${crate}/src"
  {
    echo "[package]"
    echo "name = \"gl-target-probe\""
    echo 'version = "0.0.0"'
    echo 'edition = "2024"'
    echo 'publish = false'
    echo
    echo "[dependencies]"
    echo "fandhe-silicon-contract = { path = \"${ROOT_DIR}/crates/contract\", default-features = false, features = [\"${feature}\"] }"
    echo
    echo "[workspace]"
  } >"${crate}/Cargo.toml"
  echo "pub use ${CRATE}::${path};" >"${crate}/src/lib.rs"
  # 依存の版はリポジトリの Cargo.lock のまま使う（--offline で registry を引かない）。
  cp "${ROOT_DIR}/Cargo.lock" "${crate}/Cargo.lock"

  out="${work}/out.${name}"
  log "cargo check --target ${target} (probe=${name} features=${feature})"
  rc=0
  # 利用者の環境の RUSTFLAGS 系・出力先・target は引き継がない。色は照合のために切る。
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS \
    -u CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS \
    -u CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS \
    -u CARGO_TARGET_DIR -u CARGO_BUILD_TARGET_DIR -u CARGO_BUILD_TARGET \
    cargo check --color never --offline --manifest-path "${crate}/Cargo.toml" \
    --target "${target}" --target-dir "${ROOT_DIR}/target/gl-target-check" >"${out}" 2>&1 || rc=$?

  # target が無いときは行を判定せず止める（fail の行を合格にしない）。
  if grep -q -F 'may not be installed' "${out}"; then
    echo "error: the ${target} target is not installed (rustup target add ${target})" >&2
    exit 2
  fi

  result="ng"
  if [ "${expect}" = "pass" ]; then
    if [ "${rc}" -eq 0 ]; then result="ok"; fi
  elif [ "${rc}" -ne 0 ]; then
    # `^error\[` の行数と、その行の先頭のコード・識別子を照らす。
    count="$(grep -c '^error\[' "${out}" || :)"
    if [ "${count}" -eq 1 ]; then
      line="$(grep '^error\[' "${out}")"
      case "${line}" in
        "error[${code}]:"*"\`${ident}\`"*) result="ok" ;;
      esac
    fi
  fi

  if [ "${result}" = "ng" ]; then
    failures=$((failures + 1))
    # 一時パスを含みうる行は出さず、`error` で始まる行だけを出す。
    grep '^error' "${out}" | grep -v -F -e "${work}" -e "${ROOT_DIR}" >&2 || :
  fi
  echo "record: probe=${name} target=${target} features=${feature} path=${path} expect=${expect} code=${code} result=${result}"
done <"${work}/table"

if [ "${failures}" -ne 0 ]; then
  echo "gl-target-check: ${failures} probe(s) failed" >&2
  exit 1
fi
echo "gl-target-check: all probes passed"
