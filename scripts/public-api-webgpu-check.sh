#!/usr/bin/env bash
# feature `native-blocking-wait` を外した構成で、契約のコア（`crates/core` と `crates/contract`）の公開面に
# ブロッキング待ちの名前の公開アイテムが 0 件であることを、rustdoc の JSON から数えて確かめる
# （spec TASK-241 のポインタ。親 Issue #465 の 2/6。内容の (1)）。
# あわせて、パイプライン生成の入力の形（spec BUILD-31 のポインタ。親 Issue #465 の 4/6。内容の (2)）も同じ JSON から確かめる。
# さらに、拡張の trait の閉じ込めと submit 系の `wait` 引数の形（spec BUILD-32 のポインタ。親 Issue #465 の 5/6。内容の (3)）を確かめる。
# 呼び出し元: `make public-api-webgpu-check`（直接実行も可。CI の `deny` ジョブと `verify-macos` ジョブも実行する）。回帰テストは `make test-public-api-webgpu-check`
# （`scripts/test-public-api-webgpu-check.sh`。合成 JSON と一時 workspace の実物の rustdoc の JSON を通す）。検査の枠（rustdoc の JSON を作る段）は
# `scripts/public-api-check.sh --emit-json <dir> --without-feature <名前>` を呼んで共有し、
# 抽出の実体と feature 列をここに持たない。(1)(2) は `native-blocking-wait` を外した組 A、(3) の G1 は `ext-interop` を外した組 B で、
# JSON を作る呼び出しは 3 回になる（2 つを同時に外すと (1) の組が変わるため別々に作る。3 回目は内容の (5) 用で `--without-feature` を付けない）。
#
# 使い方:
#   scripts/public-api-webgpu-check.sh --config <path> [--json <path>...]
#   --config  語の一覧（必須。書式は public-api-webgpu-check.conf の先頭）。語はこのスクリプトに持たない。
#   --json    渡した rustdoc の JSON だけを検査する（cargo・git を呼ばない。組は `-` と表示）。無ければ JSON を作る。組 A として扱う。
#   --token-json    内容の (5) 用の `all-features` の JSON（core・contract）。`--json` と一緒にだけ受け付ける（単独は誤用）。無ければ (5) をかけず、record の submit_token_checked=0 で示す。
#   --interop-json  組 B の JSON。`--json` と一緒にだけ受け付ける（単独は誤用）。無ければ G1 をかけず、record の ext_interop_checked=0 で示す。
# 終了コード: 0 一致が 0 件 / 1 一致が 1 件以上（違反） / 2 誤用・前提の不足・入力を読み切れない（成功扱いにしない）
#   2 になるもの: 引数の誤用、設定の欠落・書式違反、指定のファイルが無い・読めない、JSON の形の不一致
#   （public-api-check.sh の V1〜V3 と同じ形の検査）、JSON 1 本あたりの公開アイテムが 0 件、JSON を作る段の失敗
#   （core と contract の文書がそろわない場合を含む）、参照先が外部 crate または解決できない glob の再公開、想定外の例外。除外の印・対象を外す口は持たない。
#
# 照合の規則:
#   対象は crate_id が 0 で visibility が public / default のアイテム（public-api-check.sh の公開アイテムと同じ数え方）のうち、
#   inner が function のもの（自由関数・inherent と trait のメソッド）と再公開（use）。
#   名前を `_` で区切って小文字にした語のどれかが [blocking-words] の語に等しければ違反（部分一致では当てない）。
#
# 内容の (2) の照合の規則（対象は (1) と同じ組 A の JSON）:
#   E1 crate_id 0・公開の `PipelineInput` という名前のアイテム（再公開は数えない）が、core の文書（root の名前が
#      `fandhe_silicon_core`）にちょうど 1 つあり、inner が enum で、attrs に non_exhaustive の印があること。
#      0 件・2 件以上・enum でない・印が無い・core 以外の文書にある定義は違反。
#   E2 その enum が `Wgsl` の variant を持つこと。
#   F1 公開の関数・メソッドのうち、名前を `_` で区切って小文字にした語に pipeline と生成の語（create / build / compile / load /
#      make / new）が 1 つずつ以上あるものは、引数の型か generics に `PipelineInput`（パスの最後の区切りで照合。参照・入れ子・
#      `impl Into<..>` の中を含む）を持つこと。持たない関数は違反（ネイティブの成果物だけを受け付ける口を作らない）。
#      ただし、`self` 以外の引数がちょうど 1 つで、その型が参照を外すと、`paths` の完全なパスが次のどちらかと一致するものは生成の関数に数えない。
#      `fandhe_silicon_core::execution::compute::PipelineHandle`（作った後のパイプラインの handle だけを受ける操作。handle は `PipelineInput` を
#      通した生成からしか得られない）と、`fandhe_silicon_core::binding::PipelineLayoutDescriptor`（記述子はシェーダーも成果物も運ばない）。
#   形の崩れ（attrs・variants が並びでない、variant の id が解決できない、名前が当たった関数の sig が読めない）は終了コード 2。
#   `--json` の経路で core の文書が無いときは E1・E2 をかけず、`record:` の pipeline_input_checked=0 で明示する（F1 と
#   core 以外の文書にある定義の検出はかける）。既定の経路は core と contract がそろわなければ終了コード 2 なので常に 1。
#
# 内容の (3) の照合の規則（crate_id 0・公開のアイテムが対象。名前は構造の事実としてこのスクリプトの定数に持つ）:
#   G1（組 B だけ）`ExternalInterop` という名前のアイテム（種類を問わない。再公開の名前を含む）と、名前が拡張の trait の 4 つの操作
#      （export_memory / import_memory / export_semaphore / import_semaphore）に完全一致する関数・再公開が 1 件でもあれば違反
#      （feature `ext-interop` の裏に閉じていれば、これを外した組には出ない）。組 A では `ExternalInterop` の数を情報として数えるだけ。
#   G2（組 A・B）`ImportedSemaphoreHandle` の公開の定義（再公開・variant・field・関数は数えない）は core の文書にちょうど 1 つあり、
#      その完全なパスが core の `execution` モジュールの中であること。core 以外の文書にある・2 件以上・execution の外は違反。
#      0 件は違反にせず record の semaphore_handle_defined=0 で示す。パスが `paths` から引けなければ終了コード 2。
#   G3（組 A・B）名前を `_` で区切って小文字にした語に `submit` を含む公開の関数・メソッドのうち、`wait` という名前の引数を持つものは、
#      その型が `&[ImportedSemaphoreHandle]`（共有参照の slice で、要素が G2 と同じパスの型）であること。違反の reason は
#      not-shared-slice / not-semaphore-handle / outside-execution。`wait` を持たない submit 系は数えるだけで違反にしない。
#      名前が当たった関数の sig が読めない・`wait` の型が object でない・要素の id が引けないは終了コード 2。
#   (3) の欄: 組 A の scanned の末尾に `external_interop_items=<n> semaphore_handle_defs=<n> submit_functions=<n> submit_wait_params=<n>
#      interop_violations=<n>`、組 B の scanned は (1)(2) の欄を持たず `external_interop_items interop_op_names semaphore_handle_defs
#      submit_functions submit_wait_params interop_violations`。record の末尾に `interop_documents ext_interop_checked
#      external_interop_items_total semaphore_handle_defined submit_wait_params_total interop_violations_total`、ok の末尾に `, ext-interop ok`（--interop-json 無しで G1 をかけないときは `, ext-interop skipped`）。
#      違反の行は `violation: crate=<c> features=<f> item=<名前> kind=<種類> check=ext-interop reason=<visible-without-feature|interop-op-without-feature>`、
#      `... check=semaphore-handle reason=<outside-core|duplicate|outside-execution>`、
#      `... item=<関数名> kind=function check=submit-wait reason=<..>`。FAILED の件数は (1)(2)(3) の合計。
#
# 標準出力: 文書ごとの `scanned:`、全部を検査し終えたとき（終了コード 0 と 1）だけ締めの `record:`、合格時の `ok:`。
#   標準エラー: `violation:`・`FAILED:`・`error:`。
#   `record: commit=<rev> documents=<n> public_items_total=<n> public_functions_total=<n> blocking_wait_names_total=<n>`
#   (2) の欄は末尾に足す: scanned に `pipeline_create_functions=<n> pipeline_input_violations=<n>`、
#   record に `pipeline_create_functions_total=<n> pipeline_input_checked=<0|1> pipeline_input_violations_total=<n>`、
#   ok の末尾に `, pipeline input ok`。(2) の違反の行は `violation: crate=<c> features=<f> check=pipeline-input reason=<..>` と
#   `violation: crate=<c> features=<f> item=<名前> kind=function check=pipeline-create reason=no-pipeline-input`。
#   FAILED の件数は (1)(2)(3)(4)(5) の合計。
#
# 内容の (4) の照合の規則（TASK-155 のポインタ。対象は組 A と組 B の JSON）:
#   H1 crate_id が 0 で visibility が public / default のアイテムのうち、inner が function・use・struct・enum・union・trait・
#      trait_alias・type_alias・variant のものの名前（再公開は局所名 use.name も）を、`_` と大文字小文字の切れ目で語に分け
#      （`WebGpuX`・`as_webgpu` は webgpu を含む語の並びになる）、連続する語をつないだ文字列が [webgpu-words] の語に等しければ違反。
#      加えて、大文字だけの語（略語の並び）の中で語が終わる場合も違反にする: つないだ文字列が語で始まり、その手前までの文字列が語より
#      短ければ当たる（`WebGPUX`・`WEBGPUX`・`XWebGPUDevice` を拾う）。小文字を含む語の途中で一致するだけ（`webgpus`・`Webgpus`・`nonwebgpu`）は
#      当てない。const・static・field・module・マクロは数えない（WebGPU の口の非対応を答える値は操作でない）。
#   違反の行は `violation: crate=<c> features=<f> item=<名前> kind=<種類> check=webgpu-name word=<語>`。
#   scanned の末尾に `webgpu_names=<n>`、record の末尾に `webgpu_names_total=<n>`。組 B の JSON にも同じ規則をかけ、
#      組 A で数えた同じ (crate, 名前, 種類, 語) は同じ個数まで引いて、組 A と組 B の和集合で数える
#      （`native-blocking-wait` の裏のアイテムは組 B にだけ現れる）。(4) の対象にならない種類（const・static・field・module・
#      関連型・関連定数・マクロ）は数えない。JSON は流した OS の target で作り、その組で見える面を数える（CI では Linux の `deny` と macOS の `verify-macos` の両方で流す）。
#      外部 crate を指す glob の再公開・解決できない参照先は、組 A・B とも (1) と同じ規則で終了コード 2。
#   commit は JSON を作る経路では ROOT_DIR の HEAD（変更が在れば末尾に `-dirty`）、--json の経路では `-`。
#
# 内容の (5) の照合の規則（TASK-313 のポインタ。対象は 3 回目の `public-api-check.sh --emit-json`〔`--without-feature` なし。
#   `--document-hidden-items` なし〕が作る core・contract の `all-features` の JSON だけ。組 A・B の数えには混ぜない）:
#   crate_id 0・公開の関数・メソッドのうち、`sig.inputs` の型の入れ子の中に core の `SubmitToken`（`paths` で引いた完全なパスの
#   先頭が fandhe_silicon_core で末尾が SubmitToken）を含むもの、および core の `SubmitToken` の impl（blanket・自動 impl を除く）の
#   メソッドで `Self` を受けるものの名前が、[submit-token-ops] の名前に完全一致しなければ違反（部分一致では当てない）。
#   sig の崩れ・型の id が引けないは終了コード 2。一覧にあって JSON に無い名前は違反にしない。
#   出力: scanned の末尾に `submit_token_ops=<n> submit_token_violations=<n>`、record の末尾に
#   `submit_token_checked=<0|1> submit_token_ops_total=<n> submit_token_violations_total=<n>`、ok の末尾に `, submit token ops ok|skipped`、
#   違反は `violation: crate=<c> features=<f> item=<名前> kind=function check=submit-token-op reason=not-allowed`。
#   (5) の検査しないもの: `SubmitToken` を受けない口、名前だけで照合するので一覧と同じ名前の別の口、流した OS の target で外れる面、
#   `#[doc(hidden)]` の公開の口、`SubmitToken` の impl に無い trait の既定の本体だけの `Self` メソッド、
#   exec・upper・wasm-abi の公開面、production の組。
#
# 検査しないもの: 語を含まない名前のブロッキング待ち、完了の通知に非ブロッキングの形があるか、exec・upper の公開面、
#   production から 1 つ外した組以外の feature の組、doc コメント・シグネチャの中の文字列。(2) では、名前に pipeline と
#   生成の語の両方を含まない生成の口、再公開の名前、外部 crate の関数、variant の中身の形、`Wgsl` 以外の variant の有無、
#   生成の関数が実際に WGSL を受け付けるか（実行時の振る舞い）。(3) では、`ExternalInterop` 以外の拡張の trait の名前、4 つの操作以外の
#   名前の拡張の操作（語の照合はしない）、`wait` を持たない submit 系、`submit` の語を含まない名前の待ちを取る口、外した feature の裏に置いた
#   submit の `wait` の形（その feature を外した組で見えるものに限る）、WebGPU 側の実装が実行時に `wait` を空として扱うか。
# ホストの絶対パス・環境変数の値は出力に出さない。ソースを変更しない。Python 3.8 以上の標準ライブラリだけ。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

