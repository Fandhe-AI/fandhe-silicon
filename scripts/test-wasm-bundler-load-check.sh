#!/usr/bin/env bash
# wasm-bundler-load-check.sh の回帰テスト（TASK-249 のポインタ）。
# 本体は一時ディレクトリの仮のリポジトリへ写して流し、node・cargo・rustc・wasm-bindgen は偽のコマンドを PATH の先頭に入れて差し替える。
# 偽の node は合成の結果のファイルを書き出すので、判定の全経路をネットワークなしで確かめられる。
# wasm/node/bundler/ の observe.mjs・entry.mjs は本物の node で偽の glue を読ませ、wasm/node/load-web.mjs の結果と比べる。
# 呼び出し元: `make test-wasm-bundler-load-check`（直接実行も可）。
#
# 判定は「終了コード + 標準出力・標準エラーの部分一致（先頭が ! の語は含まれないこと）」で行う。
# 期待値を緩めない。途中で止めず、最後に件数を出す。リポジトリのファイルは変更しない。
# bash 3.2 互換（mapfile・連想配列・空配列の "${arr[@]}" を使わない）。
# 偽のコマンドの本文と、展開させない合成の値を単引用符で書くため。
# shellcheck disable=SC2016
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"
reject_args "$(basename "$0")" "$@"

require_cmd python3
require_cmd node

BUNDLER_SRC="${ROOT_DIR}/wasm/node/bundler"
LOAD_WEB="${ROOT_DIR}/wasm/node/load-web.mjs"
# 偽の bin を PATH に入れる前に本物を控える。
REAL_NODE="$(command -v node)"

work="$(mktemp -d "${TMPDIR:-/tmp}/test-wasm-bundler-load-check.XXXXXX")"
trap 'rm -rf "${work:?}"' EXIT
OUT_F="${work}/stdout.txt"
ERR_F="${work}/stderr.txt"
bin="${work}/bin"
res="${work}/results"
mkdir -p "${bin}" "${res}"
passed=0
failed=0
rc=0

unset FAKE_NODE_VERSION FAKE_BUNDLE_FAIL FAKE_BUNDLE_NOFILE FAKE_RUN_FAIL

COMBOS="release-scalar release-simd128 wasm-size-scalar wasm-size-simd128"
PKGVER="$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["dependencies"]["@rspack/core"])' "${BUNDLER_SRC}/package.json")"

# ---- 偽の node ----
# `--version` は版を返す。`*/build.mjs <wasm_glue.js> <出力>` は束ね、`*/bundle.cjs <結果>` は流す呼び出しとして扱う。
export FAKE_LOG="${work}/calls.log"
export FAKE_RESULTS_DIR="${res}"
printf '#!/bin/sh\n%s\n' 'if [ "$1" = "--version" ]; then echo "${FAKE_NODE_VERSION:-v24.13.0}"; exit 0; fi
case "$1" in
*/build.mjs)
  combo="$(basename "$(dirname "$(dirname "$2")")")"
  echo "bundle $combo" >>"$FAKE_LOG"
  [ "${FAKE_BUNDLE_FAIL:-}" != "$combo" ] || exit 1
  mkdir -p "$3"
  [ "${FAKE_BUNDLE_NOFILE:-}" = "$combo" ] || echo "// fake bundle" >"$3/bundle.cjs"
  exit 0 ;;
*/bundle.cjs)
  combo="$(basename "$(dirname "$1")")"
  echo "run $combo" >>"$FAKE_LOG"
  [ "${FAKE_RUN_FAIL:-}" != "$combo" ] || exit 3
  if [ -f "$FAKE_RESULTS_DIR/$combo.json" ]; then cp "$FAKE_RESULTS_DIR/$combo.json" "$2"
  elif [ -f "$FAKE_RESULTS_DIR/default.json" ]; then cp "$FAKE_RESULTS_DIR/default.json" "$2"; fi
  exit 0 ;;
esac
exit 9' >"${bin}/node"
chmod +x "${bin}/node"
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

# check <名前> <0 なら成功>: 静的な性質の確認。
check() {
  if [ "$2" = "0" ]; then pass "$1"; else fail "$1" "check failed"; fi
}

# 最小 PATH: 指定したコマンドだけを symlink した bin。
mkbin() {
  local d="$1" c p
  shift
  mkdir -p "${d}"
  for c in "$@"; do
    p="$(command -v "${c}")"
    ln -sf "${p}" "${d}/${c}"
  done
}

# ---- 仮のリポジトリ ----
# 本体は lib.sh の位置からリポジトリのルートを決めるので、本体・lib.sh・道具の置き場の写しを持つ仮のリポジトリから流す。

pristine="${work}/pristine"
mkdir -p "${pristine}/scripts" "${pristine}/wasm/node/bundler/node_modules/@rspack/core" "${pristine}/wasm/crates/glue"
cp "${DIR}/wasm-bundler-load-check.sh" "${DIR}/lib.sh" "${pristine}/scripts/"
chmod +x "${pristine}/scripts/wasm-bundler-load-check.sh"
cp "${BUNDLER_SRC}/package.json" "${BUNDLER_SRC}/package-lock.json" "${BUNDLER_SRC}/build.mjs" "${BUNDLER_SRC}/entry.mjs" "${BUNDLER_SRC}/observe.mjs" "${pristine}/wasm/node/bundler/"
printf '{"version":"%s"}\n' "${PKGVER}" >"${pristine}/wasm/node/bundler/node_modules/@rspack/core/package.json"
cp "${ROOT_DIR}/wasm/crates/glue/Cargo.toml" "${pristine}/wasm/crates/glue/"
check "p0 script is the real one" "$(cmp -s "${DIR}/wasm-bundler-load-check.sh" "${pristine}/scripts/wasm-bundler-load-check.sh" && echo 0 || echo 1)"

n=0
repo=""
# newrepo: 仮のリポジトリの写しを新しく作り、パスを repo に入れる。
newrepo() {
  n=$((n + 1))
  repo="${work}/repo${n}"
  cp -R "${pristine}" "${repo}"
}

# w <引数...>: repo の本体を実行し rc・標準出力・標準エラーを控える。
w() {
  rc=0
  : >"${FAKE_LOG}"
  "${BASH}" "${repo}/scripts/wasm-bundler-load-check.sh" "$@" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
}

# ---- 入力の fixture ----

