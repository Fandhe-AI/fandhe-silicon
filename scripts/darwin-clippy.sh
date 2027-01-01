#!/usr/bin/env bash
# macOS 向け（aarch64-apple-darwin）の clippy を Linux でも流す（型検査だけで、リンクも実行もしない）。
# - 目的: `cfg(target_os = "macos")` でだけビルドされる Metal の背後実装の lint と、macOS 向けの target での `backend-vulkan` を含む組の lint を、ubuntu の `verify` でも拾う
# - 組: workspace の `--all-features`、契約の crate の `backend-metal` だけの組、契約の crate の `backend-vulkan` を含む 3 組の計 5 回
# - 前提: rustup の target `aarch64-apple-darwin` が導入済み（無ければ skip せず失敗する。導入は CI の step か手元の rustup）
# - 終了コード: 0 合格 / 1 clippy の失敗（cargo の非 0 を 1 にそろえる） / 2 誤用・前提の不足
# 呼び出し元: `make darwin-clippy`、CI の `verify` ジョブ。ソースは変更しない。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

reject_args "$(basename "$0")" "$@"
require_cmd cargo || exit 2
require_cmd rustup || exit 2

readonly DARWIN_TARGET="aarch64-apple-darwin"
# rust-toolchain.toml の toolchain で target を照らすため、先にリポジトリのルートへ移る。
cd "${ROOT_DIR}"
if ! rustup target list --installed | grep -qx "${DARWIN_TARGET}"; then
  echo "error: rustup target not installed: ${DARWIN_TARGET} (run: rustup target add ${DARWIN_TARGET})" >&2
  exit 2
fi

echo "==> cargo clippy --workspace --target ${DARWIN_TARGET} --all-targets --all-features -- -D warnings"
if ! cargo clippy --workspace --target "${DARWIN_TARGET}" --all-targets --all-features -- -D warnings; then
  exit 1
fi

# 既定で無効の feature の裏の定義を、無効の組から参照していないかを拾う（--all-features だけでは見えない）。
echo "==> cargo clippy -p fandhe-silicon-contract --target ${DARWIN_TARGET} --all-targets --features backend-metal -- -D warnings"
if ! cargo clippy -p fandhe-silicon-contract --target "${DARWIN_TARGET}" --all-targets --features backend-metal -- -D warnings; then
  exit 1
fi

# 契約の crate の `backend-vulkan` を含む組（既定の feature なし。TASK-1514 のポインタ）。
# どれも `backend-vulkan-portability` を含まず、Apple で Vulkan の module が無い形を見る（入る形は `--all-features` の 1 回）。
# 1 つ目は名前を並べた組なので、feature を足しても自動では入らない。
# 2 つ目は Metal を含まず `backend-vulkan` と `backend-cuda` を含む組、3 つ目は `backend-vulkan` と `hot-reload` だけの組。
readonly CONTRACT_SETS=(
  "api-validation,artifact-inspection,backend-cuda,backend-dx12-compute,backend-gl,backend-metal,backend-vulkan,contract-core,cpu-isa,cpu-ops,ext-interop,fault-injection,graphics,hot-reload,native-blocking-wait,native-handles,pvrtc-probe,shader-validation,sync-request,test-support,vulkan-shader-arith,wgsl"
  "contract-core,cpu-isa,cpu-ops,backend-vulkan,backend-cuda,graphics,ext-interop"
  "backend-vulkan,hot-reload"
)
for set in "${CONTRACT_SETS[@]}"; do
  echo "==> cargo clippy -p fandhe-silicon-contract --target ${DARWIN_TARGET} --all-targets --no-default-features --features ${set} -- -D warnings"
  if ! cargo clippy -p fandhe-silicon-contract --target "${DARWIN_TARGET}" --all-targets --no-default-features --features "${set}" -- -D warnings; then
    exit 1
  fi
done