require_cmd python3 || exit 2
# シェルは入力の値に触れない。値の扱いはすべて Python の中で行う。
exec python3 -I - "${ROOT_DIR}" "$@" <<'PY'
import argparse
import collections
import json
import os
import re
import subprocess
import sys
import tempfile

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)

# 外す feature の名前（public-api-check.sh の production の列にある名前）と、検査する crate の package 名。
# 組 A は (1)(2) 用、組 B は (3) の「ext-interop の裏に閉じている」の確かめ用（2 つを同時に外すと (1) の組が変わるため別々に作る）。
WITHOUT_BLOCKING = "native-blocking-wait"
WITHOUT_INTEROP = "ext-interop"
TARGET_PACKAGES = ("fandhe-silicon-core", "fandhe-silicon-contract")
SECTIONS = ("blocking-words", "webgpu-words", "submit-token-ops")
# 内容の (5)（TASK-313 のポインタ）: 3 回目の JSON（`--without-feature` なし）の組の名前と、引数に受ける型の名前。
ALL_FEATURES = "all-features"
SUBMIT_TOKEN = "SubmitToken"
WORD_GRAMMAR = {"submit-token-ops": r"[a-z_][a-z0-9_]*"}
# 内容の (4) の対象（名前を持つ「操作」と型。const・static・field・module・マクロは数えない）。
WEBGPU_KINDS = ("function", "use", "struct", "enum", "union", "trait", "trait_alias", "type_alias", "variant")
NAME_TOKEN = re.compile(r"[A-Z]+(?![a-z])|[A-Z]?[a-z]+|[0-9]+")
# 内容の (2) の照合の名前（構造の事実なので語の一覧の conf には持たない）。
CORE_CRATE = "fandhe_silicon_core"
PIPELINE_INPUT = "PipelineInput"
REQUIRED_VARIANT = "Wgsl"
PIPELINE_WORDS = ("pipeline",)
CREATE_WORDS = ("create", "build", "compile", "load", "make", "new")
# 内容の (3) の照合の名前（構造の事実なので語の一覧の conf には持たない）。
EXTERNAL_INTEROP = "ExternalInterop"
SEMAPHORE_HANDLE = "ImportedSemaphoreHandle"
HANDLE_PATH = (CORE_CRATE, "execution", SEMAPHORE_HANDLE)
# F1 で、これだけを受ける操作を生成の関数に数えない型の完全なパス（定義の場所）。
NON_CREATING_ARG_PATHS = (
    (CORE_CRATE, "execution", "compute", "PipelineHandle"),
    (CORE_CRATE, "binding", "PipelineLayoutDescriptor"),
)
SUBMIT_WORDS = ("submit",)
WAIT_PARAM = "wait"
INTEROP_OPS = ("export_memory", "import_memory", "export_semaphore", "import_semaphore")