# newfix: 4 組そろった入力を新しいディレクトリに作り、パスを fx に入れる。
fx=""
newfix() {
  n=$((n + 1))
  fx="${work}/fix${n}"
  local c
  for c in ${COMBOS}; do
    mkdir -p "${fx}/${c}/bundler"
    echo "// fake glue" >"${fx}/${c}/bundler/wasm_glue.js"
    echo "// fake bg" >"${fx}/${c}/bundler/wasm_glue_bg.js"
    echo "wasm" >"${fx}/${c}/bundler/wasm_glue_bg.wasm"
  done
}

# setres <json> [組...]: 組が無ければ default.json、あればその組の結果だけを書く。
setres() {
  local json="$1" c
  shift
  rm -f "${res}"/*.json
  if [ "$#" -eq 0 ]; then
    printf '%s\n' "${json}" >"${res}/default.json"
  else
    for c in "$@"; do printf '%s\n' "${json}" >"${res}/${c}.json"; done
  fi
}

ALL7='"gemm_scalar","gemm_simd","topk_scalar","topk_simd","elementwise_scalar","elementwise_simd","detect_isa_bits"'
setres_isa() {
  # setres_isa <scalar の値> <simd128 の値>: detect_isa_bits だけが在る結果。
  rm -f "${res}"/*.json
  printf '{"init":"ok","exports":["detect_isa_bits"],"detect_isa_bits":%s}\n' "$1" >"${res}/release-scalar.json"
  printf '{"init":"ok","exports":["detect_isa_bits"],"detect_isa_bits":%s}\n' "$1" >"${res}/wasm-size-scalar.json"
  printf '{"init":"ok","exports":["detect_isa_bits"],"detect_isa_bits":%s}\n' "$2" >"${res}/release-simd128.json"
  printf '{"init":"ok","exports":["detect_isa_bits"],"detect_isa_bits":%s}\n' "$2" >"${res}/wasm-size-simd128.json"
}

ITEMS10="gemm-scalar-1 gemm-scalar-2 gemm-simd-1 gemm-simd-2 topk-scalar topk-simd elementwise-scalar-relu elementwise-scalar-add elementwise-simd-relu elementwise-simd-add"
# mkcalls <項目の名前=値>...: 10 項目すべてが 0 の calls の本文を作り、指定の項目だけ値を替える（値は JSON のまま）。
mkcalls() {
  local it ov v out=""
  for it in ${ITEMS10}; do
    v=0
    for ov in "$@"; do
      if [ "${ov%%=*}" = "${it}" ]; then v="${ov#*=}"; fi
    done
    out="${out}${out:+,}\"${it}\":${v}"
  done
  printf '%s' "${out}"
}
# setres_all <scalar の calls の本文> <simd128 の calls の本文>: 7 名がそろう結果を 4 組に書く。
setres_all() {
  rm -f "${res}"/*.json
  printf '{"init":"ok","exports":[%s],"detect_isa_bits":0,"calls":{%s}}\n' "${ALL7}" "$1" >"${res}/release-scalar.json"
  printf '{"init":"ok","exports":[%s],"detect_isa_bits":0,"calls":{%s}}\n' "${ALL7}" "$1" >"${res}/wasm-size-scalar.json"
  printf '{"init":"ok","exports":[%s],"detect_isa_bits":1,"calls":{%s}}\n' "${ALL7}" "$2" >"${res}/release-simd128.json"
  printf '{"init":"ok","exports":[%s],"detect_isa_bits":1,"calls":{%s}}\n' "${ALL7}" "$2" >"${res}/wasm-size-simd128.json"
}
ZERO10="$(mkcalls)"

count_eq() {
  # count_eq <パターン> <ファイル> <件数>: 0 なら一致。
  [ "$(grep -c -e "$1" "$2" || true)" = "$3" ] && echo 0 || echo 1
}

# ---- 判定 ----

newrepo
newfix

# 1. 7 名とも無い
setres '{"init":"ok","exports":[]}'
w --from-dir "${fx}"
expect "1 no exports" 1 "summary: combos=4 items=44 ok=0 ng=0 not-run=44" "reason=missing-export" "FAILED:"
check "1 44 missing-export rows" "$(count_eq 'reason=missing-export' "${OUT_F}" 44)"
check "1 bundle and run once per combo" "$([ "$(grep -c '^bundle ' "${FAKE_LOG}")" = 4 ] && [ "$(grep -c '^run ' "${FAKE_LOG}")" = 4 ] && echo 0 || echo 1)"
check "1 one tool line" "$(count_eq '^tool: ' "${OUT_F}" 1)"
check "1 tool line first" "$([ "$(head -n 1 "${OUT_F}")" = "tool: bundler=@rspack/core version=${PKGVER} node=v24.13.0" ] && echo 0 || echo 1)"
check "1 init rows say bundler" "$(count_eq '^init: combo=.* target=bundler result=ok$' "${OUT_F}" 4)"

# 2. detect_isa_bits だけが在り値が合う
setres_isa 0 1
w --from-dir "${fx}"
expect "2 isa values match" 1 "summary: combos=4 items=44 ok=4 ng=0 not-run=40" "item: combo=release-scalar item=detect-isa-bits export=detect_isa_bits label=ok value=0" "item: combo=wasm-size-simd128 item=detect-isa-bits export=detect_isa_bits label=ok value=1"

# 3. 値が合わない
setres_isa 1 1
w --from-dir "${fx}"
expect "3 isa mismatch" 1 "item: combo=release-scalar item=detect-isa-bits export=detect_isa_bits label=ng value=1" "ok=2 ng=2"
setres_isa 0 3
w --from-dir "${fx}"
expect "3b simd128 returns 3" 1 "item: combo=release-simd128 item=detect-isa-bits export=detect_isa_bits label=ng value=3" "ok=2 ng=2"
setres_isa 0 0
w --from-dir "${fx}"
expect "3c simd128 returns 0" 1 "item: combo=wasm-size-simd128 item=detect-isa-bits export=detect_isa_bits label=ng value=0" "ok=2 ng=2"
setres_isa 2 1
w --from-dir "${fx}"
expect "3d scalar returns 2" 1 "item: combo=wasm-size-scalar item=detect-isa-bits export=detect_isa_bits label=ng value=2" "ok=2 ng=2"

# 4. call-failed
setres_isa '"call-failed"' '"call-failed"'
w --from-dir "${fx}"
expect "4 call-failed" 1 "label=ng reason=call-failed" "ng=4"

# 5. 7 名とも在り、計算の 10 項目の戻りがどれも 0 で detect_isa_bits も合う
setres_all "${ZERO10}" "${ZERO10}"
w --from-dir "${fx}"
expect "5 all exports present" 0 "summary: combos=4 items=44 ok=44 ng=0 not-run=0" "item: combo=release-scalar item=gemm-scalar-1 export=gemm_scalar label=ok value=0" "!FAILED:"
check "5 forty-four ok rows" "$(count_eq 'label=ok' "${OUT_F}" 44)"
check "5 one tool line" "$(count_eq '^tool: ' "${OUT_F}" 1)"

# 5b. 1 項目が 1
setres_all "$(mkcalls gemm-scalar-1=1)" "${ZERO10}"
w --from-dir "${fx}"
expect "5b one item returns 1" 1 "item: combo=release-scalar item=gemm-scalar-1 export=gemm_scalar label=ng value=1" "ok=42 ng=2 not-run=0" "FAILED:"

# 5c. call-failed
setres_all "${ZERO10}" "$(mkcalls 'topk-simd="call-failed"')"
w --from-dir "${fx}"
expect "5c one item call-failed" 1 "item: combo=release-simd128 item=topk-simd export=topk_simd label=ng reason=call-failed" "ok=42 ng=2 not-run=0"

# 5d. 一部の export だけ在る
setres '{"init":"ok","exports":["gemm_scalar","detect_isa_bits"],"detect_isa_bits":0,"calls":{"gemm-scalar-1":0,"gemm-scalar-2":0}}' release-scalar wasm-size-scalar
printf '{"init":"ok","exports":["gemm_scalar","detect_isa_bits"],"detect_isa_bits":1,"calls":{"gemm-scalar-1":0,"gemm-scalar-2":0}}\n' >"${res}/release-simd128.json"
cp "${res}/release-simd128.json" "${res}/wasm-size-simd128.json"
w --from-dir "${fx}"
expect "5d partial exports" 1 "summary: combos=4 items=44 ok=12 ng=0 not-run=32" "item: combo=release-scalar item=gemm-scalar-2 export=gemm_scalar label=ok value=0" "item: combo=release-scalar item=gemm-simd-1 export=gemm_simd label=not-run reason=missing-export"

# 5e. 壊れた calls
for case_json in \
  '{"init":"ok","exports":["gemm_scalar"]}' \
  '{"init":"ok","exports":[],"calls":{}}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":{"gemm-scalar-1":0}}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":{"gemm-scalar-1":0,"gemm-scalar-2":0,"gemm-simd-1":0}}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":{"gemm-scalar-1":0,"bogus":0}}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":[]}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":{"gemm-scalar-1":-1,"gemm-scalar-2":0}}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":{"gemm-scalar-1":true,"gemm-scalar-2":0}}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":{"gemm-scalar-1":0.5,"gemm-scalar-2":0}}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":{"gemm-scalar-1":4294967296,"gemm-scalar-2":0}}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":{"gemm-scalar-1":"0","gemm-scalar-2":0}}' \
  '{"init":"ok","exports":["gemm_scalar"],"calls":{"gemm-scalar-1":null,"gemm-scalar-2":0}}'; do
  setres "${case_json}"
  w --from-dir "${fx}"
  expect "5e broken calls ${case_json}" 2 "error:" "!summary:" "!tool:"
done

# 6. 壊れた結果
for case_json in \
  'not json' \
  '[]' \
  '{"init":"weird"}' \
  '{"init":"ok","exports":[1]}' \
  '{"init":"ok","exports":["detect_isa_bits"]}' \
  '{"init":"ok","exports":[],"detect_isa_bits":0}' \
  '{"init":"ok","exports":["detect_isa_bits"],"detect_isa_bits":-1}' \
  '{"init":"ok","exports":["detect_isa_bits"],"detect_isa_bits":true}' \
  '{"init":"ok","exports":[],"extra":1}' \
  '{"init":"failed","exports":[]}' \
  '{"init":"ok","exports":["gemm_scalar","gemm_scalar"]}' \
  '{"init":"ok","exports":["roundtrip_f32"]}'; do
  setres "${case_json}"
  w --from-dir "${fx}"
  expect "6 broken result ${case_json}" 2 "error:" "!summary:" "!tool:"
done

# 7. 束ね・実行の失敗
setres '{"init":"ok","exports":[]}'
FAKE_BUNDLE_FAIL=release-simd128 w --from-dir "${fx}"
expect "7a bundle failed" 1 "init: combo=release-simd128 target=bundler result=not-run reason=bundle-failed" "item: combo=release-simd128 item=topk-simd export=topk_simd label=not-run reason=bundle-failed" "summary: combos=4 items=44 ok=0 ng=0 not-run=44"
check "7a twelve bundle-failed lines" "$(count_eq 'combo=release-simd128 .*reason=bundle-failed' "${OUT_F}" 12)"
check "7a run skipped for the failed combo" "$(grep -q 'run release-simd128' "${FAKE_LOG}" && echo 1 || echo 0)"
FAKE_BUNDLE_NOFILE=wasm-size-scalar w --from-dir "${fx}"
expect "7b no bundle file" 1 "init: combo=wasm-size-scalar target=bundler result=not-run reason=bundle-failed"
check "7b run skipped" "$(grep -q 'run wasm-size-scalar' "${FAKE_LOG}" && echo 1 || echo 0)"
FAKE_RUN_FAIL=wasm-size-scalar w --from-dir "${fx}"
expect "7c run failed" 1 "init: combo=wasm-size-scalar target=bundler result=ng" "item: combo=wasm-size-scalar item=topk-simd export=topk_simd label=not-run reason=init-failed" "!reason=bundle-failed"
setres '{"init":"ok","exports":[]}' release-scalar release-simd128 wasm-size-simd128
w --from-dir "${fx}"
expect "7d no result file" 1 "init: combo=wasm-size-scalar target=bundler result=ng" "reason=init-failed"
setres '{"init":"failed"}'
w --from-dir "${fx}"
expect "7e init failed" 1 "init: combo=release-scalar target=bundler result=ng" "summary: combos=4 items=44 ok=0 ng=0 not-run=44"
setres '{"init":"ok","exports":[]}'

# 8. 入力の欠け・空・シンボリックリンク
newfix
rm -rf "${fx}/release-simd128"
w --from-dir "${fx}"
expect "8a missing combo dir" 1 "init: combo=release-simd128 target=bundler result=not-run reason=missing-directory"
check "8a not bundled" "$(grep -q 'bundle release-simd128' "${FAKE_LOG}" && echo 1 || echo 0)"
newfix
rm -rf "${fx}/release-scalar/bundler"
w --from-dir "${fx}"
expect "8b missing bundler dir" 1 "init: combo=release-scalar target=bundler result=not-run reason=missing-directory"
newfix
rm "${fx}/wasm-size-scalar/bundler/wasm_glue_bg.js"
w --from-dir "${fx}"
expect "8c missing file" 1 "init: combo=wasm-size-scalar target=bundler result=not-run reason=missing-file"
newfix
: >"${fx}/wasm-size-scalar/bundler/wasm_glue_bg.wasm"
w --from-dir "${fx}"
expect "8d empty file" 1 "init: combo=wasm-size-scalar target=bundler result=not-run reason=empty-file"
newfix
mv "${fx}/release-scalar" "${work}/real-combo"
ln -s "${work}/real-combo" "${fx}/release-scalar"
w --from-dir "${fx}"
expect "8e symlinked combo dir" 2 "error:" "!summary:"
newfix
mv "${fx}/release-scalar/bundler" "${work}/real-bundler"
ln -s "${work}/real-bundler" "${fx}/release-scalar/bundler"
w --from-dir "${fx}"
expect "8f symlinked bundler dir" 2 "error:" "!summary:"
newfix
ln -sf "${fx}/release-simd128/bundler/wasm_glue_bg.wasm" "${fx}/release-scalar/bundler/wasm_glue.js"
w --from-dir "${fx}"
expect "8g symlinked file" 2 "error:" "!summary:"
w --from-dir "${work}/nonexistent"
expect "8h missing from-dir" 2 "error:" "!summary:"
echo x >"${work}/afile"
w --from-dir "${work}/afile"
expect "8i from-dir is a file" 2 "error:" "!summary:"

# 9. パスを出さない
newfix
setres '{"init":"ok","exports":[]}'
w --from-dir "${fx}"
expect "9 no path leak" 1 "!${work}"

# 10. 前提の照らし（どれも終了コード 2 で、束ね・実行が呼ばれない）
# prereq <名前> <期待の語>: repo で from-dir を流す。
prereq() {
  w --from-dir "${fx}"
  expect "$1" 2 "$2" "!summary:" "!tool:"
  check "$1 nothing run" "$([ ! -s "${FAKE_LOG}" ] && echo 0 || echo 1)"
}
# lockmut <python の式>: repo の package-lock.json を書き換える。
lockmut() {
  python3 -I -c 'import json,sys
p=sys.argv[1]
d=json.load(open(p))
exec(sys.argv[2])
json.dump(d,open(p,"w"))' "${repo}/wasm/node/bundler/package-lock.json" "$1"
}
BD="wasm/node/bundler"

newrepo
w --from-dir "${fx}"
expect "10a pristine repo runs" 1 "summary:"
FAKE_NODE_VERSION=v24.21.0 w --from-dir "${fx}"
expect "10b node version mismatch" 2 "node version mismatch" "expected v24.13.0" "got v24.21.0" "!summary:" "!tool:"
check "10b nothing run" "$([ ! -s "${FAKE_LOG}" ] && echo 0 || echo 1)"
newrepo
printf '{"version":"2.3.5"}\n' >"${repo}/${BD}/node_modules/@rspack/core/package.json"
prereq "10c rspack version mismatch" "does not match package.json"
newrepo
rm -rf "${repo}/${BD}/node_modules"
prereq "10d node_modules missing" "npm ci --ignore-scripts"
newrepo
lockmut 'del d["packages"]["node_modules/@rspack/binding-darwin-arm64"]'
prereq "10e binding missing" "package-lock.json is missing a package"
newrepo
lockmut 'del d["packages"]["node_modules/@rspack/binding-linux-arm64-gnu"]'
prereq "10f arm64 binding missing" "package-lock.json is missing a package"
newrepo
lockmut 'del d["packages"]["node_modules/@rspack/binding"]["integrity"]'
prereq "10g integrity missing" "sha512 integrity"
newrepo
lockmut 'd["packages"]["node_modules/@rspack/binding"]["integrity"]="sha1-abc"'
prereq "10h integrity not sha512" "sha512 integrity"
newrepo
lockmut 'd["packages"]["node_modules/@rspack/binding"]["resolved"]="https://example.invalid/x.tgz"'
prereq "10i resolved outside registry" "registry resolved"
newrepo
lockmut 'del d["packages"]["node_modules/@rspack/binding"]["resolved"]'
prereq "10j resolved missing" "registry resolved"
newrepo
lockmut 'd["packages"][""]["dependencies"]["extra"]="1.0.0"'
prereq "10k root dependencies two" "root dependencies"
newrepo
lockmut 'd["packages"][""]["dependencies"]["@rspack/core"]="^'"${PKGVER}"'"'
prereq "10l root range" "root dependencies"
newrepo
lockmut 'd["lockfileVersion"]=2'
prereq "10m lockfile version" "lockfileVersion 3"
newrepo
lockmut 'd["packages"]["node_modules/@rspack/binding-linux-x64-gnu"]["version"]="0.0.1"'
prereq "10n binding version differs" "different version"
newrepo
python3 -I -c 'import json,sys
p=sys.argv[1]
d=json.load(open(p))
d["dependencies"]["@rspack/core"]="^"+d["dependencies"]["@rspack/core"]
json.dump(d,open(p,"w"))' "${repo}/${BD}/package.json"
prereq "10o package.json range" "exact version"
newrepo
python3 -I -c 'import json,sys
p=sys.argv[1]
d=json.load(open(p))
d["dependencies"]["extra"]="1.0.0"
json.dump(d,open(p,"w"))' "${repo}/${BD}/package.json"
prereq "10p package.json two dependencies" "exactly one entry"
newrepo
rm "${repo}/${BD}/build.mjs"
prereq "10q build.mjs missing" "build.mjs is missing"
newrepo
rm "${repo}/${BD}/entry.mjs"
prereq "10q2 entry.mjs missing" "entry.mjs is missing"
newrepo
rm "${repo}/${BD}/observe.mjs"
prereq "10q3 observe.mjs missing" "observe.mjs is missing"
newrepo
rm "${repo}/${BD}/package-lock.json"
prereq "10r lockfile missing" "package-lock.json"

# 11. 引数の誤用・コマンドの欠け
newrepo
mkbin "${work}/nocargo" dirname basename sed head mktemp rm cat grep python3
cp "${bin}/node" "${work}/nocargo/node"
rc=0
PATH="${work}/nocargo" "${BASH}" "${repo}/scripts/wasm-bundler-load-check.sh" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "11a no args enters build route" 2 "required command not found on PATH: cargo" "!usage:" "!summary:"
w --from-dir
expect "11b no value" 2 "usage:"
w --from-dir ""
expect "11c empty value" 2 "usage:"
w --from-dir "${fx}" --from-dir "${fx}"
expect "11d twice" 2 "usage:"
w --from-dir "${fx}" --bogus
expect "11e unknown" 2 "usage:"
w --bogus
expect "11f unknown only" 2 "usage:"
mkbin "${work}/nonode" python3 dirname basename sed head mktemp rm cat grep
rc=0
PATH="${work}/nonode" "${BASH}" "${repo}/scripts/wasm-bundler-load-check.sh" --from-dir "${fx}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "11g node missing" 2 "node"
mkbin "${work}/nopy" dirname basename sed head mktemp rm cat grep
cp "${bin}/node" "${work}/nopy/node"
rc=0
PATH="${work}/nopy" "${BASH}" "${repo}/scripts/wasm-bundler-load-check.sh" --from-dir "${fx}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "11h python3 missing" 2 "python3"

# ---- ビルドの経路（偽の cargo・rustc・wasm-bindgen・node） ----

bb="${work}/bbin"
mkbin "${bb}" bash env dirname basename mkdir cp mktemp rm cat sed head grep python3
cp "${bin}/node" "${bb}/node"
export FAKE_BLOG="${work}/build.log"
export FAKE_TARGET_DIR="${work}/faketarget"
export FAKE_SYSROOT="${work}/sysroot"
mkdir -p "${FAKE_SYSROOT}/lib/rustlib/wasm32-unknown-unknown" "${work}/sysroot-empty"
printf '#!/bin/sh\n%s\n' 'case "$1" in
metadata)
  echo "meta" >>"$FAKE_BLOG"
  printf "{\"target_directory\": \"%s\"}\n" "$FAKE_TARGET_DIR"
  exit 0 ;;
build)
  shift
  td=""; prof=""; tgt=""; pkg=""; locked=no; offline=no
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --target-dir) td="$2"; shift ;;
      --profile) prof="$2"; shift ;;
      --target) tgt="$2"; shift ;;
      -p) pkg="$2"; shift ;;
      --locked) locked=yes ;;
      --offline) offline=yes ;;
    esac
    shift
  done
  isa="$(basename "$td")"
  echo "build profile=$prof isa=$isa target=$tgt pkg=$pkg locked=$locked offline=$offline encoded=$CARGO_ENCODED_RUSTFLAGS rustflags=${RUSTFLAGS:-unset}" >>"$FAKE_BLOG"
  [ "${FAKE_BUILD_FAIL:-}" != "$prof-$isa" ] || exit 1
  mkdir -p "$td/$tgt/$prof"
  echo wasm >"$td/$tgt/$prof/wasm_glue.wasm"
  exit 0 ;;
esac
exit 0' >"${bb}/cargo"
printf '#!/bin/sh\n%s\n' 'if [ "$1" = "--print" ]; then echo "${FAKE_SYSROOT_OVERRIDE:-$FAKE_SYSROOT}"; exit 0; fi
echo "rustc 1.0.0"' >"${bb}/rustc"
printf '#!/bin/sh\n%s\n' 'if [ "$1" = "--version" ]; then echo "${FAKE_BINDGEN_VERSION-wasm-bindgen 0.2.128}"; exit 0; fi
[ "$1" = "--target" ] && [ "$2" = "bundler" ] || exit 9
echo "bindgen target=$2 out=$4" >>"$FAKE_BLOG"
case "$4" in */"${FAKE_BINDGEN_FAIL:-none}"/bundler) exit 1 ;; esac
echo js >"$4/wasm_glue.js"; echo js >"$4/wasm_glue_bg.js"; echo wasm >"$4/wasm_glue_bg.wasm"' >"${bb}/wasm-bindgen"
chmod +x "${bb}/cargo" "${bb}/rustc" "${bb}/wasm-bindgen"
check "b0 real cargo hidden" "$(PATH="${bb}" command -v cargo | grep -q "${bb}" && echo 0 || echo 1)"
GLUE_VER="$(sed -n 's/^wasm-bindgen = "=\(.*\)"$/\1/p' "${ROOT_DIR}/wasm/crates/glue/Cargo.toml" | head -1)"
check "b0 glue manifest version found" "$([ -n "${GLUE_VER}" ] && echo 0 || echo 1)"
export FAKE_BINDGEN_VERSION="wasm-bindgen ${GLUE_VER}"

