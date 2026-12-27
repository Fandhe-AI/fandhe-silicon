#!/usr/bin/env bash
# wasm32 向けの cdylib（crates/wasm-abi）の 2 版の成果物の判別・公開の型の存在・simd128 がビルド時の cfg で決まることを確かめる
# （spec TASK-237・BUILD-21・BUILD-25 のポインタ。親 Issue #462 の 3/4・4/4 と、TASK-237 の 1/3〜3/3）。
# 呼び出し元: `make wasm-build-check`（CI の deny-wasm ジョブも呼ぶ。渡す型の名前は Makefile に置く）。
# `--cfg-only` は `scripts/wasm-verify.sh` が呼ぶ（CI の deny-wasm・wasm-arm64 ジョブ。spec TASK-2954 のポインタ）。
# 回帰テストは `make test-wasm-build-check`（`scripts/test-wasm-build-check.sh`）。
#
# 使い方:
#   scripts/wasm-build-check.sh [--require-type <path>]... [--from-dir <scalar.wasm> <simd128.wasm>]
#                               [--source-root <dir>] [--rustdoc-json <path>] [--rustdoc-dir <dir>]
#   scripts/wasm-build-check.sh --cfg-only [--source-root <dir>]
#     --require-type   公開アイテムに在るべき型の path（crate 名の有無はどちらでもよい。複数可。確かめる名前はこのスクリプトに持たせない）
#     --from-dir       ビルドせず、渡した 2 つの wasm を判別する（回帰テスト用。順は scalar、simd128。名前に反してファイルを 2 つ取る）
#     --source-root    cfg の走査の起点（既定は crates/）
#     --rustdoc-json   cargo を呼ばずにこの rustdoc JSON で（2 版とも）型を確かめる（回帰テスト用）
#     --rustdoc-dir    cargo を呼ばずに、`<crate>.json` を並べたこのディレクトリで（2 版とも）型を確かめる（回帰テスト用。`--rustdoc-json` との併用は誤用）
#     --cfg-only       `cfg:` の行だけを流す。ビルドしない・cargo を呼ばない。`--source-root` 以外との併用（`--rustdoc-dir` を含む）は誤用（終了コード 2）。
#                      前提は python3 3.8 以上だけ。`record:` は `mode=cfg-only` を持つ。出現が 0 件なら not-run で終了コード 1。
# 終了コード: 0 全行が match / 1 mismatch または not-run が 1 行以上 / 2 誤用・前提の不足・読めない入力。
# 標準出力: 行ごとの `artifact:`・`type:`・`cfg:`（label は match / mismatch / not-run。理由は reason=）、
#   終了コード 0 と 1 のときだけ `record:`、合格時の `ok:`。標準エラー: `error:`（2）・`FAILED:`（1）。
#   ホストの絶対パス・環境変数の値は出力しない。
# 各行:
#   artifact  2 つの wasm の先頭が `\0asm` で、custom section `target_features` に `+simd128` が simd128 版にだけ在り、2 つが別のバイト列であること。
#   type      --require-type の各 path が、2 版それぞれと同じ指定（simd128 版は +simd128）で作った wasm32 向けの rustdoc JSON の
#             公開アイテムに型（struct / enum / union / type alias / trait）として在ること（crate のルートから公開の module と use〔再エクスポートの別名を含む〕をたどった公開パスで照合する）。行は build=scalar|simd128 ごと。wasm-abi の依存の crate の rustdoc JSON も、2 版と同じ指定の `cargo doc` で作り、path の先頭が依存の crate 名ならその crate の公開パスで照合する。0 個なら not-run（reason=no-required-types）。
#   cfg       文字列・文字リテラルの外の `target_feature = "simd128"` の出現（コメントを除く）がすべて `cfg(all(target_arch = "wasm32", target_feature = "simd128"))`
#             （または `cfg(not(all(...)))`。scalar 側の分岐用）の中に在り、実行時の検出（`_feature_detected!("simd128")`）が無いこと。出現が 0 件なら not-run（reason=no-simd128-sites）。
# 既定の経路（ビルドする）の前提: python3 3.8 以上・cargo・wasm32-unknown-unknown の target。外れたら終了コード 2。
#   feature の組は `contract-core,cpu-isa,cpu-ops`、--locked。成果物は cargo の target_directory 配下の専用ディレクトリ
#   （wasm-build-check）に分け、製品のビルドと共有しない。RUSTFLAGS は子プロセスへ渡さず、命令の指定は
#   CARGO_ENCODED_RUSTFLAGS だけで渡す。RUSTC_BOOTSTRAP は `cargo doc` の子プロセスにだけ渡す（public-api-check.sh と同じ扱い）。
# 検査しないもの: 実行時の振る舞い、型の中身、CI への組み込み。
# 値の扱いはすべて Python の中で行い、シェルは入力の値に触れない。Python 3.8 以上の標準ライブラリだけ。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