class Misuse(Exception):
    """誤用・前提の不足・読み切れない入力（終了コード 2）。"""


def need(cond, msg):
    if not cond:
        raise Misuse(msg)


def clean(text):
    """出力に出す値から制御文字や想定外の文字を落とす。"""
    return re.sub(r"[^A-Za-z0-9_.:/()-]", "?", str(text))[:80]


def is_int(v):
    return isinstance(v, int) and not isinstance(v, bool)


def load_config(path):
    """語の一覧を読む。書式違反・欠落は Misuse。"""
    try:
        with open(path, encoding="utf-8") as f:
            lines = f.read().splitlines()
    except (OSError, UnicodeDecodeError):
        raise Misuse("cannot read the config file")
    conf = {}
    cur = None
    for raw in lines:
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        m = re.fullmatch(r"\[(.*)\]", line)
        if m:
            need(m.group(1) in SECTIONS, "unknown config section")
            need(m.group(1) not in conf, "duplicate config section")
            cur = m.group(1)
            conf[cur] = []
            continue
        need(cur is not None, "word before the first config section")
        need(re.fullmatch(WORD_GRAMMAR.get(cur, r"[a-z0-9]+"), line) is not None, "malformed word in a config section")
        need(line not in conf[cur], "duplicate word in a config section")
        conf[cur].append(line)
    for sec in SECTIONS:
        need(sec in conf, "missing config section")
        need(conf[sec], "empty config section")
    return conf


