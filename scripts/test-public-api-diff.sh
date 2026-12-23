#!/usr/bin/env bash
# public-api-diff.sh の回帰テスト（spec TASK-17 のポインタ。親 Issue #65 の 1/5）。
# 一時ディレクトリの合成 rustdoc JSON（ダミーの名前）を 2 本渡し、終了コード・標準出力・標準エラーの文言を
# 確かめる。cargo もネットワークも `docs/spec` の取得も使わず、リポジトリのファイルを変更しない。
# 呼び出し元: `make test-public-api-diff`（直接実行も可。CI の `test-hooks` ジョブも呼ぶ）。
# 前提: python3（無ければ失敗にし、skip しない）。
#
# 判定は「終了コード + 標準出力 + 標準エラーの部分一致」で行う。終了コードだけでは別の理由で落ちても
# 気付けず、検査が素通りする退行（fail-open）を見逃すため。
# 期待値を緩めない。現行の道具と食い違ったらテストでなく道具側の挙動として直す。
# 途中で止めず、最後に件数を出す。bash 3.2 互換（mapfile・連想配列・空配列の "${arr[@]}" を使わない）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"
reject_args "$(basename "$0")" "$@"

require_cmd python3

TOOL="${DIR}/public-api-diff.sh"
work="$(mktemp -d "${TMPDIR:-/tmp}/test-public-api-diff.XXXXXX")"
trap 'rm -rf "${work:?}"' EXIT
OUT_F="${work}/stdout.txt"
ERR_F="${work}/stderr.txt"
passed=0
failed=0
rc=0

# 合成 JSON をまとめて作る。ファイル名は ${work}/<ケース名>.json。
python3 -I - "${work}" <<'PY'
import json
import os
import sys

out = sys.argv[1]
ESC = chr(27)

# 基本の公開 API（ダミー）: (kind, path, visibility)。
BASE = [
    ("module", ["dummy"], "public"),
    ("function", ["dummy", "f"], "public"),
    ("struct", ["dummy", "S"], "public"),
    ("enum", ["dummy", "E"], "public"),
    ("variant", ["dummy", "E", "A"], "default"),
]


def doc(items, base_id=0, order=1, extra=None, fv=61, root_name="dummy", mutate=None):
    """items から rustdoc 風の JSON を作る。id は base_id から order 方向に振る（版違いで変わる再現）。"""
    ids = list(range(base_id, base_id + len(items)))
    if order < 0:
        ids.reverse()
    index = {}
    paths = {}
    for iid, (kind, path, vis) in zip(ids, items):
        index[str(iid)] = {"id": iid, "crate_id": 0, "name": path[-1], "visibility": vis, "inner": {kind: {}}}
        paths[str(iid)] = {"crate_id": 0, "kind": kind, "path": path}
    root_id = ids[0]
    index[str(root_id)]["name"] = root_name
    d = {
        "root": root_id,
        "format_version": fv,
        "includes_private": False,
        "external_crates": {"1": {"name": "other_lib"}},
        "paths": paths,
        "index": index,
    }
    if extra:
        extra(d)
    if mutate:
        mutate(d)
    return d


def ext(d):
    """外部 crate のアイテムを index・paths の両方へ足す。"""
    d["index"]["900"] = {"id": 900, "crate_id": 1, "name": "X", "visibility": "public", "inner": {"struct": {}}}
    d["paths"]["900"] = {"crate_id": 1, "kind": "struct", "path": ["other_lib", "X"]}


cases = {}
cases["base"] = doc(BASE)
cases["renumbered"] = doc(BASE, base_id=500, order=-1)
cases["plus_g"] = doc(BASE + [("function", ["dummy", "g"], "public")], base_id=40)
cases["minus_f"] = doc([i for i in BASE if i[1] != ["dummy", "f"]])
cases["plus_g_minus_f"] = doc([i for i in BASE if i[1] != ["dummy", "f"]] + [("function", ["dummy", "g"], "public")])
cases["kind_changed"] = doc([("constant", ["dummy", "f"], "public") if i[1] == ["dummy", "f"] else i for i in BASE])
cases["private_added"] = doc(BASE + [("function", ["dummy", "hidden"], "crate")])
cases["restricted_added"] = doc(
    BASE + [("function", ["dummy", "scoped"], {"restricted": {"parent": 0, "path": "::dummy"}})]
)
cases["external_added"] = doc(BASE, extra=ext)
cases["path_unindexed_added"] = doc(
    BASE, extra=lambda d: d["paths"].update({"901": {"crate_id": 0, "kind": "function", "path": ["dummy", "ghost"]}})
)
cases["fv_62"] = doc(BASE, fv=62)
cases["other_root"] = doc(BASE, root_name="another")
cases["includes_private"] = doc(BASE, mutate=lambda d: d.update({"includes_private": True}))
cases["fv_str"] = doc(BASE, mutate=lambda d: d.update({"format_version": "61"}))
cases["not_object"] = ["x"]
cases["missing_index"] = doc(BASE, mutate=lambda d: d.pop("index"))
cases["missing_root"] = doc(BASE, mutate=lambda d: d.pop("root"))
cases["bad_paths_entry"] = doc(BASE, mutate=lambda d: d["paths"].update({"902": "oops"}))
cases["bad_paths_path"] = doc(BASE, mutate=lambda d: d["paths"].update({"902": {"crate_id": 0, "kind": "function", "path": [1]}}))
cases["bad_paths_crate_id"] = doc(BASE, mutate=lambda d: d["paths"].update({"902": {"crate_id": True, "kind": "function", "path": ["a"]}}))
cases["root_no_name"] = doc(BASE, mutate=lambda d: d["index"][str(d["root"])].pop("name"))
cases["root_foreign"] = doc(BASE, mutate=lambda d: d["index"][str(d["root"])].update({"crate_id": 1}))
cases["no_public_items"] = doc([("module", ["dummy"], "crate")])
cases["escape_path"] = doc(BASE + [("function", ["dummy", "bad" + ESC + "[31mname"], "public")])
cases["deep"] = None  # 下で文字列として書く


# --signatures 用の合成 JSON。項目は名前で組み立て、id は最後に振る。
def fn(inputs=(), output=None, unsafe=False, bounds=(), body=True, vis="public"):
    return vis, {"function": {
        "sig": {"inputs": [list(i) for i in inputs], "output": output, "is_c_variadic": False},
        "generics": {"params": [], "where_predicates": [{"lifetime_predicate": {"lifetime": b, "outlives": []}} for b in bounds]},
        "header": {"is_const": False, "is_unsafe": unsafe, "is_async": False, "abi": "Rust"},
        "has_body": body,
    }}


def ref(name, args=None):
    return {"resolved_path": {"path": name, "id": "@" + name, "args": args}}


NO_GENERICS = {"params": [], "where_predicates": []}
U32 = {"primitive": "u32"}
SELF = ["self", {"generic": "Self"}]


def impl(owner, items=(), trait=None, assoc=None, blanket=None, negative=False):
    return "default", {"impl": {
        "is_unsafe": False, "generics": NO_GENERICS, "provided_trait_methods": [],
        "trait": None if trait is None else {"path": trait, "id": "@" + trait, "args": assoc},
        "for": ref(owner), "items": ["@" + i for i in items], "is_negative": negative, "is_synthetic": False,
        "blanket_impl": blanket,
    }}


def struct(fields, impls, stripped=False):
    return "public", {"struct": {
        "kind": {"plain": {"fields": ["@" + f for f in fields], "has_stripped_fields": stripped}},
        "generics": NO_GENERICS, "impls": ["@" + i for i in impls],
    }}


def module(items):
    return "public", {"module": {"is_crate": False, "items": ["@" + i for i in items], "is_stripped": False}}


def use(name, target, glob=False):
    return "public", {"use": {"source": target, "name": name, "id": "@" + target, "is_glob": glob}}


