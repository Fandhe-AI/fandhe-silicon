#!/usr/bin/env bash
# 公開しない crate の設定と、公開する crate の名前・依存の向きを照らす検査（TASK-1517 のポインタ。親 Issue #2963）。
# crate を公開する前に人が流す照合 `scripts/publish-check.sh` とは別の検査。
# 呼び出し元: `make publish-config-check`、CI の `deny` ジョブ。
#
# 照らすもの:
#   config  (1) 4 つの workspace（製品・measure/・wasm/・baseline-wgpu/）の member を全部数え、公開する一覧にも
#               公開しない側にも当たらない crate と、どの workspace の member にも数えられない Cargo.toml（.agents/ 配下を除く）を違反にする
#           (2) 公開しない側の crate は、解決した publish が空の並び（false）で、`cargo publish --dry-run` が
#               その設定を理由に失敗すること。ほかの理由の失敗は合格にしない
#           (3) 公開する crate の通常・build の依存は、許可した向きの公開する crate と crates.io だけ。取得元は名前に依らず全部に
#               照らし、path の依存は source も registry も持たないこと、ほかは crates.io であることを求める
#           公開する側の publish の値は見ない
#   names   公開する crate の名前が crates.io の索引に無いこと（`-` と `_` の入れ替えを含む）。読めないときは失敗にする
#
# 使い方:
#   scripts/publish-config-check.sh [--part all|config|names]      既定は all。names だけがネットワークを使う
#   差し替えの口（回帰テスト用。合成の入力で、cargo もネットワークも使わずに判定を確かめる）:
#     --metadata-dir <dir>  product.json・measure.json・wasm.json・baseline-wgpu.json（cargo metadata の JSON）と
#                           manifests.txt（Cargo.toml の相対パスの一覧）を読む。指定したときは、流す部分に応じて
#                           --dry-run-dir・--index-dir も必須（片方だけ実物になるのを防ぐ）
#     --dry-run-dir <dir>   <dir>/<crate 名>: 1 行目が終了コード、残りが標準エラー
#     --index-dir <dir>     <dir>/<問い合わせる名前>: 1 行目が HTTP の状態の数、残りが本文。ファイルが無ければ読めない扱い
# 終了コード: 0 合格 / 1 違反あり / 2 誤用・前提の不足（cargo・git・python3 の失敗、入力の形の崩れ、索引が読めないことを含む）
#   違反と索引の読めなさが両方在るときは 1。
# 標準出力: `record:` の行（数え終えた部分ごと）と、合格時の `ok:` の 1 行。標準エラー: `violation:`・`error:`・`FAILED:`。
#
# 公開の操作について: cargo に渡す引数は DRY_RUN_ARGS の固定の並びだけで、常に --dry-run と --offline を含む。
#   認証の情報を使わないように、CARGO_HOME は target/ の下の専用の場所へ向け、registry 系の環境変数は子へ渡さない。
#   外へ送るのは索引の URL に含まれる crate の名前だけ。
# ソースを変更しない（出力先は target/publish-config-check）。Python 3.8 以上の標準ライブラリだけ。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

require_cmd python3 || exit 2
# シェルは入力の値に触れない。値の扱いはすべて Python の中で行う。
exec python3 -I - "${ROOT_DIR}" "$@" <<'PY'
import argparse
import http.client
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)