require_cmd python3 || exit 2
exec python3 -I - "${ROOT_DIR}" "$@" <<'PY'
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)

PACKAGE = "fandhe-silicon-wasm-abi"
LIB = "fandhe_silicon_wasm_abi"
FEATURES = "contract-core,cpu-isa,cpu-ops"
TARGET = "wasm32-unknown-unknown"
SUBDIR = "wasm-build-check"
SIMD_FLAGS = "-C\x1ftarget-feature=+simd128"
# 子プロセスへ引き継がない rustflags 系の環境変数（命令の指定を利用者の環境から切り離す）。
FLAG_ENVS = ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS",
            "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS", "RUSTC_BOOTSTRAP",
            "RUSTDOCFLAGS", "CARGO_ENCODED_RUSTDOCFLAGS", "CARGO_BUILD_RUSTDOCFLAGS",
            "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTDOCFLAGS")
# 型として数える rustdoc JSON の kind（関数・モジュール・定数などは型ではない）。
TYPE_KINDS = ("struct", "enum", "union", "type_alias", "trait")


class Misuse(Exception):
    pass


def fail2(msg):
    print("error: " + msg, file=sys.stderr)
    sys.exit(2)


def usage():
    fail2("usage: wasm-build-check.sh [--require-type <path>]... [--from-dir <scalar.wasm> <simd128.wasm>] "
          "[--source-root <dir>] [--rustdoc-json <path>] [--rustdoc-dir <dir>] | --cfg-only [--source-root <dir>]")


def parse_args(argv):
    a = {"types": [], "from": None, "src": None, "json": None, "dir": None, "cfg_only": False}
    i = 0
    n = len(argv)
    while i < n:
        t = argv[i]
        if t == "--require-type" and i + 1 < n:
            a["types"].append(argv[i + 1])
            i += 2
        elif t == "--from-dir" and i + 2 < n:
            a["from"] = (argv[i + 1], argv[i + 2])
            i += 3
        elif t == "--source-root" and i + 1 < n:
            a["src"] = argv[i + 1]
            i += 2
        elif t == "--rustdoc-json" and i + 1 < n:
            a["json"] = argv[i + 1]
            i += 2
        elif t == "--rustdoc-dir" and i + 1 < n:
            a["dir"] = argv[i + 1]
            i += 2
        elif t == "--cfg-only":
            a["cfg_only"] = True
            i += 1
        else:
            usage()
    if a["cfg_only"] and (a["types"] or a["from"] is not None or a["json"] is not None or a["dir"] is not None):
        usage()
    if a["json"] is not None and a["dir"] is not None:
        usage()
    return a


def clean_env(extra=None):
    env = {k: v for k, v in os.environ.items() if k not in FLAG_ENVS}
    if extra:
        env.update(extra)
    return env