def sig_base():
    """名前つきの部品の表。値は (visibility, inner)。鍵の「.」の後ろが項目の名前。"""
    return {
        "dummy": module(["f", "S", "E", "T", "K", "inner", "use1"]),
        "f": fn([["a", U32], ["b", ref("S")]], ref("Vec", {"angle_bracketed": {"args": [{"type": U32}], "constraints": []}}), bounds=["'a", "'b"]),
        "S": struct(["S.x"], ["impl1", "impl2", "impl3", "impl4"]),
        "S.x": ("public", {"struct_field": U32}),
        "impl1": impl("S", ["S.get", "S.hidden"]),
        "S.get": fn([SELF], U32),
        "S.hidden": fn([SELF], U32, vis="crate"),
        "impl2": impl("S", ["S.fmt"], trait="Debug"),
        "S.fmt": fn([SELF], None, vis="default"),
        "impl3": impl("S", trait="Send"),
        "impl4": impl("S", trait="Into", blanket={"generic": "T"}),
        "E": ("public", {"enum": {"generics": NO_GENERICS, "has_stripped_variants": False, "variants": ["@E.A", "@E.B"], "impls": []}}),
        "E.A": ("default", {"variant": {"kind": "plain", "discriminant": None}}),
        "E.B": ("default", {"variant": {"kind": {"tuple": ["@E.B.0", None]}, "discriminant": None}}),
        "E.B.0": ("default", {"struct_field": U32}),
        "T": ("public", {"trait": {
            "is_auto": False, "is_unsafe": False, "is_dyn_compatible": True, "items": ["@T.need", "@T.given"],
            "generics": NO_GENERICS, "bounds": [], "implementations": [],
        }}),
        "T.need": fn([SELF], None, body=False, vis="default"),
        "T.given": fn([SELF], None, vis="default"),
        "K": ("public", {"constant": {"type": U32, "const": {"expr": "1", "value": "1u32", "is_literal": True}}}),
        "inner": module(["g"]),
        "g": fn([["m", ref("Moved")]]),
        "use1": use("Moved", "Moved"),
        "Moved": struct([], []),
    }


EXTERNAL = {"Vec": ["alloc", "vec", "Vec"], "Debug": ["core", "fmt", "Debug"], "Send": ["core", "marker", "Send"],
            "Into": ["core", "convert", "Into"], "Sync": ["core", "marker", "Sync"]}


def sig_doc(edit=None, base_id=0, private_module="hidden", attrs=None, deprecated=()):
    items = sig_base()
    if edit:
        edit(items)
    names = list(items) + list(EXTERNAL)
    ids = {n: base_id + i for i, n in enumerate(names if base_id == 0 else reversed(names))}

    def number(v):
        if isinstance(v, dict):
            return {k: number(x) for k, x in v.items()}
        if isinstance(v, (list, tuple)):
            return [number(x) for x in v]
        if isinstance(v, str) and v.startswith("@"):
            return ids.get(v[1:], 999999)
        return v

    kinds = ("function", "struct", "enum", "trait", "constant", "module", "variant", "type_alias")
    index, paths = {}, {}
    for n, (vis, inner) in items.items():
        kind = next(iter(inner))
        name = None if kind in ("impl", "use") else n.split(".")[-1]
        index[str(ids[n])] = {"id": ids[n], "crate_id": 0, "name": name, "visibility": vis, "attrs": (attrs or {}).get(n, []),
                              "deprecation": {"since": None, "note": None} if n in deprecated else None, "inner": number(inner)}
        if kind in kinds and vis != "crate":
            where = [private_module] if n in ("Moved", "U") else []
            paths[str(ids[n])] = {"crate_id": 0, "kind": kind, "path": ["dummy"] + where + ([] if n == "dummy" else n.split("."))}
    for n, p in EXTERNAL.items():
        paths[str(ids[n])] = {"crate_id": 1, "kind": "struct", "path": p}
    return {"root": ids["dummy"], "format_version": 61, "includes_private": False, "external_crates": {}, "paths": paths, "index": index}


def put(name, value):
    return lambda d: d.update({name: value})


def drop(owner, key, name):
    """owner の並び key から name を外す。"""
    def run(d):
        body = next(iter(d[owner][1].values()))
        body = body["kind"]["plain"] if key == "fields" else body
        body[key].remove("@" + name)
        del d[name]
    return run


def also(owner, key, name, value):
    def run(d):
        next(iter(d[owner][1].values()))[key].append("@" + name)
        d[name] = value
    return run


VEC_U32 = {"angle_bracketed": {"args": [{"type": U32}], "constraints": []}}
B = ref("S")
sigs = {
    "base": sig_doc(),
    "renumbered": sig_doc(base_id=700),
    "private_move": sig_doc(private_module="elsewhere"),
    "param_renamed": sig_doc(put("f", fn([["z", U32], ["b", B]], ref("Vec", VEC_U32), bounds=["'a", "'b"]))),
    "bounds_reordered": sig_doc(put("f", fn([["a", U32], ["b", B]], ref("Vec", VEC_U32), bounds=["'b", "'a"]))),
    "const_value": sig_doc(put("K", ("public", {"constant": {"type": U32, "const": {"expr": "2", "value": "2u32", "is_literal": True}}}))),
    "hidden_changed": sig_doc(put("S.hidden", fn([SELF], None, vis="crate"))),
    "blanket_dropped": sig_doc(drop("S", "impls", "impl4")),
    "param_type": sig_doc(put("f", fn([["a", {"primitive": "u64"}], ["b", B]], ref("Vec", VEC_U32), bounds=["'a", "'b"]))),
    "return_arg": sig_doc(put("f", fn([["a", U32], ["b", B]], ref("Vec", {"angle_bracketed": {"args": [{"type": {"primitive": "u8"}}], "constraints": []}}), bounds=["'a", "'b"]))),
    "now_unsafe": sig_doc(put("f", fn([["a", U32], ["b", B]], ref("Vec", VEC_U32), unsafe=True, bounds=["'a", "'b"]))),
    "method_gone": sig_doc(drop("impl1", "items", "S.get")),
    "method_type": sig_doc(put("S.get", fn([SELF], {"primitive": "u64"}))),
    "field_gone": sig_doc(drop("S", "fields", "S.x")),
    "field_private": sig_doc(lambda d: (drop("S", "fields", "S.x")(d), put("S", struct([], ["impl1", "impl2", "impl3", "impl4"], stripped=True))(d))),
    "field_type": sig_doc(put("S.x", ("public", {"struct_field": {"primitive": "u64"}}))),
    "non_exhaustive": sig_doc(attrs={"E": ["non_exhaustive"]}),
    "variant_added": sig_doc(also("E", "variants", "E.C", ("default", {"variant": {"kind": "plain", "discriminant": None}}))),
    "variant_shape": sig_doc(put("E.A", ("default", {"variant": {"kind": {"tuple": []}, "discriminant": None}}))),
    "trait_required": sig_doc(also("T", "items", "T.more", fn([SELF], None, body=False, vis="default"))),
    "trait_default_gone": sig_doc(put("T.given", fn([SELF], None, body=False, vis="default"))),
    "impl_gone": sig_doc(drop("S", "impls", "impl2")),
    "auto_gone": sig_doc(drop("S", "impls", "impl3")),
    "auto_negative": sig_doc(put("impl3", impl("S", trait="Send", negative=True))),
    "const_type": sig_doc(put("K", ("public", {"constant": {"type": {"primitive": "u8"}, "const": {"expr": "1", "value": "1u8", "is_literal": True}}}))),
    "reexport_renamed": sig_doc(put("use1", use("Renamed", "Moved"))),
    "reexport_gone": sig_doc(lambda d: (drop("dummy", "items", "use1")(d), put("g", fn([["m", U32]]))(d))),
    "reexport_external": sig_doc(lambda d: (put("use1", use("Vec", "Vec"))(d), put("g", fn([["m", U32]]))(d))),
    "glob_cycle": sig_doc(lambda d: (d["inner"][1]["module"]["items"].append("@loop"), d.update({"loop": use("dummy", "dummy", glob=True)}))),
    "dangling": sig_doc(lambda d: d["dummy"][1]["module"]["items"].append("@nowhere")),
    "no_sig": sig_doc(lambda d: d["f"][1]["function"].pop("sig")),
    "two_inner": sig_doc(lambda d: d["f"][1].update({"struct": {}})),
}


# 2 本の組で比べる入力（基準の形ではないもの）。
def add(*edits):
    def run(d):
        for e in edits:
            e(d)
    return run


def item(owner, name, value):
    return also(owner, "items", name, value)


