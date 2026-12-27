#!/usr/bin/env bash
# 同じ crate の 2 つの版（比較基準の版と新しい版）について、rustdoc の JSON から公開 API の差分
# （足された項目・消えた項目）を機械で出す（spec TASK-17 のポインタ。親 Issue #65 の 1/5）。
# 呼び出し元: 手元の直接実行・`scripts/publish-check.sh api-diff` と、回帰テスト `scripts/test-public-api-diff.sh`（`make test-public-api-diff`。CI の `test-hooks` ジョブも呼ぶ）。
# make ターゲットは持たない: 比べる JSON のパスの引数が要るため。既定の入力を持たせると、
# 実物を検査したと誤解させる（scripts/perf-record-check.sh と同じ扱い）。JSON の作り方は docs/public-api-diff.md の「比べる 2 つの JSON の作り方」の節を参照。
#
# 使い方:
#   scripts/public-api-diff.sh [--signatures] <比較基準の JSON> <新しい版の JSON>
#   --signatures（TASK-1519 のポインタ）: 項目の有無に加えて、method・フィールド・trait の項目・trait の実装と、シグネチャの変化を比べる。
#   付けないときの動きと出力は、下の D1〜D6 のとおり。
# 終了コード（diff(1) の意味にそろえる）:
#   0 差分なし / 1 差分あり（足された項目か消えた項目が 1 件以上。--signatures では changed も数える） / 2 誤用・前提の不足・JSON を読み切れない・想定外の例外
#   （2 を成功扱いにしない。読めない入力を「差分なし」と読ませない）
# 標準出力（終了コード 0 と 1 のとき）: 鍵で並べた決定的な行。
#   `removed: kind=<種別> path=<パス>` → `added: kind=<種別> path=<パス>` → 締めの
#   `summary: added=<n> removed=<n> unchanged=<n> format_version=<n>`。0 のときは続けて `ok: no public API differences`。
# 標準エラー: 終了コード 1 で `DIFFERENT: <n> difference(s)`、終了コード 2 で `error: <固定の文言>`。
#
# 突き合わせの鍵は (kind, path を "::" でつないだ文字列)。id は版をまたいで安定しないので比べない。
# 同じ path で kind が変わった項目は「消えた + 足された」として出す。
#
# 数える項目の規則（外れたら終了コード 2）:
#   D1 トップが object で index・paths・external_crates が object、root が在り、includes_private が false、format_version が整数
#   D2 index[root] が crate_id 0 で name が文字列のアイテム
#   D3 paths の全項目が object で、整数の crate_id・文字列の kind・文字列の並びの path を持つ
#   D4 2 本の format_version が等しい（食い違う JSON の形は比べない）
#   D5 2 本の root の crate 名が等しい（1 つの crate の版違いを比べる道具）
#   D6 公開項目が 1 件以上（0 件は取り出しの失敗と区別できない）
#   公開項目 = paths の crate_id が 0 の項目のうち、id が index に在り、visibility が public / default のもの。
#   外部 crate（crate_id が 0 以外）・index に無い id・非公開の項目は数えない。variant は paths に載るので数える。
#
# 比べないもの: シグネチャ・型の変化（added / removed だけ）、impl の下にだけ在るメソッド・フィールド・
#   関連定数（paths に載らない）、再公開（use）の別名、doc の文言、wasm32 など target 違いの API。
#
# --signatures のとき:
#   出力は removed → added → changed → summary。`changed: kind=<種別> path=<パス> parts=<変わった部分>`。
#   `summary: added=<n> removed=<n> changed=<n> unchanged=<n> format_version=<n> mode=signatures`。
#   S1 root の module から公開の項目を辿り、利用者が書ける公開のパスを鍵にする（再公開は、その名前で展開する。外部 crate の再公開は kind=use）
#      root の module 自身も、属性を持つ module として比べる
#   S2 型の中の id は、公開のパス（外部 crate は paths のパス）に置き換えて比べる。id の付け替えと、非公開の module の間の移動は差分にしない
#      公開のパスが複数あるときは、もう一方の版にもあるパスのうち最も短いもの（共通が無ければ、その版で最も短いもの）
#      公開のパスを持たない crate 内の trait・型は `<crate>::(unexported)::<名前>`（同じ名前が 2 つ以上あるときは paths のパスのまま）
#   S3 trait の実装は `path=<型>:<trait>` を鍵にする（auto trait を含む。全ての型に当たる blanket impl は型の側では数えない）
#      鍵の中の実装の型引数・lifetime の名前は、現れた順の印（`#0`・`'#1`）にする
#   S4 D1〜D5 は同じ。D6 は、辿った公開項目が 1 件以上（root の module は数えない）
#      自分を含む module への glob の再公開は、展開せずに kind=use の 1 件に数える
#      glob の再公開の名前のうち、同じ module の直接の項目か単独の再公開が同じ名前空間で持つものは数えない
#      同じ module の複数の glob が、同じ名前空間の同じ名前で別の参照先を持ち込むものは、曖昧で使えないので数えない
#      （同じ参照先が 2 つの glob から来るものは数える。JSON に出ない候補との衝突は分からない）
#   S5 辿る先の id が index に無い・形が読めないときは終了コード 2。式が `{ _ }` に省かれた値の無い const 引数も同じ
#      公開の型の別名が、公開のパスを持たない crate 内の型を指すときと、公開の項目の型・境界（実装の境界を含む）から
#      公開のパスを持たない crate 内の struct・enum・union・trait へ届くときも 2（JSON に比べる実装が出ない）
#      例外は、trait の親 trait（bounds に直接並ぶ trait）。止めずに中身を `(unexported)` の鍵で比べる（その型引数の中は 2 のまま）
#      公開の項目の型から届く、公開のパスを持たない型の別名は、JSON に出る中身を `(unexported)` の鍵で比べる
#      （両方の版で届くものだけ。片方だけのものは、届く元の項目の差として出る）
#      辿る id が index にも paths にも無いときも 2（trait の実装の関連型の先だけは、比べずに通す）
#      引数位置の impl Trait の型引数は名前を比べず、impl Trait と dyn の境界は順序を比べない
#   S6 enum の variant の宣言順と、repr(C) か整数の repr を持つ型の名前つきフィールドの宣言順を比べる
#   no_mangle の有無と export_name の値を比べる（trait の実装の method を含む。parts=symbol）。
#   trait の実装に書かれた method の引数の型・返しの型・型引数と境界・unsafe などを比べる（parts=sig,generics,header）。
#   JSON の実装には書かれた method だけが出るので、既定の実装を持つ method の上書きの付け外しも、同じ 3 つの変化として出る。
#   実装に書かれた method の target_feature（parts=target_feature）と、関連定数の型（parts=assoc_consts。値は比べない）も比べる。
#   比べないもの: 引数の名前（レシーバの self かどうかは比べる）・定数の値・doc の文言・must_use などの助言の属性・target 違いの API・link_section。
#   dyn Trait 向けの固有の実装と、crate の struct・enum を含まない dyn Trait 向けの外部 trait の実装は、JSON に出ず差分にも出ない。
#   const 引数の式は JSON にソースの字しか無いので、式の字が同じなら、指す定数の値が変わっても差分に出ない。
#   型引数と lifetime の名前の変更は、変化として出る。
#   JSON に出ない項目（#[doc(hidden)] など）と非公開のフィールドとの前後関係も比べない。
#
# path・kind は入力の値なので、[A-Za-z0-9_.:-]（--signatures の path は <>&,()[]*'+=!;#? も）以外を ? にして出す。引数のファイルパス・ホストの絶対パス・環境変数の値は出さない。
# 入力は読むだけで、ファイルを作らず、ネットワークを使わない。Python 3.8 以上の標準ライブラリだけ。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

