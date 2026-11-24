#!/usr/bin/env bash
# Metal の実機（Mac mini）で試験を流す回の手順を助けるスクリプト（spec TASK-19・TASK-28 のポインタ）。
# 呼び出し元: `docs/metal-run-procedure.md` の手順（実機に届く端末のセッションが直接実行する）と、
# 回帰テスト `scripts/test-metal-session.sh`。make ターゲットは持たない（サブコマンドと引数が要るため。
# 既定の入力を持たせると「実物を流した」と誤解させる）。
#
# 使い方:
#   scripts/metal-session.sh probe
#   scripts/metal-session.sh pinned-build --target-dir <dir>
#   scripts/metal-session.sh run --combination <name> [--permissions <csv>] [--validation-layer] [--gate-cell <id>] [--developer-dir <dir>] [--no-caffeinate] -- <command> [args...]
#   scripts/metal-session.sh redact <words-file> <input> <output>
#   scripts/metal-session.sh scan <words-file> <file>...
# 終了コード: 0 成功 / 1 違反（置き換えの後に語か形が残る・入力が不適）/ 2 誤用・前提の不足。
# `run` は起動したコマンドの終了コードをそのまま返す。
#
# probe: 環境の集計値を JSON で標準出力へ出す。キーは回の前後の環境の欄（utc・power_source・
#   low_power_mode・thermal_warning・loadavg）と同じ名前と型。欄に入らない参考の値（スリープの
#   分数）は `reference` の下にまとめる。macOS 以外では 2 で終わる。取れなかった値は null にして
#   `unavailable` にその名前を並べ、JSON を出したうえで 1 で終わる（黙って既定値を入れない）。
#   コマンドの出力は全文を流さず、正規表現で数値と決まった語だけを取り出す
#   （ホスト名・ユーザー名・プロセス名・識別子は出力に出ない）。
#   常駐プロセスと GUI のログインの状態は人が記入する欄で、触れない（`not_probed` に名前を出す）。
# pinned-build: `measure-clock-resolution` の bin を、Cargo の設定の影響を受けない形でビルドする入口。
#   引数は出力先の --target-dir <dir> だけで、<dir> は存在しない、または空のディレクトリに限る（シンボリックリンクと、
#   最後の要素が `.`・`..` の指定は拒む）。ビルドの前に、作業ツリーが clean であること（未追跡のファイルも無いこと）を確かめ、
#   `HEAD` の SHA を読む。その SHA の木だけを一時のディレクトリへ取り出し（local clone ＋ `checkout --detach`。確認の後に
#   別の端末でブランチが切り替わっても、埋め込む SHA と違うソースをビルドしない）、取り出した側が SHA の木と一致することを確かめる。
#   取り出した側のルートとその祖先の全部に `.cargo/config`・`.cargo/config.toml` が無いことを確かめ、どれかに当たれば
#   何もビルドせず 2 で終わる。
#   一時のディレクトリの空の CARGO_HOME を使い、`env -i` で環境を絞る（PATH・HOME・RUSTUP_HOME〔設定されているときだけ〕と
#   CARGO_HOME だけ。`CARGO_*` と RUSTFLAGS 系は渡さない）。その環境でだけ CLOCK_RESOLUTION_PINNED_BUILD=<HEAD の 40 桁の SHA> を付け、
#   取り出した側で `cargo build --locked --release --manifest-path measure/Cargo.toml -p measure-clock-resolution --bins --target-dir <dir>` を流す
#   （`--config` は渡さない）。終わったら一時のディレクトリ（CARGO_HOME と取り出した木）を消す。cargo の終了コードをそのまま返す。
#   空の CARGO_HOME なので、依存の取得にはネットワークが要る。この印は、このスクリプトが設定を確かめて付ける。
#   手で環境変数を付けたビルドは、この確かめを通っていない。
# run: 試験の枠が読む環境変数と DEVELOPER_DIR を設定して、`--` 以降のコマンドを exec する。
#   --validation-layer を付けたときだけ、検証レイヤーの環境変数（MTL_DEBUG_LAYER・MTL_SHADER_VALIDATION）を
#   どちらも 1 にする。付けないときは 2 つとも外し、呼び出し側の環境から引き継がない。
#   --gate-cell <id> は GEMM の門の run で流す 1 セルの識別名を渡す（1 プロセス 1 セル。セルを回すループは
#   呼び出し側が持つ）。付けないときは外す。値の形（[a-z0-9-]・64 文字以下）だけ検査し、
#   知らない識別名かどうかは枠が決める。
#   組み合わせの名前は既定を持たず必須。許可は --permissions で明示したときだけ設定し、
#   呼び出し側の環境に同名の変数があっても引き継がない。DEVELOPER_DIR は --developer-dir か
#   呼び出し側の環境の値（実在するディレクトリ）が要る。既定の開発者ディレクトリは切り替えない。
#   スリープの抑止は既定で `caffeinate -i` の下で起動する。外すのは --no-caffeinate を付けたときだけ
#   （caffeinate が見つからず --no-caffeinate も無いときは起動せず 2）。
# redact / scan: 持ち帰るテキストの置き換えと漏れの検索。語の一覧（1 行に「語 TAB 印」。印は
#   `<` + [A-Za-z0-9-]+ + `>`。機材の別名に英大文字を含んでよい）は機材の側に置く。git の作業ツリーの
#   中にある一覧と、作業ツリーの中への出力は拒否する（ハードリンクは検出しない）。語は固定の文字列
#   （正規表現として解釈しない・大文字小文字を区別する・長い語を先に置き換える）。出力とエラーに
#   語も印も出さず、件数と行番号だけを出す。置き換えは別のファイルへ書く（入力と既存のファイルを
#   上書きしない）。
#   値を前もって知らないものは「形」で拾う: IPv4 アドレス・IPv6 アドレス・UUID。`scan` は語の一覧に
#   加えて、この 3 種の形が残っていても 1 で終わる（種類ごとの件数と行番号だけを出し、値は出さない。
#   検出を切るオプションは無い）。`redact` は語の置き換えのあと、`scan` と同じ判定で拾った形を、
#   IPv4・IPv6 は `<ip>`、UUID は `<uuid>` に置き換える（切るオプションは無い。この 2 つの印は予約で、
#   語の一覧の印に同じものを使ってよいが、語がこの印の中に含まれる一覧は拒否する）。種類ごとの
#   置き換えの件数と先頭の行番号だけを出し、値も印も出さない。置き換えの後に語か形が残るなら
#   何も書かずに 1 で終わる。
#   形は取りこぼすより置き換えすぎる側に倒す。前後が何であっても 0〜255 の 1〜3 桁の数が 4 つドットで
#   つながっていれば IPv4 として置き換わる（版の番号の 4 つ組・5 つ組も `<ip>` になる。出力の件数と
#   行番号を、人が元のファイルと見比べて確かめる）。IPv6 の候補が前の文字を取り込んで切り分けが
#   一意にできないときは候補の全体を置き換える。元の値の断片を残さないよう、置き換えの範囲は一致を含む
#   数字とドットの並び（IPv4）・16 進数字とハイフンの並び（UUID）の全体と、IPv6 のゾーンまで伸ばす。形で拾えない値と語の一覧の漏れは残りうるので、
#   `scan` で確かめ、止まった値を語の一覧に印つきで足して `redact` をやり直す。
#
# 入れていないもの: 設定の変更・プロセスの停止（低電力モードの切り替え・常駐プロセスの停止は人の作業）、
#   `xcode-select` の呼び出し、ネットワーク、プロセスの一覧の取得。
# 実行環境: 実機（macOS）でも流すので bash 3.2 互換・Python 3.8 以上の標準ライブラリだけ。
set -euo pipefail
# `CDPATH` を引き継がない（`cd` が別の場所へ移ったり、標準出力へパスを出したりしないように）。
unset CDPATH
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