# 長いパスだけを持つ型と trait。deep_short はそれに短い再公開を足す。
deep = add(
    item("inner", "inner.Deep", struct([], ["impl5"])),
    put("impl5", impl("inner.Deep", trait="Send")),
    item("inner", "inner.Tr", ("public", {"trait": {
        "is_auto": False, "is_unsafe": False, "is_dyn_compatible": True, "items": [],
        "generics": NO_GENERICS, "bounds": [], "implementations": ["@impl6"],
    }})),
    put("impl6", impl("S", trait="inner.Tr")),
    item("dummy", "h", fn([["d", ref("inner.Deep")]], ref("inner.Deep"))),
)
sigs["deep"] = sig_doc(deep)
sigs["deep_short"] = sig_doc(add(deep, item("dummy", "use2", use("Deep", "inner.Deep")), item("dummy", "use3", use("Tr", "inner.Tr"))))
# どの module にも無い型 U を返す関数。
hidden = add(put("U", struct([], [])), item("dummy", "make", fn([], ref("U"))))
sigs["hidden_type"] = sig_doc(hidden)
sigs["hidden_type_moved"] = sig_doc(hidden, private_module="elsewhere")
sigs["public_make"] = sig_doc(item("dummy", "make", fn([], ref("S"))))
sigs["hidden_type_content"] = sig_doc(add(
    put("U", struct(["U.y"], [])), put("U.y", ("public", {"struct_field": U32})), item("dummy", "make", fn([], ref("U")))))
def hidden_nested(field):
    return sig_doc(add(
        hidden, put("U", struct(["U.v"], [])), put("U.v", ("public", {"struct_field": ref("V")})),
        put("V", struct(["V.y"], [])), put("V.y", ("public", {"struct_field": field}))))


def hidden_trait_return(*methods):
    bound = {"trait_bound": {"trait": {"path": "Tr", "id": "@Hidden", "args": None}, "generic_params": [], "modifier": "none"}}
    return sig_doc(add(
        put("Hidden", ("public", {"trait": {
            "is_auto": False, "is_unsafe": False, "is_dyn_compatible": True, "items": ["@" + m for m in methods],
            "generics": NO_GENERICS, "bounds": [], "implementations": [],
        }})),
        put("m1", fn([SELF])), put("m2", fn([SELF])),
        item("dummy", "make", fn([], {"impl_trait": [bound]}))))


# 公開の項目の型から届く、公開のパスを持たない enum・union・trait の実装の型引数・index に無い型。
def into_u(d):
    d["U"] = struct([], [])
    also("S", "impls", "impl9", impl("S", trait="Into", assoc={"angle_bracketed": {"args": [{"type": ref("U")}], "constraints": []}}))(d)


def returns_hidden(value):
    return sig_doc(add(put("U", value), item("dummy", "make", fn([], ref("U")))))


sigs["hidden_enum"] = returns_hidden(("public", {"enum": {"generics": NO_GENERICS, "has_stripped_variants": False, "variants": [], "impls": []}}))
sigs["hidden_union"] = returns_hidden(("public", {"union": {"generics": NO_GENERICS, "has_stripped_fields": True, "fields": [], "impls": []}}))
sigs["hidden_impl_arg"] = sig_doc(into_u)
sigs["hidden_unindexed"] = sig_doc(item("dummy", "make", fn([], ref("Gone"))))
sigs["hidden_unindexed"]["paths"]["999999"] = {"crate_id": 0, "kind": "struct", "path": ["dummy", "hidden", "Gone"]}
# どの公開の項目の型にも現れない型 U が、公開の trait を実装する。
implementor = add(
    put("U", struct([], [])), put("impl9", impl("U", trait="T")),
    lambda d: d["T"][1]["trait"].update({"implementations": ["@impl9"]}),
)
sigs["hidden_implementor"] = sig_doc(implementor)
sigs["hidden_implementor_moved"] = sig_doc(implementor, private_module="elsewhere")
# 公開の trait を実装する、同じ名前の型が 2 つ。
two_implementors = add(
    implementor, put("a.U", struct([], [])), put("impl10", impl("a.U", trait="T")),
    lambda d: d["T"][1]["trait"].update({"implementations": ["@impl9", "@impl10"]}),
)
sigs["hidden_same_implementor"] = sig_doc(two_implementors)
sigs["hidden_same_implementor_moved"] = sig_doc(two_implementors, private_module="elsewhere")
sigs["hidden_nested_u32"] = hidden_nested(U32)
sigs["hidden_nested_u64"] = hidden_nested({"primitive": "u64"})
sigs["hidden_trait_two"] = hidden_trait_return("m1", "m2")
sigs["hidden_trait_one"] = hidden_trait_return("m1")


# 公開のパスを持たない trait Hidden。rustdoc は、その実装を JSON に出さない。
def hidden_bound(written="Hidden"):
    return {"trait_bound": {"trait": {"path": "Hidden", "id": "@" + written, "args": None},
                            "generic_params": [], "modifier": "none"}}


HIDDEN_TRAIT = put("Hidden", ("public", {"trait": {
    "is_auto": False, "is_unsafe": False, "is_dyn_compatible": True, "items": [],
    "generics": NO_GENERICS, "bounds": [], "implementations": [],
}}))
BOUNDED = {"params": [{"name": "T", "kind": {"type": {"bounds": [hidden_bound()], "default": None, "is_synthetic": False}}}],
            "where_predicates": []}


def bounded_fn():
    value = fn([["a", {"generic": "T"}]])
    value[1]["function"]["generics"] = BOUNDED
    return value


sigs["hidden_trait_bound"] = sig_doc(add(HIDDEN_TRAIT, item("dummy", "take", bounded_fn())))
# index に無く paths にだけ在る trait。
sigs["hidden_trait_unindexed"] = sig_doc(item("dummy", "make", fn([], {"impl_trait": [hidden_bound("Gone")]})))
sigs["hidden_trait_unindexed"]["paths"]["999999"] = {"crate_id": 0, "kind": "trait", "path": ["dummy", "hidden", "Hidden"]}


# 公開の trait T の親 trait が、公開のパスを持たない。
def hidden_super(*methods):
    def run(d):
        d["Hidden"][1]["trait"]["items"] = ["@" + m for m in methods]
        d["T"][1]["trait"]["bounds"] = [hidden_bound()]
    return sig_doc(add(HIDDEN_TRAIT, put("m1", fn([SELF])), put("m2", fn([SELF])), run))


sigs["hidden_super_trait"] = hidden_super("m1", "m2")
sigs["hidden_super_trait_one"] = hidden_super("m1")


# 親 trait の型引数に、公開のパスを持たない型 U がある。
def super_arg(d):
    bound = hidden_bound()
    bound["trait_bound"]["trait"]["args"] = {"angle_bracketed": {"args": [{"type": ref("U")}], "constraints": []}}
    d["U"] = struct([], [])
    d["T"][1]["trait"]["bounds"] = [bound]


sigs["hidden_super_trait_arg"] = sig_doc(add(HIDDEN_TRAIT, super_arg))
sigs["root_only"] = sig_doc(put("dummy", module([])))
sigs["root_deprecated"] = sig_doc(deprecated=("dummy",))


# 固有の実装と trait の実装の境界だけが、公開のパスを持たない trait を指す。
def bounded_impl(name, trait=None):
    def run(d):
        value = impl("S", ["S.m"] if trait is None else [], trait=trait)
        value[1]["impl"]["generics"] = BOUNDED
        if trait is None:
            d["S.m"] = fn([SELF])
        also("S", "impls", name, value)(d)
    return run


sigs["hidden_impl_bound"] = sig_doc(add(HIDDEN_TRAIT, bounded_impl("impl11")))
sigs["hidden_trait_impl_bound"] = sig_doc(add(HIDDEN_TRAIT, bounded_impl("impl12", trait="Debug")))
# 返り値の型の method を持つ版と持たない版。rustdoc は公開のパスの無い型の impls を空で出す。
sigs["hidden_returned"] = sig_doc(add(put("U", struct([], [])), item("dummy", "make", fn([], ref("U")))))
# 公開のパスを持たない型の別名の中身の変化。
def hidden_alias(target):
    return sig_doc(add(put("H", ("public", {"type_alias": {"type": target, "generics": NO_GENERICS}})),
    item("dummy", "make", fn([], ref("H")))))