def match_words(name, words):
    """名前を `_` で区切って小文字にした語のうち、[blocking-words] に等しいものを返す。"""
    parts = name.lower().split("_")
    return [w for w in words if w in parts]


def name_tokens(name):
    """名前を `_` と大文字小文字の切れ目（`WebGpu`・`WebGPUHandle`）で区切った語の並びを、元の大小のまま返す。"""
    out = []
    for seg in name.split("_"):
        out.extend(NAME_TOKEN.findall(seg))
    return out


def match_webgpu(name, words):
    """[webgpu-words] の語に当たるものを返す。次のどちらかで当てる（部分一致では当てない）。
    (a) 連続する語を小文字でつないだ文字列が語に等しい。
    (b) 語の途中で終わる位置が、大文字だけの語（略語の並び。`WebGPUX` の `GPUX`）の中にある。略語の並びは次の語との
        境界があいまいなので、つないだ文字列が語で始まり、その手前までの文字列は語より短いときも当てる（fail-closed）。
        小文字を含む語の途中で一致するだけ（`webgpus`・`Webgpus`・`nonwebgpu`）は当てない。"""
    toks = name_tokens(name)
    joined = set()
    prefix = set()
    for i in range(len(toks)):
        acc = ""
        for j in range(i, len(toks)):
            before = acc
            acc += toks[j].lower()
            joined.add(acc)
            if toks[j].isalpha() and toks[j].isupper():
                prefix.add((before, acc))
    out = []
    for w in words:
        if w in joined or any(a.startswith(w) and len(b) < len(w) for b, a in prefix):
            out.append(w)
    return out


def webgpu_hits(doc, words):
    """(4) 用に、inspect を通った JSON 1 本から WebGPU の語を名前に含む公開の操作・型を [(名前, 種類, 語)] で返す。
    種類は WEBGPU_KINDS に限る。const・static・field は WebGPU の口の非対応を答える値や部品であり数えない。"""
    hits = []
    for it in doc["index"].values():
        if it["crate_id"] != 0 or it.get("visibility") not in ("public", "default"):
            continue
        inner = it["inner"]
        kind = next((k for k in WEBGPU_KINDS if k in inner), None)
        if kind is None:
            continue
        for nm in item_names(it):
            for w in match_webgpu(nm, words):
                hits.append((clean(nm), kind, clean(w)))
    return hits


def mentions_pipeline_input(node):
    """型・generics の入れ子の中に、パスの最後の区切りが PipelineInput のものがあるか。"""
    if isinstance(node, dict):
        p = node.get("path")
        if isinstance(p, str) and p.split("::")[-1] == PIPELINE_INPUT:
            return True
        return any(mentions_pipeline_input(v) for v in node.values())
    if isinstance(node, list):
        return any(mentions_pipeline_input(v) for v in node)
    return False


def takes_only_non_creating_arg(doc, inputs):
    """self を除く引数がちょうど 1 つで、参照を外した型が `NON_CREATING_ARG_PATHS` の型そのものか。入れ子は探さない。
    id を `paths` で引き、core の定義と確かめられたものだけを真にする（解決できない id・別 crate・形が崩れたものは False）。"""
    rest = []
    for ent in inputs:
        if not (isinstance(ent, list) and len(ent) == 2 and isinstance(ent[0], str)):
            return False
        if ent[0] != "self":
            rest.append(ent[1])
    if len(rest) != 1:
        return False
    t = rest[0]
    while isinstance(t, dict) and isinstance(t.get("borrowed_ref"), dict):
        t = t["borrowed_ref"].get("type")
    rpath = t.get("resolved_path") if isinstance(t, dict) else None
    if not (isinstance(rpath, dict) and is_int(rpath.get("id"))):
        return False
    ent = doc["paths"].get(str(rpath["id"]))
    pth = ent.get("path") if isinstance(ent, dict) else None
    return (isinstance(pth, list) and bool(pth) and all(isinstance(x, str) for x in pth)
            and tuple(pth) in NON_CREATING_ARG_PATHS)


def is_pipeline_create(name):
    parts = name.lower().split("_")
    return any(w in parts for w in PIPELINE_WORDS) and any(w in parts for w in CREATE_WORDS)


def has_non_exhaustive(attrs):
    for a in attrs:
        vals = [a] if isinstance(a, str) else list(a.values()) if isinstance(a, dict) else []
        for v in vals:
            if isinstance(v, str) and v.strip() in ("non_exhaustive", "#[non_exhaustive]"):
                return True
    return False


def evaluate_pipeline_enum(doc, item):
    """core の文書にある PipelineInput の定義 1 件を E1・E2 で判定し、違反の reason の一覧を返す。"""
    inner = item["inner"]
    if "enum" not in inner:
        return ["not-enum"]
    reasons = []
    attrs = item.get("attrs")
    need(isinstance(attrs, list), "malformed attrs on PipelineInput")
    if not has_non_exhaustive(attrs):
        reasons.append("not-non-exhaustive")
    en = inner["enum"]
    need(isinstance(en, dict) and isinstance(en.get("variants"), list), "malformed variants on PipelineInput")
    names = []
    for vid in en["variants"]:
        v = doc["index"].get(str(vid))
        need(
            isinstance(v, dict) and isinstance(v.get("inner"), dict) and "variant" in v["inner"],
            "unresolved variant id on PipelineInput")
        names.append(v.get("name"))
    if REQUIRED_VARIANT not in names:
        reasons.append("no-wgsl")
    return reasons


