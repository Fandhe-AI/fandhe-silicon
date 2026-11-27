#!/usr/bin/env bash
# scripts/*.sh が共有するヘルパー。直接実行せず source して使う:
#   DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
#   source "${DIR}/lib.sh"
#
# 呼び出し元は `set -euo pipefail` を引き継ぐため、未定義変数・失敗した
# コマンド・パイプライン途中の失敗はその場でスクリプトを中断し、終了コードが
# そのまま呼び出し元（人・`make`・lefthook）へ伝播する。
set -euo pipefail

# 本ファイルの親ディレクトリ（= リポジトリルート）を cwd に依存せず解決する。
# `scripts/check.sh` を直接叩いても `make check` 経由でも同じ対象を扱うための前提。
repo_root() {
  local lib_dir
  lib_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  (cd "${lib_dir}/.." && pwd)
}

ROOT_DIR="$(repo_root)"
# shellcheck disable=SC2034 # source した側のスクリプトで参照する
readonly ROOT_DIR

# require_cmd <name>: PATH 上に無ければ明確なメッセージで失敗する。
# 導入は一切試みない（導入手順の案内は doctor.sh / README の役割）。
require_cmd() {
  local cmd="$1"
  if ! command -v "${cmd}" >/dev/null 2>&1; then
    echo "error: required command not found on PATH: ${cmd} (run \`make doctor\` for details)" >&2
    return 1
  fi
}

# reject_args <script-name> "$@": 引数を取らないスクリプトで未知の入力を
# 黙って無視せず、usage を出して終了コード 2（誤用）で止める。
reject_args() {
  local script_name="$1"
  shift
  if [ "$#" -ne 0 ]; then
    echo "usage: ${script_name} (no arguments)" >&2
    exit 2
  fi
}

log() {
  echo "[$(basename "$0")] $*" >&2
}

# private_test_dir <prefix>: 回帰テストの作業のディレクトリを、経路を差し替えられない一時の領域の直下に排他的に作り、
# そのパスを標準出力へ出す（mode 0700）。共有の一時の領域でも、作ってから消すまでの間にほかの人が経路を差し替えて
# 別の場所の権限を変えさせたり消させたりできないことを、作る前に確かめる。
# - 一時の領域（`TMPDIR`、無ければ `/tmp`）はリンクを解いてから使う
# - 一時の領域とその祖先は、どれも持ち主が実行者か root で、group・other が書けないか sticky（ルートから順に確かめる）
# - macOS では拡張の ACL も付いていない（`/bin/ls -ldeq` の mode の欄の末尾の `+` と、拡張属性と併存するときの ACL の
#   項目の行。確かめられなければ付いているものとして扱う）
# 満たさなければ何も作らずに失敗する。Linux では作ったディレクトリから継承される ACL（既定の ACL）を外し、中に作る
# fixture が umask に従うようにする。python3 が要る。
private_test_dir() {
  python3 -I - "$1" "${TMPDIR:-/tmp}" <<'PY'
import errno, os, re, stat, subprocess, sys, tempfile

prefix, base = sys.argv[1], os.path.realpath(sys.argv[2])
me = os.geteuid()


def has_acl(path):
    if sys.platform != "darwin":
        return False
    try:
        out = subprocess.run(["/bin/ls", "-ldeq", "--", path], capture_output=True, check=True).stdout.decode()
    except (OSError, subprocess.CalledProcessError, UnicodeDecodeError):
        return True
    lines = out.splitlines()
    if not lines or not lines[0].split():
        return True
    return lines[0].split()[0].endswith("+") or any(re.match(r"\s*[0-9]+:", l) for l in lines[1:])


# ルートから順に確かめる。確かめ終えた祖先はほかの人が差し替えられないので、次の要素の lstat も同じ実体を見る。
chain = [base]
while os.path.dirname(chain[-1]) != chain[-1]:
    chain.append(os.path.dirname(chain[-1]))
for p in reversed(chain):
    try:
        st = os.lstat(p)
    except OSError as e:
        sys.exit(f"error: cannot check the temp dir path: {p}: {e.strerror}")
    mode = st.st_mode
    if not (stat.S_ISDIR(mode) and st.st_uid in (me, 0)
            and (mode & 0o022 == 0 or mode & stat.S_ISVTX) and not has_acl(p)):
        sys.exit(f"error: the temp dir path can be changed by others: {p}")
work = tempfile.mkdtemp(prefix=prefix + ".", dir=base)
if sys.platform.startswith("linux"):
    try:
        os.removexattr(work, "system.posix_acl_default")
    except OSError as e:
        if e.errno not in (errno.ENODATA, errno.ENOTSUP, errno.EOPNOTSUPP):
            os.rmdir(work)  # 呼び出し側はパスを受け取る前なので、作ったばかりの空のディレクトリをここで片づける
            sys.exit(f"error: cannot remove the default ACL: {work}: {e.strerror}")
print(work)
PY
}