# index にも paths にも無い型。trait の実装の関連型の先は通し、関数の返しの型は止める。
sigs["unknown_assoc_type"] = sig_doc(add(
    also("S", "impls", "impl13", impl("S", ["S.Item"], trait="Sync")),
    put("S.Item", ("default", {"assoc_type": {"generics": NO_GENERICS, "bounds": [], "type": ref("Nowhere")}}))))
sigs["unknown_return"] = sig_doc(item("dummy", "make", fn([], ref("Nowhere"))))
sigs["readable_key"] = sig_doc(also("S", "impls", "impl14", impl("S", trait="Into", assoc={"angle_bracketed": {"args": [
    {"type": {"raw_pointer": {"is_mutable": False, "type": U32}}},
    {"type": {"dyn_trait": {"lifetime": None, "traits": [{"trait": {"path": "Debug", "id": "@Debug", "args": None}, "generic_params": []}]}}},
    {"const": {"expr": "3", "value": None, "is_literal": True}}], "constraints": []}})))
sigs["hidden_alias_u32"] = hidden_alias(U32)
sigs["hidden_alias_u64"] = hidden_alias({"primitive": "u64"})
# 公開のパスを持たない型 U が 2 つあり、どちらも公開の関数が返す。
same_name = add(hidden, put("a.U", struct([], [])), item("dummy", "make2", fn([], ref("a.U"))))
sigs["hidden_same_name"] = sig_doc(same_name)
sigs["hidden_same_name_moved"] = sig_doc(same_name, private_module="elsewhere")
# 非公開の module と enum の glob の再公開。
sigs["glob_module"] = sig_doc(add(
    put("mm", ("crate", {"module": {"is_crate": False, "items": ["@mm.X"], "is_stripped": False}})),
    put("mm.X", struct([], [])),
    item("dummy", "use2", use("mm", "mm", glob=True)),
))
sigs["glob_enum"] = sig_doc(item("dummy", "use2", use("E", "E", glob=True)))
sigs["module_deprecated"] = sig_doc(deprecated=("inner",))


# 非公開の module の glob と、同じ名前の直接の項目。make は ret の型を返す。
def shadow(ret, hidden_type=U32):
    return add(
        put("mm", ("crate", {"module": {"is_crate": False, "items": ["@mm.X", "@mm.make", "@mm.N"], "is_stripped": False}})),
        put("mm.X", struct(["mm.X.a"], [])), put("mm.X.a", ("public", {"struct_field": hidden_type})),
        put("mm.make", fn([], ref(ret))), put("mm.N", fn()),
        item("dummy", "X", struct([], [])),
        item("dummy", "N", struct([], [])),
        item("dummy", "use2", use("mm", "mm", glob=True)),
    )


sigs["shadow"] = sig_doc(shadow("mm.X"))
sigs["shadow_return_moved"] = sig_doc(shadow("X"))
sigs["shadow_hidden_content"] = sig_doc(shadow("mm.X", {"primitive": "u64"}))
# 単独の再公開も glob の同じ名前を隠す。
sigs["shadow_single"] = sig_doc(add(
    put("mm", ("crate", {"module": {"is_crate": False, "items": ["@mm.Moved"], "is_stripped": False}})),
    put("mm.Moved", struct(["mm.Moved.a"], [])), put("mm.Moved.a", ("public", {"struct_field": U32})),
    item("dummy", "use2", use("mm", "mm", glob=True)),
))



# 2 つの glob が同じ名前を持ち込む。別の参照先なら曖昧で数えず、同じ参照先なら数える。
def glob_of(key, *children):
    return put(key, ("crate", {"module": {"is_crate": False, "items": ["@" + c for c in children], "is_stripped": False}}))


def two_globs(*extra):
    return add(
        glob_of("ga", "ga.X"), put("ga.X", struct([], [])),
        item("dummy", "use2", use("ga", "ga", glob=True)), *extra,
    )


sigs["glob_one"] = sig_doc(two_globs())
sigs["glob_ambiguous"] = sig_doc(two_globs(
    glob_of("gb", "gb.X"), put("gb.X", struct([], [])), item("dummy", "use3", use("gb", "gb", glob=True))))
# gc は ga を glob で持ち直すだけなので、同じ参照先になる。
sigs["glob_diamond"] = sig_doc(two_globs(
    glob_of("gc", "gc.use"), put("gc.use", use("ga", "ga", glob=True)), item("dummy", "use3", use("gc", "gc", glob=True))))
# gc の glob を通して入る曖昧な名前も数えない。
sigs["glob_ambiguous_nested"] = sig_doc(two_globs(
    glob_of("gb", "gb.X"), put("gb.X", struct([], [])), glob_of("gc", "gc.use"), put("gc.use", use("gb", "gb", glob=True)),
    item("dummy", "use3", use("gc", "gc", glob=True))))


# 型の別名。rustdoc は、公開のパスを持たない型の impls を空で出す。
def type_alias(written, target):
    path = {"resolved_path": {"path": written, "id": "@" + target, "args": None}}
    return ("public", {"type_alias": {"type": path, "generics": NO_GENERICS}})


private_type = add(
    put("P", struct([], [])), item("dummy", "Alias", type_alias("hidden::P", "P")))
sigs["alias_hidden"] = sig_doc(private_type)
sigs["alias_chain_hidden"] = sig_doc(add(
    put("P", struct([], [])), put("mid", type_alias("hidden::P", "P")), item("dummy", "Alias", type_alias("mid", "mid"))))
sigs["alias_public"] = sig_doc(item("dummy", "Alias", type_alias("S", "S")))
sigs["alias_external"] = sig_doc(item("dummy", "Alias", type_alias("core::fmt::Debug", "Debug")))


# 引数位置の impl Trait。型引数の名前はソースの文字列。
def impl_arg(written, traits):
    bounds = [{"trait_bound": {
        "trait": {"path": written, "id": "@" + t, "args": None}, "generic_params": [], "modifier": "none",
    }} for t in traits]
    value = fn([["a", {"impl_trait": bounds}]])
    value[1]["function"]["generics"]["params"] = [{
        "name": "impl " + " + ".join(written for _ in traits),
        "kind": {"type": {"bounds": bounds, "default": None, "is_synthetic": True}},
    }]
    return item("dummy", "take", value)


sigs["impl_trait"] = sig_doc(impl_arg("crate::hidden::X", ["Debug", "Send"]))
sigs["impl_trait_moved"] = sig_doc(impl_arg("crate::elsewhere::X", ["Debug", "Send"]))
sigs["impl_trait_short"] = sig_doc(impl_arg("X", ["Debug", "Send"]))
sigs["impl_trait_reordered"] = sig_doc(impl_arg("crate::hidden::X", ["Send", "Debug"]))
sigs["impl_trait_changed"] = sig_doc(impl_arg("crate::hidden::X", ["Debug", "Sync"]))
sigs["const_elided"] = sig_doc(put("f", fn([], ref("Vec", {"angle_bracketed": {
    "args": [{"const": {"expr": "{ _ }", "value": None, "is_literal": False}}], "constraints": []}}))))


# #[target_feature] の有無と、機能名の並び。
def target_features(*groups):
    return sig_doc(attrs={"f": [{"target_feature": {"enable": list(g)}} for g in groups]})


sigs["target_feature"] = target_features(["avx2", "fma"])
sigs["target_feature_reordered"] = target_features(["fma"], ["avx2"])


# 外に出すシンボル名の属性。f は自由な関数、S.fmt は trait の実装の method。
def with_attrs(name, *values):
    return sig_doc(attrs={name: list(values)})


sigs["no_mangle"] = with_attrs("f", "no_mangle")
sigs["export_name"] = with_attrs("f", {"export_name": "one"})
sigs["export_name_changed"] = with_attrs("f", {"export_name": "two"})
sigs["export_name_item_name"] = with_attrs("f", {"export_name": "f"})
sigs["both_symbol_attrs"] = with_attrs("f", {"export_name": "one"}, "no_mangle")
sigs["impl_method_export_name"] = with_attrs("S.fmt", {"export_name": "one"})
sigs["link_section"] = with_attrs("f", {"link_section": ".text.one"})