def inspect(doc, words):
    """JSON 1 本を検査して (crate 名, format_version, 公開アイテム数, 公開の関数数, 違反の一覧,
    PipelineInput の定義の一覧, パイプライン生成の関数の (名前, 入力を持つか) の一覧) を返す。"""
    need(isinstance(doc, dict), "top level is not an object")
    for k in ("index", "paths", "external_crates"):
        need(isinstance(doc.get(k), dict), "missing or malformed '%s'" % k)
    need("root" in doc, "missing 'root'")
    need(doc.get("includes_private") is False, "includes_private is not false")
    fv = doc.get("format_version")
    need(is_int(fv), "format_version is not an integer")
    root = doc["index"].get(str(doc["root"]))
    need(
        isinstance(root, dict) and root.get("crate_id") == 0 and is_int(root.get("crate_id"))
        and isinstance(root.get("inner"), dict) and isinstance(root.get("name"), str),
        "malformed root item")
    for it in doc["index"].values():
        need(isinstance(it, dict) and is_int(it.get("crate_id")), "index item lacks integer crate_id")

    public = 0
    functions = 0
    hits = []
    pdefs = []
    pfuncs = []
    for it in doc["index"].values():
        if it["crate_id"] != 0 or it.get("visibility") not in ("public", "default"):
            continue
        public += 1
        inner = it.get("inner")
        need(isinstance(inner, dict), "public item lacks 'inner'")
        names = []
        if isinstance(it.get("name"), str):
            names.append(it["name"])
        kind = None
        if it.get("name") == PIPELINE_INPUT and not any(k in inner for k in ("use", "variant", "function", "struct_field")):
            pdefs.append(it)
        if "function" in inner:
            kind = "function"
            functions += 1
            nm = it.get("name")
            if isinstance(nm, str) and is_pipeline_create(nm):
                fn = inner["function"]
                sig = fn.get("sig") if isinstance(fn, dict) else None
                need(
                    isinstance(sig, dict) and isinstance(sig.get("inputs"), list),
                    "pipeline-creating function lacks a valid sig")
                if not takes_only_non_creating_arg(doc, sig["inputs"]):
                    ok = mentions_pipeline_input(sig["inputs"]) or mentions_pipeline_input(fn.get("generics"))
                    pfuncs.append((clean(nm), ok))
        elif isinstance(inner.get("use"), dict):
            kind = "use"
            if isinstance(inner["use"].get("name"), str):
                names.append(inner["use"]["name"])
            if inner["use"].get("is_glob") is True:
                # glob の再公開は use.name が `*` で名前を照合できない。参照先が同じ crate の中なら
                # その中のアイテムを直接数えるので足りる。外部 crate や解決できない参照先は、
                # 禁止名の公開を見落とさないよう成功扱いにせず止める（fail-closed）。
                target = doc["index"].get(str(inner["use"].get("id")))
                need(
                    isinstance(target, dict) and target.get("crate_id") == 0,
                    "glob re-export target is external or unresolved")
        if kind is None:
            continue
        # 非 glob の再公開は name と use.name が同じ局所名になる。1 件の再公開を 2 回数えない。
        for nm in dict.fromkeys(names):
            for w in match_words(nm, words):
                hits.append((clean(nm), kind, clean(w)))
    need(public >= 1, "no public items found")
    return root["name"], fv, public, functions, hits, pdefs, pfuncs


def item_names(it):
    """アイテムの名前と、再公開の局所名（use.name）。重複は 1 つにまとめる。"""
    names = []
    if isinstance(it.get("name"), str):
        names.append(it["name"])
    inner = it["inner"]
    if isinstance(inner.get("use"), dict) and isinstance(inner["use"].get("name"), str):
        names.append(inner["use"]["name"])
    return list(dict.fromkeys(names))


def wait_param_reason(doc, wait_type):
    """submit 系の関数の `wait` 引数の型を判定し、違反の reason（形が合えば None）を返す。
    合う形は `&[ImportedSemaphoreHandle]`（共有参照の slice で、要素が core の execution の型）。"""
    need(isinstance(wait_type, dict), "submit function lacks a valid sig")
    ref = wait_type.get("borrowed_ref")
    if not isinstance(ref, dict) or ref.get("is_mutable") is not False:
        return "not-shared-slice"
    target = ref.get("type")
    if not isinstance(target, dict) or "slice" not in target:
        return "not-shared-slice"
    elem = target["slice"]
    rpath = elem.get("resolved_path") if isinstance(elem, dict) else None
    if not isinstance(rpath, dict) or not isinstance(rpath.get("path"), str) \
            or rpath["path"].split("::")[-1] != SEMAPHORE_HANDLE:
        return "not-semaphore-handle"
    resolved = resolve_path(doc, rpath.get("id"), "unresolved wait parameter type")
    return None if resolved == HANDLE_PATH else "outside-execution"


def resolve_path(doc, iid, msg):
    """`paths` から id の完全なパスを引く。引けなければ Misuse（成功扱いにしない）。"""
    ent = doc["paths"].get(str(iid)) if is_int(iid) else None
    need(isinstance(ent, dict) and isinstance(ent.get("path"), list)
        and all(isinstance(x, str) for x in ent["path"]), msg)
    return tuple(ent["path"])


