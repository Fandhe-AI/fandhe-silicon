#!/usr/bin/env bash
# 測定専用の別 workspace（measure/）の品質ゲート（非破壊）: fmt --check・clippy（-D warnings）・test・依存の検査。
# 呼び出し元: `make measure-verify`。CI の deny ジョブも同じ make ターゲットを呼ぶ。
# ソースは変更しない。ネットワーク不要（--locked で Cargo.lock の不一致を失敗させる）。
# 回帰テストは持たない（verify.sh と同じく、検査本体を持たず既存の道具を順に呼ぶ入口のため）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

# 試験の一時ディレクトリの親（実行ごとに新しく作り、終わりに消す）。EXIT の trap から読むので、関数の外に置く。
MEASURE_TEST_TMP=""

cleanup_test_tmp() {
  if [[ -n "${MEASURE_TEST_TMP}" ]]; then
    # 権限を落とした試験のディレクトリも消せるように、ツリーの中のディレクトリにだけ自分の権限を戻してから消す
    # （`find` はリンクをたどらない。ファイルには触れないので、ハードリンクでツリーの外と共有する inode の権限も変えない）。
    # 1 つずつ（`\;`）にして、降りる前にそのディレクトリへ権限を戻す（まとめると、権限の無いディレクトリに降りられない）。
    find "${MEASURE_TEST_TMP}" -type d -exec chmod u+rwx {} \; 2>/dev/null || true
    rm -rf "${MEASURE_TEST_TMP}"
  fi
}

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

  # `measure-clock-resolution` の試験は作った一時ディレクトリを消さずに残す（`test_dir` の module の説明）。試験の
  # `TMPDIR` を、この実行だけのディレクトリ（`mktemp -d`。mode 0700）にして、終わりに丸ごと消す（実行のたびに溜まらない）。
  local made
  made="$(mktemp -d "${TMPDIR:-/tmp}/measure-verify.XXXXXX")"
  # 後始末の対象を先に決めてから、絶対パスに直す（`TMPDIR` が相対でも、試験〔package のルートで動く〕と後始末が同じ場所を指す）。
  MEASURE_TEST_TMP="${made}"
  trap cleanup_test_tmp EXIT
  MEASURE_TEST_TMP="$(cd "${made}" && pwd -P)"

  log "cargo test (measure/)"
  TMPDIR="${MEASURE_TEST_TMP}" cargo test --manifest-path measure/Cargo.toml --workspace --all-features --locked

  # `measure-metal-gemm-arm` は GEMM の比較の腕を feature `gemm-gate`（核の試験専用の `test-support` を有効にする）の
  # 裏に置く。上の --all-features では見えない、feature を外した構成も lint と試験にかける。
  log "cargo clippy (measure-metal-gemm-arm, --no-default-features) -D warnings"
  cargo clippy --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --no-default-features --all-targets --locked -- -D warnings
  log "cargo test (measure-metal-gemm-arm, --no-default-features)"
  TMPDIR="${MEASURE_TEST_TMP}" cargo test --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --no-default-features --locked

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
