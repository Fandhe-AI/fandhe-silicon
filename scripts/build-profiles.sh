#!/usr/bin/env bash
# プロファイルごとの feature の組で contract crate がビルドできることと、exec・upper が feature なしと native-blocking-wait 付きで
# （upper は sync-request だけ・graphics だけでも）通ることと、core crate が feature なし・test-support だけ（試験の枠の
# test-support を外した形と足した形）で clippy と test を通ることを確かめる（非破壊。core の spec 対応は TASK-470）。
# native では build / clippy（-D warnings）/ test、wasm32 では contract の check と clippy（scalar・simd128 の 2 構成）と wasm-abi の 2 版（scalar・simd128）の release ビルドを回す。
# 呼び出し元: `make build-profiles`（手元で全部を流す）。CI は分担して流す（ubuntu は build-profiles-1・build-profiles-2 ジョブ、
# macOS は test-hooks-macos〔分担 1〕・verify-macos〔分担 2〕ジョブ）。verify ジョブは --all-features しか見ないため、
# feature の組でだけ出るビルド失敗・未使用警告をここで拾う。
# 組の spec 対応は ID のポインタだけを添える（本文は転記しない）。
# wasm32 の target が無い場合は skip せず失敗する（導入は rust-toolchain.toml / rustup の役割）。
# 試験の枠の記録の書き出し先（FANDHE_SILICON_TEST_RECORD_DIR）は、呼び出し側の環境に在っても外す。ここは同じ試験を
# feature の組ごとに何度も流すので、同じディレクトリへ同じ部品を 2 回書くと失敗する。
# 記録と集計は verify.sh の `cargo test` の 1 回だけが扱う。
# exec は fault-injection 付きの clippy・test と wasm32 の check も回す（TASK-921 のポインタ）。
#
# 使い方: scripts/build-profiles.sh [--shard <1..SHARD_COUNT>]
#   引数なしは全部を流す（`make build-profiles`。手元用）。`--shard` は CI の 1 ジョブの所要を縮めるための分担で、
#   `make build-profiles-shard-<n>` から呼ぶ。分担 1 は NATIVE_SETS の偶数番目（0 始まり）と core、分担 2 は残りの NATIVE_SETS と
#   それ以外（既定の組・全 feature・exec・upper・wasm32）。配列へ足した組は自動でどちらかに入る。
#   新しい節は必ず `if in_shard <n>; then ... fi` で 1 つの分担に入れる。漏れ・重複・空の分担と ci.yml の呼び忘れは
#   `make build-profiles-shard-check` が失敗にする。
# 終了コード: 0 合格 / 2 誤用 / それ以外は失敗
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

# 分担の数（単一宣言点。build-profiles-shard-check.sh がこの行を読む）
readonly SHARD_COUNT=2

shard=""
if [ "$#" -ne 0 ]; then
  if [ "$#" -ne 2 ] || [ "$1" != "--shard" ] || ! [[ "$2" =~ ^[1-9]$ ]] || [ "$2" -gt "${SHARD_COUNT}" ]; then
    echo "usage: $(basename "$0") [--shard <1..${SHARD_COUNT}>]" >&2
    exit 2
  fi
  shard="$2"
fi
readonly shard

require_cmd cargo
require_cmd rustup
unset FANDHE_SILICON_TEST_RECORD_DIR

readonly PKG="fandhe-silicon-contract"
readonly CORE_PKG="fandhe-silicon-core"
readonly EXEC_PKG="fandhe-silicon-exec"
readonly UPPER_PKG="fandhe-silicon-upper"
readonly WASM_TARGET="wasm32-unknown-unknown"
readonly WASM_ABI_PKG="fandhe-silicon-wasm-abi"
readonly WASM_ABI_LIB="fandhe_silicon_wasm_abi"