# 試験の枠が読む環境変数の名前。綴りは crates/core/src/test_frame/setting.rs に揃える
# （回帰テストが突き合わせる）。
COMBINATION_ENV="FANDHE_SILICON_TEST_MACHINE_COMBINATION"
PERMISSIONS_ENV="FANDHE_SILICON_TEST_PERMISSIONS"
# GEMM の門の run の枠が読む環境変数の名前。綴りは crates/core/src/parity/gemm_gate.rs に揃える
# （回帰テストが突き合わせる）。
GATE_CELL_ENV="FANDHE_SILICON_GEMM_GATE_CELL"
DEBUG_LAYER_ENV="MTL_DEBUG_LAYER"
SHADER_VALIDATION_ENV="MTL_SHADER_VALIDATION"

usage() {
  cat >&2 <<'EOF'
usage:
  metal-session.sh probe
  metal-session.sh pinned-build --target-dir <dir>
  metal-session.sh run --combination <name> [--permissions <csv>] [--validation-layer] [--gate-cell <id>] [--developer-dir <dir>] [--no-caffeinate] -- <command> [args...]
      example name: metal-mac-mini
  metal-session.sh redact <words-file> <input> <output>
  metal-session.sh scan <words-file> <file>...
EOF
  exit 2
}

die() {
  echo "error: $*" >&2
  exit 2
}

# ---- probe ----

cmd_probe() {
  [ "$#" -eq 0 ] || usage
  if [ "$(uname -s 2>/dev/null || true)" != "Darwin" ]; then
    die "probe runs on macOS only"
  fi
  require_cmd python3 || exit 2
  PROBE_TMP="$(mktemp -d "${TMPDIR:-/tmp}/metal-session-probe.XXXXXX")"
  # 取得したコマンドの出力は一時ディレクトリに置き、Python が必要な値だけを取り出す。
  trap 'rm -rf "${PROBE_TMP:?}"' EXIT
  # cap <名前> <コマンド...>: 成功したときだけ ${PROBE_TMP}/<名前> に標準出力を残す。
  cap() {
    local name="$1"
    shift
    if ! "$@" >"${PROBE_TMP}/${name}" 2>/dev/null </dev/null; then
      rm -f "${PROBE_TMP:?}/${name}"
    fi
  }
  cap utc date -u +%Y-%m-%dT%H:%M:%SZ
  cap pmset_g pmset -g
  cap pmset_batt pmset -g batt
  cap pmset_therm pmset -g therm
  cap loadavg sysctl -n vm.loadavg
  python3 -I - "${PROBE_TMP}" <<'PY'
import datetime
import json
import os
import re
import sys

MAX_BYTES = 64 * 1024
d = sys.argv[1]


def read(name):
    p = os.path.join(d, name)
    try:
        with open(p, "rb") as f:
            return f.read(MAX_BYTES).decode("utf-8", errors="replace")
    except OSError:
        return None


def first_int(text, key):
    m = re.search(r"^[ \t]*" + key + r"[ \t]+([0-9]{1,9})\b", text, re.M)
    return int(m.group(1)) if m else None


out = {}
unavailable = []


def put(dst, key, value, label=None):
    dst[key] = value
    if value is None:
        unavailable.append(label or key)


TIME_RE = re.compile(r"([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})Z")


def valid_time(t):
    if t is None:
        return None
    t = t.strip()
    m = TIME_RE.fullmatch(t)
    if m is None:
        return None
    try:
        datetime.datetime(*[int(x) for x in m.groups()])
    except ValueError:
        return None
    return t


put(out, "utc", valid_time(read("utc")))

b = read("pmset_batt")
src = None
if b is not None:
    m = re.search(r"^Now drawing from '(AC Power|Battery Power|UPS Power)'", b, re.M)
    if m:
        src = {"AC Power": "ac", "Battery Power": "battery", "UPS Power": "ups"}[m.group(1)]
put(out, "power_source", src)

g = read("pmset_g")
m = None if g is None else re.search(r"^[ \t]*lowpowermode[ \t]+([01])\b", g, re.M)
put(out, "low_power_mode", None if m is None else m.group(1) == "1")

t = read("pmset_therm")
# 「警告の記録なし」の注記があるときだけ false。注記が無ければ言い切れないので null。
if t is not None and re.search(r"^Note: No thermal warning level has been recorded", t, re.M):
    put(out, "thermal_warning", False)
else:
    put(out, "thermal_warning", None)

la = read("loadavg")
# 受ける範囲は measure-perf の LoadAvg::parse に揃える（整数部 1〜6 桁、小数部は無しか 1〜3 桁）。
num = r"([0-9]{1,6}(?:\.[0-9]{1,3})?)"
m = None if la is None else re.fullmatch(r"\s*\{?\s*" + num + r"\s+" + num + r"\s+" + num + r"\s*\}?\s*", la)
put(out, "loadavg", None if m is None else [float(x) for x in m.groups()])

# 回の記録の欄に入らない参考の値。
ref = {}
for k, key in (
    ("sleep_minutes", "sleep"),
    ("display_sleep_minutes", "displaysleep"),
    ("disk_sleep_minutes", "disksleep"),
):
    put(ref, k, None if g is None else first_int(g, key), "reference." + k)
out["reference"] = ref

out["unavailable"] = unavailable
out["not_probed"] = ["resident_process_stopped", "gui_login_state"]
print(json.dumps(out, indent=2))
if unavailable:
    print("error: %d value(s) unavailable" % len(unavailable), file=sys.stderr)
    sys.exit(1)
PY
}

