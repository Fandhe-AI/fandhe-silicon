#!/usr/bin/env bash
# crate を公開する前に流す照合（spec TASK-1519 のポインタ）。
# 呼び出し元: `docs/publish-check.md` の手順（人か Claude Code が直接流す）と、回帰テスト `scripts/test-publish-check.sh`。
# make ターゲットは持たない（引数が要るため）。残すファイルは cargo のビルドの出力のほかは api-record の記録だけで、公開・tag の作成・ネットワークの利用はしない。
#
# 使い方:
#   scripts/publish-check.sh text --words <語の一覧> [--spec <private spec の作業ツリー>]
#   scripts/publish-check.sh tag <.crate のファイル>...
#   scripts/publish-check.sh api-record <記録のディレクトリ>
#   scripts/publish-check.sh api-diff <直前の版の記録> <新しい版の記録>
# 終了コード: 0 当たりなし / 1 当たりあり / 2 誤用・前提の不足・読み切れない入力（成功扱いにしない）
#
# text: 製品の 4 crate の package に入るファイルと、公開する側の文書を、4 種で照らす。
#   対象: `cargo package --list` が挙げるファイル、`docs/contract/` の全部の `.md`、リポジトリの根の `README.md`、
#     在れば根の `CHANGELOG.md`。cargo が作る 3 つのうち、`Cargo.toml` と `Cargo.lock` は元になる根の
#     `Cargo.toml`・`Cargo.lock` を、`Cargo.toml.orig` は crate の `Cargo.toml` を見る。
#     `.cargo_vcs_info.json`（コミットのハッシュとリポジトリの中のパスだけ）は見ない。
#     隠しファイル・隠しディレクトリも見る。照らすファイルの名前（根からの相対パス）も照らす。
#   2 にする入力: シンボリックリンクを通るファイル・NUL を含むファイル・UTF-8 でないファイル・名前に改行のあるファイル。
#   作業ツリーに変更か追跡外のファイル、index の assume-unchanged・skip-worktree があれば 2（照らしたものと、コミットの中身が食い違うため。submodule の差は見ない）。
#     照らす間に、コミットか作業ツリーが変わったときも 2。
#   種類:
#     words    語の一覧の語（固定の文字列。大文字小文字を区別する）。一覧の書式と置き場の決まりは
#              `scripts/metal-session.sh scan` と同じ（1 行に「語 TAB 印」。git の作業ツリーの中の一覧は拒否する）
#     shapes   IPv4・UUID の形（`scripts/metal-session.sh scan` の判定）と、IPv6 の形、ホームのパスの形。
#              IPv6 は `scan` の判定が Rust のパスの `::` に当たるので、ここで別に決める（`is_ipv6_at`）
#     secrets  秘密情報の型（`scripts/hooks/secret-scan.sh --files` の判定。型の定義はそちらだけに置く）
#     spec     private spec の `04-behavior/*.md` と `05-tasks*.md` の行との、長い一致。両方から漢字・仮名だけを
#              取り出してつなぎ、SPEC_MATCH_LEN 字以上続けて同じなら 1 件（対象の側は行をまたいで続ける）。
#              型や関数の名前の並びは両方に在って当然なので、漢字・仮名のほかは比べない。言い換えは拾わない
#   標準出力: 種類・ファイルごとの `finding:`（件数と行番号。当たった値は出さない）、締めの `record:`、0 件のとき `ok:`。
#   当たりを外す指定・一覧・印は持たない。
#
# tag: `cargo package` が作った `.crate` ごとに、`<package の名前>-v<版>` の tag が在り、tag の指すコミットが
#   `.crate` の `.cargo_vcs_info.json` の `git.sha1` と同じで、`git.dirty` が立っていないことを確かめる。
#   `dirty` の欄は、変更の無い作業ツリーから作った `.crate` には無い（cargo の出力の形）。
#   見るのは手元のリポジトリの tag だけ。`.cargo_vcs_info.json` が無い（git の外で作った）`.crate` は 2。
#   標準出力: `.crate` ごとの `tag:`、締めの `record:`、全部そろえば `ok:`。
#
# api-record: 4 crate × 2 組の feature（production・all-features）の rustdoc の JSON を `public-api-check.sh --emit-json`
#   で作り、記録のディレクトリに置く。ディレクトリは無いか空であること。最後に書く `record.json` に、コミット・
#   package の版・rustc の版とコミットのハッシュと host・JSON の `format_version`・ファイルごとの sha256 を残す。
#   JSON は `external_crates` の `path`（ホストの絶対パス）を除いて置く。子には `CARGO_NET_OFFLINE=true` を渡す。
#   書き込みの途中で失敗したら、書いたファイルと作ったディレクトリ（親を含む）を消す。`record.json` の無いディレクトリは api-diff が受けない。
#   作業ツリーに変更があれば 2。
#   JSON に出るのは、流した host の target の公開 API だけ。
# api-diff: 2 つの記録の同じファイルどうしを `public-api-diff.sh --signatures` で比べ、差分の行と、ファイルごと・
#   組ごとの件数を出す。0 差分なし / 1 差分あり（版の番号の上げ方と照らす材料で、それだけでは公開を止めない）/
#   2 誤用（2 つに同じディレクトリを渡すことを含む）・壊れた記録・sha256 の食い違い・`format_version` か host の違い（形や target の違う JSON は比べない）。
#
# 入力の値はシェルで扱わず Python の中で扱う。Python 3.8 以上の標準ライブラリだけ。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