# native の組（--no-default-features に付ける feature 列）
NATIVE_SETS=(
  "contract-core,cpu-isa,cpu-ops"                                                  # spec BUILD-1
  "contract-core,cpu-isa,cpu-ops,backend-metal"                                    # spec BUILD-2
  "contract-core,cpu-isa,cpu-ops,backend-vulkan,graphics"                          # spec BUILD-3
  "contract-core,cpu-isa,cpu-ops,backend-vulkan,backend-cuda,graphics,ext-interop" # spec BUILD-4
  "backend-metal"                                                                  # spec TASK-5（含意で contract-core が入る）
  "backend-vulkan"                                                                 # spec TASK-5
  "backend-cuda"                                                                   # spec TASK-5
  "backend-gl"                                                                     # spec TASK-2583
  "artifact-inspection"                                                            # spec BUILD-65
  "fault-injection"                                                                # spec TASK-271（テスト専用の feature 単独の組）
  "test-support"                                                                   # spec TASK-24（検証用の道具。背後実装なし）
  "backend-metal,test-support"                                                     # spec TASK-24
  "backend-vulkan,test-support"                                                    # spec TASK-24
  "backend-cuda,test-support"                                                      # spec TASK-24
  "native-blocking-wait"                                                           # spec TASK-233（BUILD-11・BUILD-12。ゲートの feature 単独の組）
  "ext-interop"                                                                    # spec TASK-233（BUILD-13。ゲートの feature 単独の組）
  "backend-vulkan,ext-interop"                                                     # spec TASK-231（BUILD-14。片方の背後実装に ext-interop を足した組）
  "backend-cuda,ext-interop"                                                       # spec TASK-231（BUILD-14。片方の背後実装に ext-interop を足した組）
  "backend-metal,ext-interop"                                                      # spec TASK-231（BUILD-14。片方の背後実装に ext-interop を足した組）
  "contract-core"                                                                  # spec TASK-2457（cpu-ops を含まない組）
  "backend-metal,fault-injection"                                                  # spec TASK-158（graphics を付けない形の Metal の試験。verify-macos の --all-features では流れない）
  "contract-core,cpu-isa,cpu-ops,backend-vulkan,graphics,vulkan-shader-arith"      # spec TASK-220（TASK-942。BUILD-3 の組に vulkan-shader-arith を足した組）
  "contract-core,cpu-isa,cpu-ops,backend-metal,graphics,native-handles"           # spec TASK-198（Metal の組に graphics と native-handles を足した組）
  "backend-metal,native-handles"                                                   # spec TASK-198（graphics を付けない形の native-handles。テクスチャの行が作られない形の試験を流す）
  "api-validation"                                                                 # spec TASK-1563（検証の層の feature だけを足した組）
  "shader-validation"                                                              # spec TASK-1570（パイプラインの検証の指定の feature だけを足した組）
  "hot-reload"                                                                     # spec TASK-1771（パイプラインの中身の差し替えの feature だけを足した組）
  "backend-metal,hot-reload"                                                       # spec TASK-1772（Metal の組に hot-reload を足した組）
  "backend-vulkan,hot-reload"                                                      # spec TASK-1773（Vulkan の組に hot-reload を足した組）
  "backend-cuda,hot-reload"                                                        # spec TASK-1774（CUDA の組に hot-reload を足した組）
  "backend-vulkan-portability"                                                     # spec TASK-1514
  "contract-core,cpu-isa,cpu-ops,backend-dx12-compute"  # spec TASK-234
)

# wasm32 の組
WASM_SETS=(
  "contract-core,cpu-isa,cpu-ops"                 # spec BUILD-19
  "contract-core,cpu-isa,cpu-ops,backend-metal"   # spec BUILD-22
  "contract-core,cpu-isa,cpu-ops,backend-vulkan"  # spec BUILD-23
  "contract-core,cpu-isa,cpu-ops,backend-cuda"    # spec BUILD-23
  "contract-core,cpu-isa,cpu-ops,backend-gl"      # spec TASK-2583
  "contract-core,cpu-isa,cpu-ops,api-validation"  # spec TASK-1563
  "contract-core,cpu-isa,cpu-ops,backend-vulkan-portability"  # spec TASK-1514
  "contract-core,cpu-isa,cpu-ops,backend-dx12-compute"  # spec TASK-234
)

# 分担の指定が無ければ常に真。指定があれば、その分担の節だけ真。
in_shard() {
  [ -z "${shard}" ] || [ "${shard}" = "$1" ]
}

