#!/usr/bin/env bash
# `scripts/build-profiles.sh` の分担（`--shard`）に漏れ・重複・空が無く、CI が ubuntu と macOS の両方で全部の分担を呼ぶことを確かめる。
# 呼び出し元: `make build-profiles-shard-check`、CI の `verify` ジョブ、回帰テスト `scripts/test-build-profiles-shard-check.sh`。
#
# 使い方: scripts/build-profiles-shard-check.sh [--root <dir>]
#   --root: 調べる木（`Makefile`・`scripts/build-profiles.sh`・`.github/workflows/ci.yml`）の差し替え（回帰テスト用）。
# 終了コード: 0 合格 / 1 違反 / 2 誤用・前提の不足（成功扱いにしない）
#
# 偽の cargo と rustup を PATH の先頭に置き、`make build-profiles` と `make build-profiles-shard-<n>` を実際に流して、
# cargo の呼び出し（引数と CARGO_ENCODED_RUSTFLAGS）を記録して突き合わせる。何もビルドしない。`cargo metadata` は
# 出力先を問い合わせるだけで検査ではないので数えない。
#   S1 全部の実行に同じ呼び出しが 2 回無い
#   S2 どの分担も 1 件以上を流す
#   S3 分担を合わせた呼び出しが、全部の実行の呼び出しと過不足なく一致する
#   S4 ci.yml の `run: make build-profiles-shard-<n>` を呼ぶジョブの `runs-on` ごとに数え、`ubuntu-latest` と `macos-latest` の
#      それぞれが 1..SHARD_COUNT を各 1 回だけ呼ぶ（ほかの番号・ほかの `runs-on`・`runs-on` が読めないジョブの呼び出しは無い）
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

usage() {
  echo "usage: $(basename "$0") [--root <dir>]" >&2
  exit 2
}

root="${ROOT_DIR}"
if [ "$#" -ne 0 ]; then
  { [ "$#" -eq 2 ] && [ "$1" = "--root" ] && [ -d "$2" ]; } || usage
  root="$(cd "$2" && pwd)"
fi
require_cmd make || exit 2
require_cmd python3 || exit 2

script="${root}/scripts/build-profiles.sh"
workflow="${root}/.github/workflows/ci.yml"
for f in "${root}/Makefile" "${script}" "${workflow}"; do
  [ -f "${f}" ] || {
    echo "error: missing input file: ${f#"${root}/"}" >&2
    exit 2
  }
done
count="$(sed -n 's/^readonly SHARD_COUNT=\([0-9][0-9]*\)$/\1/p' "${script}")"
if ! [[ "${count}" =~ ^[2-9]$ ]]; then
  echo "error: expected exactly 1 'readonly SHARD_COUNT=<2..9>' line in build-profiles.sh" >&2
  exit 2
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/build-profiles-shard-check.XXXXXX")"
trap 'rm -rf "${work:?}"' EXIT
mkdir "${work}/bin"

cat >"${work}/bin/cargo" <<'FAKE'
#!/usr/bin/env bash
if [ "${1:-}" = metadata ]; then
  printf '{"target_directory":"%s"}\n' "${SHARD_CHECK_TARGET_DIR}"
  exit 0
fi
{
  printf '%q ' "CARGO_ENCODED_RUSTFLAGS=${CARGO_ENCODED_RUSTFLAGS:-}" "$@"
  printf '\n'
} >>"${SHARD_CHECK_LOG}"
# wasm-abi の手順が確かめる成果物（wasm の先頭 4 バイトだけ）を置く。
prev=""
for a in "$@"; do
  if [ "${1:-}" = build ] && [ "${prev}" = "--target-dir" ]; then
    mkdir -p "${a}/wasm32-unknown-unknown/release"
    printf '\000asm' >"${a}/wasm32-unknown-unknown/release/fandhe_silicon_wasm_abi.wasm"
  fi
  prev="${a}"
done
FAKE
cat >"${work}/bin/rustup" <<'FAKE'
#!/usr/bin/env bash
echo wasm32-unknown-unknown
FAKE
chmod +x "${work}/bin/cargo" "${work}/bin/rustup"

# collect <target> <log-name>: make のターゲットを偽の道具で流し、呼び出しを記録する。
collect() {
  : >"${work}/$2"
  if ! env SHARD_CHECK_LOG="${work}/$2" SHARD_CHECK_TARGET_DIR="${work}/target" PATH="${work}/bin:${PATH}" \
    make --no-print-directory -C "${root}" "$1" >"${work}/out" 2>&1; then
    cat "${work}/out" >&2
    echo "FAILED: make $1 failed with the fake cargo" >&2
    exit 1
  fi
}

status=0
fail() {
  echo "violation: $1" >&2
  status=1
}

collect build-profiles all
[ -s "${work}/all" ] || fail "S2 'make build-profiles' ran no cargo command"
dup="$(LC_ALL=C sort "${work}/all" | uniq -d)"
[ -z "${dup}" ] || fail "S1 duplicated cargo command: ${dup}"

: >"${work}/union"
n=1
while [ "${n}" -le "${count}" ]; do
  collect "build-profiles-shard-${n}" "shard.${n}"
  [ -s "${work}/shard.${n}" ] || fail "S2 shard ${n} ran no cargo command"
  cat "${work}/shard.${n}" >>"${work}/union"
  echo "record: shard=${n} cargo_commands=$(wc -l <"${work}/shard.${n}" | tr -d ' ')"
  n=$((n + 1))
done
echo "record: all cargo_commands=$(wc -l <"${work}/all" | tr -d ' ')"

LC_ALL=C sort "${work}/all" >"${work}/all.sorted"
LC_ALL=C sort "${work}/union" >"${work}/union.sorted"
if ! cmp -s "${work}/all.sorted" "${work}/union.sorted"; then
  diff "${work}/all.sorted" "${work}/union.sorted" >&2 || :
  fail "S3 the shards together differ from 'make build-profiles' ('<' missing, '>' duplicated or extra)"
fi

# ジョブ ID の行（2 字下げ）で runs-on を忘れ、そのジョブの `runs-on:`（4 字下げ）を覚えて、呼び出しを「runner 番号」の行にする。
# matrix・配列・`runs-on` より前の呼び出しは期待の行に一致しないので違反になる。コメントの行は先頭が # なので当たらない。
called="$(awk '
  /^  [A-Za-z0-9_-]+:[[:space:]]*(#.*)?$/ { runner = "unknown" }
  /^    runs-on:/ { runner = $2 }
  /^[[:space:]]*run:[[:space:]]*make build-profiles-shard-[0-9]+[[:space:]]*$/ {
    n = $NF
    sub(/^.*-/, "", n)
    print (runner == "" ? "unknown" : runner), n
  }
' "${workflow}" | LC_ALL=C sort)"
expected="$(for runner in macos-latest ubuntu-latest; do
  seq 1 "${count}" | sed "s/^/${runner} /"
done)"
[ "${called}" = "${expected}" ] ||
  fail "S4 ci.yml must run each of shards 1..${count} exactly once on each of ubuntu-latest and macos-latest (found: $(echo "${called}" | tr '\n' ',' ))"

[ "${status}" -eq 0 ] || exit 1
echo "ok: build-profiles shards cover every command exactly once (${count} shards)"
