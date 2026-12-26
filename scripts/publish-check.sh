#!/usr/bin/env bash
# crate を公開する前に流す照合（spec TASK-1519 のポインタ）。
# 呼び出し元: `docs/publish-check.md` の手順（人か Claude Code が直接流す）と、回帰テスト `scripts/test-publish-check.sh`。
# make ターゲットは持たない（引数が要るため）。照らすだけで、公開・tag の作成・ネットワークの利用はしない。
#
# 使い方:
#   scripts/publish-check.sh text --words <語の一覧> [--spec <private spec の作業ツリー>]
# 終了コード: 0 当たりなし / 1 当たりあり / 2 誤用・前提の不足・読み切れない入力（成功扱いにしない）
#
# text: 製品の 4 crate の package に入るファイルと、公開する側の文書を、4 種で照らす。
#   対象: `cargo package --list` が挙げるファイル、`docs/contract/` の全部の `.md`、リポジトリの根の `README.md`、
#     在れば根の `CHANGELOG.md`。cargo が作る 3 つのうち、`Cargo.toml` と `Cargo.lock` は元になる根の
#     `Cargo.toml`・`Cargo.lock` を、`Cargo.toml.orig` は crate の `Cargo.toml` を見る。
#     `.cargo_vcs_info.json`（コミットのハッシュとリポジトリの中のパスだけ）は見ない。
#   作業ツリーに変更か追跡外のファイルがあれば 2（照らしたものと、コミットの中身が食い違うため。submodule の差は見ない）。
#   種類:
#     words    語の一覧の語（固定の文字列。大文字小文字を区別する）。一覧の書式と置き場の決まりは
#              `scripts/metal-session.sh scan` と同じ（1 行に「語 TAB 印」。git の作業ツリーの中の一覧は拒否する）
#     shapes   IPv4・UUID の形（`scripts/metal-session.sh scan` の判定）と、IPv6 の形、ホームのパスの形。
#              IPv6 は `scan` の判定が Rust のパスの `::` に当たるので、ここで絞る: 前後が識別子の文字でなく
#              （`.` の直後と `ラベル:` の直後は読む）、IPv6 として読め、数字を 1 つ以上含むか、単独の `:` の区切りを持つもの
#     secrets  秘密情報の型（`scripts/hooks/secret-scan.sh --files` の判定。型の定義はそちらだけに置く）
#     spec     private spec の `04-behavior/*.md` と `05-tasks*.md` の行との、長い一致。両方から漢字・仮名だけを
#              取り出してつなぎ、SPEC_MATCH_LEN 字以上続けて同じなら 1 件（対象の側は行をまたいで続ける）。
#              型や関数の名前の並びは両方に在って当然なので、漢字・仮名のほかは比べない。言い換えは拾わない
#   標準出力: 種類・ファイルごとの `finding:`（件数と行番号。当たった値は出さない）、締めの `record:`、0 件のとき `ok:`。
#   当たりを外す指定・一覧・印は持たない。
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
import glob
import ipaddress
import itertools
import json
import os
import re
import subprocess
import sys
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

# 始まりは識別子の文字の直後でない位置か、`ラベル:` の単独の `:` の直後、または `.` の直後。
# finditer の一致は重ならないので、`.` の直後は別の式で読む。1 つの式にすると、`a.b:1:…` の `b` から始まる
# 読めない長い候補が、`ラベル:` の直後からの当たりを飲み込む。
_IPV6_BODY = r"[0-9A-Fa-f:]*:[0-9A-Fa-f:]*(?:(?:\.[0-9]{1,3}){3})?(?![0-9A-Za-z_])"
IPV6_RES = (
    re.compile(r"(?:(?<![0-9A-Za-z_:.])|(?<=[0-9A-Za-z_.]:)(?!:(?!:)))" + _IPV6_BODY),
    re.compile(r"(?<=\.)" + _IPV6_BODY),
)
HOME_RE = re.compile(r"/(?:home|Users)/[A-Za-z0-9._-]+")
JA_RE = re.compile("[\u3005\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff]+")
SCAN_RE = re.compile(r"error: input ([0-9]+): ([0-9]+) (residual occurrence|ipv4-shaped value|ipv6-shaped value|uuid-shaped value)\(s\) on line\(s\) ([0-9, ]+)")
SCAN_TOTAL_RE = re.compile(r"FAILED: ([0-9]+) residual occurrence\(s\)")


class Misuse(Exception):
    """誤用・前提の不足・読み切れない入力（終了コード 2）。"""


def need(cond, msg):
    if not cond:
        raise Misuse(msg)