# 照らす package の一覧（空白区切り。どのサブコマンドもこの 1 か所を使う）。
PACKAGES="fandhe-silicon-core fandhe-silicon-contract fandhe-silicon-exec fandhe-silicon-upper"

usage() {
  cat >&2 <<'EOF'
usage:
  publish-check.sh text --words <words-file> [--spec <dir>]
  publish-check.sh tag <crate-file>...
  publish-check.sh api-record <new-dir>
  publish-check.sh api-diff <old-dir> <new-dir>
EOF
  exit 2
}

cmd_text() {
  require_cmd python3 || exit 2
  require_cmd cargo || exit 2
  require_cmd git || exit 2
  python3 -I - "${ROOT_DIR}" "${PACKAGES}" "${BASH}" "$@" <<'PY'
import argparse
import bisect
import collections
import functools
import glob
import ipaddress
import itertools
import json
import os
import re
import subprocess
import sys
import tempfile
import unicodedata

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)

KINDS = ("words", "shapes", "secrets", "spec")
MAX_LINES_SHOWN = 20
# spec の行との一致とみなす、漢字・仮名の続きの長さ。
SPEC_MATCH_LEN = 60
# 長さ SPEC_MATCH_LEN の一致は、対象の側で STEP 字おきに取った PIECE 字の並びを必ず 1 つ含む。
PIECE = 30
STEP = SPEC_MATCH_LEN - PIECE + 1
# 子のスクリプトに 1 回で渡す入力の数。全部を 1 回で渡すと、引数の長さの上限（ARG_MAX）を超えて起動できないことがある。
BATCH = 200

# IPv6 を探す並び。この中の部分列を 1 つずつ `is_ipv6_at` で決める。
ADDR_RUN_RE = re.compile(r"[0-9A-Fa-f:.]+")
ADDR_MAX = 45
# 直後にパスが続く形（`::` と、識別子・`<`・`{`・`*`・`(`）。
PATH_NEXT_RE = re.compile(r"::[A-Za-z0-9_<{*(]")
IDENT = frozenset("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_")
# 直前・直後に付くと識別子の一部に見える字句。長さを保って空白にした行も照らす（元の行も照らすので当たりは減らない）。
MASK_RES = (
    # `\t` などの 1 字のエスケープ
    re.compile(r"\\+."),
    # ANSI の色指定・数値のエスケープ・URL の 1 バイト
    re.compile(r"(?:\x1b|\\+(?:x1[Bb]|u001[Bb]|033|e))\[[0-9;]*m"
              r"|\\+(?:x[0-9A-Fa-f]{2}|u[0-9A-Fa-f]{4}|U[0-9A-Fa-f]{8}|[0-7]{1,3})|%[0-9A-Fa-f]{2}"),
)
# 強調などで語の端に付く下線。上の伏せ方と重ねて使う。
EDGE_UNDERSCORE_RE = re.compile(r"(?<![0-9A-Za-z_])_+|_+(?![0-9A-Za-z_])")
HOME_RE = re.compile(r"(?:/(?:home|Users)/|\\+Users\\+)[\w.-]+")
JA_RE = re.compile("[\u3005\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff]+")
SCAN_RE = re.compile(r"error: input ([0-9]+): ([0-9]+) (residual occurrence|ipv4-shaped value|ipv6-shaped value|uuid-shaped value)\(s\) on line\(s\) ([0-9, ]+)")
SCAN_TOTAL_RE = re.compile(r"FAILED: ([0-9]+) residual occurrence\(s\)")


# 呼び出し側のリポジトリを指す git の変数。子には渡さない（照らす対象が別のリポジトリに替わらないように）。
GIT_LOCATION_VARS = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_COMMON_DIR")


class Misuse(Exception):
    """誤用・前提の不足・読み切れない入力（終了コード 2）。"""


def need(cond, msg):
    if not cond:
        raise Misuse(msg)


def run(cmd, root, what, ok=(0,)):
    """子の標準エラーは値を含みうるので出さず、何が失敗したかだけを言う。"""
    env = {k: v for k, v in os.environ.items() if k not in GIT_LOCATION_VARS}
    try:
        done = subprocess.run(cmd, cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, check=False)
    except OSError:
        raise Misuse("cannot run " + what)
    need(done.returncode in ok, "%s failed" % what)
    try:
        return done.returncode, done.stdout.decode("utf-8"), done.stderr.decode("utf-8")
    except UnicodeDecodeError:
        raise Misuse("%s printed non-UTF-8 output" % what)


def walk_md(top, what):
    """top の下の `.md` を、隠しファイル・隠しディレクトリも含めて返す。読めない所は飛ばさず 2 にする。"""
    def fail(_):
        raise Misuse(what + " is missing or unreadable")

    found = []
    for cur, dirs, names in os.walk(top, onerror=fail):
        need(not any(os.path.islink(os.path.join(cur, d)) for d in dirs), what + " has a symbolic link to a directory")
        found += [os.path.join(cur, n) for n in names if n.lower().endswith(".md")]
    return sorted(found)