# trait の実装の method。S.fmt の返しの型・境界・header・型引数の名前を変える。
def impl_method(output=None, bound=(), unsafe=False, param=None):
    value = fn([SELF], output, unsafe=unsafe, vis="default")
    if param:
        bounds = [{"trait_bound": {
            "trait": {"path": t, "id": "@" + t, "args": None}, "generic_params": [], "modifier": "none",
        }} for t in bound]
        value[1]["function"]["sig"]["inputs"].append(["u", {"generic": param}])
        value[1]["function"]["generics"]["params"] = [
            {"name": param, "kind": {"type": {"bounds": bounds, "default": None, "is_synthetic": False}}}]
    return sig_doc(put("S.fmt", value))


sigs["impl_method_return_u8"] = impl_method({"primitive": "u8"})
sigs["impl_method_return_u16"] = impl_method({"primitive": "u16"})
sigs["impl_method_relaxed"] = impl_method(param="U")
sigs["impl_method_bounded"] = impl_method(bound=["Send"], param="U")
sigs["impl_method_param_renamed"] = impl_method(param="V")
sigs["impl_method_unsafe"] = impl_method(unsafe=True)
sigs["impl_method_target_feature"] = with_attrs("S.fmt", {"target_feature": {"enable": ["avx2", "fma"]}})
sigs["impl_method_target_feature_reordered"] = with_attrs(
    "S.fmt", {"target_feature": {"enable": ["fma"]}}, {"target_feature": {"enable": ["avx2"]}})


# trait の実装の関連定数。型は lifetime の違い、値だけの違いも作る。
def impl_assoc_const(lifetime, value="x"):
    ty = {"borrowed_ref": {"lifetime": lifetime, "is_mutable": False, "type": {"primitive": "str"}}}
    return sig_doc(also("impl2", "items", "S.C", ("default", {"assoc_const": {"type": ty, "value": value}})))


sigs["impl_assoc_const_static"] = impl_assoc_const("'static")
sigs["impl_assoc_const_narrowed"] = impl_assoc_const("'a")
sigs["impl_assoc_const_value_only"] = impl_assoc_const("'static", "y")
# 既定の実装を持つ method の上書き。JSON の実装には、書いたときだけ出る。
sigs["impl_method_override"] = sig_doc(also("impl2", "items", "S.extra", fn([SELF], None, vis="default")))


# 宣言順。C を付けると repr(C) にする。
def repr_attr(kind):
    return {"repr": {"kind": kind, "align": None, "packed": None, "int": None}}


def swap(owner, key):
    """owner の並び key を逆順にする。"""
    def run(d):
        body = next(iter(d[owner][1].values()))
        body = body["kind"]["plain"] if key == "fields" else body
        body = body["kind"]["struct"] if key == "variant_fields" else body
        body["fields" if key == "variant_fields" else key].reverse()
    return run


two_fields = add(
    put("S", struct(["S.x", "S.y"], ["impl1", "impl2", "impl3", "impl4"])),
    put("S.y", ("public", {"struct_field": U32})),
)
struct_variant = add(
    put("E.A", ("default", {"variant": {"kind": {"struct": {"fields": ["@E.A.x", "@E.A.y"], "has_stripped_fields": False}}, "discriminant": None}})),
    put("E.A.x", ("default", {"struct_field": U32})),
    put("E.A.y", ("default", {"struct_field": U32})),
)
glob_enum = item("dummy", "use2", use("E", "E", glob=True))
sigs["variant_reordered"] = sig_doc(swap("E", "variants"))
sigs["glob_enum_reordered"] = sig_doc(add(glob_enum, swap("E", "variants")))
for tag, kinds in (("plain", []), ("repr_c", [repr_attr("c")])):
    sigs[tag + "_fields"] = sig_doc(two_fields, attrs={"S": kinds})
    sigs[tag + "_fields_reordered"] = sig_doc(add(two_fields, swap("S", "fields")), attrs={"S": kinds})
    sigs[tag + "_variant_fields"] = sig_doc(struct_variant, attrs={"E": kinds})
    sigs[tag + "_variant_fields_reordered"] = sig_doc(add(struct_variant, swap("E.A", "variant_fields")), attrs={"E": kinds})


# レシーバの self が普通の引数になる。
THIS = ["this", {"generic": "Self"}]
sigs["receiver_lost"] = sig_doc(put("S.get", fn([THIS], U32)))
sigs["trait_receiver_lost"] = sig_doc(put("T.need", fn([THIS], None, body=False, vis="default")))


# 型引数を持つ実装。S に Into の実装を足す。
def generic_impl(params, target_args, trait_arg):
    value = impl("S", trait="Into", assoc={"angle_bracketed": {"args": [trait_arg], "constraints": []}})
    value[1]["impl"]["generics"] = {"params": [{"name": p, "kind": {}} for p in params], "where_predicates": []}
    value[1]["impl"]["for"] = ref("S", {"angle_bracketed": {"args": target_args, "constraints": []}})
    return sig_doc(also("S", "impls", "impl9", value))


def param(name):
    return {"type": {"generic": name}}


def borrowed(lifetime):
    return {"type": {"borrowed_ref": {"lifetime": lifetime, "is_mutable": False, "type": U32}}}


def const_arg(expr):
    return {"const": {"expr": expr, "value": None, "is_literal": False}}


sigs["impl_param"] = generic_impl(["T", "U"], [param("T"), param("U")], param("T"))
sigs["impl_param_renamed"] = generic_impl(["A", "B"], [param("A"), param("B")], param("A"))
sigs["impl_param_moved"] = generic_impl(["T", "U"], [param("T"), param("U")], param("U"))
sigs["impl_lifetime"] = generic_impl(["'a"], [], borrowed("'a"))
sigs["impl_lifetime_renamed"] = generic_impl(["'b"], [], borrowed("'b"))
sigs["impl_const"] = generic_impl(["N"], [const_arg("N")], param("u8"))
sigs["impl_const_renamed"] = generic_impl(["M"], [const_arg("M")], param("u8"))


# 名前つきの定数を使う const 引数。JSON には式の字だけが残る。
def const_expr(value):
    return sig_doc(add(
        put("K", ("public", {"constant": {"type": U32, "const": {"expr": value, "value": value + "u32", "is_literal": True}}})),
        put("f", fn([], ref("Vec", {"angle_bracketed": {"args": [const_arg("K")], "constraints": []}}))),
    ))


sigs["const_expr"] = const_expr("1")
sigs["const_expr_changed"] = const_expr("2")

for name, d in sigs.items():
    cases["sig_" + name] = d

for name, d in cases.items():
    if d is None:
        continue
    with open(os.path.join(out, name + ".json"), "w", encoding="utf-8") as f:
        json.dump(d, f)

with open(os.path.join(out, "notjson.json"), "w", encoding="utf-8") as f:
    f.write("{not json")
with open(os.path.join(out, "deep.json"), "w", encoding="utf-8") as f:
    f.write("[" * 200000)
with open(os.path.join(out, "badutf8.json"), "wb") as f:
    f.write(b"\xff\xfe\x00")
PY

# ---- 土台 ----

report_ok() {
  passed=$((passed + 1))
  echo "ok: $1"
}

report_fail() {
  failed=$((failed + 1))
  echo "FAIL: $1: $2" >&2
  echo "--- stderr ---" >&2
  sed 's/^/    /' "${ERR_F}" >&2 || true
}

# run_tool <引数...>: 道具を実行し rc・標準出力・標準エラーを控える。
run_tool() {
  rc=0
  "${TOOL}" "$@" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
}

# judge <名前> <期待コード> [語...]: o:<語> は標準出力に、e:<語> は標準エラーに含まれること。!<語> はどちらにも含まれないこと。
# どのケースでも一時ディレクトリの絶対パス（引数のパス）が出力に出ないことも確かめる。
judge() {
  local name="$1" want="$2" s
  shift 2
  if [ "${rc}" -ne "${want}" ]; then
    report_fail "${name}" "expected exit ${want}, got ${rc}"
    return 0
  fi
  if grep -qF -e "${work}" "${ERR_F}" "${OUT_F}"; then
    report_fail "${name}" "output must not contain the argument path"
    return 0
  fi
  for s in "$@"; do
    case "${s}" in
      '!'*)
        if grep -qF -e "${s#!}" "${ERR_F}" "${OUT_F}"; then
          report_fail "${name}" "output must not contain: ${s#!}"
          return 0
        fi
        ;;
      o:*)
        if ! grep -qF -e "${s#o:}" "${OUT_F}"; then
          report_fail "${name}" "stdout lacks: ${s#o:}"
          return 0
        fi
        ;;
      e:*)
        if ! grep -qF -e "${s#e:}" "${ERR_F}"; then
          report_fail "${name}" "stderr lacks: ${s#e:}"
          return 0
        fi
        ;;
    esac
  done
  report_ok "${name}"
}