# ==== 数え方の定義（公開する一覧と向きを変えるときはここだけを変える） ====
# 公開する crate と、それぞれが通常・build で依存してよい公開する crate。
PUBLISHED = {
    "fandhe-silicon-core": (),
    "fandhe-silicon-contract": ("fandhe-silicon-core",),
    "fandhe-silicon-exec": ("fandhe-silicon-core",),
    "fandhe-silicon-upper": ("fandhe-silicon-core", "fandhe-silicon-exec"),
}
# 製品の workspace の member のうち公開しないもの。ほかの workspace の member はすべて公開しない。
PRODUCT_PRIVATE = ("fandhe-silicon-wasm-abi",)
# (ラベル, workspace の manifest)。先頭が製品の workspace。
WORKSPACES = (
    ("product", "Cargo.toml"),
    ("measure", "measure/Cargo.toml"),
    ("wasm", "wasm/Cargo.toml"),
    ("baseline-wgpu", "baseline-wgpu/Cargo.toml"),
)
# member でなくてよい Cargo.toml の置き場（外部から取得したスキルの見本）。
MANIFEST_SKIP_PREFIXES = (".agents/",)
CRATES_IO_SOURCE = "registry+https://github.com/rust-lang/crates.io-index"
# ==== 数え方の定義ここまで ====

METADATA_ARGS = ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"]
# 公開の操作はこの並びだけを使う。--dry-run を外さない。
DRY_RUN_ARGS = ["cargo", "publish", "--dry-run", "--offline", "--locked"]
DRY_RUN_TIMEOUT = 120
# cargo が publish の設定を理由に断るときの文。両方そろわなければ、その理由とは数えない。
REFUSAL_LINES = (
    "`{name}` cannot be published.",
    "`package.publish` must be set to `true` or a non-empty list",
)
INDEX_URL = "https://index.crates.io/"
# 索引が読めているかの対照。登録の在る名前が「在る」と返らなければ、404 を「無い」と数えない。
INDEX_CONTROL = "serde"
INDEX_TIMEOUT = 10
INDEX_ATTEMPTS = 3
INDEX_RETRY_WAIT = 2
INDEX_LINE_LIMIT = 1 << 20
NAME_RE = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_-]{0,63}")


class Misuse(Exception):
    """誤用・前提の不足・読み切れない入力（終了コード 2）。"""


def need(cond, msg):
    if not cond:
        raise Misuse(msg)


def clean(text):
    """出力に出す値から制御文字や想定外の文字を落とす。"""
    return re.sub(r"[^A-Za-z0-9_.:/+@-]", "?", str(text))[:100]


def fold(name):
    return name.lower().replace("_", "-")


def violation(found, kind, detail):
    found.append(kind)
    print("violation: check=%s %s" % (kind, detail), file=sys.stderr)


def read_text(path):
    try:
        with open(path, "rb") as f:
            return f.read().decode("utf-8")
    except (OSError, UnicodeDecodeError):
        raise Misuse("cannot read input file: %s" % clean(os.path.basename(path)))


def run(cmd, root, env=None, timeout=None):
    """引数の並びで起動して (終了コード, 標準出力, 標準エラー) を返す。起動できない・時間切れは Misuse。"""
    try:
        done = subprocess.run(
            cmd, cwd=root, env=env, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False, timeout=timeout)
    except (OSError, subprocess.TimeoutExpired):
        raise Misuse("cannot run %s" % " ".join(cmd[:2]))
    return done.returncode, done.stdout.decode("utf-8", "replace"), done.stderr.decode("utf-8", "replace")


def load_metadata(root, metadata_dir):
    """workspace ごとの metadata を WORKSPACES の順で返す。"""
    result = []
    for label, manifest in WORKSPACES:
        if metadata_dir:
            text = read_text(os.path.join(metadata_dir, label + ".json"))
        else:
            code, text, _ = run(METADATA_ARGS + ["--manifest-path", os.path.join(root, manifest)], root)
            need(code == 0, "cargo metadata failed for %s" % manifest)
        try:
            md = json.loads(text)
        except ValueError:
            raise Misuse("metadata is not JSON: %s" % label)
        need(isinstance(md, dict) and isinstance(md.get("packages"), list)
              and isinstance(md.get("workspace_members"), list) and md["workspace_members"]
              and isinstance(md.get("workspace_root"), str) and md["workspace_root"],
              "malformed metadata: %s" % label)
        result.append((label, manifest, md))
    return result