# wb <引数...>: 最小の PATH で repo の本体を流す。
wb() {
  rc=0
  : >"${FAKE_LOG}"
  : >"${FAKE_BLOG}"
  PATH="${bb}" "${BASH}" "${repo}/scripts/wasm-bundler-load-check.sh" "$@" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
}
nbuilds() { grep -c '^build ' "${FAKE_BLOG}" || true; }

newrepo
setres '{"init":"ok","exports":[]}'
wb
expect "b1 build route" 1 "summary: combos=4 items=44 ok=0 ng=0 not-run=44" "reason=missing-export" "FAILED:" "!reason=build-failed" "!reason=bindgen-failed"
check "b1 four builds" "$([ "$(nbuilds)" = 4 ] && echo 0 || echo 1)"
check "b1 two release builds" "$(count_eq '^build profile=release ' "${FAKE_BLOG}" 2)"
check "b1 two wasm-size builds" "$(count_eq '^build profile=wasm-size ' "${FAKE_BLOG}" 2)"
check "b1 locked offline wasm32 pkg" "$(count_eq 'target=wasm32-unknown-unknown pkg=wasm-glue locked=yes offline=yes' "${FAKE_BLOG}" 4)"
check "b1 four bindgen bundler" "$(count_eq '^bindgen target=bundler' "${FAKE_BLOG}" 4)"
check "b1 bundle once per combo" "$(count_eq '^bundle ' "${FAKE_LOG}" 4)"
check "b1 run once per combo" "$(count_eq '^run ' "${FAKE_LOG}" 4)"