require_cmd python3 || exit 2
# シェルは入力の値に触れない。値の扱いはすべて Python の中で行う。
exec python3 -I - "$@" <<'PY'
import argparse
import json
import re
import sys

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)

USAGE = "usage: public-api-diff.sh [--signatures] <baseline.json> <new.json>"


class Misuse(Exception):
    """誤用・前提の不足・読み切れない入力（終了コード 2）。"""


class Parser(argparse.ArgumentParser):
    def error(self, message):
        # argparse の既定は入力の語を含む文言を出すので、固定の文言に置き換える。
        print(USAGE, file=sys.stderr)
        sys.exit(2)


def clean(text):
    """出力に出す名前から制御文字や想定外の文字を落とす。別の path が潰れ合わないよう長めに切る。"""
    return re.sub(r"[^A-Za-z0-9_.:-]", "?", str(text))[:256]


def clean_path(text):
    """--signatures の path 用。型の書き方に要る印だけを足して残す。空白は残さない（1 行の欄の区切りのため）。"""
    return re.sub(r"[^A-Za-z0-9_.:<>&,()\[\]*'+=!;#?-]", "?", str(text))[:1024]


def is_int(v):
    return isinstance(v, int) and not isinstance(v, bool)


def need(cond, msg):
    if not cond:
        raise Misuse(msg)


def load(path):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, UnicodeDecodeError, ValueError):
        raise Misuse("cannot read input as JSON")