def clean_commit(root):
    """作業ツリーがコミットと同じことを確かめ、そのコミットを返す。照らす前と後に呼び、間に変わったことを見つける。"""
    _, commit, _ = run(["git", "rev-parse", "HEAD"], root, "git rev-parse")
    _, dirty, _ = run(["git", "--no-optional-locks", "status", "--porcelain", "--untracked-files=normal",
                      "--ignore-submodules=all"], root, "git status")
    need(dirty == "", "the work tree has uncommitted or untracked files")
    # assume-unchanged・skip-worktree の付いたファイルは、コミットと違っても status に出ない。
    _, flags, _ = run(["git", "ls-files", "-v", "-z"], root, "git ls-files")
    need(all(x.startswith("H ") for x in flags.split("\0") if x),
        "the index hides changes (assume-unchanged, skip-worktree or an unmerged entry)")
    # 名前の改行は、`cargo package --list` の 1 行 1 件と、名前の一覧の行番号を崩す。
    need("\n" not in flags, "a tracked file has a newline in its name")
    return commit.strip()


def collect(root, packages):
    """照らすファイルを、リポジトリの根からの相対パスの並び（重複なし）で返す。"""
    _, meta, _ = run(["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked", "--offline"],
                      root, "cargo metadata")
    dirs = {}
    try:
        for p in json.loads(meta)["packages"]:
            dirs[p["name"]] = os.path.relpath(os.path.realpath(os.path.dirname(p["manifest_path"])), os.path.realpath(root))
    except (ValueError, KeyError, TypeError):
        raise Misuse("cargo metadata is malformed")
    files = []
    for name in packages:
        need(name in dirs, "package not found in the workspace: " + name)
        _, listed, _ = run(["cargo", "package", "--list", "--locked", "--offline", "-p", name], root,
                            "cargo package --list for " + name)
        entries = [x for x in listed.split("\n") if x]
        need("Cargo.toml" in entries, "cargo package --list has no Cargo.toml for " + name)
        for entry in entries:
            if entry == ".cargo_vcs_info.json":
                continue
            if entry in ("Cargo.toml", "Cargo.lock"):
                files.append(entry)
            elif entry == "Cargo.toml.orig":
                files.append(os.path.join(dirs[name], "Cargo.toml"))
            else:
                files.append(os.path.join(dirs[name], entry))
    top = os.path.join(root, "docs", "contract")
    contract = walk_md(top, "docs/contract") if os.path.isdir(top) else []
    need(contract, "docs/contract has no document")
    files += [os.path.relpath(p, root) for p in contract]
    files.append("README.md")
    if os.path.exists(os.path.join(root, "CHANGELOG.md")):
        files.append("CHANGELOG.md")
    files = list(dict.fromkeys(os.path.normpath(f) for f in files))
    # 追跡していない (ignore された) 文書も集まるので、集めた名前も確かめる。
    need(not any("\n" in f for f in files), "a file to check has a newline in its name")
    # リンクは、コミットに入る中身（行き先のパス）と読む中身が食い違う。
    real = os.path.realpath(root)
    for f in files:
        need(os.path.realpath(os.path.join(root, f)) == os.path.join(real, f),
            "a file to check is reached through a symbolic link")
    return files


def read_text(path, what):
    need(os.path.isfile(path), what + " is missing or not a regular file")
    try:
        with open(path, "rb") as f:
            text = f.read().decode("utf-8")
        # NUL は UTF-16 などの印で、字の並びの照合が素通りする。
        need("\0" not in text, what + " has a NUL byte")
        return text
    except OSError:
        raise Misuse(what + " is unreadable")
    except UnicodeDecodeError:
        raise Misuse(what + " is not UTF-8")


def in_batches(scan, paths):
    """paths を BATCH 件ずつ scan に渡し、返る入力の番号を paths の中の番号に直して集める。"""
    return [(kind, first + i, n, lines)
            for first in range(0, len(paths), BATCH)
            for kind, i, n, lines in scan(paths[first:first + BATCH])]


def scan_words(root, bash, words, paths):
    """metal-session.sh の scan を流し、語・IPv4・UUID の当たりを読む。IPv6 の当たりは数だけ照らして捨てる。

    知らない行・合計の食い違いは、読み落としを合格にしないため 2 にする。
    """
    rc, out, err = run([bash, os.path.join(root, "scripts", "metal-session.sh"), "scan", words] + paths, root,
                        "metal-session.sh scan (words file refused or an input could not be read)", ok=(0, 1))
    if rc == 0:
        need(err == "" and out.startswith("ok: "), "metal-session.sh scan printed an unexpected line")
        return []
    hits = []
    seen = 0
    total = None
    for line in err.splitlines():
        m = SCAN_RE.fullmatch(line)
        t = SCAN_TOTAL_RE.fullmatch(line)
        if m:
            seen += int(m.group(2))
            kind = m.group(3)
            if kind != "ipv6-shaped value":
                hits.append(("words" if kind.startswith("residual") else "shapes",
                              int(m.group(1)) - 1, int(m.group(2)), [int(x) for x in m.group(4).split(", ")]))
        elif t and total is None:
            total = int(t.group(1))
        else:
            raise Misuse("metal-session.sh scan printed an unexpected line")
    need(total is not None and total == seen, "metal-session.sh scan totals do not add up")
    return hits