# この実行で流した件数（分担が空のまま成功しないための数え）。
ran=0

# コマンドを表示してから実行する。
run() {
  ran=$((ran + 1))
  log "$*"
  "$@"
}

# リポジトリ外から呼ばれても rust-toolchain.toml の toolchain を見るよう、確認の前に移動する。
cd "${ROOT_DIR}"

if ! rustup target list --installed | grep -qx "${WASM_TARGET}"; then
  echo "error: rust target not installed: ${WASM_TARGET}" >&2
  echo "  install with: rustup target add ${WASM_TARGET} (or: rustup toolchain install)" >&2
  exit 1
fi

# 既定（spec BUILD-8）
if in_shard 2; then
  run cargo build -p "${PKG}"
  run cargo clippy -p "${PKG}" --all-targets -- -D warnings
  run cargo test -p "${PKG}"
fi

index=0
for feats in "${NATIVE_SETS[@]}"; do
  if in_shard "$((index % SHARD_COUNT + 1))"; then
    run cargo build -p "${PKG}" --no-default-features --features "${feats}"
    run cargo clippy -p "${PKG}" --all-targets --no-default-features --features "${feats}" -- -D warnings
    run cargo test -p "${PKG}" --no-default-features --features "${feats}"
  fi
  index=$((index + 1))
done

if in_shard 1; then
  # core を feature なしで（verify は --all-features だけなので、条件なしの型の試験が test-support 抜きでも通ることをここで拾う。spec TASK-470）
  run cargo clippy -p "${CORE_PKG}" --all-targets -- -D warnings
  run cargo test -p "${CORE_PKG}"

  # core を test-support だけで（verify は --all-features なので、fault-injection などを外した形の core 自身の試験と lint はここで拾う）
  run cargo clippy -p "${CORE_PKG}" --all-targets --features test-support -- -D warnings
  run cargo test -p "${CORE_PKG}" --features test-support

  # core を graphics だけ・test-support と graphics で（verify は --all-features なので、描画の型の doctest と試験をほかの feature 抜きでここで拾う。spec TASK-837）
  run cargo clippy -p "${CORE_PKG}" --all-targets --features graphics -- -D warnings
  run cargo test -p "${CORE_PKG}" --features graphics
  run cargo clippy -p "${CORE_PKG}" --all-targets --features test-support,graphics -- -D warnings
  run cargo test -p "${CORE_PKG}" --features test-support,graphics
fi