def surface(doc):
    """検証して (root の crate 名, format_version, {(kind, path)}) を返す。D1〜D3。"""
    need(isinstance(doc, dict), "top level is not an object")
    for k in ("index", "paths", "external_crates"):
        need(isinstance(doc.get(k), dict), "missing or malformed '%s'" % k)
    need("root" in doc, "missing 'root'")
    need(doc.get("includes_private") is False, "includes_private is not false")
    fv = doc.get("format_version")
    need(is_int(fv), "format_version is not an integer")
    root = doc["index"].get(str(doc["root"]))
    need(
        isinstance(root, dict) and root.get("crate_id") == 0 and not isinstance(root.get("crate_id"), bool)
        and isinstance(root.get("name"), str),
        "malformed root item",
    )
    items = set()
    for key, ent in doc["paths"].items():
        need(isinstance(ent, dict), "malformed paths entry")
        need(is_int(ent.get("crate_id")), "malformed paths entry")
        need(isinstance(ent.get("kind"), str), "malformed paths entry")
        p = ent.get("path")
        need(isinstance(p, list) and all(isinstance(s, str) for s in p), "malformed paths entry")
        if ent["crate_id"] != 0:
            continue
        it = doc["index"].get(key)
        if not isinstance(it, dict):
            continue
        if it.get("visibility") not in ("public", "default"):
            continue
        items.add((ent["kind"], "::".join(p)))
    return root["name"], fv, items


UNORDERED = ("bounds", "where_predicates", "constraints", "traits", "impl_trait")
SHAPES = ("plain", "tuple", "unit", "struct")


def dump(v):
    return json.dumps(v, sort_keys=True, separators=(",", ":"))


def namespaces(kind, body):
    """項目の名前が入る名前空間。先頭が、その項目を隠すかの判定に使うもの。body が無ければ外部の項目。"""
    braced = kind == "struct" and (body is None or (isinstance(body["kind"], dict) and "plain" in body["kind"]))
    if kind == "variant" or (kind == "struct" and not braced):
        return ("type", "value")
    if kind in ("function", "constant", "static"):
        return ("value",)
    if kind in ("macro", "proc_macro", "proc_attribute", "proc_derive"):
        return ("macro",)
    return ("type",)


def symbol(it):
    """外に出すシンボル名の属性の並び。no_mangle は項目名を、export_name は値を添える。"""
    attrs = it.get("attrs")
    need(isinstance(attrs, list), "malformed attrs")
    found = ["export_name=%s" % a["export_name"] for a in attrs if isinstance(a, dict) and "export_name" in a]
    if "no_mangle" in attrs:
        found.append("no_mangle=%s" % it.get("name"))
    return sorted(found)


def target_features(it):
    """target_feature の機能名。並びは呼び出し側に意味が無いのでそろえる。"""
    attrs = it.get("attrs")
    need(isinstance(attrs, list), "malformed attrs")
    return sorted(f for a in attrs if isinstance(a, dict) and "target_feature" in a for f in a["target_feature"]["enable"])