def is_ipv6_at(line, start, end):
    """line[start:end] を IPv6 の表記として当てるか。IPv6 の規則はこの関数だけに置く。

    - 両隣が識別子の文字でなく、部分列の全体が IPv6 として読める
    - 単独の `:` の区切りか、数字で始まる組を持てば当てる（Rust のパスには無い形）
    - どちらも無い形（`fe80::`・`f32::` など）は、数字を含み、直前が `::` でなく、直後にパスが続かないときだけ当てる
    """
    if (start > 0 and line[start - 1] in IDENT) or (end < len(line) and line[end] in IDENT):
        return False
    cand = line[start:end]
    if cand.count(":") < 2:
        return False
    try:
        ipaddress.IPv6Address(cand)
    except ValueError:
        return False
    if re.search("(?<!:):(?!:)", cand) or re.search("(?:^|:)[0-9]", cand):
        return True
    return (re.search("[0-9]", cand) is not None and not line.endswith("::", 0, start)
            and PATH_NEXT_RE.match(line, end) is None)


def ipv6_spans(line):
    """IPv6 を含む並びの (始まり, 終わり) を返す。1 つの並びは 1 件と数える。"""
    for m in ADDR_RUN_RE.finditer(line):
        first, last = m.span()
        if m.group().count(":") >= 2 and any(
                is_ipv6_at(line, start, end)
                for start in range(first, last)
                for end in range(start + 2, min(last, start + ADDR_MAX) + 1)):
            yield first, last


def count_ipv6(line):
    def blank(m):
        return " " * len(m.group())

    views = [line] + [r.sub(blank, line) for r in MASK_RES]
    views += [EDGE_UNDERSCORE_RE.sub(blank, v) for v in views]
    count = 0
    covered = 0
    # 元の行と伏せた行で重なる当たりは 1 件にまとめる。
    for first, last in sorted({span for view in dict.fromkeys(views) for span in ipv6_spans(view)}):
        if first >= covered:
            count += 1
        covered = max(covered, last)
    return count


def scan_shapes(texts):
    hits = []
    for i, text in enumerate(texts):
        lines = []
        for no, line in enumerate(text.split("\n"), 1):
            lines += [no] * (len(HOME_RE.findall(line)) + count_ipv6(line))
        if lines:
            hits.append(("shapes", i, len(lines), lines))
    return hits


def scan_secrets(root, bash, paths):
    rc, out, _ = run([bash, os.path.join(root, "scripts", "hooks", "secret-scan.sh"), "--files"] + paths, root,
                      "secret-scan.sh --files", ok=(0, 1))
    found = collections.defaultdict(list)
    for line in out.splitlines():
        m = re.fullmatch("([0-9]+)\t([0-9]+)", line)
        need(m, "secret-scan.sh --files printed an unexpected line")
        found[int(m.group(1)) - 1].append(int(m.group(2)))
    need((rc == 1) == bool(found), "secret-scan.sh --files result and exit code disagree")
    return [("secrets", i, len(v), v) for i, v in sorted(found.items())]


def japanese(line):
    return "".join(JA_RE.findall(unicodedata.normalize("NFKC", line)))


def scan_spec(spec, texts):
    top = os.path.join(spec, "04-behavior")
    behaviors = walk_md(top, "the spec behavior directory") if os.path.isdir(top) else []
    tasks = sorted(glob.glob(os.path.join(glob.escape(spec), "05-tasks*.md")))
    need(behaviors and os.path.join(spec, "05-tasks.md") in tasks, "the spec work tree is missing or incomplete")
    streams = []
    pieces = collections.defaultdict(list)
    for i, text in enumerate(texts):
        parts = [japanese(line) for line in text.split("\n")]
        stream = "".join(parts)
        streams.append((stream, list(itertools.accumulate(len(p) for p in parts))))
        for at in range(0, len(stream) - PIECE + 1, STEP):
            pieces[stream[at:at + PIECE]].append((i, at))
    spec_lines = 0
    starts = collections.defaultdict(set)
    for path in behaviors + tasks:
        for line in read_text(path, "a spec document").split("\n"):
            src = japanese(line)
            if len(src) < SPEC_MATCH_LEN:
                continue
            spec_lines += 1
            for j in range(len(src) - PIECE + 1):
                for i, at in pieces.get(src[j:j + PIECE], ()):
                    stream = streams[i][0]
                    back = 0
                    while at > back and j > back and stream[at - back - 1] == src[j - back - 1]:
                        back += 1
                    ahead = PIECE
                    while at + ahead < len(stream) and j + ahead < len(src) and stream[at + ahead] == src[j + ahead]:
                        ahead += 1
                    if back + ahead >= SPEC_MATCH_LEN:
                        starts[i].add(at - back)
    need(spec_lines > 0, "the spec work tree has no line long enough to compare")
    hits = []
    for i, at in sorted(starts.items()):
        lines = sorted(bisect.bisect_right(streams[i][1], x) + 1 for x in at)
        hits.append(("spec", i, len(lines), lines))
    return hits