if in_shard 2; then
  # exec と upper を feature なしと native-blocking-wait 付きで（verify は --all-features だけなので、feature の組でだけ出る
  # ビルド失敗・未使用警告・試験の組み立てをここで拾う。upper は exec と core の同名 feature を転送する）
  for pkg in "${EXEC_PKG}" "${UPPER_PKG}"; do
    run cargo clippy -p "${pkg}" --all-targets -- -D warnings
    run cargo test -p "${pkg}"
    run cargo clippy -p "${pkg}" --all-targets --features native-blocking-wait -- -D warnings
    run cargo test -p "${pkg}" --features native-blocking-wait
  done

  # upper を sync-request だけ・graphics だけで（転送する feature を 1 つずつ見る。instance の窓口の試験は sync-request の下でだけ組まれる）
  for feats in sync-request graphics; do
    run cargo clippy -p "${UPPER_PKG}" --all-targets --features "${feats}" -- -D warnings
    run cargo test -p "${UPPER_PKG}" --features "${feats}"
  done

  # exec を fault-injection 付きで（TASK-921 のポインタ。upper は exec の fault-injection を転送しない）
  run cargo clippy -p "${EXEC_PKG}" --all-targets --features fault-injection -- -D warnings
  run cargo test -p "${EXEC_PKG}" --features fault-injection

  # 全 feature（spec BUILD-6。後から増える feature も自動で含む）
  run cargo build -p "${PKG}" --all-features
  run cargo clippy -p "${PKG}" --all-targets --all-features -- -D warnings
  run cargo test -p "${PKG}" --all-features

  for feats in "${WASM_SETS[@]}"; do
    run cargo check -p "${PKG}" --target "${WASM_TARGET}" --no-default-features --features "${feats}"
  done

  # 契約の crate の lib を wasm32 の scalar 構成・simd128 構成で clippy にかける（TASK-1351 のポインタ）。
  # simd128 構成は cfg で選ぶコードを含むので check だけでは lint が届かない。rustflags 系は wasm-abi の build と同じく外す。
  wasm_target_dir="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
  wasm_lint_feats="contract-core,cpu-isa,cpu-ops"
  log "contract wasm32 scalar: cargo clippy -p ${PKG} --target ${WASM_TARGET} --no-default-features --features ${wasm_lint_feats} -- -D warnings"
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS -u CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS \
    cargo clippy -p "${PKG}" --target "${WASM_TARGET}" --no-default-features --features "${wasm_lint_feats}" -- -D warnings
  log "contract wasm32 simd128: cargo clippy -p ${PKG} --target ${WASM_TARGET} --no-default-features --features ${wasm_lint_feats} -- -D warnings (+simd128)"
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS -u CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS \
    CARGO_ENCODED_RUSTFLAGS="$(printf -- '-C\037target-feature=+simd128')" \
    cargo clippy -p "${PKG}" --target "${WASM_TARGET}" --no-default-features --features "${wasm_lint_feats}" \
    --target-dir "${wasm_target_dir}/wasm32-simd128" -- -D warnings

  # exec と upper の wasm32 の check（feature なしと native-blocking-wait 付き）。試験の型検査は wasm-verify.sh が受け持つ。
  for pkg in "${EXEC_PKG}" "${UPPER_PKG}"; do
    run cargo check -p "${pkg}" --target "${WASM_TARGET}"
    run cargo check -p "${pkg}" --target "${WASM_TARGET}" --features native-blocking-wait
  done

  # exec の wasm32 の check（fault-injection 付き。TASK-921 のポインタ）
  run cargo check -p "${EXEC_PKG}" --target "${WASM_TARGET}" --features fault-injection

  # wasm-abi の cdylib の 2 版の release ビルド（spec BUILD-19・BUILD-20 のポインタ。TASK-237 の 4/4）。
  # 利用者の環境の rustflags 系を外し、simd128 版だけ CARGO_ENCODED_RUSTFLAGS で命令を足す（値は wasm-build-check.sh の SIMD_FLAGS と同じ）。
  # 2 版の判別（target_features）は wasm-build-check.sh の受け持ちで、ここでは成果物の在りかと wasm の先頭 4 バイトだけを確かめる。
  wasm_abi_build() {
    local variant="$1" encoded_flags="$2" target_dir="$3"
    local artifact="${target_dir}/${WASM_TARGET}/release/${WASM_ABI_LIB}.wasm"
    log "wasm-abi ${variant}: cargo build -p ${WASM_ABI_PKG} --target ${WASM_TARGET} --release --locked --target-dir ${target_dir}"
    env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS -u CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS \
      ${encoded_flags:+CARGO_ENCODED_RUSTFLAGS="${encoded_flags}"} \
      cargo build -p "${WASM_ABI_PKG}" --no-default-features --features contract-core,cpu-isa,cpu-ops \
      --target "${WASM_TARGET}" --release --locked --target-dir "${target_dir}"
    if [ ! -s "${artifact}" ]; then
      echo "error: wasm-abi ${variant}: artifact missing or empty" >&2
      exit 1
    fi
    if [ "$(od -An -tx1 -N4 "${artifact}" | tr -d ' \n')" != "0061736d" ]; then
      echo "error: wasm-abi ${variant}: artifact does not start with the wasm magic" >&2
      exit 1
    fi
  }

  wasm_abi_build scalar "" "${wasm_target_dir}"
  wasm_abi_build simd128 "$(printf -- '-C\037target-feature=+simd128')" "${wasm_target_dir}/wasm32-simd128"
fi

if [ "${ran}" -eq 0 ]; then
  echo "error: build-profiles: no command ran" >&2
  exit 1
fi
log "build-profiles: all feature sets passed${shard:+ (shard ${shard}/${SHARD_COUNT})}"