def run(cmd, cwd, env):
    try:
        return subprocess.run(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    except OSError:
        fail2("cannot run " + cmd[0])


def target_dir(root):
    done = run(["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"], root, clean_env())
    if done.returncode != 0:
        fail2("cargo metadata failed")
    try:
        return json.loads(done.stdout.decode("utf-8"))["target_directory"]
    except (ValueError, KeyError, UnicodeDecodeError):
        fail2("cannot read cargo metadata")


def check_wasm_target(root):
    if shutil.which("rustup") is None:
        return
    done = run(["rustup", "target", "list", "--installed"], root, clean_env())
    if done.returncode == 0 and TARGET not in done.stdout.decode("utf-8", "replace").split():
        fail2("rust target not installed: " + TARGET)


def build_wasm(root, td, kind, flags):
    out = os.path.join(td, SUBDIR, kind)
    env = clean_env({"CARGO_ENCODED_RUSTFLAGS": flags} if flags else None)
    cmd = ["cargo", "build", "-p", PACKAGE, "--no-default-features", "--features", FEATURES,
          "--target", TARGET, "--release", "--locked", "--target-dir", out]
    if run(cmd, root, env).returncode != 0:
        fail2("cargo build failed for the %s artifact" % kind)
    return os.path.join(out, TARGET, "release", LIB + ".wasm")


def build_rustdoc_dir(root, td, kind, flags):
    """依存の crate を含めて、2 版のビルドと同じ target・feature・命令の指定で rustdoc JSON を作り、その置き場を返す。"""
    out = os.path.join(td, SUBDIR, "rustdoc-" + kind)
    doc = os.path.join(out, TARGET, "doc")
    if os.path.isdir(doc):
        for name in os.listdir(doc):
            if name.endswith(".json"):
                os.remove(os.path.join(doc, name))
    cmd = ["cargo", "doc", "--release", "--locked", "--target-dir", out, "-p", PACKAGE, "--no-default-features",
          "--features", FEATURES, "--target", TARGET]
    # 依存の crate も同じ target・feature で JSON にし、simd128 版は rustc と rustdoc の両方に同じ命令の指定を渡す。
    docflags = "-Zunstable-options\x1f--output-format\x1fjson"
    extra = {"RUSTC_BOOTSTRAP": "1", "CARGO_ENCODED_RUSTDOCFLAGS": docflags + ("\x1f" + flags if flags else "")}
    if flags:
        extra["CARGO_ENCODED_RUSTFLAGS"] = flags
    if run(cmd, root, clean_env(extra)).returncode != 0:
        fail2("cargo doc failed")
    if not os.path.isfile(os.path.join(doc, LIB + ".json")):
        fail2("rustdoc JSON was not produced")
    return doc


# ---- wasm の読み取り ----
def leb(data, pos, end):
    """u32 の LEB128（最大 5 バイト。5 バイト目は下位 4 ビットだけが有効で継続ビットも立てない）。"""
    val = 0
    for i in range(5):
        if pos >= end:
            raise Misuse("malformed LEB128")
        b = data[pos]
        pos += 1
        if i == 4 and b & 0xF0:
            raise Misuse("malformed LEB128")
        val |= (b & 0x7F) << (7 * i)
        if not b & 0x80:
            return val, pos
    raise Misuse("malformed LEB128")


def target_features(data):
    """custom section `target_features` の項目（`+simd128` 形式）の集合。無ければ None。"""
    if len(data) < 8 or data[:8] != b"\x00asm\x01\x00\x00\x00":
        raise Misuse("not a wasm module")
    pos = 8
    found = None
    while pos < len(data):
        sid = data[pos]
        pos += 1
        size, pos = leb(data, pos, len(data))
        end = pos + size
        if end > len(data):
            raise Misuse("section exceeds the file")
        if sid == 0:
            nlen, p = leb(data, pos, end)
            if p + nlen > end:
                raise Misuse("section name exceeds the section")
            name = data[p:p + nlen]
            p += nlen
            if name == b"target_features":
                if found is not None:
                    raise Misuse("duplicate target_features section")
                count, p = leb(data, p, end)
                found = set()
                for _ in range(count):
                    if p >= end:
                        raise Misuse("truncated target_features")
                    prefix = chr(data[p])
                    p += 1
                    flen, p = leb(data, p, end)
                    if p + flen > end:
                        raise Misuse("truncated target_features")
                    found.add(prefix + data[p:p + flen].decode("utf-8", "replace"))
                    p += flen
                if p != end:
                    raise Misuse("trailing bytes in target_features")
        pos = end
    return found


def read_wasm(path):
    try:
        with open(path, "rb") as f:
            data = f.read()
    except OSError:
        raise Misuse("cannot read a wasm input")
    if not data:
        raise Misuse("empty wasm input")
    return data


def artifact_rows(paths):
    if os.path.abspath(paths[0]) == os.path.abspath(paths[1]):
        raise Misuse("the two wasm inputs are the same path")
    blobs = [read_wasm(p) for p in paths]
    feats = [target_features(b) for b in blobs]
    same = blobs[0] == blobs[1]
    rows = []
    for kind, blob, f, want in (("scalar", blobs[0], feats[0], False), ("simd128", blobs[1], feats[1], True)):
        has = f is not None and "+simd128" in f
        reason = ""
        if same:
            ok, reason = False, " reason=identical-artifacts"
        elif f is None:
            ok, reason = False, " reason=missing-target-features"
        else:
            ok = has == want
        lab = "match" if ok else "mismatch"
        rows.append(("artifact: kind=%s label=%s simd128=%s%s bytes=%d sha256=%s" % (
            kind, lab, "present" if has else "absent", reason, len(blob), hashlib.sha256(blob).hexdigest()), lab))
    return rows


# ---- 型 ----
def public_types(json_path):
    """crate のルートから公開の module と use をたどり、利用者が参照できる公開パスの集合を返す
    （定義パスではなく再エクスポートの別名を含む。cfg(doc) などの確認は cfg_rows 側）。"""
    try:
        with open(json_path, encoding="utf-8") as f:
            doc = json.load(f)
        index, root = doc["index"], doc["root"]
        if not isinstance(index, dict) or not isinstance(doc["paths"], dict):
            raise ValueError
        root_item = index[str(root)]
        if not isinstance(root_item["inner"]["module"]["items"], list):
            raise ValueError
    except (OSError, UnicodeDecodeError, ValueError, KeyError, TypeError):
        raise Misuse("cannot read rustdoc JSON")
    public = set()
    seen = set()

    def kind_of(item):
        inner = item["inner"]
        if not isinstance(inner, dict) or len(inner) != 1:
            raise ValueError
        return next(iter(inner))

    def exported(item):
        # "default" は非公開モジュール・非公開 use を表すので公開としない（公開 use 経由のパスだけが公開の名前になる）。
        return item.get("visibility") == "public"

    def walk(mid, prefix, depth):
        if depth > 32 or (mid, prefix) in seen:
            return
        seen.add((mid, prefix))
        for cid in index[str(mid)]["inner"]["module"]["items"]:
            item = index.get(str(cid))
            if not isinstance(item, dict) or not exported(item):
                continue
            kind = kind_of(item)
            if kind == "use":
                use = item["inner"]["use"]
                target = index.get(str(use["id"])) if use.get("id") is not None else None
                if not isinstance(target, dict):
                    continue
                tkind = kind_of(target)
                if tkind == "module":
                    walk(use["id"], prefix if use.get("is_glob") else prefix + (use["name"],), depth + 1)
                elif tkind in TYPE_KINDS and not use.get("is_glob"):
                    public.add("::".join(prefix + (use["name"],)))
            elif kind == "module":
                walk(cid, prefix + (item["name"],), depth + 1)
            elif kind in TYPE_KINDS:
                public.add("::".join(prefix + (item["name"],)))

    try:
        walk(root, (), 0)
    except (KeyError, TypeError, AttributeError, ValueError):
        raise Misuse("unexpected rustdoc JSON shape")
    return public


def crate_sets(source):
    """source は rustdoc JSON のファイル（wasm-abi だけ）か、`<crate>.json` を並べたディレクトリ。crate 名 → 公開パスの集合。"""
    if os.path.isdir(source):
        names = sorted(n for n in os.listdir(source) if n.endswith(".json"))
        if LIB + ".json" not in names:
            raise Misuse("cannot read rustdoc JSON")
        return {n[:-5]: public_types(os.path.join(source, n)) for n in names}
    return {LIB: public_types(source)}


def lookup(t, sets):
    """先頭の区切りが依存の crate 名ならその crate の公開パス、そうでなければ wasm-abi の公開パス（crate 名は有っても無くてもよい）で照合する。"""
    head, sep, rest = t.partition("::")
    if sep and head != LIB and head in sets:
        return rest in sets[head]
    public = sets[LIB]
    return t in public or (head == LIB and sep and rest in public)


def type_rows(types, sources):
    """sources は (build 名, rustdoc JSON のファイルかディレクトリ) の列。build ごとに要求された型を照合する。"""
    if not types:
        return [("type: label=not-run reason=no-required-types", "not-run")], 0
    sets = [(kind, crate_sets(src)) for kind, src in sources]
    rows = []
    both = 0
    for t in types:
        all_ok = True
        for kind, cs in sets:
            ok = lookup(t, cs)
            all_ok = all_ok and ok
            lab = "match" if ok else "mismatch"
            rows.append(("type: name=%s label=%s build=%s" % (re.sub(r"[^A-Za-z0-9_:]", "?", t), lab, kind), lab))
        if all_ok:
            both += 1
    return rows, both


# ---- cfg ----
RAW_OPEN = re.compile(r'(?:b|c)?r(#*)"')


def is_ident(ch):
    return ch.isalnum() or ch == "_"


def strip_comments(text):
    """コメントを空白に置き換える（改行を残し、位置と行番号を保つ）。
    戻り値は (本文, 文字列・文字リテラルの内側かの印)。通常文字列・raw string・文字リテラルは字句として読み、
    印の付いた位置から始まる一致は属性やマクロ呼び出しではないので数えない。"""
    out = []
    mark = []
    i, n = 0, len(text)

    def emit(ch, flag):
        out.append(ch)
        mark.append(flag)

    while i < n:
        c = text[i]
        two = text[i:i + 2]
        if two == "//":
            while i < n and text[i] != "\n":
                emit(" ", False)
                i += 1
            continue
        if two == "/*":
            depth = 0
            while i < n:
                if text[i:i + 2] == "/*":
                    depth += 1
                    emit(" ", False)
                    emit(" ", False)
                    i += 2
                elif text[i:i + 2] == "*/":
                    depth -= 1
                    emit(" ", False)
                    emit(" ", False)
                    i += 2
                    if depth == 0:
                        break
                else:
                    emit("\n" if text[i] == "\n" else " ", False)
                    i += 1
            continue
        prev_ident = i > 0 and is_ident(text[i - 1])
        raw = RAW_OPEN.match(text, i) if c in "rbc" and not prev_ident else None
        if raw:
            close = '"' + raw.group(1)
            end = text.find(close, raw.end())
            end = n if end < 0 else end + len(close)
            while i < end:
                emit(text[i], True)
                i += 1
            continue
        if c == '"':
            emit(c, True)
            i += 1
            while i < n and text[i] != '"':
                if text[i] == "\\" and i + 1 < n:
                    emit(text[i], True)
                    i += 1
                emit(text[i], True)
                i += 1
            if i < n:
                emit('"', True)
                i += 1
            continue
        if c == "'":
            # 文字リテラル（'x' '\n' '"'）か、ライフタイム（'a）か。
            if i + 1 < n and text[i + 1] == "\\":
                j = i + 2
                while j < n and text[j] != "'" and text[j] != "\n":
                    j += 1
                end = j + 1 if j < n and text[j] == "'" else i + 1
            elif i + 2 < n and text[i + 2] == "'" and text[i + 1] != "'":
                end = i + 3
            else:
                end = i + 1
            while i < end:
                emit(text[i], end > i + 1)
                i += 1
            continue
        emit(c, False)
        i += 1
    return "".join(out), mark


# 値は通常の文字列に加え raw string（r"..." / r#"..."#。# の個数は開きと閉じで同じ）も拾う。raw 表記は GOOD に当たらず不正な形になる。
SITE = re.compile(r'target_feature\s*=\s*(?:"simd128"|r(#*)"simd128"\1)')
ALL = r'all\s*\(\s*target_arch\s*=\s*"wasm32"\s*,\s*target_feature\s*=\s*"simd128"\s*,?\s*\)'
GOOD = re.compile(r'cfg!?\s*\(\s*(?:' + ALL + r'|not\s*\(\s*' + ALL + r'\s*\))\s*\)')
# cfg / cfg_attr（の条件）/ cfg! の括弧の中。rustdoc は --release でも -C の指定を見ず cfg(debug_assertions) を常に有効とし、
# さらに cfg(doc) も有効にするため、rustdoc の JSON の公開型が release の成果物と食い違いうる。条件の中の出現だけを拒否する。
CFG_OPEN = re.compile(r'(?<![A-Za-z0-9_])(cfg_attr|cfg)\s*!?\s*\(')
COND_WORDS = (("debug-assertions-cfg", re.compile(r'(?<![A-Za-z0-9_])debug_assertions(?![A-Za-z0-9_])')),
              ("doc-cfg", re.compile(r'(?<![A-Za-z0-9_])doc(?![A-Za-z0-9_])')))


def cfg_conditions(text, mark):
    """(条件の文字列, 本文での開始位置) の列。文字列リテラルの中身は空白に置き換える。"""
    blank = "".join(" " if m and ch != "\n" else ch for ch, m in zip(text, mark))
    for m in CFG_OPEN.finditer(blank):
        if mark[m.start()]:
            continue
        start = m.end()
        depth = 1
        i = start
        top_comma = None
        while i < len(blank) and depth:
            ch = blank[i]
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
            elif ch == "," and depth == 1 and top_comma is None:
                top_comma = i
            i += 1
        end = i - 1 if depth == 0 else i
        if m.group(1) == "cfg_attr" and top_comma is not None:
            end = top_comma
        yield blank[start:end], start


RUNTIME = re.compile(r'_feature_detected\s*!\s*\(\s*(?:"simd128"|r(#*)"simd128"\1)')


def cfg_rows(root, src_root):
    sites = 0
    bad = []
    if not os.path.isdir(src_root):
        raise Misuse("source root is not a directory")
    aroot = os.path.abspath(root) + os.sep
    for base, dirs, files in os.walk(src_root):
        dirs[:] = sorted(d for d in dirs if d not in ("target", ".git"))
        for name in sorted(files):
            if not name.endswith(".rs"):
                continue
            full = os.path.join(base, name)
            try:
                with open(full, encoding="utf-8") as f:
                    text, mark = strip_comments(f.read())
            except (OSError, UnicodeDecodeError):
                raise Misuse("cannot read a source file")
            rel = os.path.relpath(full, root if os.path.abspath(full).startswith(aroot) else src_root)
            good = [m.span() for m in GOOD.finditer(text) if not mark[m.start()]]
            for m in SITE.finditer(text):
                if mark[m.start()]:
                    continue
                sites += 1
                if not any(s <= m.start() and m.end() <= e for s, e in good):
                    bad.append((rel, text.count("\n", 0, m.start()) + 1, "unsupported-cfg-form"))
            for cond, off in cfg_conditions(text, mark):
                for why, rx in COND_WORDS:
                    for m in rx.finditer(cond):
                        bad.append((rel, text.count("\n", 0, off + m.start()) + 1, why))
            for m in RUNTIME.finditer(text):
                if mark[m.start()]:
                    continue
                bad.append((rel, text.count("\n", 0, m.start()) + 1, "runtime-detection"))
    lines = []
    if bad:
        lines.append(("cfg: sites=%d label=mismatch reason=%s" % (sites, bad[0][2]), "mismatch"))
        for rel, ln, why in bad:
            lines.append(("violation: file=%s line=%d reason=%s" % (rel, ln, why), None))
    elif sites == 0:
        lines.append(("cfg: sites=0 label=not-run reason=no-simd128-sites", "not-run"))
    else:
        lines.append(("cfg: sites=%d label=match" % sites, "match"))
    return lines, sites


def commit(root):
    env = dict(os.environ, GIT_OPTIONAL_LOCKS="0")
    try:
        r = subprocess.run(["git", "-C", root, "rev-parse", "--short", "HEAD"], env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        if r.returncode != 0:
            return "-"
        rev = r.stdout.decode().strip()
        s = subprocess.run(["git", "-C", root, "status", "--porcelain"], env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        return rev + ("-dirty" if s.returncode == 0 and s.stdout.strip() else "")
    except OSError:
        return "-"


def main_cfg_only(root, a):
    # cfg の行だけを出す入口。cargo も wasm も rustdoc も使わない（wasm-verify.sh から呼ばれる）。
    try:
        cfg, sites = cfg_rows(root, a["src"] or os.path.join(root, "crates"))
    except Misuse as e:
        fail2(str(e))
    for text, _ in cfg:
        print(text)
    labels = [lab for _, lab in cfg if lab]
    not_run = sum(1 for lab in labels if lab == "not-run")
    print("record: commit=%s mode=cfg-only cfg_sites=%d not_run=%d" % (commit(root), sites, not_run))
    if all(lab == "match" for lab in labels):
        print("ok: all rows match")
        return 0
    print("FAILED: at least one row is mismatch or not-run", file=sys.stderr)
    return 1


def main():
    root = sys.argv[1]
    a = parse_args(sys.argv[2:])
    if a["cfg_only"]:
        return main_cfg_only(root, a)
    try:
        td = None
        offline = a["json"] if a["json"] is not None else a["dir"]
        if a["from"] is None or (a["types"] and offline is None):
            if shutil.which("cargo") is None:
                fail2("required command not found on PATH: cargo")
            check_wasm_target(root)
            td = target_dir(root)
        if a["from"] is None:
            paths = (build_wasm(root, td, "scalar", ""), build_wasm(root, td, "simd128", SIMD_FLAGS))
        else:
            paths = a["from"]
        if a["types"] and offline is None:
            scalar_doc = build_rustdoc_dir(root, td, "scalar", "")
            simd_doc = build_rustdoc_dir(root, td, "simd128", SIMD_FLAGS)
            jsons = (("scalar", scalar_doc), ("simd128", simd_doc))
        else:
            jsons = (("scalar", offline), ("simd128", offline))
        art = artifact_rows(paths)
        typ, tm = type_rows(a["types"], jsons)
        src = a["src"] or os.path.join(root, "crates")
        cfg, sites = cfg_rows(root, src)
    except Misuse as e:
        fail2(str(e))
    rows = art + typ + cfg
    for text, _ in rows:
        print(text)
    labels = [lab for _, lab in rows if lab]
    matched = sum(1 for _, lab in art if lab == "match")
    not_run = sum(1 for lab in labels if lab == "not-run")
    print("record: commit=%s artifact=%d/2 types=%d/%d cfg_sites=%d not_run=%d" % (
        commit(root), matched, tm, len(a["types"]), sites, not_run))
    if all(lab == "match" for lab in labels):
        print("ok: all rows match")
        return 0
    print("FAILED: at least one row is mismatch or not-run", file=sys.stderr)
    return 1


sys.exit(main())
PY