def inspect_interop(doc):
    """(3) 用に、inspect を通った JSON 1 本から次を集める。
    (ExternalInterop のアイテム [(名前, 種類)], 拡張の操作の名前 [(名前, 種類)],
    ImportedSemaphoreHandle の定義 [アイテム], submit 系の関数の数, wait 引数の判定 [(関数名, reason|None)])。"""
    ext, ops, hdefs, wait_results = [], [], [], []
    submits = 0
    for it in doc["index"].values():
        if it["crate_id"] != 0 or it.get("visibility") not in ("public", "default"):
            continue
        inner = it["inner"]
        names = item_names(it)
        is_use = isinstance(inner.get("use"), dict)
        is_fn = "function" in inner
        kind = "use" if is_use else "function" if is_fn else clean(next(iter(inner), "item"))
        if EXTERNAL_INTEROP in names:
            ext.append((clean(EXTERNAL_INTEROP), kind))
        if is_use or is_fn:
            for nm in names:
                if nm in INTEROP_OPS:
                    ops.append((clean(nm), kind))
        if it.get("name") == SEMAPHORE_HANDLE and not any(
                k in inner for k in ("use", "variant", "function", "struct_field")):
            hdefs.append(it)
        nm = it.get("name")
        if is_fn and isinstance(nm, str) and any(w in SUBMIT_WORDS for w in nm.lower().split("_")):
            submits += 1
            fn = inner["function"]
            sig = fn.get("sig") if isinstance(fn, dict) else None
            need(isinstance(sig, dict) and isinstance(sig.get("inputs"), list),
                    "submit function lacks a valid sig")
            for ent in sig["inputs"]:
                need(isinstance(ent, list) and len(ent) == 2 and isinstance(ent[0], str),
                        "submit function lacks a valid sig")
                if ent[0] == WAIT_PARAM:
                    wait_results.append((clean(nm), wait_param_reason(doc, ent[1])))
    return ext, ops, hdefs, submits, wait_results


def mentions_submit_token(doc, node):
    """型の入れ子の中に、core の `SubmitToken` に解決される resolved_path があるか。解決できない id は Misuse。"""
    if isinstance(node, dict):
        rp = node.get("resolved_path")
        if isinstance(rp, dict) and is_int(rp.get("id")):
            if is_submit_token_id(doc, rp["id"]):
                return True
        return any(mentions_submit_token(doc, v) for v in node.values())
    if isinstance(node, list):
        return any(mentions_submit_token(doc, v) for v in node)
    return False


def is_submit_token_id(doc, iid):
    """id が core の `SubmitToken` を指すか。`paths` に無ければ局所の `index` を引き、どちらにも無ければ Misuse。"""
    ent = doc["paths"].get(str(iid))
    if isinstance(ent, dict):
        need(isinstance(ent.get("path"), list) and all(isinstance(x, str) for x in ent["path"]),
                "unresolved type id in a function signature")
        pth = ent["path"]
        return bool(pth) and pth[0] == CORE_CRATE and pth[-1] == SUBMIT_TOKEN
    local = doc["index"].get(str(iid))
    need(isinstance(local, dict), "unresolved type id in a function signature")
    return False


def mentions_self(node):
    """型の入れ子の中に `Self`（`self`・`&self` の型）があるか。"""
    if isinstance(node, dict):
        return node.get("generic") == "Self" or any(mentions_self(v) for v in node.values())
    if isinstance(node, list):
        return any(mentions_self(v) for v in node)
    return False


def fn_inputs(item):
    """関数アイテムの `sig.inputs`（[名前, 型] の並び）を返す。崩れていれば Misuse。"""
    fn = item["inner"]["function"]
    sig = fn.get("sig") if isinstance(fn, dict) else None
    need(isinstance(sig, dict) and isinstance(sig.get("inputs"), list), "function lacks a valid sig")
    for ent in sig["inputs"]:
        need(isinstance(ent, list) and len(ent) == 2 and isinstance(ent[0], str), "function lacks a valid sig")
    return sig["inputs"]


def inspect_submit_token(doc):
    """(5) 用に、inspect を通った JSON 1 本から `SubmitToken` を受ける公開の関数・メソッドの名前の並びを返す。
    引数の型に SubmitToken を含むものと、SubmitToken の impl（blanket・自動 impl を除く）の中で `Self` を受けるメソッドを数える。"""
    out = []
    seen = set()
    for it in doc["index"].values():
        if it["crate_id"] != 0 or it.get("visibility") not in ("public", "default"):
            continue
        inner = it["inner"]
        if "function" in inner:
            nm = it.get("name")
            need(isinstance(nm, str), "function lacks a name")
            if it.get("id") not in seen and mentions_submit_token(doc, fn_inputs(it)):
                out.append(clean(nm))
                seen.add(it.get("id"))
        elif isinstance(inner.get("impl"), dict):
            imp = inner["impl"]
            if imp.get("blanket_impl") is not None or imp.get("is_synthetic") is True:
                continue
            target = imp.get("for")
            if not mentions_submit_token(doc, target):
                continue
            items = imp.get("items")
            need(isinstance(items, list), "malformed impl items")
            for mid in items:
                m = doc["index"].get(str(mid))
                if not isinstance(m, dict) or "function" not in m.get("inner", {}) or m.get("id") in seen:
                    continue
                if mentions_self(fn_inputs(m)):
                    need(isinstance(m.get("name"), str), "function lacks a name")
                    out.append(clean(m["name"]))
                    seen.add(m.get("id"))
    return out


def run_token(inputs, allowed):
    """(5) を JSON 1 本ずつにかけ、(口の数, 違反の数) の合計を返す。出力は scanned と violation の行。"""
    ops_total = viol_total = 0
    for _crate, label, path in inputs:
        doc = load_json(path)
        name, fv, public, _f, _h, _pd, _pf = inspect(doc, [])
        names = inspect_submit_token(doc)
        bad = [n for n in names if n not in allowed]
        print("scanned: crate=%s features=%s format_version=%d public_items=%d submit_token_ops=%d submit_token_violations=%d"
              % (clean(name), clean(label), fv, public, len(names), len(bad)))
        for n in bad:
            print("violation: crate=%s features=%s item=%s kind=function check=submit-token-op reason=not-allowed"
                  % (clean(name), clean(label), n), file=sys.stderr)
        ops_total += len(names)
        viol_total += len(bad)
    return ops_total, viol_total


def _git(root, args):
    env = dict(os.environ, GIT_OPTIONAL_LOCKS="0")
    try:
        done = subprocess.run(
            ["git"] + args, cwd=root, env=env, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=False, timeout=60)
    except (OSError, subprocess.TimeoutExpired):
        return None
    if done.returncode != 0:
        return None
    return done.stdout.decode("utf-8", "replace")


