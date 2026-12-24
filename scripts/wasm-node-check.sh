#!/usr/bin/env bash
# wasm32 の .wasm を wasm-bindgen の glue 越しに Node で呼び、結果をネイティブの参照と照合する土台
# （spec TASK-22 のポインタ）。行ごとに match（一致）・mismatch（不一致）・not-run（未実施）を出す。
# 呼び出し元: `make wasm-node-check`（直接実行も可）。CI では `wasm-arm64` ジョブが呼ぶ（回帰テストは
# `make test-wasm-node-check`＝scripts/test-wasm-node-check.sh。CI の test-hooks ジョブが呼ぶ）。
#
# 使い方: scripts/wasm-node-check.sh [--wasm <path>] [--wasm-simd128 <path>] [--cases <path>] [--output-dir <dir>]
#   [--record-dir <dir> --record-combination <name>]
#        scripts/wasm-node-check.sh --recount <dir> [--expect-cases <path>]
#   --wasm  既にある scalar の .wasm を使う（cargo を呼ばない）。省略時は行が使うビルドだけを
#           `-p wasm-glue --features stub-flow,operand-check` で --profile wasm-size でビルドする（simd128 は +simd128 と別の target ディレクトリ）。
#           渡す .wasm が feature なしのビルドなら、固定の行 stub_flow_f32・operand_check_words は呼び出しの失敗として mismatch になる
#   --wasm-simd128 既にある simd128 の .wasm（TASK-994）。どちらかの口を渡したら cargo でビルドしない
#   --cases 照合の入力の JSON（既定: wasm/node/cases.json）
#   --output-dir 選んだときだけ、native-scalar の生成の行の保存の形（manifest・入力・参照・wasm の出力・outputs.json）
#           を <dir> へ新しく書く（TASK-994。書き出し先の規則は --record-dir と同じ。
#           加えて空のディレクトリに限り、--record-dir とは別のディレクトリであること。
#           native-scalar の生成の行が無い入力では終了コード 2）
#   --recount 保存の形のディレクトリだけから件数を数え直して `recount:` の行を出す（TASK-994。ほかの口とは併用できない。
#           python3 だけを要り、node・wasm-bindgen・cargo は要らない。終了コード 0 全行の件数が 0・1 件数が 0 でない行か
#           比べなかった行がある・2 誤用・読めない・形の不正・sha256 の違い）
#   --expect-cases <path> --recount と組でだけ渡せる。入力の JSON（--cases と同じ形）の native-scalar の生成の行と欄 `cases`
#           （ケースごとの kind・dims）を期待として、保存の形の行の集合（id・export・build・case）と manifest のケースの
#           集合・種類・寸法が一致しなければ終了コード 2。欄 `simd_sum_order_differs` を持つケースの simd128 の gemm_simd の行は
#           max-abs が 0 なら不一致（`recount-flat:` の行・終了コード 1）。渡さなければ保存の形の中の値だけで数える
#   --record-dir / --record-combination  選んだときだけ、行の結果を試験の枠の記録の部品
#           （`<行の id>.<組み合わせ>.json`）として <dir> へ書く（必ず組で渡す。既定なし）。<dir> は既存のディレクトリで、
#           ファイルは新しく作る（上書きしない）。記録は本リポに置かず、パスは引数で受ける
# 終了コード: 0 全行 match / 1 mismatch か not-run がある・行が 0 件 / 2 誤用・前提の不足（node と
#   wasm-bindgen の CLI の版違いを含む）・入力や結果が不正・Node の実行が失敗・部品の書き出しの失敗
#
# 役割の分担: wasm/node/run-glue.cjs は glue を呼んで f32 のビット列を書き出すだけで、判定は持たない。
# 判定は本スクリプトの python3（標準ライブラリだけ・-I）にあり、入力の値をシェルに展開しない。
# 行は 2 つの形（TASK-994）。固定の行（export は roundtrip_f32・detect_isa_bits・stub_flow_f32・operand_check_words。値は行に書く）と、生成の行
# （export は gemm_scalar・gemm_simd・topk_scalar・topk_simd・elementwise_scalar・elementwise_simd。値は host 側の道具 `wasm-parity-host gen` が作る入力と
# ネイティブの参照で、ケースの種類ごとの単位〔gemm・elementwise は 4 バイトの語・topk は 8 バイトの 1 件〕で完全一致に比べて件数を出す。
# 種類の表は KINDS。行の export の種類と case の種類が違えば終了コード 2。TASK-996）。
# 固定の行の擬似 export reject_*（TASK-2460）は、値でなく長さと寸法の語を受け、[戻りの語, 番兵から変わった out の語の数] の 2 語を返す。
# 参照は「戻りが 1・変わった語が 0」だけを受け、語の数か参照が違えば終了コード 2。
# 連鎖の種類 chain（TASK-1000）: 擬似 export chain_gemm_simd_topk_simd は gemm_simd（n=1）の出力を topk_simd へ渡し、topk の出力を書く。
# 行の判定は実行の成功と出力の長さだけ。`chain: <行> slots=<n>/<k> set-diff=<n> score-bits=<n>/<k>` は記録で、判定と終了コードに関わらない
# （数え直しも `recount-chain:` と同じ `chain:` の行を出す）。
# KINDS の t1 の組（gemm の gemm_simd・simd128 と、特殊値の入力の 2 種類の 4 組）は完全一致でなく T1 の閾値で語ごとに比べ、`t1: <行> max-abs=… max-rel=… abs-over=… rel-over=…`
# の行を出す（TASK-995。出すだけで判定には関わらない）。
# KINDS の cpu の欄（CPU 参照のファイルの鍵）を持つ種類は、wasm の出力を CPU 参照とも T1 の閾値で比べ、不一致があれば行は mismatch
# （`row:` の detail は `cpu-reference mismatches <件数>/<n>`）。`cpu-count: <行> mismatches=… n=…` と、数え直しの
# `recount-cpu:` の行を出す（TASK-999）。
# KINDS の bits の欄（(export, build) の組と参照のファイルの鍵）を持つ種類は、その組の行の wasm の出力を、その参照と語ごとの
# ビットで直に比べ、不一致があれば行は mismatch。`row:` の detail は優先順で 1 つだけ出し、通常の参照の比べの不一致
# （`mismatches <件数>/<n>`）、CPU 参照の比べの不一致（`cpu-reference mismatches <件数>/<n>`）の後で、どちらも 0 のときだけ
# `bits-reference mismatches <件数>/<n>`。`bits-count: <行> mismatches=… n=…` と、数え直しの `recount-bits:` の行を出す。
# T1 の閾値で比べない組の bits の参照は native-scalar の参照と sha256 が同じでなければならず、違えば manifest の不正として
# 終了コード 2。T1 の閾値で比べる組の bits の参照は native-scalar の参照と sha256 が違わなければならず、同じなら同じく
# 終了コード 2（数え直しも同じ照らしを通る）（TASK-2447）。
# topk のケースがあるときは `nonfinite: <ケース> input=<件数> output=<件数>` の行を出す（指数部が全部 1 の語の数。
# 出すだけで判定と終了コードには関わらない）。
# elementwise・elementwise-special のケースがあるときは `input-special: <ケース> nan=<件数> inf=<件数> zero=<件数>` の行を出す（入力の語の
# NaN・Inf・±0 の数。TASK-997。出すだけで判定には関わらない）。行の build（scalar・simd128）でどちらの glue を呼ぶかを選ぶ。
# 行の参照の出どころは必須の欄 reference_source（fixed＝固定値 / native-neon＝ネイティブの NEON /
# native-scalar＝ネイティブの scalar 版）で、
# 欠け・未知の値は終了コード 2。出どころをこの環境で作れない行（固定の行の native-neon と、manifest のケースに native_neon_file が無い
# 生成の行の native-neon。後者は KINDS の optional の 2 つの鍵が在るときだけ、そのファイルと T1 の閾値で比べ、TASK-995。
# 要素ごと演算（elementwise）の native-neon の行は、参照が native-scalar のファイルと語ごとのビットで同じかも直に比べ、
# `neon-count: <行> mismatches=… n=…` の行を出す（不一致があれば行は mismatch。`row:` の detail は `native-neon mismatches <件数>/<n>`。
# 数え直しの `recount` には出さない。TASK-997）。
# 比べる相手のあるケースで simd_sum_order_differs が真かつ参照が native-scalar のファイルと同じ sha256 なら
# `mismatch (native-neon equals native-scalar)`）は
# `not-run (reference-unavailable)`、作れる出どころで参照（reference）が無い行は `not-run (reference-missing)` にする。
# どちらも一致扱いにしない。出どころを先に見る。TASK-23 のラベルへの写しは crates/core/src/rerun/reference.rs（TASK-29）。
# 保存と数え直し（TASK-994）: native-scalar の生成の行が 1 行以上ある実行は、判定のあと作業の一時ディレクトリに保存の形を
# 作り、同じ関数（recount_form）で保存の形だけから数え直して判定の件数と突き合わせる（違えば終了コード 2）。
# `recount:` の行は比べた行、`recount-uncompared:` の行は比べなかった行（呼び出しの失敗・語の数の違い）。
# 部品の書き出し（TASK-29 の追加の葉）: 判定のあと、標準出力へ印字する前に python3 の中で書く。書けなければ
# row・summary を出さずに終了コード 2 にする。行の状態から枠のラベルへの写し（ROW_LABELS）と組み合わせ → 機材の表
# （COMBINATIONS）は目印の間に置き、crates/core/tests/rerun_node_record.rs が RowState・MachineCombination と
# 突き合わせる。部品の形は RecordPart::to_json と同じ。mismatch の詳細（自由な文）は部品に入れない。
# ネットワークは使わない・npm パッケージは足さない。
# 生成物（glue・結果）は mktemp -d の一時ディレクトリにだけ出し、終了時に消す。
# bash 3.2 互換（mapfile・連想配列・空配列の "${arr[@]}" を使わない）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