def fold_names(found, base):
    """名前の当たりを、`(names)` の行番号を持つ種類ごとの 1 件にまとめる。

    base 番目より後の入力は、名前を 1 件だけ書いたファイル。`scan` の行番号の欄は件数の上限で切れるので、
    行番号でなく「何番目の入力か」で名前を決める。base 番目は名前の一覧の全体（行番号をそのまま使う）。
    """
    hits = []
    names = {}
    for kind, i, n, lines in found:
        if i < base:
            hits.append((kind, i, n, lines))
            continue
        entry = names.setdefault(kind, [0, []])
        entry[0] += n
        entry[1] += lines if i == base else [i - base]
    return hits + [(kind, base, n, lines) for kind, (n, lines) in names.items()]


class Once(argparse.Action):
    """同じ指定の 2 回目は誤用にする（後勝ちで 1 つ目の語の一覧が黙って外れないように）。"""

    def __call__(self, parser, namespace, values, option_string=None):
        if getattr(namespace, self.dest) is not None:
            parser.error("%s is given twice" % option_string)
        setattr(namespace, self.dest, values)


def main():
    root, packages, bash = sys.argv[1], sys.argv[2].split(), sys.argv[3]
    parser = argparse.ArgumentParser(prog="publish-check.sh text", add_help=False, allow_abbrev=False)
    parser.add_argument("--words", required=True, action=Once)
    parser.add_argument("--spec", action=Once)
    args = parser.parse_args(sys.argv[4:])
    need(os.path.isfile(args.words), "words file is missing or not a regular file")
    commit = clean_commit(root)
    files = collect(root, packages)
    texts = [read_text(os.path.join(root, f), "a file to check") for f in files]
    paths = [os.path.join(root, f) for f in files]
    spec = os.path.abspath(os.path.join(root, "docs", "spec") if args.spec is None else args.spec)
    # ファイルの名前も公開されるので、中身と同じ判定にかける。IPv6 とホームのパスは 1 行 1 件の一覧で見る。
    names = "".join(f + "\n" for f in files)
    with tempfile.TemporaryDirectory() as tmp:
        # 語・形・秘密情報の型は、名前を 1 件ずつの入力で照らす。len(files) 番目は空にして位置を空ける（`fold_names`）。
        inputs = list(paths)
        for no, name in enumerate([""] + [f + "\n" for f in files]):
            inputs.append(os.path.join(tmp, "name-%d" % no))
            with open(inputs[-1], "w", encoding="utf-8") as f:
                f.write(name)
        found = in_batches(functools.partial(scan_words, root, bash, os.path.abspath(args.words)), inputs)
        found += in_batches(functools.partial(scan_secrets, root, bash), inputs)
    found += scan_shapes(texts + [names])
    hits = fold_names(found, len(files))
    hits += scan_spec(spec, texts)
    need(clean_commit(root) == commit, "the commit changed during the check")
    counts = collections.Counter()
    # 名前に当たりがあるファイルは、名前を出さず一覧の行番号で指す。
    named = {line for _, i, _, lines in hits if i == len(files) for line in lines}
    # 判定の出どころが分かれる種類（shapes）も、(種類, ファイル) で 1 行にする。
    merged = {}
    for kind, i, n, lines in hits:
        entry = merged.setdefault((KINDS.index(kind), i), [0, []])
        entry[0] += n
        entry[1] += lines
    for (rank, i), (n, lines) in sorted(merged.items()):
        kind = KINDS[rank]
        counts[kind] += n
        shown = ",".join(str(x) for x in sorted(set(lines))[:MAX_LINES_SHOWN])
        if i == len(files):
            label = "(names)"
        elif i + 1 in named:
            label = "(withheld-%d)" % (i + 1)
        else:
            label = re.sub(r"[^A-Za-z0-9_./-]", "?", files[i])
        print("finding: kind=%s file=%s count=%d lines=%s" % (kind, label, n, shown))
    print("record: commit=%s files=%d %s" % (commit, len(files), " ".join("%s=%d" % (k, counts[k]) for k in KINDS)))
    if hits:
        print("FAILED: %d finding(s)" % sum(counts.values()), file=sys.stderr)
        sys.exit(1)
    print("ok: nothing found in %d file(s)" % len(files))


try:
    main()
except Misuse as e:
    print("error: " + str(e), file=sys.stderr)
    sys.exit(2)
except Exception as e:  # 想定外の失敗を 1（当たりあり）と取り違えさせない
    print("error: unexpected failure: " + type(e).__name__, file=sys.stderr)
    sys.exit(2)
PY
}

cmd_tag() {
  require_cmd python3 || exit 2
  require_cmd git || exit 2
  [ "$#" -ge 1 ] || usage
  python3 -I - "${ROOT_DIR}" "${PACKAGES}" "$@" <<'PY'
import json
import os
import re
import subprocess
import sys
import tarfile

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)

TOP_RE = re.compile("(" + "|".join(map(re.escape, sys.argv[2].split())) + r")-([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?)")
MAX_INFO_BYTES = 65536
# 呼び出し側のリポジトリを指す git の変数。git には渡さない（別のリポジトリの tag と照らさないように）。
GIT_LOCATION_VARS = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_COMMON_DIR")