def run(cmd, root, what, ok=(0,)):
    """子の標準エラーは値を含みうるので出さず、何が失敗したかだけを言う。"""
    try:
        done = subprocess.run(cmd, cwd=root, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, check=False)
    except OSError:
        raise Misuse("cannot run " + what)
    need(done.returncode in ok, "%s failed" % what)
    try:
        return done.returncode, done.stdout.decode("utf-8"), done.stderr.decode("utf-8")
    except UnicodeDecodeError:
        raise Misuse("%s printed non-UTF-8 output" % what)


def collect(root, packages):
    """照らすファイルを、リポジトリの根からの相対パスの並び（重複なし）で返す。"""
    _, dirty, _ = run(["git", "--no-optional-locks", "status", "--porcelain", "--untracked-files=normal",
                      "--ignore-submodules=all"], root, "git status")
    need(dirty == "", "the work tree has uncommitted or untracked files")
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
    contract = sorted(glob.glob(os.path.join(glob.escape(root), "docs", "contract", "**", "*.md"), recursive=True))
    need(contract, "docs/contract has no document")
    files += [os.path.relpath(p, root) for p in contract]
    files.append("README.md")
    if os.path.exists(os.path.join(root, "CHANGELOG.md")):
        files.append("CHANGELOG.md")
    return list(dict.fromkeys(files))


def read_text(path, what):
    need(os.path.isfile(path), what + " is missing or not a regular file")
    try:
        with open(path, "rb") as f:
            return f.read().decode("utf-8")
    except OSError:
        raise Misuse(what + " is unreadable")
    except UnicodeDecodeError:
        raise Misuse(what + " is not UTF-8")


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


def is_ipv6(cand):
    if not (re.search("[0-9]", cand) or re.search("(?<!:):(?!:)", cand)):
        return False
    try:
        ipaddress.IPv6Address(cand)
    except ValueError:
        return False
    return True


def scan_shapes(texts):
    hits = []
    for i, text in enumerate(texts):
        lines = []
        for no, line in enumerate(text.split("\n"), 1):
            # 2 つの式が同じ番地に当たるので、終わりの位置で 1 件にまとめる。
            ends = set()
            for m in itertools.chain.from_iterable(r.finditer(line) for r in IPV6_RES):
                cand = m.group(0)
                # 値の直前・直後の区切りの単独の `:`（`::` の一部ではないもの。先頭の `:::` は 1 つ目）は外して読む。
                trimmed = cand[:-1] if cand.endswith(":") and not cand.endswith("::") else cand
                if trimmed.startswith(":") and (not trimmed.startswith("::") or trimmed.startswith(":::")):
                    trimmed = trimmed[1:]
                # 16 進の英字だけのラベルは候補に取り込まれるので、先頭の 1 組を外した形も読む。
                label, _, rest = trimmed.partition(":")
                unlabeled = bool(label) and (rest.startswith("::") or not rest.startswith(":")) and is_ipv6(rest)
                if is_ipv6(cand) or is_ipv6(trimmed) or unlabeled:
                    ends.add(m.end())
            lines += [no] * (len(HOME_RE.findall(line)) + len(ends))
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
    behaviors = sorted(glob.glob(os.path.join(glob.escape(spec), "04-behavior", "*.md")))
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


def main():
    root, packages, bash = sys.argv[1], sys.argv[2].split(), sys.argv[3]
    parser = argparse.ArgumentParser(prog="publish-check.sh text", add_help=False, allow_abbrev=False)
    parser.add_argument("--words", required=True)
    parser.add_argument("--spec", default=os.path.join(root, "docs", "spec"))
    args = parser.parse_args(sys.argv[4:])
    need(os.path.isfile(args.words), "words file is missing or not a regular file")
    files = collect(root, packages)
    texts = [read_text(os.path.join(root, f), "a file to check") for f in files]
    paths = [os.path.join(root, f) for f in files]
    hits = scan_words(root, bash, os.path.abspath(args.words), paths)
    hits += scan_shapes(texts)
    hits += scan_secrets(root, bash, paths)
    hits += scan_spec(os.path.abspath(args.spec), texts)
    _, commit, _ = run(["git", "rev-parse", "HEAD"], root, "git rev-parse")
    counts = collections.Counter()
    for kind, i, n, lines in sorted(hits, key=lambda h: (KINDS.index(h[0]), h[1])):
        counts[kind] += n
        shown = ",".join(str(x) for x in sorted(set(lines))[:MAX_LINES_SHOWN])
        print("finding: kind=%s file=%s count=%d lines=%s" % (kind, re.sub(r"[^A-Za-z0-9_./-]", "?", files[i]), n, shown))
    print("record: commit=%s files=%d %s" % (commit.strip(), len(files), " ".join("%s=%d" % (k, counts[k]) for k in KINDS)))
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

[ "$#" -ge 1 ] || usage
sub="$1"
shift
case "${sub}" in
  text) cmd_text "$@" ;;
  *) usage ;;
esac