# same <名前> <a> <b> [語...]: 差分なし（終了コード 0）。
same() {
  local name="$1" a="$2" b="$3"
  shift 3
  run_tool "${work}/${a}.json" "${work}/${b}.json"
  judge "${name}" 0 "o:ok: no public API differences" "o:summary: added=0 removed=0 unchanged=" "!added:" "!removed:" "!DIFFERENT" "$@"
}

# differ <名前> <a> <b> [語...]: 差分あり（終了コード 1）。
differ() {
  local name="$1" a="$2" b="$3"
  shift 3
  run_tool "${work}/${a}.json" "${work}/${b}.json"
  judge "${name}" 1 "e:DIFFERENT: " "o:summary: " "!ok: " "$@"
}

# misuse <名前> <a> <b> [語...]: 前提の不足（終了コード 2・error の行・成功や締めの行なし）。
misuse() {
  local name="$1" a="$2" b="$3"
  shift 3
  run_tool "${work}/${a}.json" "${work}/${b}.json"
  judge "${name}" 2 "e:error: " "!ok: " "!summary: " "!DIFFERENT" "$@"
}

# ---- 差分なし ----

same same base base "o:summary: added=0 removed=0 unchanged=5 format_version=61"
# id を全部付け替えて並びも入れ替えても差分なし（id で比べないことの確かめ）
same renumbered base renumbered "o:unchanged=5"
same renumbered_rev renumbered base
# 非公開・restricted・外部 crate・index に無い id は数えない
same private_added base private_added
same restricted_added base restricted_added
same external_added base external_added
same path_unindexed_added base path_unindexed_added

# ---- 差分あり ----

differ added base plus_g "o:added: kind=function path=dummy::g" "o:summary: added=1 removed=0 unchanged=5" "e:DIFFERENT: 1 difference" "!removed:"
differ removed base minus_f "o:removed: kind=function path=dummy::f" "o:summary: added=0 removed=1 unchanged=4" "!added:"
differ added_and_removed base plus_g_minus_f "o:removed: kind=function path=dummy::f" "o:added: kind=function path=dummy::g" "o:summary: added=1 removed=1 unchanged=4" "e:DIFFERENT: 2 difference"
differ kind_changed base kind_changed "o:removed: kind=function path=dummy::f" "o:added: kind=constant path=dummy::f" "o:summary: added=1 removed=1 unchanged=4"
# 向きを逆にすると added と removed が入れ替わる
differ added_reversed plus_g base "o:removed: kind=function path=dummy::g" "!added:"

# 出力は removed → added → summary の順で決定的
run_tool "${work}/base.json" "${work}/plus_g_minus_f.json"
if [ "$(grep -n -e '^removed: ' "${OUT_F}" | cut -d: -f1)" = "1" ] && [ "$(grep -n -e '^added: ' "${OUT_F}" | cut -d: -f1)" = "2" ] \
  && [ "$(grep -n -e '^summary: ' "${OUT_F}" | cut -d: -f1)" = "3" ]; then
  report_ok "output_order"
else
  report_fail "output_order" "expected removed, added, summary in this order"
fi

# 制御文字は生のまま出さず ? に置き換える
run_tool "${work}/base.json" "${work}/escape_path.json"
esc="$(printf '\033')"
if [ "${rc}" -eq 1 ] && ! grep -qF -e "${esc}" "${OUT_F}" "${ERR_F}" && grep -qF -e "path=dummy::bad??31mname" "${OUT_F}"; then
  report_ok "sanitized_path"
else
  report_fail "sanitized_path" "expected exit 1 with the escape and bracket replaced by ?"
fi

# ---- 前提の不足 ----

misuse format_version_mismatch base fv_62
misuse format_version_mismatch_rev fv_62 base
misuse root_name_mismatch base other_root
misuse includes_private_true base includes_private
misuse includes_private_true_first includes_private base
misuse format_version_string base fv_str
misuse not_object base not_object
misuse missing_index base missing_index
misuse missing_root base missing_root
misuse malformed_paths_entry base bad_paths_entry
misuse malformed_paths_path base bad_paths_path
misuse malformed_paths_crate_id base bad_paths_crate_id
misuse root_without_name base root_no_name
misuse root_foreign_crate base root_foreign
misuse no_public_items base no_public_items
misuse no_public_items_first no_public_items base
misuse notjson base notjson
misuse notjson_first notjson base
misuse badutf8 base badutf8 "!utf"
# 深すぎる入れ子は違反の 1 と読ませず 2 で止める
misuse deep_nesting base deep

run_tool "${work}/base.json" "${work}/missing_file.json"
judge "missing_file" 2 "e:error: " "!ok: " "!summary: " "!missing_file"
run_tool "${work}/base.json" "${work}"
judge "directory_as_input" 2 "e:error: " "!ok: " "!summary: "

# ---- --signatures ----

# sig <名前> <期待コード> <新しい版> [語...]: 基準の sig_base と比べる。
sig() {
  local name="$1" want="$2" b="$3"
  shift 3
  run_tool --signatures "${work}/sig_base.json" "${work}/sig_${b}.json"
  case "${want}" in
    0) judge "sig_${name}" 0 "o:ok: no public API differences" "o:summary: added=0 removed=0 changed=0 " "!DIFFERENT" "$@" ;;
    1) judge "sig_${name}" 1 "e:DIFFERENT: " "o: mode=signatures" "!ok: " "$@" ;;
    *) judge "sig_${name}" 2 "e:error: " "!ok: " "!summary: " "!DIFFERENT" "$@" ;;
  esac
}

# 差分なし
sig same 0 base "o:unchanged=18 "
for c in renumbered private_move param_renamed bounds_reordered const_value hidden_changed blanket_dropped; do
  sig "${c}" 0 "${c}"