def list_manifests(root, metadata_dir):
    """作業ツリーの Cargo.toml（追跡しているものと、無視していない未追跡のもの）の相対パスを返す。"""
    if metadata_dir:
        lines = read_text(os.path.join(metadata_dir, "manifests.txt")).split("\n")
    else:
        code, out, _ = run(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "Cargo.toml", "*/Cargo.toml"],
            root, env=dict(os.environ, GIT_OPTIONAL_LOCKS="0"), timeout=60)
        need(code == 0, "git ls-files failed")
        lines = out.split("\0")
    found = [p for p in lines if p and not p.startswith(MANIFEST_SKIP_PREFIXES)]
    need(found, "no Cargo.toml is listed")
    return found


def collect_members(workspaces):
    """全 workspace の member を返す。各要素は workspace・名前・manifest の相対パス・package。"""
    product_root = workspaces[0][2]["workspace_root"]
    members = []
    for label, manifest, md in workspaces:
        by_id = {}
        for p in md["packages"]:
            need(isinstance(p, dict) and isinstance(p.get("id"), str) and p["id"] not in by_id,
                  "malformed package: %s" % label)
            by_id[p["id"]] = p
        for mid in md["workspace_members"]:
            p = by_id.get(mid)
            need(p is not None, "a workspace member is missing from 'packages': %s" % label)
            name, path = p.get("name"), p.get("manifest_path")
            need(isinstance(name, str) and NAME_RE.fullmatch(name) is not None, "malformed package name: %s" % label)
            need(isinstance(path, str) and path, "malformed manifest_path: %s" % label)
            need("publish" in p and (p["publish"] is None or isinstance(p["publish"], list)),
                  "malformed 'publish': %s" % clean(name))
            need(isinstance(p.get("dependencies"), list), "malformed 'dependencies': %s" % clean(name))
            rel = os.path.relpath(path, product_root).replace(os.sep, "/")
            members.append({"ws": label, "manifest": manifest, "name": name, "rel": rel, "pkg": p})
    return members


def check_dependencies(found, member, members, product_root):
    """公開する crate の通常・build の依存を照らし、照らした数を返す。"""
    name = member["name"]
    allowed = PUBLISHED[name]
    known = {fold(m["name"]) for m in members}
    dirs = {m["name"]: os.path.dirname(m["rel"]) for m in members if m["ws"] == "product"}
    count = 0
    for d in member["pkg"]["dependencies"]:
        need(isinstance(d, dict) and isinstance(d.get("name"), str), "malformed dependency: %s" % name)
        kind = d.get("kind")
        need(kind in (None, "normal", "build", "dev"), "unknown dependency kind: %s" % name)
        if kind == "dev":
            continue
        count += 1
        dep, path, source = d["name"], d.get("path"), d.get("source")
        need(path is None or isinstance(path, str), "malformed dependency path: %s" % name)
        where = "package=%s kind=%s dependency=%s" % (name, kind or "normal", clean(dep))
        # 取得元は向きと独立に全部に照らす（許可した名前でも git や代わりの registry は通さない）。
        expected = None if path is not None else CRATES_IO_SOURCE
        if source != expected or d.get("registry") is not None:
            violation(found, "dep-source", where)
        # path の依存と workspace の member の名前の依存は、向きの表で照らす。
        if path is not None or fold(dep) in known:
            if dep not in allowed:
                violation(found, "dep-direction", where)
            elif path is not None and os.path.relpath(path, product_root).replace(os.sep, "/") != dirs.get(dep):
                violation(found, "dep-direction", where + " reason=path-outside-listed-crate")
    return count


def dry_run_env(root):
    """公開の操作の子に渡す環境。認証の情報の入り口（CARGO_HOME・registry 系の変数）を渡さない。"""
    env = {k: os.environ[k] for k in os.environ if not k.startswith(("CARGO_REGISTRY", "CARGO_REGISTRIES"))}
    base = os.path.join(root, "target", "publish-config-check")
    env["CARGO_HOME"] = os.path.join(base, "cargo-home")
    env["CARGO_TARGET_DIR"] = os.path.join(base, "target")
    env["CARGO_TERM_COLOR"] = "never"
    return env