class Misuse(Exception):
    """誤用・前提の不足・読み切れない入力（終了コード 2）。"""


def need(cond, msg):
    if not cond:
        raise Misuse(msg)


def read_crate(path, no):
    """(package, 版, sha1, dirty) を返す。名前と版は、`.crate` の中の根のディレクトリの名前から取る。"""
    what = "input %d: " % no
    tops = set()
    infos = []
    try:
        with tarfile.open(path, "r:gz") as tar:
            for m in tar:
                top, _, rest = m.name.partition("/")
                tops.add(top)
                if rest == ".cargo_vcs_info.json":
                    need(m.isfile() and m.size <= MAX_INFO_BYTES, what + ".cargo_vcs_info.json is not a small regular file")
                    infos.append(tar.extractfile(m).read())
    except (OSError, EOFError, tarfile.TarError):
        raise Misuse(what + "not a readable .crate file")
    m = TOP_RE.fullmatch(next(iter(tops))) if len(tops) == 1 else None
    need(m, what + "not a package of this repository")
    need(len(infos) == 1, what + ".cargo_vcs_info.json is missing or duplicated")
    try:
        git = json.loads(infos[0].decode("utf-8"))["git"]
        sha, dirty = git["sha1"], git.get("dirty", False)
    except (ValueError, KeyError, TypeError, AttributeError):
        raise Misuse(what + ".cargo_vcs_info.json is malformed")
    need(isinstance(sha, str) and re.fullmatch("[0-9a-f]{40}", sha) and isinstance(dirty, bool),
          what + ".cargo_vcs_info.json is malformed")
    return m.group(1), m.group(2), sha, dirty


def git_in(root, *args):
    env = {k: v for k, v in os.environ.items() if k not in GIT_LOCATION_VARS}
    try:
        return subprocess.run(["git"] + list(args), cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL, check=False)
    except OSError:
        raise Misuse("cannot run git")


def check_index(root):
    """assume-unchanged・skip-worktree のファイルがあれば 2（変更があっても `.crate` に dirty が立たないことがある）。"""
    done = git_in(root, "ls-files", "-v", "-z")
    need(done.returncode == 0, "git ls-files failed")
    need(all(x.startswith(b"H ") for x in done.stdout.split(b"\0") if x),
        "the index hides changes (assume-unchanged, skip-worktree or an unmerged entry)")


def tag_commit(root, tag):
    """tag の指すコミット。tag が無ければ None。git の失敗は、無いことと取り違えない。"""
    def git(*args):
        return git_in(root, *args)
    seen = git("show-ref", "--verify", "--quiet", "refs/tags/" + tag)
    if seen.returncode == 1:
        need(git("rev-parse", "--git-dir").returncode == 0, "git rev-parse failed")
        return None
    need(seen.returncode == 0, "git show-ref failed")
    done = git("rev-parse", "--verify", "--quiet", "refs/tags/%s^{commit}" % tag)
    need(done.returncode == 0, "a tag does not point to a commit")
    return done.stdout.decode("ascii").strip()


def main():
    crates = [read_crate(path, no) for no, path in enumerate(sys.argv[3:], 1)]
    names = [c[0] for c in crates]
    need(len(set(names)) == len(names), "the same package is given twice")
    check_index(sys.argv[1])
    bad = 0
    for name, version, sha, dirty in crates:
        tag = "%s-v%s" % (name, version)
        commit = tag_commit(sys.argv[1], tag)
        problems = []
        if commit is None:
            problems.append("tag-missing")
        elif commit != sha:
            problems.append("commit-differs")
        if dirty:
            problems.append("dirty")
        bad += bool(problems)
        print("tag: name=%s crate_commit=%s tag_commit=%s result=%s" % (tag, sha, commit or "-", ",".join(problems) or "match"))
    print("record: crates=%d mismatched=%d" % (len(crates), bad))
    if bad:
        print("FAILED: %d crate(s) do not match their tag" % bad, file=sys.stderr)
        sys.exit(1)
    print("ok: %d crate(s) match their tag" % len(crates))


try:
    main()
except Misuse as e:
    print("error: " + str(e), file=sys.stderr)
    sys.exit(2)
except Exception as e:  # 想定外の失敗を 1（食い違いあり）と取り違えさせない
    print("error: unexpected failure: " + type(e).__name__, file=sys.stderr)
    sys.exit(2)
PY
}

# api <record|diff> <ディレクトリ>...
cmd_api() {
  require_cmd python3 || exit 2
  if [ "$1" = record ]; then
    [ "$#" -eq 2 ] || usage
    require_cmd cargo || exit 2
    require_cmd rustc || exit 2
    require_cmd git || exit 2
  else
    [ "$#" -eq 3 ] || usage
  fi
  python3 -I - "${ROOT_DIR}" "${PACKAGES}" "${BASH}" "$@" <<'PY'
import collections
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)

