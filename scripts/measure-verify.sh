#!/usr/bin/env bash
# 測定専用の別 workspace（measure/）の品質ゲート（非破壊）: fmt --check・clippy（-D warnings）・test・依存の検査。
# 呼び出し元: `make measure-verify`。CI の deny-wasm ジョブも同じ make ターゲットを呼ぶ。
# ソースは変更しない。ネットワーク不要（--locked で Cargo.lock の不一致を失敗させる）。
# 回帰テストは持たない（verify.sh と同じく、検査本体を持たず既存の道具を順に呼ぶ入口のため）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

main() {
  reject_args "$(basename "$0")" "$@"
  require_cmd cargo
  # measure-clock-resolution の子を起動する試験（unix）は、新しいセッションの孫の作成と、シグナルの扱いを既定に戻した
  # 起動し直しに perl（POSIX 付き）を使う。無い環境では試験の途中ではなく入口で止める。
  require_cmd perl
  if ! perl -MPOSIX -e 1 >/dev/null 2>&1; then
    echo "error: perl with the POSIX module is required by the measure-clock-resolution process tests" >&2
    exit 1
  fi

  # ルートの rust-toolchain.toml を効かせるため、ルートから実行する。
  cd "${ROOT_DIR}"

  log "cargo fmt --all --check (measure/)"
  cargo fmt --all --check --manifest-path measure/Cargo.toml

  log "cargo clippy (measure/) -D warnings"
  cargo clippy --manifest-path measure/Cargo.toml --workspace --all-targets --all-features --locked -- -D warnings

  log "cargo test (measure/)"
  cargo test --manifest-path measure/Cargo.toml --workspace --all-features --locked

  # `measure-metal-gemm-arm` は GEMM の比較の腕を feature `gemm-gate`（核の試験専用の `test-support` を有効にする）の
  # 裏に置く。上の --all-features では見えない、feature を外した構成も lint と試験にかける。
  log "cargo clippy (measure-metal-gemm-arm, --no-default-features) -D warnings"
  cargo clippy --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --no-default-features --all-targets --locked -- -D warnings
  log "cargo test (measure-metal-gemm-arm, --no-default-features)"
  cargo test --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --no-default-features --locked

  # 測定の bin の crate `measure-clock-resolution` の通常の依存（dev-dependencies を除く・全 target）に、
  # 試験専用の feature `test-support` が入らないことを確かめる。
  log "test-support not in the normal dependencies of measure-clock-resolution"
  local tree
  tree="$(cargo tree --manifest-path measure/Cargo.toml -p measure-clock-resolution -e normal,features --target all --locked)"
  # 外部のコマンドを使わず、bash の文字列の照合で見る（照合の実行の失敗が「無い」に流れない）。
  if [[ "${tree}" == *'feature "test-support"'* ]]; then
    echo "error: measure-clock-resolution enables the test-only feature test-support through its normal dependencies" >&2
    exit 1
  fi

  log "deps-check (measure/)"
  # 製品の crate（crates/）への path だけを免除する（試験が core を dev-dependency で使い、`cpu-ops-arm` が contract と core に依存するため）
  "${DIR}/deps-check.sh" --allow-path-root "${ROOT_DIR}/crates" "${ROOT_DIR}/measure/Cargo.toml"
}

main "$@"