def dry_run(root, member, dry_run_dir):
    """公開しない crate 1 つの公開の試行の (終了コード, 標準エラー) を返す。"""
    if dry_run_dir:
        head, _, err = read_text(os.path.join(dry_run_dir, member["name"])).partition("\n")
        need(re.fullmatch(r"[0-9]{1,3}", head) is not None, "malformed dry-run input")
        return int(head), err
    cmd = DRY_RUN_ARGS + ["--manifest-path", os.path.join(root, member["manifest"]), "--package", member["name"]]
    code, _, err = run(cmd, root, env=dry_run_env(root), timeout=DRY_RUN_TIMEOUT)
    return code, err


def check_config(root, args, found):
    workspaces = load_metadata(root, args.metadata_dir)
    product_root = workspaces[0][2]["workspace_root"]
    members = collect_members(workspaces)
    manifests = list_manifests(root, args.metadata_dir)

    for name in PUBLISHED:
        n = sum(1 for m in members if m["ws"] == "product" and m["name"] == name)
        if n != 1:
            violation(found, "listed-missing", "package=%s found=%d" % (name, n))

    counted = {m["rel"] for m in members} | {manifest for _, manifest in WORKSPACES}
    for path in sorted(set(manifests) - counted):
        violation(found, "uncounted-manifest", "manifest=%s" % clean(path))

    listed, private, deps, refused = 0, 0, 0, 0
    for m in members:
        name, in_product = m["name"], m["ws"] == "product"
        where = "workspace=%s package=%s" % (m["ws"], name)
        if in_product and name in PUBLISHED:
            listed += 1
            deps += check_dependencies(found, m, members, product_root)
        elif name in PUBLISHED or (in_product and name not in PRODUCT_PRIVATE):
            violation(found, "unclassified", where)
        else:
            private += 1
            # publish が null は公開できる。空の並びだけが false。公開できる形には公開の操作を流さない。
            if m["pkg"]["publish"] != []:
                violation(found, "publishable", where)
                continue
            code, err = dry_run(root, m, args.dry_run_dir)
            if code != 0 and all(line.format(name=name) in err for line in REFUSAL_LINES):
                refused += 1
            else:
                violation(found, "dry-run", "%s exit=%d reason=not-refused-by-publish-setting" % (where, code))
                for line in err.strip().split("\n")[:5]:
                    print("  cargo: %s" % re.sub(r"[^ -~]", "?", line.replace(root, "."))[:200], file=sys.stderr)

    print("record: part=config inputs=%s members=%d listed=%d private=%d manifests=%d listed_deps=%d dry_run_refused=%d"
          % ("injected" if args.metadata_dir else "workspace", len(members), listed, private,
              len(manifests), deps, refused))


def name_variants(name):
    """crates.io が同じ名前と扱う `-` と `_` の入れ替えをすべて返す（索引は綴りごとに引くため）。"""
    parts = re.split("[-_]", name.lower())
    out = [parts[0]]
    for part in parts[1:]:
        out = [head + sep + part for head in out for sep in "-_"]
    return out


def index_path(name):
    if len(name) <= 2:
        return "%d/%s" % (len(name), name)
    if len(name) == 3:
        return "3/%s/%s" % (name[0], name)
    return "%s/%s/%s" % (name[:2], name[2:4], name)


class NoRedirect(urllib.request.HTTPRedirectHandler):
    """索引の転送には従わない（送り先を固定し、転送は読めない扱いにする）。"""

    def redirect_request(self, *args, **kwargs):
        return None