setres_isa 0 1
wb
expect "b2 isa matches built combos" 1 "ok=4 ng=0 not-run=40" "item: combo=release-simd128 item=detect-isa-bits export=detect_isa_bits label=ok value=1" "item: combo=wasm-size-scalar item=detect-isa-bits export=detect_isa_bits label=ok value=0"

setres '{"init":"ok","exports":[]}'
RUSTFLAGS="-C target-cpu=native" wb
expect "b3 rustflags run" 1 "summary:"
check "b3 rustflags unset in all builds" "$(count_eq 'rustflags=unset' "${FAKE_BLOG}" 4)"
check "b3 scalar encoded empty" "$(count_eq 'isa=scalar .*encoded= rustflags' "${FAKE_BLOG}" 2)"
check "b3 simd128 encoded set" "$(count_eq 'isa=simd128 .*encoded=-C.*target-feature=+simd128 rustflags' "${FAKE_BLOG}" 2)"

FAKE_BUILD_FAIL=release-simd128 wb
expect "b4 build failed" 1 "init: combo=release-simd128 target=bundler result=not-run reason=build-failed" "!bindgen-failed"
check "b4 bundle skipped for the failed combo" "$(grep -q 'bundle release-simd128' "${FAKE_LOG}" && echo 1 || echo 0)"
check "b4 three bindgen" "$(count_eq '^bindgen' "${FAKE_BLOG}" 3)"