class Surface:
    """公開の項目を {(kind, 公開のパス): [部分の dict, ...]} に集める。S1〜S6。"""

    def __init__(self, doc):
        """公開のパスを集めるまで。名前を選んで項目を集めるのは collect。"""
        self.doc = doc
        self.names = {}
        self.hidden = {}
        self.items = {}
        self.order = {}
        self.queue = []
        # 公開の面から届く公開のパスの無いアイテム。from_hidden は {その path: そこから出た鍵}。
        self.reached = []
        self.from_hidden = {}
        self.current = None
        self.glob_uses = []
        self.open_modules = []
        self.visits = 0
        root = self.item(doc["root"])
        self.paths_of = {str(doc["root"]): {root["name"]}}
        self.public = {("module", root["name"])}
        self.record("module", root["name"], self.common(root))
        self.module(root, root["name"])

    def collect(self, other_public):
        """other_public はもう一方の版の {(kind, 公開のパス)}。型の名前は両方の版にあるパスを優先する。"""
        for iid, paths in self.paths_of.items():
            kind = self.split(self.item(iid))[0]
            shared = [p for p in paths if (kind, p) in other_public]
            self.names[iid] = min(shared or paths, key=lambda p: (p.count("::"), p))
        for iid, ent in self.doc["paths"].items():
            if iid not in self.names and ent.get("crate_id") == 0 and ent.get("kind") not in ("module", "variant"):
                name = ent["path"][-1]
                self.hidden[name] = self.hidden.get(name, 0) + 1
        self.declaration_order()
        for prefix, iid, source in self.glob_uses:
            self.record("use", prefix + "::*:" + self.full(iid, source), {})
        for iid, item, path in self.queue:
            self.emit(item, path)
        done = set()
        while self.reached:
            iid = self.reached.pop()
            if iid in done:
                continue
            done.add(iid)
            it = self.item(iid)
            self.current = self.full(int(iid), it["name"])
            self.from_hidden.setdefault(self.current, set())
            self.emit(it, self.current)
        return self.items

    def declaration_order(self):
        """宣言順が効く項目の {id: 順番}。enum の variant と、repr(C) などのフィールド（S6）。"""
        for it in self.doc["index"].values():
            if not isinstance(it, dict) or it.get("crate_id") != 0 or not isinstance(it.get("inner"), dict):
                continue
            attrs = it.get("attrs") or []
            reprs = [a["repr"] for a in attrs if isinstance(a, dict) and "repr" in a]
            fixed = any(r["kind"] == "c" or r["int"] is not None for r in reprs)
            ordered = []
            if "enum" in it["inner"]:
                variants = self.ids(it["inner"]["enum"], "variants")
                ordered.append(variants)
                for vid in variants if fixed else []:
                    kind = self.item(vid)["inner"]["variant"]["kind"]
                    if isinstance(kind, dict) and "struct" in kind:
                        ordered.append(self.ids(kind["struct"], "fields"))
            elif "struct" in it["inner"] and fixed:
                kind = it["inner"]["struct"]["kind"]
                if isinstance(kind, dict) and "plain" in kind:
                    ordered.append(self.ids(kind["plain"], "fields"))
            for ids in ordered:
                self.order.update((str(i), n) for n, i in enumerate(ids))

    # 読み取り

    def item(self, iid):
        it = self.doc["index"].get(str(iid))
        need(isinstance(it, dict) and isinstance(it.get("inner"), dict) and len(it["inner"]) == 1, "malformed index entry")
        return it

    @staticmethod
    def split(it):
        kind, body = next(iter(it["inner"].items()))
        return kind, body

    def ids(self, body, key):
        v = body.get(key) if isinstance(body, dict) else None
        need(isinstance(v, list), "malformed item list")
        return v

    # S1: 公開のパスを付ける

    def module(self, it, prefix, shadowed=frozenset()):
        """shadowed は、glob の展開で外側の module に隠される (名前空間, 名前)。"""
        kind, body = self.split(it)
        need(kind == "module", "root or module item is not a module")
        self.visits += 1
        need(self.visits < 100000, "too many modules")
        self.open_modules.append(it.get("id"))
        ids = self.ids(body, "items")
        own = shadowed | set(self.explicit_names(ids))
        ambiguous = {k for k, v in self.glob_names(ids, {str(it.get("id"))}).items() if len(v) > 1}
        for iid in ids:
            self.child(iid, prefix, shadowed, own | ambiguous)
        self.open_modules.pop()

    def explicit_names(self, ids):
        """module の直接の項目と単独の再公開が持つ {(名前空間, 名前): {参照先の id}}。同じ module の glob より優先される。"""
        found = {}
        for iid in ids:
            it = self.item(iid)
            kind, body = self.split(it)
            name = it.get("name")
            target = str(iid)
            if kind == "use":
                need(isinstance(body, dict), "malformed use item")
                if body.get("is_glob") is True:
                    continue
                name = body.get("name")
                target = str(body.get("id")) if body.get("id") is not None else "?%s" % body.get("source")
                if str(body.get("id")) in self.doc["index"]:
                    kind, body = self.split(self.item(body["id"]))
                else:
                    ent = self.doc["paths"].get(str(body.get("id")))
                    kind, body = ent.get("kind") if isinstance(ent, dict) else None, None
            if kind != "impl" and isinstance(name, str):
                for ns in namespaces(kind, body):
                    found.setdefault((ns, name), set()).add(target)
        return found

    def glob_names(self, ids, visiting):
        """公開の glob の再公開が持ち込む {(名前空間, 名前): {参照先の id}}。visiting は展開中の module の id。"""
        found = {}
        for iid in ids:
            it = self.item(iid)
            kind, body = self.split(it)
            if kind != "use" or it.get("visibility") not in ("public", "default"):
                continue
            need(isinstance(body, dict), "malformed use item")
            key = str(body.get("id"))
            if body.get("is_glob") is not True or key not in self.doc["index"]:
                continue  # 外部 crate の glob は中身の名前が分からない
            kind, inner = self.split(self.item(key))
            if kind == "enum":
                names = self.explicit_names(self.ids(inner, "variants"))
            elif kind == "module" and key not in visiting:
                self.visits += 1
                need(self.visits < 100000, "too many modules")
                sub = self.ids(inner, "items")
                names = self.glob_names(sub, visiting | {key})
                names.update(self.explicit_names(sub))
            else:
                continue
            for name, targets in names.items():
                found.setdefault(name, set()).update(targets)
        return found

    def child(self, iid, prefix, shadowed, globbed=None):
        """shadowed はこの項目の名前を、globbed はこの項目が glob のときの展開先の名前を隠すもの。"""
        it = self.item(iid)
        kind, body = self.split(it)
        if it.get("visibility") not in ("public", "default"):
            return
        if kind == "use":
            self.reexport(it, body, prefix, shadowed, shadowed if globbed is None else globbed)
            return
        name = it.get("name")
        if kind == "impl":
            return
        need(isinstance(name, str), "item without a name")
        if (namespaces(kind, body)[0], name) not in shadowed:
            self.place(iid, it, prefix + "::" + name)

    def place(self, iid, it, path):
        kind = self.split(it)[0]
        self.paths_of.setdefault(str(iid), set()).add(path)
        self.public.add((kind, path))
        if kind == "module":
            self.record("module", path, self.common(it))
            if it.get("id") not in self.open_modules:
                self.module(it, path)
        else:
            self.queue.append((iid, it, path))

    def reexport(self, it, body, prefix, shadowed, globbed):
        need(isinstance(body, dict), "malformed use item")
        need(isinstance(body.get("source"), str) and isinstance(body.get("name"), str), "malformed use item")
        target = self.doc["index"].get(str(body.get("id"))) if body.get("id") is not None else None
        glob = body.get("is_glob") is True
        if target is None:
            # 外部 crate の再公開。中身は比べず、指す先だけを見る。
            name = "*:" + self.full(body.get("id"), body["source"]) if glob else body["name"]
            ent = self.doc["paths"].get(str(body.get("id")))
            ns = namespaces(ent.get("kind") if isinstance(ent, dict) else None, None)[0]
            if not glob and (ns, name) in shadowed:
                return
            self.record("use", prefix + "::" + name, {"target": self.full(body.get("id"), body["source"])})
            return
        kind, inner = self.split(target)
        if not glob:
            if (namespaces(kind, inner)[0], body["name"]) not in shadowed:
                self.place(body["id"], target, prefix + "::" + body["name"])
        elif kind == "module" and target.get("id") in self.open_modules:
            # 辿っている途中の module の glob は、展開が終わらないので、再公開そのものを 1 件に数える。
            self.glob_uses.append((prefix, body["id"], body["source"]))
        elif kind == "module":
            self.module(target, prefix, globbed)
        elif kind == "enum":
            for vid in self.ids(inner, "variants"):
                self.child(vid, prefix, globbed)
        else:
            raise Misuse("glob re-export of an unexpected item")

    # S2: 型の書き方をそろえる

    def full(self, iid, written):
        if iid is not None:
            if str(iid) in self.names:
                return self.names[str(iid)]
            ent = self.doc["paths"].get(str(iid))
            if isinstance(ent, dict) and isinstance(ent.get("path"), list):
                p = ent["path"]
                if ent.get("crate_id") == 0 and p and self.hidden.get(p[-1]) == 1:
                    # 公開のパスが無い型は、非公開の module のパスを名前に含めない。
                    return p[0] + "::(unexported)::" + p[-1]
                return "::".join(p)
        need(isinstance(written, str), "malformed path")
        return "?" + written

    def norm(self, v):
        if isinstance(v, list):
            return [self.norm(x) for x in v]
        if not isinstance(v, dict):
            return v
        # 式が省かれて値も無い const 引数は、違う式が同じ字になるので比べられない。
        need(not (v.get("expr") == "{ _ }" and v.get("value") is None), "unreadable const expression")
        kind = v.get("kind")
        if "name" in v and isinstance(kind, dict) and isinstance(kind.get("type"), dict) and kind["type"].get("is_synthetic") is True:
            # 引数位置の impl Trait の型引数の名前は、ソースの文字列。中身は bounds で比べる。
            v = dict(v, name="impl")
        if "id" in v and "path" in v:
            out = {k: self.norm(x) for k, x in v.items() if k not in ("id", "path")}
            out["path"] = self.full(v["id"], v["path"])
            if out.get("args") == {"angle_bracketed": {"args": [], "constraints": []}}:
                out["args"] = None
            return out
        if "inputs" in v and "is_c_variadic" in v:
            need(all(isinstance(p, list) and len(p) == 2 for p in v["inputs"]), "malformed signature")
            out = {k: self.norm(x) for k, x in v.items() if k != "inputs"}
            # 引数の名前は比べないが、レシーバ（名前が self）は method 呼び出しの可否が変わるので印を残す。
            out["inputs"] = [{"self": self.norm(p[1])} if p[0] == "self" else self.norm(p[1]) for p in v["inputs"]]
            return out
        out = {}
        for k, x in v.items():
            n = self.norm(x)
            if k in UNORDERED and isinstance(n, list):
                n = sorted(n, key=dump)
            out[k] = n
        return out

    def positional(self, v, names, seen):
        """実装の鍵用。実装の型引数・lifetime の名前を、現れた順の印に置き換える（Self や 'static は残る）。"""
        if isinstance(v, list):
            return [self.positional(x, names, seen) for x in v]
        if not isinstance(v, dict):
            return v
        out = {}
        for k in sorted(v):
            x = v[k]
            if k in ("generic", "lifetime", "expr", "len") and isinstance(x, str) and x in names:
                mark = "'#" if x.startswith("'") else "#"
                out[k] = seen.setdefault(x, mark + str(len(seen)))
            else:
                out[k] = self.positional(x, names, seen)
        return out

    def show(self, t):
        """鍵に入れる型の短い書き方。読み切れない形は、そろえた JSON をそのまま使う。"""
        if isinstance(t, dict) and len(t) == 1:
            k, b = next(iter(t.items()))
            if k in ("primitive", "generic") and isinstance(b, str):
                return b
            if k == "resolved_path":
                return self.show_path(b)
            if k == "tuple":
                return "(" + ",".join(self.show(x) for x in b) + ")"
            if k == "slice":
                return "[" + self.show(b) + "]"
            if k == "array":
                return "[" + self.show(b["type"]) + ";" + str(b["len"]) + "]"
            if k == "borrowed_ref":
                return "&" + (b["lifetime"] + "+" if b.get("lifetime") else "") + ("mut+" if b["is_mutable"] else "") + self.show(b["type"])
            if k == "raw_pointer":
                return ("*mut+" if b["is_mutable"] else "*const+") + self.show(b["type"])
            if k == "dyn_trait" and not any(t["generic_params"] for t in b["traits"]):
                names = [self.show_path(t["trait"]) for t in b["traits"]]
                return "+".join(["dyn"] + names + ([b["lifetime"]] if b["lifetime"] else []))
        return dump(t)

    def show_path(self, b):
        args = b.get("args")
        if args is None:
            return b["path"]
        ab = args.get("angle_bracketed")
        if not ab or ab["constraints"]:
            return b["path"] + "<" + dump(args) + ">"
        parts = []
        for a in ab["args"]:
            if isinstance(a, dict) and "type" in a:
                parts.append(self.show(a["type"]))
            elif isinstance(a, dict) and "lifetime" in a:
                parts.append(a["lifetime"])
            elif isinstance(a, dict) and "const" in a and (a["const"]["is_literal"] or a["const"]["expr"].startswith("#")):
                # 式の字だけで区別できるリテラルと、const 引数の印。
                parts.append(a["const"]["expr"])
            else:
                parts.append(dump(a))
        return b["path"] + "<" + ",".join(parts) + ">"

    # 項目を集める

    def reach(self, v, unknown_ok=False):
        """型 v が指す、公開のパスを持たない crate 内の型の別名を、比べる対象に積む。他の種類は止める（S5）。

        unknown_ok は、index にも paths にも無い id を通す（trait の実装の関連型だけ）。
        """
        if isinstance(v, list):
            for x in v:
                self.reach(x, unknown_ok)
            return
        if not isinstance(v, dict):
            return
        if "path" in v and v.get("id") is not None:
            key = str(v["id"])
            it = self.doc["index"].get(key)
            if key not in self.paths_of:
                # 公開のパスを持たない型・trait は、rustdoc の JSON に実装が出ず、消失を比べられない。
                local = isinstance(it, dict) and it.get("crate_id") == 0
                ent = it if local else self.doc["paths"].get(key)
                need(isinstance(ent, dict) or unknown_ok, "public item reaches an unknown item")
                if isinstance(ent, dict) and ent.get("crate_id") == 0:
                    kinds = set(it["inner"]) if local else {ent.get("kind")}
                    need(not kinds & {"struct", "enum", "union"}, "public item reaches a type without a public path")
                    # 中身と指す先を読める型の別名だけを通す。
                    need(local and kinds == {"type_alias"}, "public item reaches a trait or item without a public path")
                    self.reached.append(key)
        for x in v.values():
            self.reach(x, unknown_ok)

    def reach_trait(self, body):
        """reach の trait 用。公開のパスを持たない親 trait は、止めずに比べる対象に積む（S5）。

        親 trait の実装を失った型は子の trait の実装も持てず、子の実装の消失は JSON に出る。
        """
        bounds = []
        for b in body["bounds"]:
            bound = b.get("trait_bound") if isinstance(b, dict) else None
            if bound is not None:
                key = str(bound["trait"].get("id"))
                it = self.doc["index"].get(key)
                if key not in self.paths_of and isinstance(it, dict) and it.get("crate_id") == 0 and "trait" in it["inner"]:
                    self.reached.append(key)
                    # trait 自身の id と path を外し、型引数などは今のとおり辿る。
                    b = dict(bound, trait=bound["trait"].get("args"))
            bounds.append(b)
        self.reach(dict(body, bounds=bounds))

    def record(self, kind, path, parts):
        if self.current is not None and (path == self.current or path.startswith(self.current + "::")):
            self.from_hidden[self.current].add((kind, path))
        self.items.setdefault((kind, path), [])
        if parts not in self.items[(kind, path)]:
            self.items[(kind, path)].append(parts)

    def common(self, it):
        attrs = it.get("attrs")
        need(isinstance(attrs, list), "malformed attrs")
        return {
            "non_exhaustive": "non_exhaustive" in attrs,
            "repr": [self.norm(a) for a in attrs if isinstance(a, dict) and "repr" in a],
            "deprecated": it.get("deprecation") is not None,
            "target_feature": target_features(it),
            "symbol": symbol(it),
        }

    def check_alias(self, body):
        """型の別名の指す先を辿り、method を読めない crate 内の型なら止める（S5）。外部の型と型以外の形は通す。"""
        seen = set()
        while True:
            need(isinstance(body, dict), "malformed type alias")
            t = body.get("type")
            path = t.get("resolved_path") if isinstance(t, dict) else None
            if not isinstance(path, dict) or path.get("id") is None:
                return
            key = str(path["id"])
            target = self.doc["index"].get(key)
            if isinstance(target, dict) and "type_alias" in target.get("inner", {}) and key not in seen:
                seen.add(key)
                body = target["inner"]["type_alias"]
                continue
            ent = self.doc["paths"].get(key)
            external = isinstance(ent, dict) and ent.get("crate_id") != 0
            # 公開のパスを持たない型は、rustdoc の JSON の impls が空になり、method の消失を比べられない。
            need(key in self.paths_of or external, "type alias to a type without a public path")
            return

    def emit(self, it, path, extra=None, in_trait=False):
        kind, body = self.split(it)
        parts = self.common(it)
        parts.update(extra or {})
        if str(it.get("id")) in self.order:
            parts["order"] = self.order[str(it.get("id"))]
        if kind == "type_alias":
            self.check_alias(body)
        if kind == "trait":
            self.reach_trait(body)
        else:
            self.reach(body)
        if kind == "function":
            for k in ("sig", "generics", "header"):
                parts[k] = self.norm(body[k])
            if in_trait:
                parts["provided"] = body["has_body"]
        elif kind in ("struct", "union", "enum"):
            parts["generics"] = self.norm(body["generics"])
            if kind == "enum":
                parts["private_variants"] = body["has_stripped_variants"]
                for vid in self.ids(body, "variants"):
                    v = self.item(vid)
                    self.emit(v, path + "::" + v["name"])
            elif kind == "union":
                parts["private_fields"] = body["has_stripped_fields"]
                self.fields(body["fields"], path)
            else:
                self.shape(body["kind"], path, parts)
            self.impls(self.ids(body, "impls"), path)
        elif kind == "variant":
            parts["discriminant"] = self.norm(body["discriminant"])
            self.shape(body["kind"], path, parts)
        elif kind == "struct_field":
            parts["type"] = self.norm(body)
        elif kind == "trait":
            for k in ("is_auto", "is_unsafe", "is_dyn_compatible", "generics"):
                parts[k] = self.norm(body[k])
            parts["bounds"] = sorted(self.norm(body["bounds"]), key=dump)
            for cid in self.ids(body, "items"):
                c = self.item(cid)
                self.emit(c, path + "::" + c["name"], in_trait=True)
            self.impls(self.ids(body, "implementations"), None)
        elif kind == "assoc_const":
            parts["type"] = self.norm(body["type"])
            if in_trait:
                parts["provided"] = body["value"] is not None
        elif kind == "assoc_type":
            for k in ("generics", "type"):
                parts[k] = self.norm(body[k])
            parts["bounds"] = sorted(self.norm(body["bounds"]), key=dump)
        elif kind == "constant":
            parts["type"] = self.norm(body["type"])
        else:
            # type_alias・static・macro ほか。形をそのまま比べる（static の値は除く）。
            parts["body"] = self.norm({k: v for k, v in body.items() if k != "expr"} if isinstance(body, dict) else body)
        self.record(kind, path, parts)

    def shape(self, kind, path, parts):
        name, body = (kind, None) if isinstance(kind, str) else next(iter(kind.items()))
        need(name in SHAPES, "unexpected item shape")
        parts["shape"] = name
        if name == "tuple":
            parts["private_fields"] = [i for i, f in enumerate(body) if f is None]
            self.fields([f for f in body if f is not None], path)
        elif body is not None:
            parts["private_fields"] = body["has_stripped_fields"]
            self.fields(body["fields"], path)

    def fields(self, ids, path):
        for fid in ids:
            f = self.item(fid)
            if f.get("visibility") in ("public", "default"):
                self.emit(f, path + "::" + f["name"])

    def impls(self, ids, path):
        for iid in ids:
            it = self.doc["index"].get(str(iid))
            if it is None and path is None:
                continue  # 外部 crate にある実装
            it = self.item(iid)
            kind, body = self.split(it)
            need(kind == "impl", "malformed impl list")
            blanket = body["blanket_impl"] is not None
            if path is not None and blanket:
                continue
            # 実装の境界と実装先の型引数に、実装を読めないものがあれば止める（S5）。
            self.reach(body["generics"])
            if path is not None:
                self.reach(body["for"])
            target = self.norm(body["for"])
            head = {"for": target, "impl_generics": self.norm(body["generics"])}
            if body["trait"] is None:
                for cid in self.ids(body, "items"):
                    c = self.item(cid)
                    if c.get("visibility") == "public":
                        self.emit(c, path + "::" + c["name"], extra=head)
                continue
            names = {p["name"] for p in body["generics"]["params"]}
            seen = {}
            key_for = self.show(self.positional(target, names, seen))
            key_trait = self.show_path(self.positional(self.norm(body["trait"]), names, seen))
            if path is not None:
                self.reach(body["trait"].get("args"))
            trait = ("!" if body["is_negative"] else "") + key_trait
            types, consts, symbols, features = {}, {}, {}, {}
            # 書かれた method のシグネチャ。trait の宣言より狭い型や緩い境界で実装できるので、trait 側の比較では足りない。
            methods = {"sig": {}, "generics": {}, "header": {}}
            for cid in self.ids(body, "items"):
                c = self.item(cid)
                # bitflags などの生成する型は、関連型の先が JSON のどこにも無い。
                self.reach(c["inner"], unknown_ok="assoc_type" in c["inner"])
                if "function" in c["inner"]:
                    for k, found in methods.items():
                        found[c["name"]] = self.norm(c["inner"]["function"][k])
                if symbol(c):
                    symbols[c["name"]] = symbol(c)
                if target_features(c):
                    features[c["name"]] = target_features(c)
                if "assoc_const" in c["inner"]:
                    # 型だけを比べる（値は比べない）。
                    consts[c["name"]] = self.norm(c["inner"]["assoc_const"]["type"])
                if "assoc_type" in c["inner"]:
                    types[c["name"]] = self.norm(c["inner"]["assoc_type"]["type"])
            head.update({"assoc_types": types, "assoc_consts": consts, "symbol": symbols, "target_feature": features})
            head.update({"is_unsafe": body["is_unsafe"]}, **methods)
            self.record("impl", key_for + ":" + trait, head)