done
# シグネチャの変化。項目の有無だけを比べる既定の動きは、同じ 2 本を差分なしにする
sig param_type 1 param_type "o:changed: kind=function path=dummy::f parts=sig" "o:added=0 removed=0 changed=1 "
same default_ignores_signatures sig_base sig_param_type
sig return_arg 1 return_arg "o:changed: kind=function path=dummy::f parts=sig" "o:changed=1 "
sig now_unsafe 1 now_unsafe "o:changed: kind=function path=dummy::f parts=header" "o:changed=1 "
sig const_type 1 const_type "o:changed: kind=constant path=dummy::K parts=type" "o:changed=1 "
# method・フィールド・variant
sig method_gone 1 method_gone "o:removed: kind=function path=dummy::S::get" "o:added=0 removed=1 changed=0 "
sig method_type 1 method_type "o:changed: kind=function path=dummy::S::get parts=sig" "o:changed=1 "
sig field_gone 1 field_gone "o:removed: kind=struct_field path=dummy::S::x" "o:removed=1 changed=0 "
sig field_private 1 field_private "o:removed: kind=struct_field path=dummy::S::x" "o:changed: kind=struct path=dummy::S parts=private_fields"
sig field_type 1 field_type "o:changed: kind=struct_field path=dummy::S::x parts=type"
sig non_exhaustive 1 non_exhaustive "o:changed: kind=enum path=dummy::E parts=non_exhaustive" "o:changed=1 "
sig variant_added 1 variant_added "o:added: kind=variant path=dummy::E::C" "o:added=1 removed=0 changed=0 "
sig variant_shape 1 variant_shape "o:changed: kind=variant path=dummy::E::A parts=private_fields,shape"
# trait の項目と実装
sig trait_required 1 trait_required "o:added: kind=function path=dummy::T::more" "o:added=1 removed=0 changed=0 "
sig trait_default_gone 1 trait_default_gone "o:changed: kind=function path=dummy::T::given parts=provided"
sig impl_gone 1 impl_gone "o:removed: kind=impl path=dummy::S:core::fmt::Debug" "o:removed=1 changed=0 "
sig auto_gone 1 auto_gone "o:removed: kind=impl path=dummy::S:core::marker::Send" "o:removed=1 changed=0 "
sig auto_negative 1 auto_negative "o:removed: kind=impl path=dummy::S:core::marker::Send" "o:added: kind=impl path=dummy::S:!core::marker::Send"
# レシーバ
sig receiver_lost 1 receiver_lost "o:changed: kind=function path=dummy::S::get parts=sig" "o:changed=1 "
sig trait_receiver_lost 1 trait_receiver_lost "o:changed: kind=function path=dummy::T::need parts=sig" "o:changed=1 "
# 再公開
sig reexport_renamed 1 reexport_renamed "o:removed: kind=struct path=dummy::Moved" "o:added: kind=struct path=dummy::Renamed" "o:changed: kind=function path=dummy::inner::g parts=sig" "!hidden"
sig reexport_gone 1 reexport_gone "o:removed: kind=struct path=dummy::Moved" "o:added=0 removed=1 "
sig reexport_external 1 reexport_external "o:added: kind=use path=dummy::Vec" "o:removed: kind=struct path=dummy::Moved"
sig glob_cycle 1 glob_cycle "o:added: kind=use path=dummy::inner::*:dummy" "o:added=1 removed=0 changed=0 "
# pair <名前> <期待コード> <旧> <新> [語...]
pair() {
  local name="$1" want="$2" a="$3" b="$4"
  shift 4
  run_tool --signatures "${work}/sig_${a}.json" "${work}/sig_${b}.json"
  judge "sig_${name}" "${want}" "$@"
}
# 短い再公開を足すだけ・外すだけ
pair short_reexport_added 1 deep deep_short "o:added: kind=struct path=dummy::Deep" "o:added: kind=trait path=dummy::Tr" \
  "o: removed=0 changed=0 " "!removed: kind=" "!changed: kind="
pair short_reexport_removed 1 deep_short deep "o:removed: kind=struct path=dummy::Deep" "o:added=0 " "o: changed=0 " \
  "!added: kind=" "!changed: kind="
# 公開の項目の型から、公開のパスを持たない struct・enum・union へ届くと 2
# unreachable_pair <名前> <旧> <新>
unreachable_pair() {
  pair "$1" 2 "$2" "$3" "e:error: public item reaches a type without a public path" "!ok: " "!summary: " "!DIFFERENT"
}
unreachable_pair hidden_type_moved hidden_type hidden_type_moved
unreachable_pair hidden_returned_same hidden_returned hidden_returned
unreachable_pair hidden_type_content hidden_type hidden_type_content
unreachable_pair hidden_type_field_gone hidden_type_content hidden_type
unreachable_pair hidden_nested_type hidden_nested_u32 hidden_nested_u64
unreachable_pair hidden_old_only hidden_type public_make
unreachable_pair hidden_new_only public_make hidden_type
unreachable_pair hidden_enum public_make hidden_enum
unreachable_pair hidden_union public_make hidden_union
sig hidden_impl_arg 2 hidden_impl_arg "e:error: public item reaches a type without a public path"
sig hidden_unindexed 2 hidden_unindexed "e:error: public item reaches a type without a public path"
pair hidden_implementor_moved 0 hidden_implementor hidden_implementor_moved "o:ok: no public API differences" "o:changed=0 "
pair hidden_same_implementor_moved 1 hidden_same_implementor hidden_same_implementor_moved \
  "o:removed: kind=impl path=dummy::hidden::U:dummy::T" "o:added: kind=impl path=dummy::elsewhere::U:dummy::T" "o:added=1 removed=1 changed=0 "
# 公開のパスを持たない trait へ届くときも 2
# hidden_trait <名前> <旧> <新>
hidden_trait() {
  pair "$1" 2 "$2" "$3" "e:error: public item reaches a trait or item without a public path" "!ok: " "!summary: " "!DIFFERENT"
}
pair unknown_assoc_type 0 unknown_assoc_type unknown_assoc_type "o:ok: no public API differences"
sig unknown_return 2 unknown_return "e:error: public item reaches an unknown item"
sig impl_readable_key 1 readable_key "o:added: kind=impl path=dummy::S:core::convert::Into<*const+u32,dyn+core::fmt::Debug,3>"
hidden_trait hidden_trait_method_gone hidden_trait_two hidden_trait_one
hidden_trait hidden_trait_bound hidden_trait_bound hidden_trait_bound
hidden_trait hidden_trait_unindexed hidden_trait_unindexed hidden_trait_unindexed
hidden_trait hidden_impl_bound hidden_impl_bound hidden_impl_bound
hidden_trait hidden_trait_impl_bound hidden_trait_impl_bound hidden_trait_impl_bound
# 親 trait の位置だけは止めず、中身を比べる
pair hidden_super_trait 0 hidden_super_trait hidden_super_trait "o:ok: no public API differences"
pair hidden_super_trait_method_gone 1 hidden_super_trait hidden_super_trait_one \
  "o:removed: kind=function path=dummy::(unexported)::Hidden::m2" "o:added=0 removed=1 changed=0 "
unreachable_pair hidden_super_trait_arg hidden_super_trait_arg hidden_super_trait_arg
pair hidden_alias_changed 1 hidden_alias_u32 hidden_alias_u64 "o:changed: kind=type_alias path=dummy::(unexported)::H" \
  "o:added=0 removed=0 changed=1 "
unreachable_pair hidden_same_name_moved hidden_same_name hidden_same_name_moved
# glob の再公開の展開
sig glob_module 1 glob_module "o:added: kind=struct path=dummy::X" "o:added=1 removed=0 changed=0 " "!kind=use"
sig glob_enum 1 glob_enum "o:added: kind=variant path=dummy::A" "o:added: kind=variant path=dummy::B" "o: removed=0 changed=0 " "!kind=use"
# 2 つの glob の同じ名前は、別の参照先なら消失として出し、同じ参照先なら差分にしない
pair glob_ambiguous 1 glob_one glob_ambiguous "o:removed: kind=struct path=dummy::X" "o:added=0 removed=1 changed=0 "
pair glob_ambiguous_nested 1 glob_one glob_ambiguous_nested "o:removed: kind=struct path=dummy::X" "o:added=0 removed=1 changed=0 "
pair glob_diamond 0 glob_one glob_diamond "o:ok: no public API differences"
# 型の別名が公開のパスを持たない型を指すと、method を読めないので 2
sig alias_hidden 2 alias_hidden "e:error: type alias to a type without a public path"
sig alias_chain_hidden 2 alias_chain_hidden "e:error: type alias to a type without a public path"
sig alias_public 1 alias_public "o:added: kind=type_alias path=dummy::Alias" "o:added=1 removed=0 changed=0 "
sig alias_external 1 alias_external "o:added: kind=type_alias path=dummy::Alias" "o:added=1 removed=0 changed=0 "
# 同じ名前の直接の項目・単独の再公開は、glob の名前を隠す（名前空間ごと）
unreachable_pair shadow_return_moved shadow shadow_return_moved
unreachable_pair shadow_hidden_content shadow shadow_hidden_content
sig shadow_namespace 1 shadow_return_moved "o:added: kind=struct path=dummy::N" "o:added: kind=function path=dummy::N" \
  "o:added: kind=struct path=dummy::X" "o:added=4 removed=0 changed=0 " "!path=dummy::X::a"
sig shadow_single 0 shadow_single
# module の属性
sig module_deprecated 1 module_deprecated "o:changed: kind=module path=dummy::inner parts=deprecated" "o:changed=1 "
pair module_undeprecated 1 module_deprecated base "o:changed: kind=module path=dummy::inner parts=deprecated" "o:changed=1 "
# crate のルートの属性
sig root_deprecated 1 root_deprecated "o:changed: kind=module path=dummy parts=deprecated" "o:changed=1 "
pair root_undeprecated 1 root_deprecated base "o:changed: kind=module path=dummy parts=deprecated" "o:changed=1 "
pair root_only 2 root_only root_only "e:error: no public items found" "!ok: " "!summary: "
# 実装の型引数・lifetime の名前だけの変更は、削除と追加にしない
pair impl_param_renamed 1 impl_param impl_param_renamed "o:changed: kind=impl path=dummy::S<#0,#1>:core::convert::Into<#0> " \
  "o:added=0 removed=0 changed=1 "