FAKE_BINDGEN_FAIL=wasm-size-scalar wb
expect "b5 bindgen failed" 1 "init: combo=wasm-size-scalar target=bundler result=not-run reason=bindgen-failed" "!reason=build-failed"
check "b5 bundle called three times" "$(count_eq '^bundle ' "${FAKE_LOG}" 3)"

FAKE_BUNDLE_FAIL=release-scalar wb
expect "b5b bundle failed in build route" 1 "init: combo=release-scalar target=bundler result=not-run reason=bundle-failed"

mv "${bb}/wasm-bindgen" "${bb}/wasm-bindgen.off"
wb
expect "b6a bindgen missing" 2 "wasm-bindgen" "!summary:"
check "b6a no cargo build" "$([ "$(nbuilds)" = 0 ] && echo 0 || echo 1)"
mv "${bb}/wasm-bindgen.off" "${bb}/wasm-bindgen"
for v in "wasm-bindgen 0.2.127" "wasm-bindgen ${GLUE_VER}0" "garbage" ""; do
  FAKE_BINDGEN_VERSION="${v}" wb
  expect "b6b bindgen version '${v}'" 2 "version does not match" "!summary:"
  check "b6b no cargo build '${v}'" "$([ "$(nbuilds)" = 0 ] && echo 0 || echo 1)"