# 要求する Node の版（宣言点はここ 1 か所）。wasm-bindgen の CLI の版は wasm/crates/glue/Cargo.toml から読む。
NODE_EXPECTED="v24.13.0"
GLUE_MANIFEST="${ROOT_DIR}/wasm/crates/glue/Cargo.toml"
NODE_SCRIPT="${ROOT_DIR}/wasm/node/run-glue.cjs"
USAGE="usage: $(basename "$0") [--wasm <path>] [--wasm-simd128 <path>] [--cases <path>] [--output-dir <dir>] [--record-dir <dir> --record-combination <name>] | --recount <dir> [--expect-cases <cases.json>]"

# 相対パスは呼び出し元の cwd 基準で絶対パスにする（後でリポジトリルートへ cd しても同じファイルを指させる）。
abspath() {
  case "$1" in
    /*) printf '%s\n' "$1" ;;
    *) printf '%s/%s\n' "${PWD}" "$1" ;;
  esac
}

# 入力の検査と判定（固定の文字列。入力のパスは引数で渡し、値はシェルに触れさせない）。
# 引数: validate <cases> <outdir|-> [dir combo] / inputs <cases> <dir> / judge <cases> <results> <inputs|-> <outputs> <saved> <outdir|-> [dir combo] / recount <dir>。終了コード 0 / 1（judge の不一致・未実施・行 0 件）/ 2（入力が不正）。
read -r -d '' PY_CODE <<'PY' || true
import hashlib
import json
import math
import os
import re
import stat
import struct
import sys

HEX = re.compile(r"[0-9a-f]{8}\Z")
ID = re.compile(r"[a-z0-9][a-z0-9-]{0,63}\Z")
# 長さの合わない入力の固定の行の擬似 export → 入力の語の数（TASK-2460）。参照は REJECT_REFERENCE だけを受ける。
REJECT_EXPORTS = {"reject_gemm_scalar": 6, "reject_gemm_simd": 6, "reject_elementwise_scalar": 3, "reject_elementwise_simd": 3}
REJECT_REFERENCE = ["00000001", "00000000"]
FIXED_EXPORTS = ("roundtrip_f32", "detect_isa_bits", "stub_flow_f32", "operand_check_words") + tuple(REJECT_EXPORTS)
# T1 の閾値（TASK-995）。要素ごとに、相対が T1_RELATIVE 未満か絶対が T1_ABSOLUTE 未満なら一致（厳密な `<`・誤差は f64）。
# 共通の道具の `T1` と同じ値で、閾値で比べる行（KINDS の t1 の欄）の判定と `t1:` の行だけが読む。引数・環境変数・入力では変えない。
# BEGIN t1-thresholds
T1_RELATIVE = 1e-3
T1_ABSOLUTE = 1e-5
# END t1-thresholds
# ケースの種類ごとの性質の表（TASK-994・TASK-996）。種類を足すときはこの表に 1 項を足し、新しい export を持つ種類は run-glue.cjs の許可表にも足す。
# keys: manifest のケースの鍵の完全一致 / dims: 寸法の鍵（規則は zero_dims と dims_ok） / zero_dims: 真なら寸法は 0 以上で少なくとも 1 つが 0、偽なら全部が正 / files: (ファイルの鍵, sha256 の鍵, バイト数の式, `sha256:` の接尾辞) /
# unit: 比べの単位のバイト数 / exports: この種類を呼ぶ生成の行の export /
# nonfinite: `nonfinite:` の行の数え方（入力の指定, 出力の指定。指定は (ファイルの鍵, 1 件の幅, 語のオフセット)。無ければ None）/
# fields: 種類に固有の欄の照らし（(鍵, 判定の関数) の組の列。無ければ ()。TASK-997）/
# special: `input-special:` の行の数える先のファイルの鍵（無ければ None。TASK-997）/
# t1: 完全一致でなく T1 の閾値で比べる (export, build) の組の列（TASK-995。判定は uses_t1 が引く。無ければ ()）/
# cpu: CPU 参照のファイルの鍵（無ければ None。TASK-999）/
# neon_bits: 真の種類は native-neon の参照を native-scalar の参照と語ごとのビットで直に比べ、`neon-count:` の行を出す（TASK-997。gemm は偽）/
# bits: 語ごとのビットで直に比べる ((export, build), 参照のファイルの鍵) の組の列（TASK-2447。判定は bits_count が引く。t1 に無い組の
# 参照は native-scalar の参照と sha256 が同じであること、t1 に在る組の参照は違うことを load_manifest が照らす。無ければ ()）/
# record_only: 真の種類（chain）は行の判定を実行の成功と長さだけにし、参照との 3 指標は `chain:` の行に出すだけ（TASK-1000。chain は top_k が件数、k が内積の次元）。
# optional: manifest に在るときだけ読む任意の組（(ファイルの鍵, sha256 の鍵, バイト数の式, `sha256:` の接尾辞) の列。2 つの鍵は両方在るか両方無いかのどちらか。無ければ ()。TASK-995）。
KINDS = {
    "gemm": {
        "keys": ("name", "kind", "m", "k", "n", "a_file", "b_file", "native_scalar_file", "a_sha256", "b_sha256", "native_scalar_sha256"),
        "dims": ("m", "k", "n"),
        "files": (
            ("a_file", "a_sha256", lambda d: d["m"] * d["k"] * 4, "a"),
            ("b_file", "b_sha256", lambda d: d["k"] * d["n"] * 4, "b"),
            ("native_scalar_file", "native_scalar_sha256", lambda d: d["m"] * d["n"] * 4, "native-scalar"),
        ),
        "unit": 4,
        "exports": ("gemm_scalar", "gemm_simd"),
        "nonfinite": None,
        "fields": (),
        "special": None,
        "t1": (("gemm_simd", "simd128"),),
        "cpu": None,
        "optional": (("native_neon_file", "native_neon_sha256", lambda d: d["m"] * d["n"] * 4, "native-neon"),),
        "neon_bits": False,
        "bits": (),
        "zero_dims": False,
    },
    "topk": {
        "keys": ("name", "kind", "n", "k", "scores_file", "native_scalar_file", "scores_sha256", "native_scalar_sha256"),
        "dims": ("n", "k"),
        "files": (
            ("scores_file", "scores_sha256", lambda d: d["n"] * 4, "scores"),
            ("native_scalar_file", "native_scalar_sha256", lambda d: d["k"] * 8, "native-scalar"),
        ),
        "unit": 8,
        "exports": ("topk_scalar", "topk_simd"),
        "nonfinite": (("scores_file", 4, 0), ("native_scalar_file", 8, 4)),
        "fields": (),
        "special": None,
        "t1": (),
        "cpu": None,
        "optional": (),
        "neon_bits": False,
        "bits": (),
        "zero_dims": False,
    },
    "elementwise": {
        "keys": ("name", "kind", "n", "op_code", "c_bits", "input_file", "native_scalar_file", "input_sha256", "native_scalar_sha256"),
        "dims": ("n",),
        "fields": (
            ("op_code", lambda v: type(v) is int and v in (0, 1)),
            ("c_bits", lambda v: isinstance(v, str) and HEX.match(v) is not None),
        ),
        "files": (
            ("input_file", "input_sha256", lambda d: d["n"] * 4, "input"),
            ("native_scalar_file", "native_scalar_sha256", lambda d: d["n"] * 4, "native-scalar"),
        ),
        "unit": 4,
        "exports": ("elementwise_scalar", "elementwise_simd"),
        "nonfinite": None,
        "special": "input_file",
        "t1": (),
        "cpu": None,
        "optional": (("native_neon_file", "native_neon_sha256", lambda d: d["n"] * 4, "native-neon"),),
        "neon_bits": True,
        "bits": (),
        "zero_dims": False,
    },
    "gemm-special": {
        "keys": ("name", "kind", "m", "k", "n", "a_file", "b_file", "native_scalar_file", "cpu_reference_file", "a_sha256", "b_sha256", "native_scalar_sha256", "cpu_reference_sha256"),
        "dims": ("m", "k", "n"),
        "files": (
            ("a_file", "a_sha256", lambda d: d["m"] * d["k"] * 4, "a"),
            ("b_file", "b_sha256", lambda d: d["k"] * d["n"] * 4, "b"),
            ("native_scalar_file", "native_scalar_sha256", lambda d: d["m"] * d["n"] * 4, "native-scalar"),
            ("cpu_reference_file", "cpu_reference_sha256", lambda d: d["m"] * d["n"] * 4, "cpu-reference"),
        ),
        "unit": 4,
        "exports": ("gemm_scalar", "gemm_simd"),
        "nonfinite": None,
        "fields": (),
        "special": None,
        "t1": (("gemm_scalar", "scalar"), ("gemm_scalar", "simd128"), ("gemm_simd", "scalar"), ("gemm_simd", "simd128")),
        "cpu": "cpu_reference_file",
        "optional": (),
        "neon_bits": False,
        "bits": (),
        "zero_dims": False,
    },
    "elementwise-special": {
        "keys": ("name", "kind", "n", "op_code", "c_bits", "input_file", "native_scalar_file", "cpu_reference_file", "input_sha256", "native_scalar_sha256", "cpu_reference_sha256"),
        "dims": ("n",),
        "fields": (
            ("op_code", lambda v: type(v) is int and v in (0, 1)),
            ("c_bits", lambda v: isinstance(v, str) and HEX.match(v) is not None),
        ),
        "files": (
            ("input_file", "input_sha256", lambda d: d["n"] * 4, "input"),
            ("native_scalar_file", "native_scalar_sha256", lambda d: d["n"] * 4, "native-scalar"),
            ("cpu_reference_file", "cpu_reference_sha256", lambda d: d["n"] * 4, "cpu-reference"),
        ),
        "unit": 4,
        "exports": ("elementwise_scalar", "elementwise_simd"),
        "nonfinite": None,
        "special": "input_file",
        "t1": (("elementwise_scalar", "scalar"), ("elementwise_scalar", "simd128"), ("elementwise_simd", "scalar"), ("elementwise_simd", "simd128")),
        "cpu": "cpu_reference_file",
        "optional": (),
        "neon_bits": False,
        "bits": (),
        "zero_dims": False,
    },
    # 行列積の和の順の確かめの種類（TASK-2447）。simd128 のビルドの gemm_simd は和の順の参照と、scalar のビルドの
    # gemm_simd・gemm_scalar は CPU 参照と、語ごとのビットで直に比べる。
    "gemm-order": {
        "keys": ("name", "kind", "m", "k", "n", "a_file", "b_file", "native_scalar_file", "cpu_reference_file", "simd128_order_file", "a_sha256", "b_sha256", "native_scalar_sha256", "cpu_reference_sha256", "simd128_order_sha256"),
        "dims": ("m", "k", "n"),
        "files": (
            ("a_file", "a_sha256", lambda d: d["m"] * d["k"] * 4, "a"),
            ("b_file", "b_sha256", lambda d: d["k"] * d["n"] * 4, "b"),
            ("native_scalar_file", "native_scalar_sha256", lambda d: d["m"] * d["n"] * 4, "native-scalar"),
            ("cpu_reference_file", "cpu_reference_sha256", lambda d: d["m"] * d["n"] * 4, "cpu-reference"),
            ("simd128_order_file", "simd128_order_sha256", lambda d: d["m"] * d["n"] * 4, "simd128-order"),
        ),
        "unit": 4,
        "exports": ("gemm_scalar", "gemm_simd"),
        "nonfinite": None,
        "fields": (),
        "special": None,
        "t1": (("gemm_simd", "simd128"),),
        "cpu": "cpu_reference_file",
        "optional": (),
        "neon_bits": False,
        "bits": (
            (("gemm_simd", "simd128"), "simd128_order_file"),
            (("gemm_simd", "scalar"), "cpu_reference_file"),
            (("gemm_scalar", "scalar"), "cpu_reference_file"),
        ),
        "zero_dims": False,
    },
    # 寸法 0 を含む行列積の種類（TASK-2449）。出力は空か全語 +0.0 で、全 (export, build) の組を完全一致で比べる。
    "gemm-zero": {
        "keys": ("name", "kind", "m", "k", "n", "a_file", "b_file", "native_scalar_file", "a_sha256", "b_sha256", "native_scalar_sha256"),
        "dims": ("m", "k", "n"),
        "files": (
            ("a_file", "a_sha256", lambda d: d["m"] * d["k"] * 4, "a"),
            ("b_file", "b_sha256", lambda d: d["k"] * d["n"] * 4, "b"),
            ("native_scalar_file", "native_scalar_sha256", lambda d: d["m"] * d["n"] * 4, "native-scalar"),
        ),
        "unit": 4,
        "exports": ("gemm_scalar", "gemm_simd"),
        "nonfinite": None,
        "fields": (),
        "special": None,
        "t1": (),
        "cpu": None,
        "optional": (("native_neon_file", "native_neon_sha256", lambda d: d["m"] * d["n"] * 4, "native-neon"),),
        "neon_bits": False,
        "bits": (),
        "zero_dims": True,
    },
    "chain": {
        "keys": ("name", "kind", "m", "k", "top_k", "a_file", "b_file", "native_scalar_file", "a_sha256", "b_sha256", "native_scalar_sha256"),
        "dims": ("m", "k", "top_k"),
        "files": (
            ("a_file", "a_sha256", lambda d: d["m"] * d["k"] * 4, "a"),
            ("b_file", "b_sha256", lambda d: d["k"] * 4, "b"),
            ("native_scalar_file", "native_scalar_sha256", lambda d: d["top_k"] * 8, "native-scalar"),
        ),
        "unit": 8,
        "exports": ("chain_gemm_simd_topk_simd",),
        "nonfinite": None,
        "fields": (),
        "special": None,
        "t1": (),
        "cpu": None,
        "optional": (),
        "neon_bits": False,
        "bits": (),
        "zero_dims": False,
        "record_only": True,
    },
}


def record_only(kind):
    # 行の判定を長さだけで決める種類か（TASK-1000）。
    return KINDS[kind].get("record_only", False)


def chain_line(rid, want, data):
    # 連鎖の記録の行。1 件は slot（u32 LE）と score の 4 バイト。score はビットのまま比べる。判定には使わない。
    ws = list(struct.iter_unpack("<II", want))
    ds = list(struct.iter_unpack("<II", data))
    slots = sum(1 for x, y in zip(ws, ds) if x[0] == y[0])
    score_bits = sum(1 for x, y in zip(ws, ds) if x[1] == y[1])
    set_diff = len({x[0] for x in ws} ^ {y[0] for y in ds})
    return "chain: %s slots=%d/%d set-diff=%d score-bits=%d/%d" % (rid, slots, len(ws), set_diff, score_bits, len(ws))


def dims_ok(kind, values):
    """寸法の値の列が種類の規則に合うか。整数（bool 不可）で、zero_dims の種類は 0 以上かつ少なくとも 1 つが 0、ほかは全部が正。"""
    vs = list(values)
    if not all(isinstance(v, int) and not isinstance(v, bool) for v in vs):
        return False
    if KINDS[kind]["zero_dims"]:
        return all(v >= 0 for v in vs) and any(v == 0 for v in vs)
    return all(v > 0 for v in vs)
# 生成の行の export（TASK-994）。値は host 側の道具の入力とネイティブの参照。表から作る。
GEN_EXPORTS = tuple(dict.fromkeys(e for spec in KINDS.values() for e in spec["exports"]))
BUILDS = ("scalar", "simd128")
# 参照の出どころ（綴りは crates/core/src/rerun/reference.rs の ReferenceSource::name に揃える）。
SOURCES = ("fixed", "native-neon", "native-scalar")
# 生成の行が取れる出どころ（fixed は値を行に書く形なので生成の行では使わない）。
GEN_SOURCES = ("native-scalar", "native-neon")
# この環境で参照を作れる出どころ（定数の 1 か所。native-scalar は host 側の道具が作る）。引数・環境変数では変えない。
PRODUCIBLE = ("fixed", "native-scalar")
FILE_NAME = re.compile(r"[a-z0-9.-]+\Z")
SHA = re.compile(r"[0-9a-f]{64}\Z")
# 行の状態 → 枠のラベル（state, 理由, label, label_reason）。RowState::from_tokens → run_result → ラベルの写しと同じにする。
ROW_LABELS = (
    # BEGIN row-labels
    ("match", None, "ok", None),
    ("mismatch", None, "ng", None),
    ("not-run", "reference-missing", "not-run", "reference-missing"),
    ("not-run", "reference-unavailable", "not-run", "reference-unavailable"),
    # END row-labels
)
# 組み合わせ → 機材（MachineCombination::ALL の順）。
COMBINATIONS = (
    # BEGIN combinations
    ("metal-mac-mini", "mac-mini"),
    ("vulkan-node-b", "node-b"),
    ("vulkan-node-a", "node-a"),
    ("vulkan-amd", "amd"),
    ("vulkan-intel", "intel"),
    ("cuda-node-b", "node-b"),
    ("cuda-node-a", "node-a"),
    # END combinations
)
# 部品の固定の欄。ビヘイビア項目の ID はこの葉の範囲のもの 1 件だけ。
BEHAVIOR_IDS = ["BUILD-41"]
BODY_KIND = "contract-test"


def uses_t1(kind, export, build):
    # (export, build) の行が T1 の閾値で比べる組か（TASK-995）。比べの種類は表だけで決め、入力・保存の形の欄では変えない。
    return (export, build) in KINDS[kind]["t1"]


def die(msg):
    print("error: " + msg, file=sys.stderr)
    sys.exit(2)


def hexlist(v, what):
    if not isinstance(v, list):
        die(what + " must be a list")
    for h in v:
        if not isinstance(h, str) or not HEX.match(h):
            die(what + " has an invalid bit pattern")
    return v


def machine_of(combination):
    for name, machine in COMBINATIONS:
        if name == combination:
            return machine
    return None


def check_dir(path, what):
    # 書き出し先・読み取り元の検査（export.rs の check_dir と同じ規則）。絶対パス・`..` 無し・末尾の区切りと `.` は
    # 字句で落とす・存在する・ディレクトリ・シンボリックリンクでない。エラーに引数の値は入れない。
    if not path.startswith("/"):
        die(what + " must be absolute")
    parts = [p for p in path.split("/") if p not in ("", ".")]
    if ".." in parts:
        die(what + " must not contain a parent component")
    norm = "/" + "/".join(parts)
    try:
        st = os.lstat(norm)
    except FileNotFoundError:
        die(what + " does not exist")
    except OSError:
        die("cannot inspect " + what)
    if stat.S_ISLNK(st.st_mode):
        die(what + " must not be a symbolic link")
    if not stat.S_ISDIR(st.st_mode):
        die(what + " is not a directory")
    return norm


def out_dir(path):
    # 保存先（--output-dir）を、空のディレクトリに限って受け付ける。
    norm = check_dir(path, "output dir")
    try:
        if os.listdir(norm):
            die("output dir must be empty")
    except OSError:
        die("cannot inspect output dir")
    return norm


def same_dir(a, b):
    # 保存先と記録先が同じディレクトリを指すかを返す。
    try:
        return os.path.samefile(a, b)
    except OSError:
        return False


def record_dir(path, combination):
    if machine_of(combination) is None:
        die("unknown record combination")
    return check_dir(path, "record dir")


def part_json(rid, combination, label, reason):
    rec = {
        "behavior_ids": BEHAVIOR_IDS,
        "machine_combination": combination,
        "machine": machine_of(combination),
        "label": label,
    }
    if reason is not None:
        rec["label_reason"] = reason
    rec["body_kind"] = BODY_KIND
    rec["body"] = {"test_id": rid}
    return json.dumps(rec, separators=(",", ":"), ensure_ascii=True) + "\n"


def write_new(norm, items, what):
    # 新しいファイルだけを作る（O_EXCL。リンクは辿らない）。items は (名前, バイト列) の列。
    # 失敗したらこの実行で作ったものを全部消し、終了コード 2。作った名前の列を返す。
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_CLOEXEC", 0)
    created = []
    failed = False
    dfd = -1
    try:
        dfd = os.open(norm, os.O_RDONLY | os.O_DIRECTORY | getattr(os, "O_NOFOLLOW", 0))
        for name, data in items:
            fd = os.open(name, flags, 0o644, dir_fd=dfd)
            created.append(name)
            with os.fdopen(fd, "wb") as f:
                f.write(data)
    except OSError:
        failed = True
    if failed:
        left = False
        for name in created:
            try:
                os.unlink(name, dir_fd=dfd)
            except OSError:
                left = True
        if dfd >= 0:
            os.close(dfd)
        die("cannot write %s, nothing was kept" % what if not left else "cannot write %s and cleanup was incomplete" % what)
    os.close(dfd)
    return created


def remove_written(norm, names):
    # 先に書き終えた口の書き出しを、後の口の失敗で取り消す（この実行で作った名前だけ）。
    try:
        dfd = os.open(norm, os.O_RDONLY | os.O_DIRECTORY | getattr(os, "O_NOFOLLOW", 0))
    except OSError:
        return
    for name in names:
        try:
            os.unlink(name, dir_fd=dfd)
        except OSError:
            pass
    os.close(dfd)


def write_parts(norm, combination, outs):
    write_new(norm, [("%s.%s.json" % (rid, combination), part_json(rid, combination, label, reason).encode("ascii")) for rid, label, reason in outs], "record parts")


def load_cases(path):
    try:
        with open(path, encoding="utf-8") as f:
            d = json.load(f)
    except (OSError, ValueError):
        die("cannot read cases as JSON")
    if not isinstance(d, dict) or not {"rows"} <= set(d) <= {"rows", "cases"} or not isinstance(d["rows"], list):
        die("cases must be an object with a rows list")
    expect = load_expect(d["cases"]) if "cases" in d else None
    seen = set()
    rows = []
    for r in d["rows"]:
        if not isinstance(r, dict):
            die("a row has missing or unknown keys")
        # 行の形の判別は 1 か所。case の鍵があるか export が生成の export なら生成の行。
        gen = "case" in r or r.get("export") in GEN_EXPORTS
        if gen:
            if set(r) != {"id", "export", "build", "case", "reference_source"}:
                die("a row has missing or unknown keys")
        else:
            need = {"id", "export", "input", "reference_source"}
            if not need <= set(r) or not set(r) <= need | {"reference", "build"}:
                die("a row has missing or unknown keys")
        rid = r["id"]
        if not isinstance(rid, str) or not ID.match(rid):
            die("a row id has an invalid form")
        if rid in seen:
            die("duplicate row id: " + rid)
        seen.add(rid)
        exports = GEN_EXPORTS if gen else FIXED_EXPORTS
        if not isinstance(r["export"], str) or r["export"] not in exports:
            die("unknown export in row: " + rid)
        build = r.get("build", "scalar")
        if not isinstance(build, str) or build not in BUILDS:
            die("unknown build in row: " + rid)
        row = {"id": rid, "export": r["export"], "build": build, "gen": gen}
        if gen:
            case = r["case"]
            if not isinstance(case, str) or not ID.match(case):
                die("a row case has an invalid form")
            src = r["reference_source"]
            if not isinstance(src, str) or src not in SOURCES:
                die("unknown reference_source in row: " + rid)
            if src not in GEN_SOURCES:
                die("reference_source not allowed in row: " + rid)
            row.update(case=case, src=src, inp=None, ref=None)
        else:
            inp = hexlist(r["input"], "input")
            if r["export"] == "detect_isa_bits" and inp:
                die("detect_isa_bits takes no input in row: " + rid)
            src = r["reference_source"]
            if not isinstance(src, str) or src not in SOURCES:
                die("unknown reference_source in row: " + rid)
            if src == "native-scalar":
                die("reference_source not allowed in row: " + rid)
            ref = r.get("reference")
            if ref is not None:
                ref = hexlist(ref, "reference")
            if r["export"] == "stub_flow_f32" and ref is not None and ref != inp:
                die("stub_flow_f32 reference must equal its input in row: " + rid)
            if r["export"] in REJECT_EXPORTS and (len(inp) != REJECT_EXPORTS[r["export"]] or ref not in (None, REJECT_REFERENCE)):
                die("reject row has a wrong input or reference: " + rid)
            row.update(case=None, src=src, inp=inp, ref=ref)
        rows.append(row)
    return rows, expect


def load_expect(v):
    # 入力の JSON の任意の欄 `cases`（ケースごとの期待）を読む。比べ方と寸法は保存の形や manifest の中の値でなく、ここから決める。
    # 各項は name・kind・dims（種類の表の寸法の鍵と、種類の寸法の規則に合う整数）と、任意の simd_sum_order_differs（kind が gemm のときだけ。
    # simd128 版の gemm_simd が scalar の参照と別の和の順で走ることを期待する印）。
    if not isinstance(v, list) or not v:
        die("cases must be a non-empty list")
    out = {}
    for e in v:
        if not isinstance(e, dict) or not {"name", "kind", "dims"} <= set(e) <= {"name", "kind", "dims", "simd_sum_order_differs"}:
            die("an expected case has missing or unknown keys")
        name, kind, dims = e["name"], e["kind"], e["dims"]
        if not isinstance(name, str) or not ID.match(name) or name in out:
            die("an expected case name is invalid or repeated")
        if not isinstance(kind, str) or kind not in KINDS:
            die("an expected case kind is unknown")
        if not isinstance(dims, dict) or set(dims) != set(KINDS[kind]["dims"]):
            die("an expected case has wrong dimensions")
        if not dims_ok(kind, dims.values()):
            die("an expected case dimension is invalid")
        flat = e.get("simd_sum_order_differs", False)
        if not isinstance(flat, bool) or (flat and kind != "gemm"):
            die("an expected case flag is invalid")
        out[name] = {"kind": kind, "dims": dims, "differs": flat}
    return out


def expected_rows(rows):
    # 保存の形に入るべき行（native-scalar の生成の行）の id → (export, build, case)。
    return {r["id"]: (r["export"], r["build"], r["case"]) for r in rows if r["gen"] and r["src"] == "native-scalar"}


def check_expected(expect, cases):
    # manifest のケースの集合・種類・寸法を期待と突き合わせる。期待が無ければ何もしない。
    if expect is None:
        return
    if set(cases) != set(expect):
        die("manifest cases differ from the expected cases")
    for name, c in cases.items():
        if c["kind"] != expect[name]["kind"] or c["dims"] != expect[name]["dims"]:
            die("manifest case differs from the expected case")


def sum_order_flat(expect, case, export, build, max_abs):
    # 別の和の順で走ることを期待した simd128 版の gemm_simd の行で max-abs が 0 なら True（走らなかった疑い）。
    return expect is not None and expect[case]["differs"] and (export, build) == ("gemm_simd", "simd128") and max_abs == 0.0


def load_regular_json(path):
    # 通常のファイルだけを JSON として読む。リンクは辿らず（O_NOFOLLOW）、FIFO などで open が待たないよう
    # O_NONBLOCK で開き、fstat で通常のファイルと確かめてから読む。失敗は OSError・ValueError。
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            raise OSError("not a regular file")
        with os.fdopen(fd, encoding="utf-8") as f:
            fd = -1
            return json.load(f)
    finally:
        if fd >= 0:
            os.close(fd)


def case_files(c, spec=None):
    # manifest のケース c が持つファイルの組。必須の files に、c に在る任意の組（optional）を足す。
    spec = spec or KINDS[c["kind"]]
    extra = tuple(o for o in spec["optional"] if o[0] in c)
    return tuple(spec["files"]) + extra


def reference_file_key(r, cases):
    # 生成の行が比べる参照のファイルの鍵。比べる相手が無ければ None。
    if r["src"] == "native-scalar":
        return "native_scalar_file"
    if r["src"] == "native-neon" and "native_neon_file" in cases[r["case"]]["files"]:
        return "native_neon_file"
    return None


def load_manifest(dirpath, rows, expect=None):
    # host 側の道具の出力（manifest.json と .bin）を読んで照らす。ファイル名は文字種と `..`・先頭の `.` で拒否し、
    # 通常のファイルであること・sha256・長さを確かめる。エラーに引数のパスの値は入れない。
    def name_ok(n):
        return isinstance(n, str) and FILE_NAME.match(n) is not None and ".." not in n and not n.startswith(".")

    try:
        m = load_regular_json(os.path.join(dirpath, "manifest.json"))
    except (OSError, ValueError):
        die("cannot read manifest")
    if not isinstance(m, dict) or set(m) != {"cases"} or not isinstance(m["cases"], list):
        die("manifest must be an object with a cases list")
    cases = {}
    for c in m["cases"]:
        if not isinstance(c, dict) or "kind" not in c:
            die("manifest case has missing or unknown keys")
        kind = c["kind"]
        if not isinstance(kind, str) or kind not in KINDS:
            die("manifest case kind is unknown")
        spec = KINDS[kind]
        opt_keys = [k for o in spec["optional"] for k in o[:2]]
        if set(c) != set(spec["keys"]) and set(c) != set(spec["keys"]) | set(opt_keys):
            die("manifest case has missing or unknown keys")
        name = c["name"]
        if not isinstance(name, str) or not ID.match(name) or name in cases:
            die("manifest case name is invalid or repeated")
        dims = {}
        for key in spec["dims"]:
            v = c[key]
            if not isinstance(v, int) or isinstance(v, bool):
                die("manifest case dimension is invalid")
            dims[key] = v
        if not dims_ok(kind, dims.values()):
            die("manifest case dimension is invalid")
        for key, ok in spec["fields"]:
            if not ok(c[key]):
                die("manifest case field is invalid")
        files = {}
        for fk, hk, size, _suffix in case_files(c, spec):
            fname, want = c[fk], c[hk]
            if not name_ok(fname) or not isinstance(want, str) or not SHA.match(want):
                die("manifest file entry is invalid")
            full = os.path.join(dirpath, fname)
            try:
                st = os.lstat(full)
                if not stat.S_ISREG(st.st_mode):
                    die("manifest file is not a regular file")
                with open(full, "rb") as f:
                    data = f.read()
            except OSError:
                die("cannot read a manifest file")
            if hashlib.sha256(data).hexdigest() != want:
                die("manifest sha256 mismatch")
            if len(data) != size(dims):
                die("manifest file length mismatch")
            files[fk] = (full, want)
        # 完全一致で native-scalar の参照と比べる組の bits の参照は、native-scalar の参照と sha256（上でファイルと照らした値）が
        # 同じであること。T1 の閾値で比べる組の bits の参照は、native-scalar の参照と sha256 が違うこと（TASK-2447）。
        for pair, fk in spec["bits"]:
            if pair not in spec["t1"] and fk != "native_scalar_file" and files[fk][1] != files["native_scalar_file"][1]:
                die("manifest bits reference differs from the native-scalar reference")
            if pair in spec["t1"] and files[fk][1] == files["native_scalar_file"][1]:
                die("manifest bits reference equals the native-scalar reference")
        cases[name] = {"kind": kind, "dims": dims, "files": files}
    for r in rows:
        if r["gen"]:
            if r["case"] not in cases:
                die("unknown case in row: " + r["id"])
            if r["export"] not in KINDS[cases[r["case"]]["kind"]]["exports"]:
                die("row export does not match the case kind: " + r["id"])
    check_expected(expect, cases)
    return m["cases"], cases


def load_results(path, rows, outputs, cases):
    ids = {r["id"] for r in rows}
    gen = {r["id"]: r["gen"] for r in rows}
    srcs = {r["id"]: r["src"] for r in rows}
    units = {r["id"]: KINDS[cases[r["case"]]["kind"]]["unit"] for r in rows if r["gen"]}
    try:
        with open(path, encoding="utf-8") as f:
            lines = f.read().splitlines()
    except (OSError, ValueError):
        die("cannot read results")
    res = {}
    for ln in lines:
        try:
            o = json.loads(ln)
        except ValueError:
            die("results line is not JSON")
        if not isinstance(o, dict) or not isinstance(o.get("id"), str) or o["id"] not in ids:
            die("results line has an unknown or missing id")
        rid = o["id"]
        if rid in res:
            die("results repeat an id")
        if set(o) == {"id", "output"} and not gen[rid]:
            res[rid] = ("output", hexlist(o["output"], "output"))
        elif set(o) == {"id", "output_file"} and gen[rid] and o["output_file"] == rid + ".bin":
            # 出力のパスは結果の値を使わず id から組み立てる。
            full = os.path.join(outputs, rid + ".bin")
            try:
                if not stat.S_ISREG(os.lstat(full).st_mode):
                    die("an output file is not a regular file")
                with open(full, "rb") as f:
                    data = f.read()
            except OSError:
                die("cannot read an output file")
            if srcs[rid] == "native-scalar" and len(data) % units[rid] != 0:
                die("an output file length is not a multiple of %d" % units[rid])
            res[rid] = ("file", data)
        elif set(o) == {"id", "error"} and isinstance(o["error"], str):
            res[rid] = ("error", o["error"])
        else:
            die("results line has an unexpected shape")
    if set(res) != ids:
        die("results lack a row")
    return res


def case_sha_lines(manifest_cases, used_cases):
    # ケースごとの入力・参照の sha256 の行（manifest のケースの順）。
    out = []
    for c in manifest_cases:
        if c["name"] in used_cases:
            for fk, hk, _size, suffix in case_files(c):
                out.append("sha256: %s.%s %s" % (c["name"], suffix, c[hk]))
    return out


def nonfinite_lines(manifest_cases, cases, used_cases):
    # `nonfinite:` の行（TASK-996）。種類が数え方を持つケースだけ、manifest の順に
    # 入力の語と出力の各件の語のうち指数部が全部 1 の語の数を出す。出すだけで判定には使わない。
    def count(case, spec):
        fk, stride, off = spec
        with open(cases[case]["files"][fk][0], "rb") as f:
            data = f.read()
        return sum(
            1
            for i in range(0, len(data) - stride + 1, stride)
            if int.from_bytes(data[i + off:i + off + 4], "little") & 0x7F800000 == 0x7F800000
        )

    out = []
    for c in manifest_cases:
        spec = KINDS[c["kind"]]["nonfinite"]
        if c["name"] in used_cases and spec is not None:
            out.append("nonfinite: %s input=%d output=%d" % (c["name"], count(c["name"], spec[0]), count(c["name"], spec[1])))
    return out


def input_special_lines(manifest_cases, cases, used_cases):
    # `input-special:` の行（TASK-997）。表の special を持つケースだけ、manifest の順に入力の 4 バイトの語の
    # NaN・Inf・±0 の件数を出す。ファイルのバイト列から数え、出すだけで判定には使わない。
    out = []
    for c in manifest_cases:
        key = KINDS[c["kind"]]["special"]
        if c["name"] not in used_cases or key is None:
            continue
        with open(cases[c["name"]]["files"][key][0], "rb") as f:
            data = f.read()
        nan = inf = zero = 0
        for (w,) in struct.iter_unpack("<I", data):
            e = w & 0x7FFFFFFF
            if e == 0:
                zero += 1
            elif e == 0x7F800000:
                inf += 1
            elif e > 0x7F800000:
                nan += 1
        out.append("input-special: %s nan=%d inf=%d zero=%d" % (c["name"], nan, inf, zero))
    return out


def t1_count(want, data):
    # 参照 want と実測 data（どちらも 4 バイトの語の列で長さは揃っている）を T1 の閾値で語ごとに比べる（TASK-995）。
    # 判定の順は共通の道具の特殊値つきの要素ごとの判定と同じ。戻りは不一致の語の数と `t1:` の行の本文（id の後ろ）。
    # 集計に入れるのはどちらも有限の語だけ。行は出すだけで、判定と終了コードには関わらない。
    n = len(want) // 4
    wv = struct.unpack("<%df" % n, want)
    dv = struct.unpack("<%df" % n, data)
    diff = 0
    max_abs = max_rel = 0.0
    abs_at = rel_at = "-"
    abs_over = rel_over = 0
    for i in range(n):
        r, a = wv[i], dv[i]
        if math.isnan(r):
            ok = math.isnan(a)
        elif math.isinf(r):
            ok = a == r
        elif not math.isfinite(a):
            ok = False
        else:
            err = abs(a - r)
            rel = err / abs(r) if r != 0.0 else None
            ok = err < T1_ABSOLUTE or (rel is not None and rel < T1_RELATIVE)
            if err > max_abs:
                max_abs, abs_at = err, str(i)
            if rel is not None and rel > max_rel:
                max_rel, rel_at = rel, str(i)
            if err >= T1_ABSOLUTE:
                abs_over += 1
            if rel is not None and rel >= T1_RELATIVE:
                rel_over += 1
        if not ok:
            diff += 1
    body = "max-abs=%r max-abs-at=%s max-rel=%r max-rel-at=%s abs-over=%d rel-over=%d" % (max_abs, abs_at, max_rel, rel_at, abs_over, rel_over)
    return diff, body, max_abs


def cpu_count(case, data):
    # CPU 参照のファイルを持つ種類のとき、実測 data を参照と T1 の閾値で語ごとに比べた不一致の語の数を返す（持たない種類は None。TASK-999）。
    # manifest の照らし（sha256・長さ）と呼び出し側の長さの照らしの後に呼ぶ。語の規則は t1_count と同じ。
    key = KINDS[case["kind"]]["cpu"]
    if key is None:
        return None
    with open(case["files"][key][0], "rb") as f:
        want = f.read()
    return t1_count(want, data)[0]


def bits_count(case, export, build, data):
    # 種類の bits の欄に (export, build) の組があるとき、実測 data をその参照と 4 バイトの語ごとのビットで直に比べた
    # 不一致の語の数を返す（組が無ければ None。TASK-2447）。manifest の照らし（sha256・長さ）と呼び出し側の長さの照らしの後に呼ぶ。
    key = next((fk for pair, fk in KINDS[case["kind"]]["bits"] if pair == (export, build)), None)
    if key is None:
        return None
    with open(case["files"][key][0], "rb") as f:
        want = f.read()
    return sum(1 for i in range(0, len(want), 4) if data[i:i + 4] != want[i:i + 4])


def neon_count(case):
    # 種類が neon_bits を持つとき、native-neon の参照を native-scalar の参照と unit ごとのバイト列で直に比べた不一致の語の数を返す
    # （持たない種類は None。+0.0 と -0.0、NaN のビットの違いも数えるため float に直さない。TASK-997）。
    # manifest の照らし（sha256・長さ）の後に呼ぶ。
    spec = KINDS[case["kind"]]
    if not spec["neon_bits"]:
        return None
    with open(case["files"]["native_neon_file"][0], "rb") as f:
        neon = f.read()
    with open(case["files"]["native_scalar_file"][0], "rb") as f:
        scalar = f.read()
    unit = spec["unit"]
    return sum(1 for i in range(0, len(scalar), unit) if neon[i:i + unit] != scalar[i:i + unit])


def recount_form(d, expect=None, exp_rows=None):
    # 保存の形のディレクトリだけから件数を数え直す（TASK-994）。ディレクトリの中身を信用せず、形・名前・sha256 を
    # 照らす。読めない・形の不正・sha256 の違いは終了コード 2。想定外の例外も 2 に寄せる（1 と区別するため）。
    try:
        return recount_form_inner(d, expect, exp_rows)
    except Exception:
        die("cannot read saved directory")


def recount_form_inner(d, expect, exp_rows):
    try:
        o = load_regular_json(os.path.join(d, "outputs.json"))
    except (OSError, ValueError):
        die("cannot read outputs.json")
    if not isinstance(o, dict) or set(o) != {"rows"} or not isinstance(o["rows"], list) or not o["rows"]:
        die("outputs.json must be an object with a non-empty rows list")
    keys = {"id", "export", "build", "case", "output_file", "output_sha256"}
    rows = []
    seen = set()
    for e in o["rows"]:
        if not isinstance(e, dict) or set(e) != keys:
            die("outputs.json row has missing or unknown keys")
        rid = e["id"]
        if not isinstance(rid, str) or not ID.match(rid) or rid in seen:
            die("outputs.json row id is invalid or repeated")
        seen.add(rid)
        if e["export"] not in GEN_EXPORTS or e["build"] not in BUILDS:
            die("outputs.json row has an unknown export or build")
        if not isinstance(e["case"], str) or not ID.match(e["case"]):
            die("outputs.json row case is invalid")
        of, osha = e["output_file"], e["output_sha256"]
        if of is None:
            if osha is not None:
                die("outputs.json row output entry is inconsistent")
        elif of != rid + ".bin" or not isinstance(osha, str) or not SHA.match(osha):
            die("outputs.json row output entry is invalid")
        rows.append({"id": rid, "export": e["export"], "case": e["case"], "gen": True, "build": e["build"], "has_out": of is not None, "sha": osha})
    if exp_rows is not None and {r["id"]: (r["export"], r["build"], r["case"]) for r in rows} != exp_rows:
        die("saved rows differ from the expected rows")
    manifest_cases, cases = load_manifest(d, rows, expect)
    expected = ["manifest.json", "outputs.json"]
    for c in manifest_cases:
        expected += [c[fk] for fk, _hk, _size, _suffix in case_files(c)]
    expected += [r["id"] + ".bin" for r in rows if r["has_out"]]
    if len(set(expected)) != len(expected) or set(os.listdir(d)) != set(expected):
        die("saved directory has missing, unexpected or repeated files")
    for name in expected:
        if not stat.S_ISREG(os.lstat(os.path.join(d, name)).st_mode):
            die("saved directory entry is not a regular file")
    compared = {}
    uncompared = set()
    rec_lines = []
    sha_lines = []
    for r in rows:
        rid = r["id"]
        if not r["has_out"]:
            uncompared.add(rid)
            rec_lines.append("recount-uncompared: %s" % rid)
            continue
        with open(os.path.join(d, rid + ".bin"), "rb") as f:
            data = f.read()
        if hashlib.sha256(data).hexdigest() != r["sha"]:
            die("saved output sha256 mismatch")
        unit = KINDS[cases[r["case"]]["kind"]]["unit"]
        if len(data) % unit != 0:
            die("saved output length is not a multiple of %d" % unit)
        with open(cases[r["case"]]["files"]["native_scalar_file"][0], "rb") as f:
            want = f.read()
        if len(data) != len(want):
            uncompared.add(rid)
            rec_lines.append("recount-uncompared: %s" % rid)
            continue
        if record_only(cases[r["case"]]["kind"]):
            compared[rid] = (0, len(want) // unit, None, False, None)
            rec_lines.append("recount-chain: %s n=%d" % (rid, len(want) // unit))
            sha_lines.append("sha256: %s %s" % (rid, r["sha"]))
            sha_lines.append(chain_line(rid, want, data))
            continue
        t1 = None
        max_abs = None
        if uses_t1(cases[r["case"]]["kind"], r["export"], r["build"]):
            diff, t1, max_abs = t1_count(want, data)
        else:
            diff = sum(1 for i in range(0, len(want), unit) if data[i:i + unit] != want[i:i + unit])
        cpu = cpu_count(cases[r["case"]], data)
        bits = bits_count(cases[r["case"]], r["export"], r["build"], data)
        flat = sum_order_flat(expect, r["case"], r["export"], r["build"], max_abs)
        compared[rid] = (diff, len(want) // unit, cpu, flat, bits)
        rec_lines.append("recount: %s mismatches=%d n=%d" % (rid, diff, len(want) // unit))
        if flat:
            rec_lines.append("recount-flat: %s max-abs=0.0" % rid)
        if cpu is not None:
            rec_lines.append("recount-cpu: %s mismatches=%d n=%d" % (rid, cpu, len(want) // unit))
        if bits is not None:
            rec_lines.append("recount-bits: %s mismatches=%d n=%d" % (rid, bits, len(want) // unit))
        sha_lines.append("sha256: %s %s" % (rid, r["sha"]))
        if t1 is not None:
            sha_lines.append("t1: %s %s" % (rid, t1))
    used = {r["case"] for r in rows}
    sha_lines += case_sha_lines(manifest_cases, used)
    sha_lines += nonfinite_lines(manifest_cases, cases, used)
    sha_lines += input_special_lines(manifest_cases, cases, used)
    zero = sum(1 for v in compared.values() if v[0] == 0 and not v[2] and not v[3] and not v[4])
    summary = "recount-summary: rows=%d zero=%d nonzero=%d uncompared=%d" % (len(rows), zero, len(compared) - zero, len(uncompared))
    return {"compared": compared, "uncompared": uncompared, "rec_lines": rec_lines, "sha_lines": sha_lines, "summary": summary}


def form_items(inputs, manifest_cases, form_rows):
    # 保存の形のファイル（名前 → バイト列）。manifest と入力・参照はそのまま写し、wasm の出力は native-scalar の
    # 生成の行のものだけを入れる。
    items = {}

    def put(name, data):
        if name in items:
            die("saved form name collision")
        items[name] = data

    with open(os.path.join(inputs, "manifest.json"), "rb") as f:
        put("manifest.json", f.read())
    for c in manifest_cases:
        for fk, _hk, _size, _suffix in case_files(c):
            with open(os.path.join(inputs, c[fk]), "rb") as f:
                put(c[fk], f.read())
    out_rows = []
    for rid, r, kind, val in form_rows:
        has = kind == "file"
        if has:
            put(rid + ".bin", val)
        out_rows.append({
            "id": rid,
            "export": r["export"],
            "build": r["build"],
            "case": r["case"],
            "output_file": rid + ".bin" if has else None,
            "output_sha256": hashlib.sha256(val).hexdigest() if has else None,
        })
    put("outputs.json", (json.dumps({"rows": out_rows}, indent=2, ensure_ascii=True) + "\n").encode("ascii"))
    return list(items.items())


def main():
    mode = sys.argv[1]
    if mode == "recount":
        saved_dir = check_dir(sys.argv[2], "saved dir")
        expect = exp_rows = None
        if sys.argv[3:]:
            # 期待の入力を渡したときだけ、保存の形の行・ケースを期待と突き合わせる。
            exp_cases, expect = load_cases(sys.argv[3])
            exp_rows = expected_rows(exp_cases)
        res = recount_form(saved_dir, expect, exp_rows)
        for ln in res["rec_lines"] + res["sha_lines"] + [res["summary"]]:
            print(ln)
        return 0 if not any(v[0] or v[2] or v[3] or v[4] for v in res["compared"].values()) and not res["uncompared"] else 1
    rows, expect = load_cases(sys.argv[2])
    if mode == "validate":
        # 書き出しを選んだときだけ組み合わせと書き出し先を検査する。要るビルドと生成の入力の有無を語で返す。
        if sys.argv[3] != "-":
            vout = out_dir(sys.argv[3])
            if not any(r["gen"] and r["src"] == "native-scalar" for r in rows):
                die("output dir needs native-scalar generated rows")
        if sys.argv[4:]:
            vrec = record_dir(sys.argv[4], sys.argv[5])
            if sys.argv[3] != "-" and same_dir(vout, vrec):
                die("output dir and record dir must differ")
        needs = [b for b in BUILDS if any(r["build"] == b for r in rows)]
        if any(r["gen"] for r in rows):
            needs.append("generated")
        for n in needs:
            print(n)
        return 0
    if mode == "inputs":
        load_manifest(sys.argv[3], rows, expect)
        return 0
    results_path, inputs, outputs, saved, out_arg = sys.argv[3], sys.argv[4], sys.argv[5], sys.argv[6], sys.argv[7]
    extra = sys.argv[8:]
    norm_out = None
    if out_arg != "-":
        norm_out = out_dir(out_arg)
    norm = None
    if extra:
        norm = record_dir(extra[0], extra[1])
        if norm_out is not None and same_dir(norm_out, norm):
            die("output dir and record dir must differ")
    manifest_cases = []
    cases = {}
    if any(r["gen"] for r in rows):
        if inputs == "-":
            die("generated rows need an inputs directory")
        manifest_cases, cases = load_manifest(inputs, rows, expect)
    res = load_results(results_path, rows, outputs, cases)
    counts = {"match": 0, "mismatch": 0, "not-run": 0}
    lines = []
    outs = []
    cmp_lines = []
    used_cases = set()
    # native-scalar の生成の行の保存と数え直しの突き合わせ用。
    form_rows = []
    j_compared = {}
    j_uncompared = set()
    for r in rows:
        rid, ref, src = r["id"], r["ref"], r["src"]
        kind, val = res[rid]
        detail = ""
        if r["gen"] and src == "native-scalar":
            used_cases.add(r["case"])
            form_rows.append((rid, r, kind, val))
            j_uncompared.add(rid)
        ref_key = reference_file_key(r, cases) if r["gen"] else None
        if src not in PRODUCIBLE and ref_key is None:
            state = "not-run"
            detail = "reference-unavailable"
        elif not r["gen"] and ref is None:
            state = "not-run"
            detail = "reference-missing"
        elif kind == "error":
            state = "mismatch"
            detail = "call error"
        elif r["gen"] and record_only(cases[r["case"]]["kind"]):
            with open(cases[r["case"]]["files"][ref_key][0], "rb") as f:
                want = f.read()
            if len(val) != len(want):
                state = "mismatch"
                detail = "length expected %d got %d" % (len(want) // 8, len(val) // 8)
            else:
                state = "match"
                cmp_lines.append(chain_line(rid, want, val))
                cmp_lines.append("sha256: %s %s" % (rid, hashlib.sha256(val).hexdigest()))
                if src == "native-scalar":
                    j_compared[rid] = (0, len(want) // 8, None, False, None)
                    j_uncompared.discard(rid)
        elif r["gen"]:
            with open(cases[r["case"]]["files"][ref_key][0], "rb") as f:
                want = f.read()
            unit = KINDS[cases[r["case"]]["kind"]]["unit"]
            if src == "native-neon":
                used_cases.add(r["case"])
            if len(val) != len(want):
                state = "mismatch"
                detail = "length expected %d got %d" % (len(want) // unit, len(val) // unit)
            else:
                nwords = len(want) // unit
                t1 = None
                max_abs = None
                if uses_t1(cases[r["case"]]["kind"], r["export"], r["build"]):
                    diff, t1, max_abs = t1_count(want, val)
                else:
                    diff = sum(1 for i in range(0, len(want), unit) if want[i:i + unit] != val[i:i + unit])
                cpu = cpu_count(cases[r["case"]], val)
                bits = bits_count(cases[r["case"]], r["export"], r["build"], val)
                neon = neon_count(cases[r["case"]]) if src == "native-neon" else None
                # 別の和の順の確認は native-scalar の参照との比べに限る（NEON の参照と完全一致するのは正しい）。
                flat = src == "native-scalar" and sum_order_flat(expect, r["case"], r["export"], r["build"], max_abs)
                same_ref = (
                    src == "native-neon"
                    and expect is not None
                    and expect[r["case"]]["differs"]
                    and cases[r["case"]]["files"]["native_neon_file"][1] == cases[r["case"]]["files"]["native_scalar_file"][1]
                )
                state = "match" if diff == 0 and not cpu and not bits and not flat and not same_ref and not neon else "mismatch"
                if same_ref:
                    detail = "native-neon equals native-scalar"
                elif neon:
                    detail = "native-neon mismatches %d/%d" % (neon, nwords)
                elif diff:
                    detail = "mismatches %d/%d" % (diff, nwords)
                elif cpu:
                    detail = "cpu-reference mismatches %d/%d" % (cpu, nwords)
                elif bits:
                    detail = "bits-reference mismatches %d/%d" % (bits, nwords)
                elif flat:
                    detail = "max-abs is zero (simd128 sum order not exercised)"
                cmp_lines.append("count: %s mismatches=%d n=%d" % (rid, diff, nwords))
                if neon is not None:
                    cmp_lines.append("neon-count: %s mismatches=%d n=%d" % (rid, neon, nwords))
                if cpu is not None:
                    cmp_lines.append("cpu-count: %s mismatches=%d n=%d" % (rid, cpu, nwords))
                if bits is not None:
                    cmp_lines.append("bits-count: %s mismatches=%d n=%d" % (rid, bits, nwords))
                cmp_lines.append("sha256: %s %s" % (rid, hashlib.sha256(val).hexdigest()))
                if t1 is not None:
                    cmp_lines.append("t1: %s %s" % (rid, t1))
                if src == "native-scalar":
                    j_compared[rid] = (diff, nwords, cpu, flat, bits)
                    j_uncompared.discard(rid)
        elif val == ref:
            state = "match"
        else:
            state = "mismatch"
            if len(val) != len(ref):
                detail = "length expected %d got %d" % (len(ref), len(val))
            else:
                detail = "first difference at index %d" % next(i for i in range(len(ref)) if val[i] != ref[i])
        counts[state] += 1
        lines.append("row: %s %s%s" % (rid, state, " (" + detail + ")" if detail else ""))
        reason = detail if state == "not-run" else None
        for st, rs, label, label_reason in ROW_LABELS:
            if st == state and rs == reason:
                outs.append((rid, label, label_reason))
        if len(outs) != len(lines):
            die("no label for a row state")
    rec_extra = []
    nf_lines = []
    sp_lines = []
    written = []
    if form_rows:
        # 保存の形を作業の一時ディレクトリへ書き、保存の形だけから数え直して判定の件数と突き合わせる。
        items = form_items(inputs, manifest_cases, form_rows)
        saved_abs = os.path.abspath(saved)
        write_new(saved_abs, items, "saved form")
        rc_res = recount_form(saved_abs, expect, expected_rows(rows))
        if rc_res["compared"] != j_compared or rc_res["uncompared"] != j_uncompared:
            die("recount disagrees")
        nf_lines = nonfinite_lines(manifest_cases, cases, used_cases)
        if [ln for ln in rc_res["sha_lines"] if ln.startswith("nonfinite: ")] != nf_lines:
            die("recount disagrees")
        sp_lines = input_special_lines(manifest_cases, cases, used_cases)
        if [ln for ln in rc_res["sha_lines"] if ln.startswith("input-special: ")] != sp_lines:
            die("recount disagrees")
        scalar_ids = {rid for rid, _r, _k, _v in form_rows}
        if [ln for ln in rc_res["sha_lines"] if ln.startswith("t1: ")] != [ln for ln in cmp_lines if ln.startswith("t1: ") and ln.split()[1] in scalar_ids]:
            die("recount disagrees")
        if [ln for ln in rc_res["sha_lines"] if ln.startswith("chain: ")] != [ln for ln in cmp_lines if ln.startswith("chain: ") and ln.split()[1] in scalar_ids]:
            die("recount disagrees")
        rec_extra = rc_res["rec_lines"] + [rc_res["summary"]]
        if norm_out is not None:
            written = write_new(norm_out, items, "saved outputs")
    if norm is not None and rows:
        try:
            write_parts(norm, extra[1], outs)
        except SystemExit:
            if norm_out is not None:
                remove_written(norm_out, written)
            raise
    for ln in lines:
        print(ln)
    for ln in cmp_lines:
        print(ln)
    for ln in case_sha_lines(manifest_cases, used_cases):
        print(ln)
    for ln in nf_lines:
        print(ln)
    for ln in sp_lines:
        print(ln)
    for ln in rec_extra:
        print(ln)
    print("summary: rows=%d match=%d mismatch=%d not-run=%d" % (len(rows), counts["match"], counts["mismatch"], counts["not-run"]))
    if not rows:
        print("error: no rows", file=sys.stderr)
        return 1
    return 0 if counts["match"] == len(rows) else 1


sys.exit(main())
PY

die2() {
  echo "error: $1" >&2
  exit 2
}

# 前提のコマンドが無いときは成功扱いにせず終了コード 2 にする（導入は試みない）。
need() {
  command -v "$1" >/dev/null 2>&1 || die2 "required command not found on PATH: $1"
}

main() {
  local wasm_arg="" wasm_simd_arg="" cases="${ROOT_DIR}/wasm/node/cases.json"
  local rec_dir="" rec_combo="" have_dir=0 have_combo=0
  local out_dir="" recount_dir="" others=0 expect_cases="" have_expect=0
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --wasm)
        [ "$#" -ge 2 ] || { echo "${USAGE}" >&2; exit 2; }
        wasm_arg="$(abspath "$2")"
        others=1
        shift 2
        ;;
      --wasm-simd128)
        [ "$#" -ge 2 ] || { echo "${USAGE}" >&2; exit 2; }
        wasm_simd_arg="$(abspath "$2")"
        others=1
        shift 2
        ;;
      --cases)
        [ "$#" -ge 2 ] || { echo "${USAGE}" >&2; exit 2; }
        cases="$(abspath "$2")"
        others=1
        shift 2
        ;;
      --record-dir)
        [ "$#" -ge 2 ] && [ -n "$2" ] || { echo "${USAGE}" >&2; exit 2; }
        rec_dir="$(abspath "$2")"
        have_dir=1
        others=1
        shift 2
        ;;
      --record-combination)
        [ "$#" -ge 2 ] || { echo "${USAGE}" >&2; exit 2; }
        rec_combo="$2"
        have_combo=1
        others=1
        shift 2
        ;;
      --output-dir)
        [ "$#" -ge 2 ] && [ -n "$2" ] || { echo "${USAGE}" >&2; exit 2; }
        out_dir="$(abspath "$2")"
        others=1
        shift 2
        ;;
      --recount)
        [ "$#" -ge 2 ] && [ -n "$2" ] || { echo "${USAGE}" >&2; exit 2; }
        recount_dir="$(abspath "$2")"
        shift 2
        ;;
      --expect-cases)
        [ "$#" -ge 2 ] && [ -n "$2" ] || { echo "${USAGE}" >&2; exit 2; }
        expect_cases="$(abspath "$2")"
        have_expect=1
        shift 2
        ;;
      *)
        echo "${USAGE}" >&2
        exit 2
        ;;
    esac
  done
  # 書き出しは 2 つを組で選ぶ（片方だけは誤用）。
  [ "${have_dir}" = "${have_combo}" ] || { echo "${USAGE}" >&2; exit 2; }

  # 数え直しは保存の形だけを読む。ほかの口とは併用できず、node・wasm-bindgen・cargo を要らない。
  # --expect-cases は --recount と組のときだけ受ける（保存の形の行・ケースを期待の入力と突き合わせる）。
  [ "${have_expect}" = 0 ] || [ -n "${recount_dir}" ] || { echo "${USAGE}" >&2; exit 2; }
  if [ -n "${recount_dir}" ]; then
    [ "${others}" = 0 ] || { echo "${USAGE}" >&2; exit 2; }
    need python3
    local rrc=0
    python3 -I -c "${PY_CODE}" recount "${recount_dir}" ${expect_cases:+"${expect_cases}"} || rrc=$?
    exit "${rrc}"
  fi

  need node
  need wasm-bindgen
  need python3
  if [ -z "${wasm_arg}" ] && [ -z "${wasm_simd_arg}" ]; then
    need cargo
    need jq
  fi

  # 版は完全一致で要求する（前方一致・rc 付き・別版は失敗）。.wasm のビルドより前に確かめる。
  local node_actual wb_expected wb_actual
  node_actual="$(node --version)" || die2 "node --version failed"
  [ "${node_actual}" = "${NODE_EXPECTED}" ] || die2 "node version mismatch: expected ${NODE_EXPECTED}, got ${node_actual}"
  wb_expected="$(sed -n 's/^wasm-bindgen = "=\([0-9][0-9.]*\)".*/\1/p' "${GLUE_MANIFEST}" | head -n 1)"
  [ -n "${wb_expected}" ] || die2 "cannot read the wasm-bindgen version from ${GLUE_MANIFEST}"
  wb_actual="$(wasm-bindgen --version)" || die2 "wasm-bindgen --version failed"
  [ "${wb_actual}" = "wasm-bindgen ${wb_expected}" ] || die2 "wasm-bindgen version mismatch: expected wasm-bindgen ${wb_expected}, got ${wb_actual}"
  echo "node: ${node_actual}"
  echo "wasm-bindgen: ${wb_expected}"

  # 入力を検査し、要るビルドと生成の入力の有無を語で受ける（書き出しを選んだときは組み合わせと書き出し先も、
  # .wasm のビルドより前に検査する。${rec_dir:+...} は選ばないと 0 語）。語は標準出力に出さない。
  local needs
  needs="$(python3 -I -c "${PY_CODE}" validate "${cases}" "${out_dir:--}" ${rec_dir:+"${rec_dir}" "${rec_combo}"})" || exit "$?"
  local need_scalar=0 need_simd=0 need_gen=0 w
  for w in ${needs}; do
    case "${w}" in
      scalar) need_scalar=1 ;;
      simd128) need_simd=1 ;;
      generated) need_gen=1 ;;
    esac
  done
  if [ "${need_gen}" = 1 ]; then
    need cargo
  fi

  # 一時ディレクトリは cargo の後始末も含めて、ここから使う（EXIT の trap から参照するので関数のローカルにしない）。
  work=""
  work="$(mktemp -d "${TMPDIR:-/tmp}/wasm-node-check.XXXXXX")"
  trap 'rm -rf "${work:?}"' EXIT

  # 生成の行があるときだけ、host 側の道具で入力とネイティブの参照を作って照らす（TASK-994）。
  local inputs="-"
  if [ "${need_gen}" = 1 ]; then
    inputs="${work}/inputs"
    mkdir "${inputs}"
    (cd "${ROOT_DIR}" && cargo run --manifest-path wasm/Cargo.toml -p wasm-parity-host --locked --quiet -- gen "${inputs}" >&2) || die2 "host tool failed"
    python3 -I -c "${PY_CODE}" inputs "${cases}" "${inputs}" || exit "$?"
  fi

  # 行が使うビルドの .wasm。口を渡さなければ、使うビルドだけをここで作る。
  local wasm_scalar="" wasm_simd="" target_dir=""
  if [ -z "${wasm_arg}" ] && [ -z "${wasm_simd_arg}" ] && { [ "${need_scalar}" = 1 ] || [ "${need_simd}" = 1 ]; }; then
    cd "${ROOT_DIR}"
    target_dir="$(cargo metadata --format-version 1 --no-deps --locked --manifest-path wasm/Cargo.toml | jq -r '.target_directory')"
    if [ "${need_scalar}" = 1 ]; then
      log "cargo build (wasm-glue, wasm32-unknown-unknown, profile wasm-size, scalar)"
      env -u RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS -u CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS CARGO_ENCODED_RUSTFLAGS= \
        cargo build --manifest-path wasm/Cargo.toml -p wasm-glue --locked --features stub-flow,operand-check \
        --target wasm32-unknown-unknown --profile wasm-size >&2
      wasm_scalar="${target_dir}/wasm32-unknown-unknown/wasm-size/wasm_glue.wasm"
    fi
    if [ "${need_simd}" = 1 ]; then
      log "cargo build (wasm-glue, wasm32-unknown-unknown, profile wasm-size, simd128)"
      env -u RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS -u CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS \
        CARGO_ENCODED_RUSTFLAGS="$(printf -- '-C\037target-feature=+simd128')" \
        cargo build --manifest-path wasm/Cargo.toml -p wasm-glue --locked --features stub-flow,operand-check \
        --target wasm32-unknown-unknown --profile wasm-size --target-dir "${target_dir}/node-simd128" >&2
      wasm_simd="${target_dir}/node-simd128/wasm32-unknown-unknown/wasm-size/wasm_glue.wasm"
    fi
  else
    wasm_scalar="${wasm_arg}"
    wasm_simd="${wasm_simd_arg}"
    [ "${need_scalar}" = 0 ] || [ -n "${wasm_scalar}" ] || die2 "a scalar wasm file is required (--wasm)"
    [ "${need_simd}" = 0 ] || [ -n "${wasm_simd}" ] || die2 "a simd128 wasm file is required (--wasm-simd128)"
  fi
  local glue_scalar="-" glue_simd="-" wf base
  if [ "${need_scalar}" = 1 ]; then
    wf="${wasm_scalar}"
    [ -s "${wf}" ] || die2 "missing or empty wasm file: ${wf}"
    mkdir "${work}/glue-scalar"
    wasm-bindgen --target nodejs --out-dir "${work}/glue-scalar" "${wf}" >&2 || die2 "wasm-bindgen failed"
    base="$(basename "${wf}" .wasm)"
    glue_scalar="${work}/glue-scalar/${base}.js"
    [ -s "${glue_scalar}" ] || die2 "glue was not generated: ${base}.js"
  fi
  if [ "${need_simd}" = 1 ]; then
    wf="${wasm_simd}"
    [ -s "${wf}" ] || die2 "missing or empty wasm file: ${wf}"
    mkdir "${work}/glue-simd128"
    wasm-bindgen --target nodejs --out-dir "${work}/glue-simd128" "${wf}" >&2 || die2 "wasm-bindgen failed"
    base="$(basename "${wf}" .wasm)"
    glue_simd="${work}/glue-simd128/${base}.js"
    [ -s "${glue_simd}" ] || die2 "glue was not generated: ${base}.js"
  fi

  local results="${work}/results.jsonl" outputs="${work}/outputs" saved="${work}/saved"
  mkdir "${outputs}" "${saved}"
  node "${NODE_SCRIPT}" "${glue_scalar}" "${cases}" "${results}" "${glue_simd}" "${inputs}" "${outputs}" >&2 || die2 "node run failed"

  local rc=0
  python3 -I -c "${PY_CODE}" judge "${cases}" "${results}" "${inputs}" "${outputs}" "${saved}" "${out_dir:--}" ${rec_dir:+"${rec_dir}" "${rec_combo}"} || rc=$?
  exit "${rc}"
}

main "$@"
