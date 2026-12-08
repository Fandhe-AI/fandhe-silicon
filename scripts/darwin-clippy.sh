#!/usr/bin/env bash
# macOS 向け（aarch64-apple-darwin）の clippy を Linux でも流す（型検査だけで、リンクも実行もしない）。
# - 目的: `cfg(target_os = "macos")` でだけビルドされる Metal の背後実装の lint を、ubuntu の `verify` でも拾う
# - 前提: rustup の target `aarch64-apple-darwin` が導入済み（無ければ skip せず失敗する。導入は CI の step か手元の rustup）
# - 終了コード: 0 合格 / 1 clippy の失敗 / 2 誤用・前提の不足
# 呼び出し元: `make darwin-clippy`、CI の `verify` ジョブ。ソースは変更しない。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

reject_args "$(basename "$0")" "$@"
require_cmd cargo || exit 2
require_cmd rustup || exit 2

readonly DARWIN_TARGET="aarch64-apple-darwin"
if ! rustup target list --installed | grep -qx "${DARWIN_TARGET}"; then
  echo "error: rustup target not installed: ${DARWIN_TARGET} (run: rustup target add ${DARWIN_TARGET})" >&2
  exit 2
fi

cd "${ROOT_DIR}"
echo "==> cargo clippy --workspace --target ${DARWIN_TARGET} --all-targets --all-features -- -D warnings"
cargo clippy --workspace --target "${DARWIN_TARGET}" --all-targets --all-features -- -D warnings