pair impl_lifetime_renamed 1 impl_lifetime impl_lifetime_renamed "o:changed: kind=impl path=dummy::S:core::convert::Into<&'#0+u32> " \
  "o:added=0 removed=0 changed=1 "
pair impl_const_renamed 1 impl_const impl_const_renamed "o:changed: kind=impl " "o:added=0 removed=0 changed=1 "
pair impl_param_moved 1 impl_param impl_param_moved "o:removed: kind=impl " "o:added: kind=impl " "o:added=1 removed=1 changed=0 "
# 式の字が同じなら、定数の値が違っても差分なし（JSON に値が無い）
pair const_expr_same_text 0 const_expr const_expr_changed "o:ok: no public API differences"
# 引数位置の impl Trait
for c in moved short reordered; do
  pair "impl_trait_${c}" 0 impl_trait "impl_trait_${c}" "o:ok: no public API differences" "o:changed=0 "
done
pair impl_trait_changed 1 impl_trait impl_trait_changed "o:changed: kind=function path=dummy::take parts=generics,sig" \
  "o:added=0 removed=0 changed=1 "
# #[target_feature]
sig target_feature_added 1 target_feature "o:changed: kind=function path=dummy::f parts=target_feature" "o:changed=1 "
pair target_feature_removed 1 target_feature base "o:changed: kind=function path=dummy::f parts=target_feature" "o:changed=1 "
pair target_feature_reordered 0 target_feature target_feature_reordered "o:ok: no public API differences"
# no_mangle の有無と export_name の値は比べる。link_section は比べない
sig no_mangle_added 1 no_mangle "o:changed: kind=function path=dummy::f parts=symbol" "o:changed=1 "
pair no_mangle_removed 1 no_mangle base "o:changed: kind=function path=dummy::f parts=symbol" "o:changed=1 "
sig export_name_added 1 export_name "o:changed: kind=function path=dummy::f parts=symbol" "o:changed=1 "
pair export_name_changed 1 export_name export_name_changed "o:changed: kind=function path=dummy::f parts=symbol" "o:changed=1 "
pair no_mangle_as_export_name 1 no_mangle export_name_item_name "o:changed: kind=function path=dummy::f parts=symbol" "o:changed=1 "
pair no_mangle_beside_export_name 1 export_name both_symbol_attrs "o:changed: kind=function path=dummy::f parts=symbol" \
  "o:changed=1 "
sig impl_method_export_name 1 impl_method_export_name "o:changed: kind=impl path=dummy::S:core::fmt::Debug parts=symbol" \
  "o:changed=1 "
sig link_section 0 link_section
# trait の実装の method のシグネチャ
IMPL_DEBUG="o:changed: kind=impl path=dummy::S:core::fmt::Debug"
pair impl_method_return 1 impl_method_return_u8 impl_method_return_u16 "${IMPL_DEBUG} parts=sig" "o:added=0 removed=0 changed=1 "
pair impl_method_bound_added 1 impl_method_relaxed impl_method_bounded "${IMPL_DEBUG} parts=generics" \
  "o:added=0 removed=0 changed=1 "
pair impl_method_param_renamed 1 impl_method_relaxed impl_method_param_renamed "${IMPL_DEBUG} parts=generics,sig" \
  "o:added=0 removed=0 changed=1 "
sig impl_method_unsafe 1 impl_method_unsafe "${IMPL_DEBUG} parts=header" "o:changed=1 "
sig impl_method_override_added 1 impl_method_override "${IMPL_DEBUG} parts=generics,header,sig" "o:added=0 removed=0 changed=1 "
pair impl_method_override_removed 1 impl_method_override base "${IMPL_DEBUG} parts=generics,header,sig" \
  "o:added=0 removed=0 changed=1 "
# trait の実装の method の target_feature と、関連定数の型（値は比べない）
sig impl_method_target_feature_added 1 impl_method_target_feature "${IMPL_DEBUG} parts=target_feature" "o:changed=1 "
pair impl_method_target_feature_removed 1 impl_method_target_feature base "${IMPL_DEBUG} parts=target_feature" "o:changed=1 "
pair impl_method_target_feature_reordered 0 impl_method_target_feature impl_method_target_feature_reordered \
  "o:ok: no public API differences"
pair impl_assoc_const_type 1 impl_assoc_const_static impl_assoc_const_narrowed "${IMPL_DEBUG} parts=assoc_consts" \
  "o:added=0 removed=0 changed=1 "
pair impl_assoc_const_value 0 impl_assoc_const_static impl_assoc_const_value_only "o:ok: no public API differences"
# 宣言順: variant は常に、フィールドは repr(C) のときだけ比べる
sig variant_reordered 1 variant_reordered "o:changed: kind=variant path=dummy::E::A parts=order" \
  "o:changed: kind=variant path=dummy::E::B parts=order" "o:added=0 removed=0 changed=2 "
pair glob_enum_reordered 1 glob_enum glob_enum_reordered "o:changed: kind=variant path=dummy::A parts=order" \
  "o:changed: kind=variant path=dummy::E::A parts=order"
pair repr_c_fields_reordered 1 repr_c_fields repr_c_fields_reordered "o:changed: kind=struct_field path=dummy::S::x parts=order" \
  "o:changed: kind=struct_field path=dummy::S::y parts=order" "o:added=0 removed=0 changed=2 "
pair plain_fields_reordered 0 plain_fields plain_fields_reordered "o:ok: no public API differences"
pair repr_c_variant_fields_reordered 1 repr_c_variant_fields repr_c_variant_fields_reordered \
  "o:changed: kind=struct_field path=dummy::E::A::x parts=order" "o:added=0 removed=0 changed=2 "
pair plain_variant_fields_reordered 0 plain_variant_fields plain_variant_fields_reordered "o:ok: no public API differences"
# 読み切れない入力
sig const_elided 2 const_elided "e:error: unreadable const expression"
sig dangling 2 dangling
sig no_sig 2 no_sig
sig two_inner 2 two_inner
run_tool --signatures "${work}/sig_base.json" "${work}/fv_62.json"
judge "sig_format_version_mismatch" 2 "e:error: " "!ok: " "!summary: "
run_tool --signatures "${work}/base.json"
judge "sig_args_one" 2 "e:usage: " "!ok: " "!summary: "
run_tool --sig "${work}/base.json" "${work}/base.json"
judge "sig_abbreviated_option" 2 "e:usage: " "!ok: " "!summary: "

# ---- 誤用 ----

run_tool
judge "args_none" 2 "e:usage: " "!ok: " "!summary: "
run_tool "${work}/base.json"
judge "args_one" 2 "e:usage: " "!ok: " "!summary: "
run_tool "${work}/base.json" "${work}/base.json" "${work}/base.json"
judge "args_three" 2 "e:usage: " "!ok: " "!summary: "
# 未知のオプションの語は出力に出さない
run_tool --bogusflagword "${work}/base.json" "${work}/base.json"
judge "unknown_option" 2 "e:usage: " "!bogusflagword" "!ok: " "!summary: "

# 1 本目の誤りは、2 本目を読む前に出る（2 本目は存在しないファイル）
run_tool "${work}/not_object.json" "${work}/does_not_exist.json"
judge "first_input_checked_first" 2 "e:error: top level is not an object" "!ok: " "!summary: "

# ---- ファイルを作らない ----

empty="${work}/empty_cwd"
mkdir "${empty}"
rc=0
(cd "${empty}" && "${TOOL}" "${work}/base.json" "${work}/plus_g.json" >"${OUT_F}" 2>"${ERR_F}" </dev/null) || rc=$?
if [ "${rc}" -eq 1 ] && [ -z "$(ls -A "${empty}")" ]; then
  report_ok "creates_no_files"
else
  report_fail "creates_no_files" "expected exit 1 and an empty working directory"
fi

echo "test-public-api-diff: passed=${passed} failed=${failed}"
if [ "${failed}" -ne 0 ]; then
  exit 1
fi
