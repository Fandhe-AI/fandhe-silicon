#!/usr/bin/env bash
# GLSL の compute シェーダーを SPIR-V にコンパイルし、同じ入力から作った出力のバイト列が再現するかを見る
# （spec TASK-99 のポインタ。親 Issue #388 の 1/6）。入力ごとに別々の一時ディレクトリで 2 回コンパイルし、
# 出力の SHA-256 が一致するかを比べる。
# 呼び出し元: 手元の直接実行。make ターゲットは持たない: GLSL の引数が要るため
# （scripts/rerun-compare.sh と同じ扱い）。入力の GLSL はリポジトリに置かない。
#
# 使い方:
#   scripts/spirv-repro-check.sh [--glslang <コマンド>] <名前>=<GLSL のパス> [<名前>=<GLSL のパス> ...]
#   --glslang の既定は glslangValidator（PATH 上のコマンド）。絶対パスの差し替えもできる。
#   名前は [a-z0-9_-]{1,64} で重複しない。GLSL のパスは読める通常のファイルで、先頭が `-` でないもの。1 件以上。
# コンパイラへ渡す引数: -V --target-env vulkan1.3 -o <一時ディレクトリ>/<名前>.spv <GLSL のパス>（これだけ）。
# 終了コード: 0 全件一致 / 1 不一致あり / 2 誤用・前提の不足・コンパイルの失敗（2 を成功扱いにしない）。
# 標準出力（終了コード 0 と 1。入力は引数の順）:
#   glslang_version=<--version の 1 行目。印字できる ASCII の 200 文字まで。取れなければ unavailable。記録だけで照らさない>
#   op=<名前> sha256_1=<16 進 64 桁> sha256_2=<16 進 64 桁> same=<true|false>
#   reproduction matched=<一致した数> total=<入力の数> label=<ok|ng>   （ok は全件一致のときだけ）
# 標準エラー: 誤用は `usage: ...`、前提の不足と失敗は `error: <固定の文言>`
#   （コンパイルの失敗は `error: compile failed (op=<名前> run=<1|2>)`）。
# 出すのは検査済みの名前・ハッシュ・件数・ラベル・版の 1 行・固定の文言だけ。一時ディレクトリ・入力のパス・
#   ホスト名・環境変数の値は出さず、コンパイラの出力は捨てる。一時ディレクトリは終了時（EXIT・INT・TERM）に消す。
# 実行環境: macOS の bash 3.2 と同梱の python3（3.8 以上の標準ライブラリだけ）でも動く。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

USAGE="usage: spirv-repro-check.sh [--glslang <command>] <name>=<glsl path> [<name>=<glsl path> ...]"

usage_exit() {
  echo "${USAGE}" >&2
  exit 2
}

GLSLANG="glslangValidator"
NAMES=()
PATHS=()

while [ "$#" -gt 0 ]; do
  case "$1" in
    --glslang)
      [ "$#" -ge 2 ] || usage_exit
      GLSLANG="$2"
      [ -n "${GLSLANG}" ] || usage_exit
      shift 2
      ;;
    -*)
      usage_exit
      ;;
    *)
      case "$1" in
        *=*) ;;
        *) usage_exit ;;
      esac
      name="${1%%=*}"
      path="${1#*=}"
      [ -n "${name}" ] && [ -n "${path}" ] || usage_exit
      [ "${#name}" -le 64 ] || usage_exit
      rest="${name//[abcdefghijklmnopqrstuvwxyz0123456789_-]/}"
      [ -z "${rest}" ] || usage_exit
      case "${path}" in
        -*) usage_exit ;;
      esac
      [ -f "${path}" ] && [ -r "${path}" ] || usage_exit
      i=0
      while [ "${i}" -lt "${#NAMES[@]}" ]; do
        [ "${NAMES[${i}]}" != "${name}" ] || usage_exit
        i=$((i + 1))
      done
      NAMES+=("${name}")
      PATHS+=("${path}")
      shift
      ;;
  esac
done
[ "${#NAMES[@]}" -ge 1 ] || usage_exit

require_cmd python3 || exit 2
case "${GLSLANG}" in
  */*)
    if ! { [ -f "${GLSLANG}" ] && [ -x "${GLSLANG}" ]; }; then
      echo "error: glslang command not found" >&2
      exit 2
    fi
    ;;
  *)
    if ! command -v "${GLSLANG}" >/dev/null 2>&1; then
      echo "error: glslang command not found" >&2
      exit 2
    fi
    ;;
esac

WORK=""
cleanup() {
  if [ -n "${WORK}" ]; then
    rm -rf -- "${WORK}"
  fi
}
trap cleanup EXIT
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM
# 一時の領域とその祖先が他者に差し替えられないことを確かめてから作る（lib.sh の private_test_dir）。
if ! WORK="$(private_test_dir spirv-repro-check 2>/dev/null)"; then
  WORK=""
  echo "error: cannot create a private temporary directory" >&2
  exit 2
fi

# --version の 1 行目を整える。終了コードが 0 以外・空・例外のときは unavailable。
version_line() {
  python3 -I -c '
import subprocess
import sys

try:
    r = subprocess.run(
        [sys.argv[1], "--version"],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        timeout=30,
    )
    first = r.stdout.decode("ascii", "ignore").splitlines()[0] if r.returncode == 0 and r.stdout else ""
    out = "".join(c for c in first if " " <= c <= "~")[:200]
except Exception:
    out = ""
print(out if out else "unavailable")
' "$1"
}

# ファイルの SHA-256 を 16 進 64 桁で出す。読めなければ何も出さず 1 で終わる。
sha256_of() {
  python3 -I -c '
import hashlib
import sys

try:
    h = hashlib.sha256()
    with open(sys.argv[1], "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    print(h.hexdigest())
except Exception:
    sys.exit(1)
' "$1"
}

echo "glslang_version=$(version_line "${GLSLANG}")"

# 1 回分のコンパイルとハッシュ。ハッシュを標準出力へ出す。後始末は呼び出し側。
compile_once() {
  local name="$1" path="$2" run="$3" d sum
  d="$(mktemp -d "${WORK}/run.XXXXXX" 2>/dev/null)" || {
    echo "error: cannot create a private temporary directory" >&2
    return 2
  }
  if ! "${GLSLANG}" -V --target-env vulkan1.3 -o "${d}/${name}.spv" "${path}" </dev/null >/dev/null 2>&1 \
    || [ ! -f "${d}/${name}.spv" ]; then
    echo "error: compile failed (op=${name} run=${run})" >&2
    return 2
  fi
  if ! sum="$(sha256_of "${d}/${name}.spv")"; then
    echo "error: cannot hash the output (op=${name} run=${run})" >&2
    return 2
  fi
  rm -rf -- "${d}"
  echo "${sum}"
}

matched=0
total="${#NAMES[@]}"
i=0
while [ "${i}" -lt "${total}" ]; do
  name="${NAMES[${i}]}"
  path="${PATHS[${i}]}"
  sum1="$(compile_once "${name}" "${path}" 1)" || exit 2
  sum2="$(compile_once "${name}" "${path}" 2)" || exit 2
  if [ "${sum1}" = "${sum2}" ]; then
    same="true"
    matched=$((matched + 1))
  else
    same="false"
  fi
  echo "op=${name} sha256_1=${sum1} sha256_2=${sum2} same=${same}"
  i=$((i + 1))
done

if [ "${matched}" -eq "${total}" ]; then
  label="ok"
else
  label="ng"
fi
echo "reproduction matched=${matched} total=${total} label=${label}"
[ "${label}" = "ok" ] || exit 1