done

FAKE_SYSROOT_OVERRIDE="${work}/sysroot-empty" wb
expect "b7 target missing" 2 "is not installed" "!summary:"

FAKE_NODE_VERSION=v24.21.0 wb
expect "b8 node version mismatch" 2 "node version mismatch" "!summary:"
check "b8 cargo not called" "$([ ! -s "${FAKE_BLOG}" ] && echo 0 || echo 1)"

# 前提の外れは cargo を呼ぶ前に止まる
newrepo
rm -rf "${repo}/${BD}/node_modules"
wb
expect "b9a node_modules missing" 2 "npm ci --ignore-scripts" "!summary:"
check "b9a cargo not called" "$([ ! -s "${FAKE_BLOG}" ] && echo 0 || echo 1)"
newrepo
lockmut 'del d["packages"]["node_modules/@rspack/binding"]["integrity"]'
wb
expect "b9b lockfile broken" 2 "sha512 integrity" "!summary:"
check "b9b cargo not called" "$([ ! -s "${FAKE_BLOG}" ] && echo 0 || echo 1)"
check "b9b nothing bundled" "$([ ! -s "${FAKE_LOG}" ] && echo 0 || echo 1)"

newrepo
setres '{"init":"ok","exports":[]}'
wb
expect "b10 no path leak" 1 "!${work}" "!${FAKE_TARGET_DIR}"

# 専用のディレクトリだけを作り直す
mkdir -p "${FAKE_TARGET_DIR}/glue-size" "${FAKE_TARGET_DIR}/glue-web-load" "${FAKE_TARGET_DIR}/glue-bundler-load"
echo keep >"${FAKE_TARGET_DIR}/glue-size/keep"
echo keep >"${FAKE_TARGET_DIR}/glue-web-load/keep"
echo stale >"${FAKE_TARGET_DIR}/glue-bundler-load/stale"
wb
expect "b11 dedicated dir" 1 "summary:"
check "b11 siblings kept" "$([ -f "${FAKE_TARGET_DIR}/glue-size/keep" ] && [ -f "${FAKE_TARGET_DIR}/glue-web-load/keep" ] && echo 0 || echo 1)"
check "b11 stale removed" "$([ ! -e "${FAKE_TARGET_DIR}/glue-bundler-load/stale" ] && echo 0 || echo 1)"
check "b11 outputs under glue-bundler-load" "$([ -f "${FAKE_TARGET_DIR}/glue-bundler-load/target/scalar/wasm32-unknown-unknown/release/wasm_glue.wasm" ] && echo 0 || echo 1)"

newfix
wb --from-dir "${fx}"
expect "b12 from-dir needs no cargo" 1 "summary: combos=4 items=44 ok=0 ng=0 not-run=44"
check "b12 no cargo call" "$([ ! -s "${FAKE_BLOG}" ] && echo 0 || echo 1)"

# ---- 静的な照らし ----

check "s1 imports and banned words" "$(python3 -I - "${BUNDLER_SRC}" <<'PY' && echo 0 || echo 1
import os, re, sys
d = sys.argv[1]
ok = True
for name in ("observe.mjs", "entry.mjs", "build.mjs"):
    src = open(os.path.join(d, name), encoding="utf-8").read()
    specs = re.findall(r'\bfrom\s+["\']([^"\']+)["\']', src) + re.findall(r'\bimport\s*\(\s*["\']([^"\']+)["\']', src)
    for s in specs:
        if not (s.startswith("node:") or s in ("@rspack/core", "wasm-glue") or s.startswith("./")):
            print("bad import", name, s)
            ok = False
    for word in ("eval(", "new Function", "child_process", "require("):
        if word in src:
            print("banned", name, word)
            ok = False
sys.exit(0 if ok else 1)
PY
)"

# ---- 本物の node で observe.mjs・entry.mjs を load-web.mjs と比べる ----
# 偽の glue は ESM。計算の 6 名は受けた引数の型と長さを照らして 0 か 1 を返し、呼ばれた名前と引数を記録のファイルに書く。

real_dir="${work}/real"
mkdir -p "${real_dir}"
calllog="${real_dir}/calls.log"
export FAKE_CALL_LOG="${calllog}"

