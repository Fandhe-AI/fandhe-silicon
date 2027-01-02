#!/usr/bin/env bash
# Windows 向け（x86_64-pc-windows-msvc）の clippy を、次の 3 組で Linux でも流す（型検査だけで、リンクも実行もしない）。
# - 契約の crate の GL の背後実装の feature だけの組: `cfg(target_os = "windows")` でだけコンパイルされる GL の子モジュールの lint を拾う（TASK-2584 のポインタ）
# - 共通の crate の `ext-interop` だけの組: `cfg(windows)` でだけコンパイルされる相互運用の欄と口の lint を拾う（TASK-2129 のポインタ）
# - 契約の crate の DX12 の compute の feature を含む組: Windows の target でだけコンパイルされるモジュールの lint を拾う（TASK-234 のポインタ）
# - 前提: rustup の target `x86_64-pc-windows-msvc` が導入済み（無ければ skip せず失敗する。導入は CI の step か手元の rustup）
# - 終了コード: 0 合格 / 1 clippy の失敗（cargo の非 0 を 1 にそろえる） / 2 誤用・前提の不足
# 呼び出し元: `make gl-windows-clippy`、CI の `verify` ジョブ。ソースは変更しない。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

reject_args "$(basename "$0")" "$@"
require_cmd cargo || exit 2
require_cmd rustup || exit 2

readonly WINDOWS_TARGET="x86_64-pc-windows-msvc"
# rust-toolchain.toml の toolchain で target を照らすため、先にリポジトリのルートへ移る。
cd "${ROOT_DIR}"
if ! rustup target list --installed | grep -x "${WINDOWS_TARGET}" >/dev/null; then
  echo "error: rustup target not installed: ${WINDOWS_TARGET} (run: rustup target add ${WINDOWS_TARGET})" >&2
  exit 2
fi

echo "==> cargo clippy -p fandhe-silicon-contract --target ${WINDOWS_TARGET} --all-targets --no-default-features --features backend-gl -- -D warnings"
if ! cargo clippy -p fandhe-silicon-contract --target "${WINDOWS_TARGET}" --all-targets --no-default-features --features backend-gl -- -D warnings; then
  exit 1
fi
echo "==> cargo clippy -p fandhe-silicon-core --target ${WINDOWS_TARGET} --all-targets --no-default-features --features ext-interop -- -D warnings"
if ! cargo clippy -p fandhe-silicon-core --target "${WINDOWS_TARGET}" --all-targets --no-default-features --features ext-interop -- -D warnings; then
  exit 1
fi
echo "==> cargo clippy -p fandhe-silicon-contract --target ${WINDOWS_TARGET} --all-targets --no-default-features --features contract-core,cpu-isa,cpu-ops,backend-dx12-compute -- -D warnings"
if ! cargo clippy -p fandhe-silicon-contract --target "${WINDOWS_TARGET}" --all-targets --no-default-features --features contract-core,cpu-isa,cpu-ops,backend-dx12-compute -- -D warnings; then
  exit 1
fi
echo "gl-windows-clippy: passed"