def source_commit(root):
    """記録に載せる HEAD のコミット（変更が在れば -dirty）。取れなければ Misuse。"""
    rev = _git(root, ["rev-parse", "--verify", "HEAD^{commit}"])
    sha = rev.strip() if rev is not None else ""
    need(re.fullmatch(r"[0-9a-f]{40}([0-9a-f]{24})?", sha) is not None, "cannot resolve the source commit")
    st = _git(root, ["status", "--porcelain", "--untracked-files=normal", "--ignore-submodules=all"])
    need(st is not None, "cannot resolve the source commit")
    return sha + ("-dirty" if st.strip() else "")


def emit_docs(root, tmp, without):
    """public-api-check.sh --emit-json --without-feature <without> で JSON を作り、対象 crate の (crate, 組, パス) を返す。
    without が None のときは `--without-feature` を付けず、`all-features` の組だけを採る（内容の (5)）。"""
    script = os.path.join(root, "scripts", "public-api-check.sh")
    cmd = ["bash", script, "--emit-json", tmp] + ([] if without is None else ["--without-feature", without])
    try:
        done = subprocess.run(
            cmd,
            cwd=root, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=None, check=False)
    except OSError:
        raise Misuse("cannot run public-api-check.sh")
    need(done.returncode == 0, "public-api-check.sh --emit-json failed")
    found = {}
    for line in done.stdout.decode("utf-8", "replace").splitlines():
        m = re.fullmatch(r"emitted: crate=(\S+) features=(\S+) file=([A-Za-z0-9_.-]+\.json)", line)
        if m and m.group(1) in TARGET_PACKAGES and (without is not None or m.group(2) == ALL_FEATURES):
            need(m.group(1) not in found, "duplicate emitted document")
            found[m.group(1)] = (m.group(1), m.group(2), os.path.join(tmp, m.group(3)))
    # 片方でも欠けたまま合格にしない（fail-closed）。
    need(all(p in found for p in TARGET_PACKAGES), "core and contract documents were not both emitted")
    return [found[p] for p in TARGET_PACKAGES]


def load_json(path):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, UnicodeDecodeError, ValueError):
        raise Misuse("cannot read JSON input")


def run_docs(inputs, words, mode, wwords=(), seen=None):
    """文書ごとに規則をかける。mode "A" は (1)(2) と G2・G3、mode "B"（ext-interop を外した組）は G1・G2・G3。"""
    total = {"public": 0, "functions": 0, "hits": 0, "pcreate": 0, "pchecked": 0, "pviol": 0,
            "ei": 0, "handle_core": 0, "waits": 0, "iviol": 0, "wviol": 0, "wkeys": collections.Counter()}
    results = []
    for _crate, label, path in inputs:
        doc = load_json(path)
        name, fv, public, functions, hits, pdefs, pfuncs = inspect(doc, words)
        ext, ops, hdefs, submits, waits = inspect_interop(doc)
        whits = webgpu_hits(doc, wwords)
        # 組 B では、組 A で数えた同じ (crate, 名前, 種類, 語) を同じ個数まで引き、B にだけある分を数える（和集合）。
        remaining = collections.Counter(seen) if seen is not None else collections.Counter()
        fresh = []
        for h in whits:
            key = (clean(name), h[0], h[1], h[2])
            if remaining[key] > 0:
                remaining[key] -= 1
            else:
                fresh.append(h)
        whits = fresh
        total["wkeys"].update((clean(name), h[0], h[1], h[2]) for h in whits)
        # (2) の違反を、この文書に属するものとして集める（(行に出す属性, 理由) の並び）。mode B では (1)(2) をかけない。
        pv = []
        if mode == "A":
            for fname, ok in pfuncs:
                if not ok:
                    pv.append(("pipeline-create", fname, "no-pipeline-input"))
            if name == CORE_CRATE:
                total["pchecked"] = 1
                if not pdefs:
                    pv.append(("pipeline-input", None, "missing"))
                elif len(pdefs) > 1:
                    pv.append(("pipeline-input", None, "duplicate"))
                else:
                    for reason in evaluate_pipeline_enum(doc, pdefs[0]):
                        pv.append(("pipeline-input", None, reason))
            elif pdefs:
                pv.append(("pipeline-input", None, "outside-core"))
        else:
            hits = []
        # (3) の違反（(check, 項目名|None, 種類, reason) の並び）。
        iv = []
        if mode == "B":
            for nm, kind in ext:
                iv.append(("ext-interop", nm, kind, "visible-without-feature"))
            for nm, kind in ops:
                iv.append(("ext-interop", nm, kind, "interop-op-without-feature"))
        if name != CORE_CRATE:
            for _ in hdefs:
                iv.append(("semaphore-handle", None, None, "outside-core"))
        elif len(hdefs) > 1:
            iv.append(("semaphore-handle", None, None, "duplicate"))
        elif len(hdefs) == 1:
            got = resolve_path(doc, hdefs[0].get("id"), "unresolved path for " + SEMAPHORE_HANDLE)
            if got != HANDLE_PATH:
                iv.append(("semaphore-handle", None, None, "outside-execution"))
        for fname, reason in waits:
            if reason is not None:
                iv.append(("submit-wait", fname, "function", reason))
        results.append((name, label, fv, public, functions, hits, len(pfuncs), pv,
                        len(ext), len(ops), len(hdefs), submits, len(waits), iv, whits))
    for (name, label, fv, public, functions, hits, pcreate, pv,
        n_ext, n_ops, n_hdefs, submits, n_waits, iv, whits) in results:
        if mode == "A":
            print("scanned: crate=%s features=%s format_version=%d public_items=%d public_functions=%d blocking_wait_names=%d"
                  " pipeline_create_functions=%d pipeline_input_violations=%d"
                  " external_interop_items=%d semaphore_handle_defs=%d submit_functions=%d submit_wait_params=%d"
                  " interop_violations=%d webgpu_names=%d"
                  % (clean(name), clean(label), fv, public, functions, len(hits), pcreate, len(pv),
                    n_ext, n_hdefs, submits, n_waits, len(iv), len(whits)))
        else:
            print("scanned: crate=%s features=%s format_version=%d public_items=%d external_interop_items=%d"
                  " interop_op_names=%d semaphore_handle_defs=%d submit_functions=%d submit_wait_params=%d"
                  " interop_violations=%d webgpu_names=%d"
                  % (clean(name), clean(label), fv, public, n_ext, n_ops, n_hdefs, submits, n_waits, len(iv), len(whits)))
        for item, kind, word in hits:
            print("violation: crate=%s features=%s item=%s kind=%s word=%s"
                  % (clean(name), clean(label), item, kind, word), file=sys.stderr)
        for item, kind, word in whits:
            print("violation: crate=%s features=%s item=%s kind=%s check=webgpu-name word=%s"
                  % (clean(name), clean(label), item, kind, word), file=sys.stderr)
        for check, item, reason in pv:
            if item is None:
                print("violation: crate=%s features=%s check=%s reason=%s"
                      % (clean(name), clean(label), check, reason), file=sys.stderr)
            else:
                print("violation: crate=%s features=%s item=%s kind=function check=%s reason=%s"
                      % (clean(name), clean(label), item, check, reason), file=sys.stderr)
        for check, item, kind, reason in iv:
            if item is None:
                print("violation: crate=%s features=%s check=%s reason=%s"
                      % (clean(name), clean(label), check, reason), file=sys.stderr)
            else:
                print("violation: crate=%s features=%s item=%s kind=%s check=%s reason=%s"
                      % (clean(name), clean(label), item, kind, check, reason), file=sys.stderr)
        total["public"] += public
        total["functions"] += functions
        total["hits"] += len(hits)
        total["pcreate"] += pcreate
        total["pviol"] += len(pv)
        total["ei"] += n_ext
        total["waits"] += n_waits
        total["iviol"] += len(iv)
        total["wviol"] += len(whits)
        if mode == "A" and name == CORE_CRATE:
            total["handle_core"] += n_hdefs
    return total


