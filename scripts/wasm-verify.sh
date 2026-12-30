#!/usr/bin/env bash
# wasm32 向けの別 workspace（wasm/）の品質ゲート（非破壊）: fmt --check・clippy（ホストと wasm32、-D warnings）・
# test（ホスト）・wasm32 の build（.wasm の存在確認）・依存の検査（ポインタ: TASK-22）。
# 呼び出し元: `make wasm-verify`。CI の deny-wasm・wasm-arm64 ジョブも同じ make ターゲットを呼ぶ。
# ソースは変更しない。外部依存（wasm-bindgen）があるので、初回は取得にネットワークが要る
# （--locked で Cargo.lock の不一致を失敗させる）。wasm32 の target が無いときは skip せず失敗させる。
# 製品の `crates/core` と `crates/contract` の試験の wasm32 の型検査（cargo check）、契約の crate の試験の wasm32 の simd128 の構成と simd128 なしの構成の clippy と、wasm32 のコンパイル試験の検査
# （`wasm-compile-probe-check.sh`。一時の crate を wasm32 の組で cargo check して行ごとの期待と照らす）と、
# `crates/` の simd128 の cfg の検査（`wasm-build-check.sh --cfg-only`）も流す。
# glue の試験用の feature（`operand-check`・`stub-flow`）を有効にした host の test も流す。
# 回帰テストは持たない（検査本体を持たず既存の道具を順に呼ぶ入口のため。measure-verify.sh と同じ）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