# ---- pinned-build ----

# pinned-build が使う一時のディレクトリと、出力先の中の印のディレクトリ（EXIT の trap が読む。値は trap の文字列に展開しない）。
PINNED_TMP=""
PINNED_LOCK=""

# EXIT の trap: 一時のディレクトリを消し、自分が作った印のディレクトリだけを消す
# （`PINNED_LOCK` は `mkdir` に成功した実行だけが設定する。競合に負けた実行は、勝った実行の印を消さない）。
# 印を消すので、失敗・中断した実行は出力先を「空のディレクトリ」に戻す。成功した実行は成果物が残るので出力先は空でなくなり、
# 次回は「空でない」として拒まれる（出力先は 1 回の実行ごとに空のものを渡す）。
pinned_cleanup() {
  if [ -n "${PINNED_TMP}" ]; then
    rm -rf -- "${PINNED_TMP}"
  fi
  if [ -n "${PINNED_LOCK}" ]; then
    rmdir -- "${PINNED_LOCK}" 2>/dev/null || true
  fi
}

# pinned-git <git の引数...>: git の場所・設定・オブジェクトを環境変数で差し替えられない形で git を流す
# （`GIT_DIR`・`GIT_WORK_TREE`・`GIT_INDEX_FILE`・`GIT_OBJECT_DIRECTORY`・`GIT_ALTERNATE_OBJECT_DIRECTORIES`・`GIT_COMMON_DIR`・
# `GIT_CEILING_DIRECTORIES`・`GIT_DISCOVERY_ACROSS_FILESYSTEM`・`GIT_CONFIG*` を外す）。
pinned_git() {
  local unset_args=() name
  for name in GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES \
    GIT_COMMON_DIR GIT_CEILING_DIRECTORIES GIT_DISCOVERY_ACROSS_FILESYSTEM; do
    unset_args+=(-u "${name}")
  done
  while IFS= read -r name; do
    unset_args+=(-u "${name}")
  done < <(env | sed -n 's/^\(GIT_CONFIG[A-Za-z0-9_]*\)=.*/\1/p')
  # 利用者のグローバル・システムの git の設定（filter・autocrlf など）と、システムの属性ファイル
  # （`GIT_ATTR_NOSYSTEM`）に左右されないようにする。
  env "${unset_args[@]}" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_ATTR_NOSYSTEM=1 git "$@"
}