def main():
    root = sys.argv[1]
    parser = argparse.ArgumentParser(prog="public-api-webgpu-check.sh")
    parser.add_argument("--config", required=True, metavar="PATH")
    parser.add_argument("--json", nargs="+", metavar="PATH")
    parser.add_argument("--interop-json", nargs="+", metavar="PATH")
    parser.add_argument("--token-json", nargs="+", metavar="PATH")
    args = parser.parse_args(sys.argv[2:])
    need(args.interop_json is None or args.json is not None, "--interop-json requires --json")
    need(args.token_json is None or args.json is not None, "--token-json requires --json")

    conf = load_config(args.config)
    words = conf["blocking-words"]
    wwords = conf["webgpu-words"]
    token_ops = conf["submit-token-ops"]
    if args.json is not None:
        commit = "-"
        inputs = [("-", "-", p) for p in args.json]
        total = run_docs(inputs, words, "A", wwords)
        b_inputs = [("-", "-", p) for p in (args.interop_json or [])]
        btotal = run_docs(b_inputs, words, "B", wwords, total["wkeys"]) if b_inputs else None
        t_inputs = [("-", "-", p) for p in (args.token_json or [])]
        t_ops, t_viol = run_token(t_inputs, token_ops) if t_inputs else (0, 0)
    else:
        commit = source_commit(root)
        with tempfile.TemporaryDirectory() as tmp:
            os.mkdir(os.path.join(tmp, "a"))
            os.mkdir(os.path.join(tmp, "b"))
            inputs = emit_docs(root, os.path.join(tmp, "a"), WITHOUT_BLOCKING)
            b_inputs = emit_docs(root, os.path.join(tmp, "b"), WITHOUT_INTEROP)
            total = run_docs(inputs, words, "A", wwords)
            btotal = run_docs(b_inputs, words, "B", wwords, total["wkeys"])
            os.mkdir(os.path.join(tmp, "t"))
            t_inputs = emit_docs(root, os.path.join(tmp, "t"), None)
            t_ops, t_viol = run_token(t_inputs, token_ops)

    wviol = total["wviol"] + (btotal["wviol"] if btotal else 0)
    iviol = total["iviol"] + (btotal["iviol"] if btotal else 0)
    print("record: commit=%s documents=%d public_items_total=%d public_functions_total=%d blocking_wait_names_total=%d"
          " pipeline_create_functions_total=%d pipeline_input_checked=%d pipeline_input_violations_total=%d"
          " interop_documents=%d ext_interop_checked=%d external_interop_items_total=%d semaphore_handle_defined=%d"
          " submit_wait_params_total=%d interop_violations_total=%d webgpu_names_total=%d"
          " submit_token_checked=%d submit_token_ops_total=%d submit_token_violations_total=%d"
          % (commit, len(inputs), total["public"], total["functions"], total["hits"],
              total["pcreate"], total["pchecked"], total["pviol"],
              len(b_inputs), 1 if btotal else 0, total["ei"], total["handle_core"], total["waits"], iviol, wviol,
              1 if t_inputs else 0, t_ops, t_viol))
    failed = total["hits"] + total["pviol"] + iviol + wviol + t_viol
    if failed:
        print("FAILED: %d item(s)" % failed, file=sys.stderr)
        return 1
    print("ok: %d public API document(s) checked, no blocking-wait names, pipeline input ok, ext-interop %s, submit token ops %s"
          % (len(inputs), "ok" if btotal else "skipped", "ok" if t_inputs else "skipped"))
    return 0


try:
    sys.exit(main())
except Misuse as e:
    print("error: %s" % e, file=sys.stderr)
    sys.exit(2)
except SystemExit:
    raise
except Exception as e:  # 想定外は違反(1)と読ませない
    print("error: unexpected %s" % type(e).__name__, file=sys.stderr)
    sys.exit(2)
PY