FEATURES = ("production", "all-features")
SCHEMA = 1
SUMMARY_RE = re.compile("summary: added=([0-9]+) removed=([0-9]+) changed=([0-9]+) unchanged=([0-9]+) format_version=[0-9]+ mode=signatures")
VERSION_RE = re.compile("[0-9A-Za-z.+-]+")
# 呼び出し側のリポジトリを指す git の変数。子には渡さない（別のリポジトリの状態とコミットを記録しないように）。
GIT_LOCATION_VARS = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_COMMON_DIR")


class Misuse(Exception):
    """誤用・前提の不足・読み切れない入力（終了コード 2）。"""


def need(cond, msg):
    if not cond:
        raise Misuse(msg)


def run(cmd, root, what, ok=(0,), show_stderr=False, extra_env=None):
    env = {k: v for k, v in os.environ.items() if k not in GIT_LOCATION_VARS}
    env.update(extra_env or {})
    try:
        done = subprocess.run(cmd, cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              stderr=(None if show_stderr else subprocess.DEVNULL), check=False)
    except OSError:
        raise Misuse("cannot run " + what)
    need(done.returncode in ok, what + " failed")
    try:
        return done.returncode, done.stdout.decode("utf-8")
    except UnicodeDecodeError:
        raise Misuse(what + " printed non-UTF-8 output")


def file_names(packages):
    return ["%s.%s.json" % (p.replace("-", "_"), f) for f in FEATURES for p in packages]


def digest(path):
    h = hashlib.sha256()
    try:
        with open(path, "rb") as f:
            for block in iter(lambda: f.read(1 << 20), b""):
                h.update(block)
    except OSError:
        raise Misuse("a file of the record is missing or unreadable")
    return h.hexdigest()


def clean_commit(root):
    _, dirty = run(["git", "--no-optional-locks", "status", "--porcelain", "--untracked-files=normal",
                    "--ignore-submodules=all"], root, "git status")
    need(dirty == "", "the work tree has uncommitted or untracked files")
    # assume-unchanged・skip-worktree の付いたファイルは、コミットと違っても status に出ない。
    _, flags = run(["git", "ls-files", "-v", "-z"], root, "git ls-files")
    need(all(x.startswith("H ") for x in flags.split("\0") if x),
        "the index hides changes (assume-unchanged, skip-worktree or an unmerged entry)")
    return run(["git", "rev-parse", "HEAD"], root, "git rev-parse")[1].strip()


def without_host_paths(path):
    """rustdoc の JSON から `external_crates` の `path`（ホストの絶対パス）を除き、(format_version, バイト列) を返す。"""
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    for crate in doc["external_crates"].values():
        crate.pop("path", None)
    return doc.get("format_version"), json.dumps(doc, separators=(",", ":")).encode("utf-8")


def write_files(out, files):
    """files（名前, バイト列）を out に新しく書く。失敗したら、ここで作ったものだけを消す（一緒に作った親のディレクトリを含む）。"""
    out = os.path.realpath(out)
    made = []
    parent = out
    while not os.path.lexists(parent):
        made.append(parent)
        parent = os.path.dirname(parent)
    written = []
    try:
        os.makedirs(out, exist_ok=True)
        for name, data in files:
            path = os.path.join(out, name)
            with open(path, "xb") as f:
                written.append(path)
                f.write(data)
    except BaseException as e:
        try:
            for path in written:
                os.remove(path)
            for path in made:
                if os.path.isdir(path):
                    os.rmdir(path)
        except OSError:
            raise Misuse("cannot write the record, and cannot remove the partial files")
        if isinstance(e, OSError):
            raise Misuse("cannot write the record")
        raise


def record(root, packages, bash, out):
    # 指定の形と、実際に書く先（realpath。`無い名前/..` は指定の形では無いと見える）の両方を見る。
    for target in (out, os.path.realpath(out)):
        need(not os.path.lexists(target) or (os.path.isdir(target) and not os.listdir(target)), "the record directory is not empty")
    commit = clean_commit(root)
    rustc = dict(line.split(": ", 1) for line in run(["rustc", "-vV"], root, "rustc -vV")[1].splitlines() if ": " in line)
    need(all(rustc.get(k) for k in ("release", "commit-hash", "host")), "rustc -vV has no release, commit-hash or host")
    _, meta = run(["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked", "--offline"], root, "cargo metadata")
    versions = {p["name"]: p["version"] for p in json.loads(meta)["packages"] if p["name"] in packages}
    need(len(versions) == len(packages), "a package is not in the workspace")
    names = file_names(packages)
    with tempfile.TemporaryDirectory(prefix="publish-check.") as tmp:
        run([bash, os.path.join(root, "scripts", "public-api-check.sh"), "--emit-json", tmp], root,
            "public-api-check.sh --emit-json", show_stderr=True, extra_env={"CARGO_NET_OFFLINE": "true"})
        need(clean_commit(root) == commit, "HEAD moved while the record was made")
        formats = set()
        files = []
        for name in names:
            need(os.path.isfile(os.path.join(tmp, name)), "public-api-check.sh did not write " + name)
            version, data = without_host_paths(os.path.join(tmp, name))
            formats.add(version)
            files.append((name, data))
        need(len(formats) == 1 and type(next(iter(formats))) is int, "format_version is missing or not the same in every file")
    body = {
        "schema": SCHEMA,
        "commit": commit,
        "versions": versions,
        "rustc": {"release": rustc["release"], "commit_hash": rustc["commit-hash"], "host": rustc["host"]},
        "format_version": formats.pop(),
        "files": {name: hashlib.sha256(data).hexdigest() for name, data in files},
    }
    # record.json は最後に書く。
    files.append(("record.json", (json.dumps(body, indent=2, sort_keys=True) + "\n").encode("utf-8")))
    write_files(out, files)
    print("record: commit=%s files=%d rustc=%s host=%s format_version=%d" % (
        commit, len(names), rustc["release"], rustc["host"], body["format_version"]))
    print("ok: wrote record.json")
    return 0