cat >"${real_dir}/driver.mjs" <<'EOF_DRV'
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
const [observeUrl, dir, out] = process.argv.slice(2);
const { observeNamespace } = await import(observeUrl);
const ns = await import(pathToFileURL(path.join(dir, "wasm_glue.js")).href);
fs.writeFileSync(out, JSON.stringify(observeNamespace(ns)) + "\n");
EOF_DRV
OBSERVE_URL="file://${BUNDLER_SRC}/observe.mjs"

# mkglue <名前> <glue の本文>: 組のディレクトリを新しく作りパスを gd に入れる。
gd=""
mkglue() {
  gd="${real_dir}/$1"
  mkdir -p "${gd}"
  echo '{"type":"module"}' >"${gd}/package.json"
  printf '%s\n' "$2" >"${gd}/wasm_glue.js"
  printf 'abc' >"${gd}/wasm_glue_bg.wasm"
}

INIT_OK='export function initSync(arg) { if (typeof arg !== "object" || !(arg.module instanceof Uint8Array) || arg.module.length !== 3) throw new Error("bad init"); }'
FAKE_HELPERS='import fs from "node:fs";
const d = (x) => (ArrayBuffer.isView(x) ? x.constructor.name + "[" + Array.from(x).join(",") + "]" : String(x));
const rec = (name, args) => fs.appendFileSync(process.env.FAKE_CALL_LOG, name + " " + args.map(d).join(" ") + "\n");
const isF = (x, n) => x instanceof Float32Array && x.length === n;
const gemmOk = (a) => a.length === 6 && ((a[2] === 2 && a[3] === 3 && a[4] === 2) || (a[2] === 5 && a[3] === 6 && a[4] === 7)) && isF(a[0], a[2] * a[3]) && isF(a[1], a[3] * a[4]) && isF(a[5], a[2] * a[4]);
const topkOk = (a) => a.length === 3 && isF(a[0], 10) && a[1] === 4 && a[2] instanceof Uint8Array && a[2].length === 32;
const elemOk = (a) => a.length === 4 && (a[0] === 0 || a[0] === 1) && isF(a[2], 6) && isF(a[3], 6);
const code = (ok) => (ok ? 0 : 1);'

# mkfake <名前> <spec...>: 偽の glue を作る。spec は `関数名`（引数を照らして 0/1 を返す）・`関数名=throw`・`関数名=ret:<式>`。
mkfake() {
  local name="$1" sp fn chk="" body="" nm
  shift
  for sp in "$@"; do
    nm="${sp%%=*}"
    case "${nm}" in
      gemm_*) chk=gemmOk ;;
      topk_*) chk=topkOk ;;
      elementwise_*) chk=elemOk ;;
    esac
    case "${sp}" in
      detect_isa_bits) fn="export function detect_isa_bits() { return 1; }" ;;
      *=throw) fn="export function ${nm}(...a) { rec(\"${nm}\", a); throw new Error(\"boom\"); }" ;;
      *=ret:*) fn="export function ${nm}(...a) { rec(\"${nm}\", a); return ${sp#*=ret:}; }" ;;
      *) fn="export function ${nm}(...a) { rec(\"${nm}\", a); return code(${chk}(a)); }" ;;
    esac
    body="${body}
${fn}"
  done
  mkglue "${name}" "${INIT_OK}
${FAKE_HELPERS}${body}"
}
ALL7_SPEC="gemm_scalar gemm_simd topk_scalar topk_simd elementwise_scalar elementwise_simd detect_isa_bits"

# cmpobs <名前>: gd の glue を load-web.mjs・driver（observe.mjs）・entry.mjs（別名 wasm-glue）で流し、結果と呼び出しの記録がバイトで同じか照らす。
cmpobs() {
  local name="$1" ent="${real_dir}/ent" r
  rm -f "${real_dir}"/a.json "${real_dir}"/b.json "${real_dir}"/c.json "${real_dir}"/a.log "${real_dir}"/b.log "${real_dir}"/c.log
  rm -f "${calllog}"
  "${REAL_NODE}" "${LOAD_WEB}" "${gd}" "${real_dir}/a.json" >"${OUT_F}" 2>"${ERR_F}" </dev/null || true
  cp "${calllog}" "${real_dir}/a.log" 2>/dev/null || : >"${real_dir}/a.log"
  rm -f "${calllog}"
  "${REAL_NODE}" "${real_dir}/driver.mjs" "${OBSERVE_URL}" "${gd}" "${real_dir}/b.json" >"${OUT_F}" 2>"${ERR_F}" </dev/null || true
  cp "${calllog}" "${real_dir}/b.log" 2>/dev/null || : >"${real_dir}/b.log"
  rm -rf "${ent}"
  mkdir -p "${ent}/node_modules/wasm-glue"
  cp "${BUNDLER_SRC}/entry.mjs" "${BUNDLER_SRC}/observe.mjs" "${ent}/"
  echo '{"type":"module"}' >"${ent}/package.json"
  echo '{"name":"wasm-glue","type":"module","main":"index.js"}' >"${ent}/node_modules/wasm-glue/package.json"
  cp "${gd}/wasm_glue.js" "${ent}/node_modules/wasm-glue/index.js"
  rm -f "${calllog}"
  r=0
  "${REAL_NODE}" "${ent}/entry.mjs" "${real_dir}/c.json" >"${OUT_F}" 2>"${ERR_F}" </dev/null || r=$?
  cp "${calllog}" "${real_dir}/c.log" 2>/dev/null || : >"${real_dir}/c.log"
  check "${name} observe equals load-web" "$({ [ -s "${real_dir}/a.json" ] && cmp -s "${real_dir}/a.json" "${real_dir}/b.json"; } && echo 0 || echo 1)"
  check "${name} entry equals load-web" "$({ [ "${r}" = 0 ] && cmp -s "${real_dir}/a.json" "${real_dir}/c.json"; } && echo 0 || echo 1)"
  check "${name} calls equal" "$({ cmp -s "${real_dir}/a.log" "${real_dir}/b.log" && cmp -s "${real_dir}/a.log" "${real_dir}/c.log"; } && echo 0 || echo 1)"
}

# shellcheck disable=SC2086
mkfake all7 ${ALL7_SPEC}
cmpobs "r1 all seven exports"
check "r1 ten call lines" "$([ "$(wc -l <"${real_dir}/b.log" | tr -d ' ')" = 10 ] && echo 0 || echo 1)"
check "r1 json has ten calls" "$(python3 -I -c 'import json,sys
d=json.load(open(sys.argv[1]))
sys.exit(0 if len(d["calls"])==10 and d["detect_isa_bits"]==1 and all(v==0 for v in d["calls"].values()) else 1)' "${real_dir}/b.json" && echo 0 || echo 1)"