# pinned-build --target-dir <dir>: Cargo の設定の影響を受けない形でビルドし、確かめたビルドの印を付ける。
cmd_pinned_build() {
  [ "$#" -eq 2 ] && [ "$1" = "--target-dir" ] || usage
  local target="$2"
  [ -n "${target}" ] || die "--target-dir must not be empty"
  # 末尾のスラッシュを除く（`link/` と書いてもシンボリックリンクの検査が効くように）。
  while [ "${#target}" -gt 1 ] && [ "${target%/}" != "${target}" ]; do
    target="${target%/}"
  done
  # 最後の要素が `.`・`..` の指定（`link/.`・`dir/./`・`..`）は、シンボリックリンクの検査をすり抜けるので拒む。
  case "${target##*/}" in
    . | ..) die "--target-dir must not end with . or .." ;;
  esac
  if [ -e "${target}" ] || [ -L "${target}" ]; then
    local listing
    if [ -L "${target}" ] || [ ! -d "${target}" ]; then
      die "--target-dir must not exist or must be an empty directory"
    fi
    # 列挙が成功して結果が空のときだけ進む（読めないディレクトリは拒む）。`$(...)` は末尾の改行を落とすので、
    # 列挙の後に印（x）を足して比べる（名前が改行だけの項目も「空でない」と判定できる）。
    listing="$(ls -A -- "${target}" 2>/dev/null && printf x)" || die "--target-dir cannot be listed"
    [ "${listing}" = "x" ] || die "--target-dir must not exist or must be an empty directory"
  fi
  # 出力先は絶対パスにして渡す。
  case "${target}" in
    /*) ;;
    *) target="$(pwd -P)/${target}" ;;
  esac
  # 中断は、前景の cargo が終わってから bash が trap を走らせる（端末の INT は cargo と rustc にも同じグループで届く。
  # スクリプトだけに TERM が来たときは、cargo の終了を待ってから 143 で終わるので、終わるときに子孫は残らない）。
  trap 'pinned_cleanup' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  # 出力先を排他的に確保してから、clone・ビルドに進む（同じ出力先に 2 つの実行が並行して、どちらも空と判定しても、
  # 印のディレクトリの `mkdir` に成功した 1 つだけが進み、負けた実行は何も書かずに 2 で終わる）。出力先が無ければ
  # `mkdir`（既にあれば失敗）で作る。
  if [ ! -e "${target}" ] && [ ! -L "${target}" ]; then
    mkdir -p -- "$(dirname -- "${target}")" 2>/dev/null || die "cannot create the parent of --target-dir"
    mkdir -- "${target}" 2>/dev/null || die "--target-dir is being created by another run"
  fi
  mkdir -- "${target}/.pinned-build.lock" 2>/dev/null || die "--target-dir is held by another pinned-build"
  PINNED_LOCK="${target}/.pinned-build.lock"
  [ -n "${HOME:-}" ] || die "HOME is not set"
  require_cmd git || exit 2
  require_cmd cargo || exit 2
  # リポジトリのルートは物理パス（`pwd -P`）にする。cargo は物理パスの祖先を読むので、設定ファイルの走査の起点と
  # cargo の作業ディレクトリも同じ値にする。
  local root top top_phys dirty head_sha dir f
  root="$(CDPATH='' cd -P -- "${ROOT_DIR}" && pwd -P)" || die "cannot resolve the repository root"
  # git の検証は、環境変数で場所・設定を差し替えられない形で流す。git の作業ツリーのルートが、cargo の作業
  # ディレクトリ（物理パス）と一致しなければ止める。
  top="$(pinned_git -C "${root}" rev-parse --show-toplevel 2>/dev/null)" || die "not a git work tree"
  top_phys="$(CDPATH='' cd -P -- "${top}" && pwd -P)" || die "cannot resolve the git work tree root"
  [ "${top_phys}" = "${root}" ] || die "the git work tree root differs from the repository root"
  # 作業ツリーが clean であること（未追跡のファイル・submodule のずれを含む。利用者の git の設定で
  # `status.showUntrackedFiles` などが変わっても、同じ判定になるよう引数で固定する）。
  dirty="$(pinned_git -C "${root}" status --porcelain --untracked-files=all --ignore-submodules=none 2>/dev/null)" || die "not a git work tree"
  [ -z "${dirty}" ] || die "work tree is not clean"
  # ビルド元の commit（印の値になる。実行時に `--repo-commit` と照合される）。
  head_sha="$(pinned_git -C "${root}" rev-parse --verify HEAD 2>/dev/null)" || die "cannot read HEAD"
  printf '%s\n' "${head_sha}" | grep -Eqx '[0-9a-f]{40}' || die "HEAD is not a 40-digit commit id"
  # `TMPDIR` は先に絶対パス（物理パス）へ解決し、その配下に作る（相対パスでも、cargo に渡す場所と消す場所が一致する）。
  # 一時のディレクトリの中に、空の CARGO_HOME と、確かめた SHA の木の取り出し先を置く（trap が丸ごと消す）。
  local tmp_base src_dir cargo_home build_root src_head src_dirty tree_list tree_path
  tmp_base="$(CDPATH='' cd -P -- "${TMPDIR:-/tmp}" && pwd -P)" || die "cannot resolve TMPDIR"
  PINNED_TMP="$(mktemp -d "${tmp_base}/pinned-build-cargo-home.XXXXXX")" || die "cannot create a temporary directory"
  src_dir="${PINNED_TMP}/src"
  cargo_home="${PINNED_TMP}/cargo-home"
  mkdir "${cargo_home}" || die "cannot create a temporary directory"
  # 確かめた SHA の木だけを、一時のディレクトリへ取り出してビルドする（確認の後に別の端末でブランチが切り替わっても、
  # 埋め込む SHA と違うソースをビルドしない）。取り出しは、利用者の git の設定（filter・autocrlf・attributes など）に
  # 左右されない形（pinned_git が global・system の設定を読まない・システムの属性ファイルを読まない・autocrlf を切る・
  # 属性ファイルを `/dev/null` にする）の local clone ＋ `checkout --detach <SHA>`。属性そのものは、木に `.gitattributes` が
  # 1 つでもあれば止める（clone は `info/attributes` を持たず、木の `.gitattributes` が無ければ、利用者側の属性の経路は
  # すべて塞がれているので、checkout の変換・展開は何も起きない）。
  # `git archive` は `export-ignore`・`export-subst` が木の属性で内容を変えうるので使わない。
  pinned_git clone --quiet --no-checkout --no-hardlinks -- "${root}" "${src_dir}" >/dev/null 2>&1 || die "cannot copy the repository"
  # 木のパスは `-z` の NUL 区切りの未加工の形で読み（引用符付きや改行入りのパスに左右されない）、各パスの最後の要素が
  # `.gitattributes` かを確かめる。`ls-tree` の成功は必須で、終了コードは一時のファイルに書いてから確かめる
  # （パイプやプロセス置換では、bash 3.2 で終了コードを取りこぼす）。
  tree_list="${PINNED_TMP}/tree-list"
  pinned_git -C "${src_dir}" ls-tree -r -z --name-only "${head_sha}" >"${tree_list}" 2>/dev/null || die "cannot list the tree"
  while IFS= read -r -d '' tree_path; do
    case "${tree_path##*/}" in
      .gitattributes) die "the tree has a .gitattributes file" ;;
    esac
  done <"${tree_list}"
  pinned_git -C "${src_dir}" -c core.autocrlf=false -c core.attributesFile=/dev/null checkout --quiet --detach "${head_sha}" >/dev/null 2>&1 || die "cannot check out the commit"
  build_root="$(CDPATH='' cd -P -- "${src_dir}" && pwd -P)" || die "cannot resolve the extracted source"
  # 取り出した木が、埋め込む SHA の木と一致すること（HEAD が SHA で、未追跡のファイルを含めて変更が無い）。
  src_head="$(pinned_git -C "${build_root}" rev-parse HEAD 2>/dev/null)" || die "cannot read the extracted HEAD"
  [ "${src_head}" = "${head_sha}" ] || die "the extracted tree is not the commit"
  src_dirty="$(pinned_git -C "${build_root}" status --porcelain --untracked-files=all --ignore-submodules=none 2>/dev/null)" || die "cannot check the extracted tree"
  [ -z "${src_dirty}" ] || die "the extracted tree differs from the commit"
  # cargo の作業ディレクトリになる取り出した側の、ルートとその祖先の全部に cargo の設定ファイルが無いこと。
  # cargo は物理パスの祖先を読むので、走査の起点は物理パス（`pwd -P`）。
  dir="${build_root}"
  while :; do
    for f in "${dir}/.cargo/config" "${dir}/.cargo/config.toml"; do
      if [ -e "${f}" ] || [ -L "${f}" ]; then
        die "a cargo config file exists at the build root or an ancestor"
      fi
    done
    [ "${dir}" != "/" ] || break
    dir="$(dirname "${dir}")"
  done
  local envargs=("PATH=${PATH}" "HOME=${HOME}" "CARGO_HOME=${cargo_home}" "CLOCK_RESOLUTION_PINNED_BUILD=${head_sha}")
  if [ -n "${RUSTUP_HOME:-}" ]; then
    envargs+=("RUSTUP_HOME=${RUSTUP_HOME}")
  fi
  local rc=0
  (
    # `cd` の成功を明示の条件にする（`set -e` に頼らない）。移動できなければ cargo を呼ばない。
    CDPATH='' cd -P -- "${build_root}" || {
      echo "error: cannot enter the extracted source" >&2
      exit 2
    }
    env -i "${envargs[@]}" cargo build --locked --release --manifest-path measure/Cargo.toml \
      -p measure-clock-resolution --bins --target-dir "${target}"
  ) || rc=$?
  return "${rc}"
}