def signatures(doc_a, doc_b):
    try:
        sa, sb = Surface(doc_a), Surface(doc_b)
        found = sa.collect(sb.public), sb.collect(sa.public)
        for side, other, items in ((sa, sb, found[0]), (sb, sa, found[1])):
            for path in set(side.from_hidden) - set(other.from_hidden):
                for key in side.from_hidden[path]:
                    del items[key]
    except (KeyError, TypeError, AttributeError, IndexError):
        raise Misuse("malformed item")
    for items in found:
        for v in items.values():
            v.sort(key=dump)
    return found


def compare_signatures(doc_a, doc_b, fv):
    a, b = signatures(doc_a, doc_b)
    # root の module はいつも載るので、0 件の判定には数えない。
    root = ("module", doc_a["index"][str(doc_a["root"])]["name"])
    need(set(a) - {root} and set(b) - {root}, "no public items found")
    removed = sorted(set(a) - set(b))
    added = sorted(set(b) - set(a))
    changed = []
    for key in sorted(set(a) & set(b)):
        x, y = a[key], b[key]
        if x == y:
            continue
        if len(x) == 1 and len(y) == 1:
            parts = sorted(k for k in set(x[0]) | set(y[0]) if x[0].get(k) != y[0].get(k))
        else:
            parts = ["multiple"]
        changed.append((key, parts))
    for word, keys in (("removed", removed), ("added", added)):
        for kind, path in keys:
            print("%s: kind=%s path=%s" % (word, clean(kind), clean_path(path)))
    for (kind, path), parts in changed:
        print("changed: kind=%s path=%s parts=%s" % (clean(kind), clean_path(path), ",".join(clean(p) for p in parts)))
    same = len(set(a) & set(b)) - len(changed)
    print("summary: added=%d removed=%d changed=%d unchanged=%d format_version=%d mode=signatures"
          % (len(added), len(removed), len(changed), same, fv))
    return len(removed) + len(added) + len(changed)