def load(path, packages):
    """記録を読み、ファイルの一覧と sha256 まで確かめて返す。"""
    try:
        with open(os.path.join(path, "record.json"), encoding="utf-8") as f:
            body = json.load(f)
    except (OSError, ValueError):
        raise Misuse("record.json is missing or unreadable")
    names = file_names(packages)
    try:
        good = (body["schema"] == SCHEMA and type(body["format_version"]) is int
                and re.fullmatch("[0-9a-f]{40}", body["commit"])
                and set(body["files"]) == set(names) and set(body["versions"]) == set(packages)
                and all(VERSION_RE.fullmatch(v) for v in body["versions"].values())
                and all(re.fullmatch("[0-9A-Za-z_.-]+", body["rustc"][k]) for k in ("release", "commit_hash", "host")))
    except (KeyError, TypeError, AttributeError):
        good = False
    need(good, "record.json is malformed")
    for name in names:
        need(digest(os.path.join(path, name)) == body["files"][name], "sha256 differs from record.json: " + name)
    return body


def same_directory(a, b):
    if os.path.realpath(a) == os.path.realpath(b):
        return True
    # 大文字小文字を区別しないファイルシステムなどは、文字列が違っても同じ実体になる。
    try:
        return os.path.samefile(a, b)
    except OSError:
        return False  # 無い・読めないディレクトリは load() が落とす


def diff(root, packages, bash, old_dir, new_dir):
    need(not same_directory(old_dir, new_dir), "the old and new records are the same directory")
    old, new = load(old_dir, packages), load(new_dir, packages)
    need(old["rustc"]["host"] == new["rustc"]["host"], "the records were made on different hosts")
    need(old["format_version"] == new["format_version"],
          "format_version differs between the records; make the old record again with the current toolchain")
    found = 0
    totals = []
    for features in FEATURES:
        total = collections.Counter()
        for package in packages:
            name = "%s.%s.json" % (package.replace("-", "_"), features)
            rc, out = run([bash, os.path.join(root, "scripts", "public-api-diff.sh"), "--signatures",
                            os.path.join(old_dir, name), os.path.join(new_dir, name)],
                          root, "public-api-diff.sh for " + name, ok=(0, 1), show_stderr=True)
            lines = [x for x in out.splitlines() if not x.startswith("ok: ")]
            m = SUMMARY_RE.fullmatch(lines[-1]) if lines else None
            need(m, "public-api-diff.sh printed no summary for " + name)
            added, removed, changed, unchanged = (int(x) for x in m.groups())
            need(len(lines) - 1 == added + removed + changed and (rc == 1) == (len(lines) > 1),
                  "public-api-diff.sh counts do not add up for " + name)
            print("crate: name=%s features=%s removed=%d changed=%d added=%d unchanged=%d" % (
                package, features, removed, changed, added, unchanged))
            for line in lines[:-1]:
                print("  " + line)
            total.update(removed=removed, changed=changed, added=added)
        found += sum(total.values())
        totals.append("total: features=%s removed=%d changed=%d added=%d" % (
            features, total["removed"], total["changed"], total["added"]))
    print("\n".join(totals))
    for label, body in (("old", old), ("new", new)):
        print("record: %s commit=%s rustc=%s format_version=%d versions=%s" % (
            label, body["commit"], body["rustc"]["release"], body["format_version"],
            ",".join("%s@%s" % (p, body["versions"][p]) for p in packages)))
    if found:
        print("DIFFERENT: the public API differs", file=sys.stderr)
        return 1
    print("ok: no public API differences")
    return 0


def main():
    root, packages, bash, sub = sys.argv[1], sys.argv[2].split(), sys.argv[3], sys.argv[4]
    # abspath は使わない（`..` を文字列で畳むと、symlink の後では指定と別の場所になる）。
    dirs = [os.path.join(os.getcwd(), d) for d in sys.argv[5:]]
    return record(root, packages, bash, dirs[0]) if sub == "record" else diff(root, packages, bash, dirs[0], dirs[1])


try:
    sys.exit(main())
except Misuse as e:
    print("error: " + str(e), file=sys.stderr)
    sys.exit(2)
except Exception as e:  # 想定外の失敗を 1（差分あり）と取り違えさせない
    print("error: unexpected failure: " + type(e).__name__, file=sys.stderr)
    sys.exit(2)
PY
}

[ "$#" -ge 1 ] || usage
sub="$1"
shift
case "${sub}" in
  text) cmd_text "$@" ;;
  tag) cmd_tag "$@" ;;
  api-record) cmd_api record "$@" ;;
  api-diff) cmd_api diff "$@" ;;
  *) usage ;;
esac