# ---- run ----

cmd_run() {
  local combination="" permissions="" have_perm=0 devdir="" caffeinate=1 validation=0 gate_cell="" have_gate=0
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --combination)
        [ "$#" -ge 2 ] || usage
        combination="$2"
        shift 2
        ;;
      --permissions)
        [ "$#" -ge 2 ] || usage
        permissions="$2"
        have_perm=1
        shift 2
        ;;
      --validation-layer)
        validation=1
        shift
        ;;
      --gate-cell)
        [ "$#" -ge 2 ] || usage
        gate_cell="$2"
        have_gate=1
        shift 2
        ;;
      --developer-dir)
        [ "$#" -ge 2 ] || usage
        devdir="$2"
        shift 2
        ;;
      --no-caffeinate)
        caffeinate=0
        shift
        ;;
      --)
        shift
        break
        ;;
      *) usage ;;
    esac
  done
  [ "$#" -ge 1 ] || usage
  [ -n "${combination}" ] || die "--combination is required (no default)"
  # 値の形は core の検査と同じ文字種に揃える（知らない名前かどうかは枠が決める）。
  case "${combination}" in
    *[!abcdefghijklmnopqrstuvwxyz0123456789-]*) die "--combination has characters outside [a-z0-9-]" ;;
  esac
  [ "${#combination}" -le 64 ] || die "--combination is too long"
  if [ "${have_perm}" -eq 1 ]; then
    [ -n "${permissions}" ] || die "--permissions is empty (omit the option to grant nothing)"
    case "${permissions}" in
      *[!abcdefghijklmnopqrstuvwxyz0123456789,-]* | ,* | *, | *,,*) die "--permissions must be comma-separated names of [a-z0-9-]" ;;
    esac
    local commas part
    commas="$(printf '%s' "${permissions}" | tr -cd ',' | wc -c | tr -d ' ')"
    [ "${commas}" -le 15 ] || die "--permissions has too many names"
    local parts
    IFS=, read -r -a parts <<<"${permissions}"
    for part in "${parts[@]}"; do
      [ "${#part}" -le 64 ] || die "--permissions has a too long name"
    done
  fi
  if [ "${have_gate}" -eq 1 ]; then
    [ -n "${gate_cell}" ] || die "--gate-cell is empty (omit the option to select no cell)"
    case "${gate_cell}" in
      *[!abcdefghijklmnopqrstuvwxyz0123456789-]*) die "--gate-cell has characters outside [a-z0-9-]" ;;
    esac
    [ "${#gate_cell}" -le 64 ] || die "--gate-cell is too long"
  fi
  if [ -z "${devdir}" ]; then
    devdir="${DEVELOPER_DIR:-}"
  fi
  [ -n "${devdir}" ] || die "developer directory is required (--developer-dir or DEVELOPER_DIR)"
  case "${devdir}" in
    /*) ;;
    *) die "developer directory must be an absolute path" ;;
  esac
  [ -d "${devdir}" ] || die "developer directory does not exist"
  command -v "$1" >/dev/null 2>&1 || die "command not found: $1"
  if [ "${caffeinate}" -eq 1 ]; then
    command -v caffeinate >/dev/null 2>&1 || die "caffeinate not found on PATH"
  fi

  export "${COMBINATION_ENV}=${combination}"
  if [ "${have_perm}" -eq 1 ]; then
    export "${PERMISSIONS_ENV}=${permissions}"
  else
    unset "${PERMISSIONS_ENV}"
  fi
  if [ "${validation}" -eq 1 ]; then
    export "${DEBUG_LAYER_ENV}=1" "${SHADER_VALIDATION_ENV}=1"
  else
    unset "${DEBUG_LAYER_ENV}" "${SHADER_VALIDATION_ENV}"
  fi
  if [ "${have_gate}" -eq 1 ]; then
    export "${GATE_CELL_ENV}=${gate_cell}"
  else
    unset "${GATE_CELL_ENV}"
  fi
  export DEVELOPER_DIR="${devdir}"
  if [ "${caffeinate}" -eq 1 ]; then
    exec caffeinate -i "$@"
  fi
  exec "$@"
}

# ---- redact / scan ----

# mode(redact|scan) と引数を Python に渡す。シェルは入力の値に触れない。
text_tool() {
  require_cmd python3 || exit 2
  python3 -I - "${ROOT_DIR}" "$@" <<'PY'
import heapq
import os
import re
import stat
import subprocess
import sys

MAX_WORDS_BYTES = 1024 * 1024
MAX_INPUT_BYTES = 64 * 1024 * 1024
MAX_WORDS = 10000
MAX_LINES_SHOWN = 20
MARK_RE = re.compile(r"<[A-Za-z0-9-]+>")
# 形で拾った値の置き換えの印。予約で、語の一覧の側で同じ印を使うことは許す。
IP_MARK = b"<ip>"
UUID_MARK = b"<uuid>"
RESERVED_MARKS = ("<ip>", "<uuid>")

# ---- 形で拾う値（値を前もって知らないもの）----
# scan が語の一覧に加えて探す 3 種。バイト列に当てる（バイナリも対象）。誤検出は安全側に倒す:
# 置き換えすぎる側は人が行を確かめ、取りこぼす側は漏れになるため。
# IPv4: 前後が何であっても（英数字・ドット・4 桁以上の数字の一部でも）、0〜255 の 1〜3 桁の数
# （先頭ゼロつきを含む）が 4 つドットでつながっていれば拾う。境界を持たないので後戻りは起きない。
_OCT = rb"(?:25[0-5]|2[0-4][0-9]|[01]?[0-9]{1,2})"
IPV4_RE = re.compile(rb"(?:" + _OCT + rb"\.){3}" + _OCT)
# UUID: ハイフンつきの 8-4-4-4-12 の並びが含まれていれば拾う（前後に 16 進数字や 0x が付いていても）。
# ハイフンなしの 32 桁は、コミットのハッシュや SHA-256 と区別できないので拾わない。
UUID_RE = re.compile(rb"[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}")
# IPv6: 16 進数とコロンだけの最大の区間（コロンを含むもの）を候補にし、形を valid_ipv6 で確かめる。
# 区間の始まりだけに先読みを置くので、長い区間でも後戻りは 1 回で済む。
IPV6_CAND_RE = re.compile(rb"(?<![0-9A-Fa-f:])[0-9A-Fa-f:]*:[0-9A-Fa-f:]*")
_HEXGROUP_RE = re.compile(rb"[0-9A-Fa-f]{1,4}")
_WORD_BYTES = frozenset(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_")
# 16 進でない英字と下線。識別子の一部であることの目印（16 進の文字は区間に取り込まれるため含まない）。
_IDENT_BYTES = frozenset(b"ghijklmnopqrstuvwxyzGHIJKLMNOPQRSTUVWXYZ_")
_ALPHA_PRE_RE = re.compile(rb"([A-Fa-f]{1,4})::")
_ALPHA_POST_RE = re.compile(rb"::([A-Fa-f]{1,4})")


def valid_ipv6(cand):
    """候補が IPv6 の文字列表記（`::` は高々 1 つ）か。

    `::` を含まない形は 8 組ちょうどだけ（時刻 `12:34:56` や 6 組の MAC アドレスは拾わない。
    2 桁 8 組の EUI-64 は形が合うので拾う）。`::` を含む形は 1〜7 組。
    """
    if b":::" in cand:
        return False
    if b"::" in cand:
        if cand.count(b"::") != 1:
            return False
        head, tail = cand.split(b"::")
        groups = (head.split(b":") if head else []) + (tail.split(b":") if tail else [])
        return 1 <= len(groups) <= 7 and all(_HEXGROUP_RE.fullmatch(g) for g in groups)
    groups = cand.split(b":")
    return len(groups) == 8 and all(_HEXGROUP_RE.fullmatch(g) for g in groups)


# 候補の中に、正しい形になりうる連続した一部があるか（ラベルの末尾の 16 進文字が 1 組として
# 取り込まれて 9 組になった形などを逃さないため）。組の境目はコロンだけ。
# (a) `::` の無い並び: 区切りが単独のコロンの 16 進の組が 8 つ連続している。
_WINDOW8_RE = re.compile(rb"(?<![0-9A-Fa-f])(?:[0-9A-Fa-f]{1,4}:){7}[0-9A-Fa-f]{1,4}(?![0-9A-Fa-f])")
# (b)(c) `::` を含む並び: `::` のどちらかの側に正しい組が 1 つでも接していれば、前後を削って正しい形にできる。
_WINDOW_DC_RE = re.compile(
    rb"(?<![0-9A-Fa-f])[0-9A-Fa-f]{1,4}::|::[0-9A-Fa-f]{1,4}(?![0-9A-Fa-f])"
)


def has_ipv6_window(cand):
    return bool(_WINDOW8_RE.search(cand) or _WINDOW_DC_RE.search(cand))


def is_alpha_path(cand):
    """`::` と、数字を含まない 16 進の英字だけでできた並び（Rust のパス `a::b::c` の形）か。"""
    if b"::" not in cand:
        return False
    rest = cand.replace(b"::", b"")
    return rest != b"" and rest.strip(b"abcdefABCDEF") == b""


def ipv6_span(data, m):
    """候補の一致が IPv6 として拾う対象なら、その範囲 (開始, 終了) を返す。対象でなければ None。

    scan の検出と redact の置き換えが共有する判定で、二重に持たない。
    区間の先頭の単独のコロン（`addr:` の直後）と末尾の単独のコロン（ログの区切り）は外して確かめる。
    候補全体が正しい形のとき:
    - 前後の両方が語の文字（`std::fmt` の `d::f` など、パスの `::`）なら拾わない。片側だけなら拾う。
    - Rust のパスの `::`（`>::drop`・`std::{`）は、`::` と英字だけの 1 組（a〜f、数字なし）の形で、
      その組の外側に識別子の文字（g〜z・下線）が直接つながっているときに限り拾わない。
    候補全体が正しい形でないとき（ラベルの末尾の 16 進文字が付いて 9 組になった形、`::` が 2 つ以上
    の並びなど）も、その中に正しい形になる連続した一部があれば拾う（置き換えすぎる側）。ただし
    英字だけの並び（`a::b::c`）は、前後のどちらかが識別子の文字か、両方が語の文字なら拾わない。
    """
    cand = m.group(0)
    s, e = m.span()
    # 範囲は、先頭・末尾の単独のコロンを外した候補。ラベルの末尾の 16 進文字を取り込んだ候補は
    # アドレスとの切り分けが一意にできないので、候補の全体（外したあと）が範囲になる。
    if cand.startswith(b":") and not cand.startswith(b"::"):
        cand = cand[1:]
        s += 1
    if cand.endswith(b":") and not cand.endswith(b"::"):
        cand = cand[:-1]
        e -= 1
    before = s > 0 and data[s - 1] in _WORD_BYTES
    after = e < len(data) and data[e] in _WORD_BYTES
    if not valid_ipv6(cand):
        if not has_ipv6_window(cand):
            return None
        if is_alpha_path(cand):
            ident = (s > 0 and data[s - 1] in _IDENT_BYTES) or (e < len(data) and data[e] in _IDENT_BYTES)
            if ident or (before and after):
                return None
        return (s, e)
    if _ALPHA_PRE_RE.fullmatch(cand) and s > 0 and data[s - 1] in _IDENT_BYTES:
        return None
    if _ALPHA_POST_RE.fullmatch(cand) and e < len(data) and data[e] in _IDENT_BYTES:
        return None
    return None if (before and after) else (s, e)


# (種類名, 正規表現, 範囲を絞る関数(data, 一致) -> (開始, 終了) か None)。種類名は出力に出す（値は出さない）。
# 関数が None のものは一致の範囲そのもの。
SHAPES = (
    ("ipv4", IPV4_RE, None),
    ("ipv6", IPV6_CAND_RE, ipv6_span),
    ("uuid", UUID_RE, None),
)
SHAPE_MARKS = {"ipv4": IP_MARK, "ipv6": IP_MARK, "uuid": UUID_MARK}

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)


def misuse(msg):
    print("error: " + msg, file=sys.stderr)
    sys.exit(2)


def reject(msg):
    print("error: " + msg, file=sys.stderr)
    print("FAILED: 1 violation(s)", file=sys.stderr)
    sys.exit(1)


def git_env():
    return {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


def in_git_tree(directory):
    """directory が、どこかの git の作業ツリー（.git の中を含む）の中にあるか。

    git が使えない・所有者の違いで失敗する場合でも見逃さないよう、祖先に .git があるかも見る。
    """
    real = os.path.realpath(directory)
    for part in real.split(os.sep):
        if part == ".git":
            return True
    d = real
    while True:
        if os.path.lexists(os.path.join(d, ".git")):
            return True
        up = os.path.dirname(d)
        if up == d:
            break
        d = up
    for args in (["--show-toplevel"], ["--is-inside-git-dir"]):
        try:
            r = subprocess.run(
                ["git", "-C", real, "rev-parse"] + args,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                env=git_env(),
                timeout=20,
            )
        except (OSError, subprocess.SubprocessError):
            continue
        if r.returncode == 0:
            out = r.stdout.decode("utf-8", errors="replace").strip()
            if args[0] == "--show-toplevel" or out == "true":
                return True
    return False


def load_words(path, root):
    """語の一覧（1 行に「語 TAB 印」）を読み、語 -> 印 の辞書を返す。"""
    try:
        st = os.stat(path)
    except OSError:
        misuse("words file not found or unreadable")
    rp = os.path.realpath(path)
    rr = os.path.realpath(root)
    if rp == rr or rp.startswith(rr + os.sep) or in_git_tree(os.path.dirname(rp)):
        misuse("words file must be outside any git work tree")
    if not stat.S_ISREG(st.st_mode):
        misuse("words file is not a regular file")
    if st.st_size > MAX_WORDS_BYTES:
        misuse("words file too large")
    try:
        with open(path, "rb") as f:
            raw = f.read(MAX_WORDS_BYTES + 1)
        text = raw.decode("utf-8")
    except (OSError, UnicodeDecodeError):
        misuse("words file is unreadable or not UTF-8")
    if text.startswith("﻿"):
        misuse("words file has a BOM")
    words = {}
    for line in text.split("\n"):
        if line.endswith("\r"):
            line = line[:-1]
        if line == "":
            continue
        if "\t" not in line:
            misuse("words file has a line without a mark")
        word, mark = line.split("\t", 1)
        if word.strip() == "":
            misuse("words file has an empty or whitespace-only word")
        if MARK_RE.fullmatch(mark) is None:
            misuse("words file has a malformed mark")
        if UUID_RE.search(mark.encode("ascii")):
            # 印の文字種にドットもコロンも無いので、印が当たりうる形は UUID だけ。
            # 当たると置き換え後の scan が必ず止まる。
            misuse("words file has a mark with the shape of an IP address or UUID")
        if word in words:
            misuse("words file has a duplicate word")
        words[word] = mark
    if not words:
        misuse("words file has no words")
    if len(words) > MAX_WORDS:
        misuse("words file has too many words")
    for w in words:
        for m in set(words.values()) | set(RESERVED_MARKS):
            if w in m:
                misuse("a word occurs in a replacement mark")
    return words


def read_input(path, as_text):
    try:
        st = os.stat(path)
    except OSError:
        misuse("input not found or unreadable")
    if not stat.S_ISREG(st.st_mode):
        reject("input is not a regular file")
    if st.st_size > MAX_INPUT_BYTES:
        reject("input too large")
    try:
        with open(path, "rb") as f:
            raw = f.read(MAX_INPUT_BYTES + 1)
    except OSError:
        misuse("input not found or unreadable")
    if len(raw) > MAX_INPUT_BYTES:
        reject("input too large")
    if not as_text:
        return raw
    if b"\x00" in raw:
        reject("input is not text")
    try:
        return raw.decode("utf-8")
    except UnicodeDecodeError:
        reject("input is not text")


def byte_pattern(words):
    ws = sorted((w.encode("utf-8") for w in words), key=len, reverse=True)
    return re.compile(b"|".join(re.escape(w) for w in ws))


def residual(pattern, data, span_fn=None):
    """一致の残りの件数と、先頭の行番号（上限まで）を返す。

    span_fn(data, 一致) があれば、None を返す一致は数えない（IPv6 の候補の絞り込み）。
    行番号は前の一致の位置からの差分だけ数え、上限に達したら数えるのをやめて件数だけ数える。
    """
    n = 0
    lines = []
    pos = 0
    ln = 1
    for m in pattern.finditer(data):
        if span_fn is not None and span_fn(data, m) is None:
            continue
        n += 1
        if len(lines) < MAX_LINES_SHOWN:
            ln += data.count(b"\n", pos, m.start())
            pos = m.start()
            if not lines or lines[-1] != ln:
                lines.append(ln)
    return n, lines


# 置き換えの範囲を伸ばすための文字種（検出の判定には使わない。伸ばすのは一致が成立した後だけ）。
_DIGDOT = frozenset(b"0123456789.")
_DIGDOT_RE = re.compile(rb"[0-9.]*")
_HEXDASH = frozenset(b"0123456789ABCDEFabcdef-")
_HEXDASH_RE = re.compile(rb"[0-9A-Fa-f-]*")
_ZONE_RE = re.compile(rb"[A-Za-z0-9_.-]*")


def run_spans(data, pat, members, tail_re, edge):
    """一致を含む、members の文字だけの連続した並びの全体を範囲にして順に返す。

    断片を残さないため、一致の前後に伸ばす。並びの端の edge（ドット・ハイフン）は、一致の外側にある
    分は範囲に含めない（文の終わりのピリオドや `GPU-` のハイフンを巻き込まない）。すでに範囲に入った
    並びの中の一致は読み飛ばす（長い並びでも走査は線形）。
    """
    last = 0
    for m in pat.finditer(data):
        ms, me = m.span()
        if ms < last:
            continue
        s = ms
        while s > last and data[s - 1] in members:
            s -= 1
        while s < ms and data[s] == edge:
            s += 1
        e = tail_re.match(data, me).end()
        last = e
        while e > me and data[e - 1] == edge:
            e -= 1
        yield s, e


def ipv6_spans(data):
    """IPv6 の範囲。アドレスの直後の `%` とゾーンの名前（`%25` の形を含む）も範囲に含める。"""
    for m in IPV6_CAND_RE.finditer(data):
        r = ipv6_span(data, m)
        if r is None:
            continue
        s, e = r
        if e < len(data) and data[e] == 0x25:
            ze = _ZONE_RE.match(data, e + 1).end()
            while ze > e + 1 and data[ze - 1] in b".-":
                ze -= 1
            if ze > e + 1:
                e = ze
        yield s, e


def merged_shape_spans(data):
    """形で拾う全種類の置き換えの範囲を、開始位置の順に [開始, 終了, 種類名] で返す。

    検出は scan と同じ判定（SHAPES）で、範囲だけを伸ばす（IPv4 は数字とドットの並び、UUID は 16 進数字と
    ハイフンの並び、IPv6 はゾーンまで）。種類をまたいで重なる範囲（IPv6 の末尾に IPv4 が続く形など）や
    伸ばして重なった範囲は 1 つにまとめ、種類名は先に始まる方のもの。接するだけの範囲はまとめない。
    """
    streams = (
        run_spans(data, IPV4_RE, _DIGDOT, _DIGDOT_RE, 0x2E),
        ipv6_spans(data),
        run_spans(data, UUID_RE, _HEXDASH, _HEXDASH_RE, 0x2D),
    )

    def tag(order, kind, it):
        for s, e in it:
            yield (s, order, e, kind)

    cur = None
    for s, _, e, kind in heapq.merge(*[tag(i, SHAPES[i][0], st) for i, st in enumerate(streams)]):
        if cur is not None and s < cur[1]:
            if e > cur[1]:
                cur[1] = e
            continue
        if cur is not None:
            yield cur
        cur = [s, e, kind]
    if cur is not None:
        yield cur


def replace_shapes(data):
    """形で拾う値を印に置き換えた bytes と、種類ごとの (件数, 先頭の行番号) を返す。"""
    out = bytearray()
    view = memoryview(data)
    # 種類ごとの [件数, 行番号, 数えた位置, 数えた位置の行]
    stats = {kind: [0, [], 0, 1] for kind, _, _ in SHAPES}
    pos = 0
    for s, e, kind in merged_shape_spans(data):
        out += view[pos:s]
        out += SHAPE_MARKS[kind]
        pos = e
        st = stats[kind]
        st[0] += 1
        if len(st[1]) < MAX_LINES_SHOWN:
            st[3] += data.count(b"\n", st[2], s)
            st[2] = s
            if not st[1] or st[1][-1] != st[3]:
                st[1].append(st[3])
    out += view[pos:]
    return bytes(out), {k: (v[0], v[1]) for k, v in stats.items()}


def cmd_redact(root, words_path, in_path, out_path):
    words = load_words(words_path, root)
    text = read_input(in_path, True)
    parent = os.path.dirname(os.path.abspath(out_path))
    if not os.path.isdir(parent):
        misuse("output directory does not exist")
    if in_git_tree(parent):
        misuse("output must be outside any git work tree")
    if os.path.lexists(out_path):
        misuse("output already exists")
    ordered = sorted(words, key=len, reverse=True)
    pat = re.compile("|".join(re.escape(w) for w in ordered))
    # 語の置き換えを先に行い、そのあとで形を置き換える（語の印は形の検出に当たらない）。
    result, count = pat.subn(lambda m: words[m.group(0)], text)
    data, shaped = replace_shapes(result.encode("utf-8"))
    left, _ = residual(byte_pattern(words), data)
    if left:
        reject("a listed word would remain after replacement (%d occurrence(s))" % left)
    left = 0
    for kind, shape, fn in SHAPES:
        n, lines = residual(shape, data, fn)
        if n:
            left += n
            # 値は出さない。人が元のファイルの行を確かめられるよう、種類ごとの件数と行番号を出す。
            print(
                "error: %d %s-shaped value(s) would remain on line(s) %s" % (n, kind, ", ".join(str(x) for x in lines)),
                file=sys.stderr,
            )
    if left:
        reject("a shaped value would remain after replacement (%d occurrence(s))" % left)
    try:
        fd = os.open(out_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    except OSError:
        misuse("cannot create output")
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(data)
    except OSError:
        try:
            os.unlink(out_path)
        except OSError:
            pass
        misuse("cannot write output")
    print("ok: replaced %d occurrence(s)" % count)
    # 値も印も出さない。置き換えすぎた行を人が元のファイルと見比べられるよう、件数と行番号を出す。
    for kind, _, _ in SHAPES:
        n, lines = shaped[kind]
        if n:
            print("replaced %d %s-shaped value(s) on line(s) %s" % (n, kind, ", ".join(str(x) for x in lines)))


def cmd_scan(root, words_path, paths):
    pat = byte_pattern(load_words(words_path, root))
    total = 0
    for i, p in enumerate(paths, 1):
        data = read_input(p, False)
        n, lines = residual(pat, data)
        if n:
            total += n
            print(
                "error: input %d: %d residual occurrence(s) on line(s) %s"
                % (i, n, ", ".join(str(x) for x in lines)),
                file=sys.stderr,
            )
        for kind, shape, span_fn in SHAPES:
            n, lines = residual(shape, data, span_fn)
            if n:
                total += n
                print(
                    "error: input %d: %d %s-shaped value(s) on line(s) %s"
                    % (i, n, kind, ", ".join(str(x) for x in lines)),
                    file=sys.stderr,
                )
    if total:
        print("FAILED: %d residual occurrence(s)" % total, file=sys.stderr)
        sys.exit(1)
    print("ok: no listed word or IP address/UUID-shaped value remains in %d file(s)" % len(paths))


def main():
    root, mode, rest = sys.argv[1], sys.argv[2], sys.argv[3:]
    if mode == "redact" and len(rest) == 3:
        cmd_redact(root, *rest)
    elif mode == "scan" and len(rest) >= 2:
        cmd_scan(root, rest[0], rest[1:])
    else:
        misuse("bad arguments")


main()
PY
}

cmd_redact() {
  [ "$#" -eq 3 ] || usage
  text_tool redact "$@"
}

cmd_scan() {
  [ "$#" -ge 2 ] || usage
  text_tool scan "$@"
}

[ "$#" -ge 1 ] || usage
sub="$1"
shift
case "${sub}" in
  probe) cmd_probe "$@" ;;
  pinned-build) cmd_pinned_build "$@" ;;
  run) cmd_run "$@" ;;
  redact) cmd_redact "$@" ;;
  scan) cmd_scan "$@" ;;
  *) usage ;;
esac