mkfake throwtopk gemm_scalar gemm_simd topk_scalar topk_simd=throw elementwise_scalar elementwise_simd detect_isa_bits
cmpobs "r2 one throwing export"
check "r2 call-failed recorded" "$(grep -q '"topk-simd":"call-failed"' "${real_dir}/b.json" && echo 0 || echo 1)"
check "r2 rest still called" "$([ "$(wc -l <"${real_dir}/b.log" | tr -d ' ')" = 10 ] && echo 0 || echo 1)"

for case in "one:1" "neg:-1" "nan:NaN" "frac:0.5" "big:4294967296" "str:'0'" "undef:undefined"; do
  mkfake "ret_${case%%:*}" "gemm_scalar=ret:${case#*:}"
  cmpobs "r3 return ${case%%:*}"
done

mkfake some gemm_simd elementwise_scalar
cmpobs "r4 some exports"

mkfake isaonly detect_isa_bits
cmpobs "r5 only detect_isa_bits"
check "r5 no calls key" "$(grep -q '"calls"' "${real_dir}/b.json" && echo 1 || echo 0)"

mkfake nocompute
cmpobs "r6 no export at all"
check "r6 exports empty" "$([ "$(cat "${real_dir}/b.json")" = '{"init":"ok","exports":[]}' ] && echo 0 || echo 1)"

for case in "neg:-1" "nan:NaN" "frac:0.5" "big:4294967296" "inf:Infinity" "str:'1'" "max:4294967295"; do
  mkglue "isa_${case%%:*}" "${INIT_OK}
export function detect_isa_bits() { return ${case#*:}; }"
  cmpobs "r7 isa return ${case%%:*}"
done

mkglue isathrows "${INIT_OK}
export function detect_isa_bits() { throw new Error('boom'); }"
cmpobs "r8 detect_isa_bits throws"
check "r8 call-failed" "$(grep -q '"detect_isa_bits":"call-failed"' "${real_dir}/b.json" && echo 0 || echo 1)"

mkglue partial "${INIT_OK}
export function roundtrip_f32() { return 0; }
export function gemm_scalar() { return 0; }"
cmpobs "r9 export outside the table is ignored"
check "r9 only gemm_scalar" "$(grep -q '"exports":\["gemm_scalar"\]' "${real_dir}/b.json" && echo 0 || echo 1)"

# entry.mjs の引数
rc=0
"${REAL_NODE}" "${real_dir}/ent/entry.mjs" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "e1 zero args" 2 "usage:"
rc=0
"${REAL_NODE}" "${real_dir}/ent/entry.mjs" "${real_dir}/o.json" extra >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
expect "e2 two args" 2 "usage:"

# ---- 陽性対照: 本体の 1 規則を壊した変異体が、元の本体で通る期待を外す ----

# mutant <名前> <sed の式>: 仮のリポジトリの写しの本体を 1 規則だけ壊し、repo に入れる。写しと差があることも確かめる。
mutant() {
  newrepo
  sed "$2" "${pristine}/scripts/wasm-bundler-load-check.sh" >"${repo}/scripts/wasm-bundler-load-check.sh.new"
  mv "${repo}/scripts/wasm-bundler-load-check.sh.new" "${repo}/scripts/wasm-bundler-load-check.sh"
  chmod +x "${repo}/scripts/wasm-bundler-load-check.sh"
  check "m ${1} differs from the original" "$(cmp -s "${repo}/scripts/wasm-bundler-load-check.sh" "${pristine}/scripts/wasm-bundler-load-check.sh" && echo 1 || echo 0)"
}

# caught <名前> <期待コード> [語...]: 直前の w の結果が期待を外していれば成功（元の本体なら満たす期待）。
caught() {
  local name="$1" want="$2" s hit=1
  shift 2
  if [ "${rc}" -ne "${want}" ]; then hit=0; fi
  for s in "$@"; do
    case "${s}" in
      '!'*) if grep -qF -e "${s#!}" "${ERR_F}" "${OUT_F}"; then hit=0; fi ;;
      *) if ! grep -qF -e "${s}" "${ERR_F}" "${OUT_F}"; then hit=0; fi ;;
    esac
  done
  check "m ${name} is caught" "$([ "${hit}" = 0 ] && echo 0 || echo 1)"
}

newfix
mutant isa-always-zero 's/return 0 if combo.endswith("-scalar") else 1/return 0/'
setres_isa 0 1
w --from-dir "${fx}"
caught isa-always-zero 1 "ok=4 ng=0 not-run=40"

mutant nonzero-ok 's/elif v == 0:/elif v >= 0:/'
setres_all "$(mkcalls gemm-scalar-1=1)" "${ZERO10}"
w --from-dir "${fx}"
caught nonzero-ok 1 "ok=42 ng=2 not-run=0"

mutant node-version-unchecked 's/^  \[ "${node_actual}" = "${NODE_EXPECTED}" \] || die2.*$/  :/'
setres '{"init":"ok","exports":[]}'
FAKE_NODE_VERSION=v24.21.0 w --from-dir "${fx}"
caught node-version-unchecked 2 "node version mismatch"

mutant rspack-version-unchecked 's/if read_json(inst, "installed package.json").get("version") != want:/if False:/'
printf '{"version":"2.3.5"}\n' >"${repo}/${BD}/node_modules/@rspack/core/package.json"
w --from-dir "${fx}"
caught rspack-version-unchecked 2 "does not match package.json"

mutant integrity-unchecked 's/if not isinstance(integ, str) or not integ.startswith("sha512-"):/if False:/'
lockmut 'del d["packages"]["node_modules/@rspack/binding"]["integrity"]'
w --from-dir "${fx}"
caught integrity-unchecked 2 "sha512 integrity"

mutant bundle-failed-passes 's/judged.append((combo, "not-run", "bundle-failed", None))/judged.append((combo, "run", None, {"init": "ok", "exports": []}))/'
FAKE_BUNDLE_FAIL=release-scalar w --from-dir "${fx}"
caught bundle-failed-passes 1 "reason=bundle-failed"

mutant missing-export-ok 's/item(combo, name, exp, "not-run", "missing-export")/item(combo, name, exp, "ok", None, 0)/'
w --from-dir "${fx}"
caught missing-export-ok 1 "ok=0 ng=0 not-run=44"

echo "test-wasm-bundler-load-check: ${passed} passed, ${failed} failed"
if [ "${failed}" -ne 0 ]; then
  exit 1
fi