def fetch_once(name, index_dir):
    """(状態の数, 本文の最初の行) を返す。通信できなければ (None, "")。"""
    if index_dir:
        path = os.path.join(index_dir, name)
        if not os.path.isfile(path):
            return None, ""
        head, _, body = read_text(path).partition("\n")
        status = int(head) if re.fullmatch(r"[0-9]{3}", head) else None
        return status, body.partition("\n")[0]
    request = urllib.request.Request(INDEX_URL + index_path(name), headers={"User-Agent": "crate-name-check"})
    try:
        with urllib.request.build_opener(NoRedirect).open(request, timeout=INDEX_TIMEOUT) as response:
            return response.status, response.readline(INDEX_LINE_LIMIT).decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, ""
    except (urllib.error.URLError, http.client.HTTPException, OSError):
        return None, ""


def lookup(name, index_dir):
    """索引の返事を "registered"・"absent"・"unreadable" の 3 つに分ける。"""
    for attempt in range(INDEX_ATTEMPTS):
        status, line = fetch_once(name, index_dir)
        if status == 404:
            return "absent"
        if status == 200:
            try:
                entry = json.loads(line)
            except ValueError:
                entry = None
            if isinstance(entry, dict) and isinstance(entry.get("name"), str) and entry["name"].lower() == name:
                return "registered"
        if attempt + 1 < INDEX_ATTEMPTS and not index_dir:
            time.sleep(INDEX_RETRY_WAIT)
    return "unreadable"


def check_names(args, found):
    """公開する名前を索引で引く。読めなかったら True を返す（そこで打ち切り、衝突なしとは言わない）。"""
    queried, registered, unreadable = 0, 0, False
    if lookup(INDEX_CONTROL, args.index_dir) != "registered":
        print("error: cannot read the crates.io index (control lookup failed)", file=sys.stderr)
        unreadable = True
    for name in [v for listed in PUBLISHED for v in name_variants(listed)]:
        if unreadable:
            break
        result = lookup(name, args.index_dir)
        queried += 1
        if result == "registered":
            registered += 1
            violation(found, "name-registered", "name=%s" % name)
        elif result == "unreadable":
            print("error: cannot read the crates.io index: name=%s" % name, file=sys.stderr)
            unreadable = True
    print("record: part=names inputs=%s queried=%d registered=%d unreadable=%s"
          % ("injected" if args.index_dir else "crates.io", queried, registered, "yes" if unreadable else "no"))
    return unreadable


def main():
    root = sys.argv[1]
    parser = argparse.ArgumentParser(prog="publish-config-check.sh", allow_abbrev=False)
    parser.add_argument("--part", choices=("all", "config", "names"), default="all")
    parser.add_argument("--metadata-dir")
    parser.add_argument("--dry-run-dir")
    parser.add_argument("--index-dir")
    args = parser.parse_args(sys.argv[2:])
    for value in (args.metadata_dir, args.dry_run_dir, args.index_dir):
        need(value is None or os.path.isdir(value), "an input directory option does not point to a directory")
    if args.metadata_dir:
        need(args.part == "names" or args.dry_run_dir, "--metadata-dir requires --dry-run-dir")
        need(args.part == "config" or args.index_dir, "--metadata-dir requires --index-dir")

    found, unreadable = [], False
    if args.part in ("all", "config"):
        check_config(root, args, found)
    if args.part in ("all", "names"):
        unreadable = check_names(args, found)
    sys.stdout.flush()
    if found:
        print("FAILED: publish config check: %d violation(s)" % len(found), file=sys.stderr)
        return 1
    if unreadable:
        print("FAILED: publish config check: name collision is not checked", file=sys.stderr)
        return 2
    print("ok: publish config check passed (part=%s)" % args.part)
    return 0


try:
    sys.exit(main())
except Misuse as e:
    print("error: %s" % e, file=sys.stderr)
    sys.exit(2)
except Exception as e:
    print("error: unexpected failure: %s" % type(e).__name__, file=sys.stderr)
    sys.exit(2)
PY