def main():
    ap = Parser(prog="public-api-diff.sh", add_help=True, allow_abbrev=False)
    ap.add_argument("--signatures", action="store_true")
    ap.add_argument("paths", nargs="*")
    try:
        args = ap.parse_args(sys.argv[1:])
    except SystemExit as e:
        sys.exit(0 if e.code in (0, None) else 2)
    if len(args.paths) != 2:
        ap.error("")
    # 1 本ずつ読んで検証する（1 本目の誤りは、2 本目を読む前に出す）。
    doc_a = load(args.paths[0])
    name_a, fv_a, a = surface(doc_a)
    doc_b = load(args.paths[1])
    name_b, fv_b, b = surface(doc_b)
    need(fv_a == fv_b, "format_version differs between inputs")
    need(name_a == name_b, "root crate name differs between inputs")
    if args.signatures:
        found = compare_signatures(doc_a, doc_b, fv_a)
        if found:
            print("DIFFERENT: %d difference(s)" % found, file=sys.stderr)
            return 1
        print("ok: no public API differences")
        return 0
    need(a and b, "no public items found")
    removed = sorted(a - b)
    added = sorted(b - a)
    for kind, path in removed:
        print("removed: kind=%s path=%s" % (clean(kind), clean(path)))
    for kind, path in added:
        print("added: kind=%s path=%s" % (clean(kind), clean(path)))
    print("summary: added=%d removed=%d unchanged=%d format_version=%d" % (len(added), len(removed), len(a & b), fv_a))
    if removed or added:
        print("DIFFERENT: %d difference(s)" % (len(removed) + len(added)), file=sys.stderr)
        return 1
    print("ok: no public API differences")
    return 0


try:
    code = main()
except Misuse as e:
    print("error: %s" % e, file=sys.stderr)
    code = 2
except SystemExit:
    raise
except BaseException as e:
    # 想定外の例外（深すぎる入れ子の RecursionError など）を違反の 1 と読ませない。
    print("error: unexpected %s" % type(e).__name__, file=sys.stderr)
    code = 2
sys.exit(code)
PY