main() {
  reject_args "$(basename "$0")" "$@"
  require_cmd cargo
  require_cmd jq

  # ルートの rust-toolchain.toml を効かせるため、ルートから実行する。
  cd "${ROOT_DIR}"

  log "cargo fmt --all --check (wasm/)"
  cargo fmt --all --check --manifest-path wasm/Cargo.toml

  log "cargo clippy (wasm/, host) -D warnings"
  cargo clippy --manifest-path wasm/Cargo.toml --workspace --all-targets --all-features --locked -- -D warnings

  # wasm-bindgen の export は wasm32 のときだけ有効になるので、lint が届くのはこの実行だけ。
  log "cargo clippy (wasm/, wasm32-unknown-unknown) -D warnings"
  cargo clippy --manifest-path wasm/Cargo.toml --workspace --all-targets --all-features --locked \
    --target wasm32-unknown-unknown -- -D warnings

  # 製品の core の試験の crate が wasm32 で型検査を通ることを確かめる（実行はしない）。
  # 通知の関数が wasm32 で Send でない設計や unix 限定の補助の関数を、試験が前提にしていないかを見る。
  log "cargo check (crates/core tests, wasm32-unknown-unknown, default features)"
  cargo check -p fandhe-silicon-core --tests --locked --target wasm32-unknown-unknown

  log "cargo check (crates/core tests, wasm32-unknown-unknown, all features)"
  cargo check -p fandhe-silicon-core --tests --all-features --locked --target wasm32-unknown-unknown

  # exec と upper の試験の wasm32 での型検査（feature なしと native-blocking-wait 付き）。
  for pkg in fandhe-silicon-exec fandhe-silicon-upper; do
    log "cargo check (${pkg} tests, wasm32-unknown-unknown, default features)"
    cargo check -p "${pkg}" --tests --locked --target wasm32-unknown-unknown
    log "cargo check (${pkg} tests, wasm32-unknown-unknown, native-blocking-wait)"
    cargo check -p "${pkg}" --tests --features native-blocking-wait --locked --target wasm32-unknown-unknown
  done

  # upper の試験の wasm32 での型検査（転送する feature を 1 つずつ。TASK-2389 のポインタ）。
  for feats in sync-request graphics; do
    log "cargo check (fandhe-silicon-upper tests, wasm32-unknown-unknown, ${feats})"
    cargo check -p fandhe-silicon-upper --tests --features "${feats}" --locked --target wasm32-unknown-unknown
  done

  # exec の試験の wasm32 での型検査（fault-injection 付き。TASK-921 のポインタ）。
  log "cargo check (fandhe-silicon-exec tests, wasm32-unknown-unknown, fault-injection)"
  cargo check -p fandhe-silicon-exec --tests --features fault-injection --locked --target wasm32-unknown-unknown

  # 契約の crate の試験が wasm32 で型検査を通ること（コールバックに Send を要求しない側。TASK-240 のポインタ）。
  # --all-features は背後実装の feature を含み wasm32 では意味が違うので足さない。
  log "cargo check (crates/contract tests, wasm32-unknown-unknown, default features)"
  cargo check -p fandhe-silicon-contract --tests --locked --target wasm32-unknown-unknown

  # 契約の crate の試験を wasm32 の simd128 の構成で clippy にかける（TASK-1351 のポインタ）。
  # rustflags 系を外し、simd128 だけを足す。置き場は build-profiles.sh の simd128 の lint と同じ。
  root_target_dir="$(cargo metadata --format-version 1 --no-deps --locked | jq -r '.target_directory')"
  log "cargo clippy (crates/contract tests, wasm32-unknown-unknown, simd128) -D warnings"
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS -u CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS \
    CARGO_ENCODED_RUSTFLAGS="$(printf -- '-C\037target-feature=+simd128')" \
    cargo clippy -p fandhe-silicon-contract --tests --locked --target wasm32-unknown-unknown \
    --no-default-features --features contract-core,cpu-isa,cpu-ops,test-support \
    --target-dir "${root_target_dir}/wasm32-simd128" -- -D warnings

  # 同じ feature の組を simd128 なしの wasm32 でも clippy にかける。--tests の check（上）は既定の feature なので、
  # test-support の裏の試験は simd128 の構成とこの段でだけ lint される。rustflags 系は外し、置き場は simd128 の段と分ける。
  log "cargo clippy (crates/contract tests, wasm32-unknown-unknown, scalar) -D warnings"
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS -u CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS \
    cargo clippy -p fandhe-silicon-contract --tests --locked --target wasm32-unknown-unknown \
    --no-default-features --features contract-core,cpu-isa,cpu-ops,test-support \
    --target-dir "${root_target_dir}/wasm32-scalar" -- -D warnings

  # wasm32 の組で一時の crate を cargo check し、行ごとの期待と照らす（本体の失敗はそのまま伝わる）。
  log "wasm-compile-probe-check (wasm32 compile probes)"
  "${DIR}/wasm-compile-probe-check.sh"

  # crates/ の simd128 の cfg の出現が全部ビルド時の cfg の中にあり実行時の検出が無いことを見る（TASK-2954 のポインタ。ビルドはしない）。
  log "wasm-build-check --cfg-only (simd128 cfg sites in crates/)"
  "${DIR}/wasm-build-check.sh" --cfg-only

  log "cargo test (wasm/, host)"
  cargo test --manifest-path wasm/Cargo.toml --workspace --locked

  # glue の試験用の feature（TASK-427 のポインタ）を有効にした host の試験。
  log "cargo test (wasm/, host, wasm-glue features operand-check,stub-flow)"
  cargo test --manifest-path wasm/Cargo.toml -p wasm-glue --features operand-check,stub-flow --locked

  # operand-check 単独では core の test-support を引かないこと（stub-flow 経由の有効化に隠れないこと）の確認。
  log "cargo test (wasm/, host, wasm-glue feature operand-check only)"
  cargo test --manifest-path wasm/Cargo.toml -p wasm-glue --features operand-check --locked

  log "cargo build (wasm/, wasm32-unknown-unknown, profile wasm-size)"
  cargo build --manifest-path wasm/Cargo.toml --workspace --locked \
    --target wasm32-unknown-unknown --profile wasm-size

  # ビルドが終わっただけで成功扱いにせず、成果物の .wasm が実在して空でないことを確かめる。
  target_dir="$(cargo metadata --format-version 1 --no-deps --locked --manifest-path wasm/Cargo.toml | jq -r '.target_directory')"
  wasm_file="${target_dir}/wasm32-unknown-unknown/wasm-size/wasm_glue.wasm"
  if [ ! -s "${wasm_file}" ]; then
    echo "error: missing or empty build artifact: ${wasm_file}" >&2
    exit 1
  fi
  log "artifact: wasm_glue.wasm exists and is not empty"

  log "deps-check (wasm/)"
  "${DIR}/deps-check.sh" --allow-path-root "${ROOT_DIR}/crates" "${ROOT_DIR}/wasm/Cargo.toml"
}

main "$@"
