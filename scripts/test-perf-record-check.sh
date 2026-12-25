#!/usr/bin/env bash
# perf-record-check.sh の回帰テスト（spec TASK-27・TASK-28・TASK-2947 のポインタ）。
# 一時ディレクトリの fixture（合成のダミー値）で、終了コード・標準出力・標準エラーの文言・
# 入力の値の秘匿・入力を変更しないことを確かめる。cargo は呼ばない。
# 呼び出し元: `make test-perf-record-check`（直接実行も可。CI の `deny` ジョブも呼ぶ）。
#
# 判定は「終了コード + 標準出力の完全一致 + 標準エラーの部分一致」で行う。終了コードだけでは
# 別の理由で落ちても気付けず、検査が素通りする退行（fail-open）を見逃すため。
# 期待値を緩めない。現行の検査と食い違ったらテストでなく検査側の挙動として直す。
# 途中で止めず、最後に件数を出す。
# bash 3.2 互換（mapfile・連想配列・空配列の "${arr[@]}" を使わない）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"
reject_args "$(basename "$0")" "$@"

require_cmd python3

CHECK="${DIR}/perf-record-check.sh"
RUN_EX="${ROOT_DIR}/docs/run-record.example.json"
SESSION_EX="${ROOT_DIR}/docs/session-record.example.json"

# 検査は、記録を置くディレクトリを自分と root 以外が書き換えられると 2 で止める。作る fixture のディレクトリは、
# 呼び出し側の umask（group に書ける 002 など）によらず自分だけのものにする。
umask 077
# 作業のディレクトリは、経路を差し替えられない一時の領域の直下に排他的に作る（lib.sh の private_test_dir。Linux の
# 既定の ACL も外す）。テストはこの中の名前の権限を変えるので、ほかの人に経路を差し替えさせない。
work="$(private_test_dir test-perf-record-check)"
trap 'rm -rf "${work:?}"' EXIT
# 記入例は作業ディレクトリへ写して渡す（リポジトリの docs/ は呼び出し側の umask で group に書ける形でありうる）。
mkdir "${work}/examples"
cp "${RUN_EX}" "${work}/examples/run-record.example.json"
cp "${SESSION_EX}" "${work}/examples/session-record.example.json"
RUN_EX="${work}/examples/run-record.example.json"
SESSION_EX="${work}/examples/session-record.example.json"
IN_F="${work}/run.json"
IN2_F="${work}/run2.json"
SES_F="${work}/session.json"
OUT_F="${work}/stdout.txt"
ERR_F="${work}/stderr.txt"
MUT_PY="${work}/mut.py"
TXT_PY="${work}/txt.py"
passed=0
failed=0
rc=0

# 記入例から 1 か所だけ変えた fixture を作る Python。式は合成の固定文字列（d は辞書）。
cat >"${MUT_PY}" <<'PY'
import json, re, sys
# 記入例の小数（loadavg の固定 3 桁）は綴りのまま書き戻す。式で足す小数は通常の書き方になる。
d = json.load(open(sys.argv[1]), object_pairs_hook=lambda p: dict(p), parse_float=lambda t: "__F:" + t)
exec(sys.argv[3])
text = re.sub(r'"__F:([^"]*)"', r"\1", json.dumps(d))
with open(sys.argv[2], "w", encoding="utf-8") as f:
    f.write(text)
PY

# 記入例の文字列を 1 か所だけ置き換える Python（辞書を経由しない生の文字列の fixture 用）。
cat >"${TXT_PY}" <<'PY'
import sys
b = open(sys.argv[1], "rb").read()
b = b.replace(sys.argv[2].encode("utf-8", "surrogateescape"), sys.argv[3].encode("utf-8", "surrogateescape"), 1)
sys.stdout.buffer.write(b)
PY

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

run_check() {
  rc=0
  "${BASH}" "${CHECK}" "$@" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
}

# judge <名前> <期待コード> <期待の標準出力> [部分一致...]: 先頭が ! の語は出力に含まれないこと。
judge() {
  local name="$1" want="$2" out_want="$3" s out
  shift 3
  out="$(cat "${OUT_F}")"
  if [ "${rc}" -ne "${want}" ]; then
    report_fail "${name}" "expected exit ${want}, got ${rc}"
    return 0
  fi
  if [ "${out}" != "${out_want}" ]; then
    report_fail "${name}" "unexpected stdout"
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
      *)
        if ! grep -qF -e "${s}" "${ERR_F}"; then
          report_fail "${name}" "stderr lacks: ${s}"
          return 0
        fi
        ;;
    esac
  done
  report_ok "${name}"
}

# judge_stop <名前> <標準エラーに含む語>: 終了コード 2 で止まり、標準出力が 0 バイト（改行だけも許さない）で、
# 標準エラーに語を含み、Traceback を含まないこと。
judge_stop() {
  if [ -s "${OUT_F}" ]; then
    report_fail "$1" "stdout must be empty"
    return 0
  fi
  judge "$1" 2 "" "$2" "!Traceback"
}

# mut <src> <dst> <python 文>
mut() {
  python3 -I "${MUT_PY}" "$1" "$2" "$3"
}

# good <名前> <python 文>: 変えた run が形の検査に合格すること。
good() {
  mut "${RUN_EX}" "${IN_F}" "$2"
  run_check "${IN_F}"
  judge "$1" 0 "ok: run record shape"
}

# bad <名前> <python 文> [部分一致...]: 変えた run が違反（1）になること。
bad() {
  local name="$1" expr="$2"
  shift 2
  mut "${RUN_EX}" "${IN_F}" "${expr}"
  run_check "${IN_F}"
  judge "${name}" 1 "" "FAILED:" "$@"
}

# bad_raw <名前> <部分一致...>: ${IN_F} に在る内容が違反（1）になること。
bad_raw() {
  local name="$1"
  shift
  run_check "${IN_F}"
  judge "${name}" 1 "" "$@"
}

# raw <置き換え前> <置き換え後>: 記入例の文字列を 1 か所置き換えた fixture を ${IN_F} に作る。
raw() {
  python3 -I "${TXT_PY}" "${RUN_EX}" "$1" "$2" >"${IN_F}"
}

misuse() {
  local name="$1"
  shift
  run_check "$@"
  judge "${name}" 2 ""
}

# sess <名前> <期待コード> <期待の標準出力> <python 文(回)> <python 文(run)> [部分一致...]
# 記入例の回と run を変えて --session で流す。
sess() {
  local name="$1" want="$2" out_want="$3" sexpr="$4" rexpr="$5"
  shift 5
  mut "${SESSION_EX}" "${SES_F}" "${sexpr}"
  mut "${RUN_EX}" "${IN_F}" "${rexpr}"
  run_check --session "${SES_F}" "${IN_F}"
  judge "${name}" "${want}" "${out_want}" "$@"
}

NL=$'\n'

# 回の記録と同じディレクトリに runs/<ID>.json を置いた並び（実在の検査の前提）。
mkdir "${work}/runs"
cp "${RUN_EX}" "${work}/runs/example-run-a.json"
mut "${RUN_EX}" "${work}/runs/example-run-b.json" 'd["run_id"] = "example-run-b"'

# ---- 形の検査: 合格 ----

run_check "${RUN_EX}"
judge "pass: example in repo" 0 "ok: run record shape"

good "pass: field order changed" 'd = dict(reversed(list(d.items())))'
good "pass: label with reason" 'd["label"] = "pending"; d["label_reason"] = "threshold-unapproved"'
good "pass: label not-run" 'd["label"] = "not-run"; d["label_reason"] = "permission-missing"'
good "pass: label indeterminate" 'd["label"] = "indeterminate"; d["label_reason"] = "machine-unreachable"'
good "pass: label indeterminate evidence-missing" 'd["label"] = "indeterminate"; d["label_reason"] = "evidence-missing"'
good "pass: label indeterminate environment-differs" 'd["label"] = "indeterminate"; d["label_reason"] = "environment-differs"'
good "pass: session none" 'd["session_ref"] = "_none"'
good "pass: baseline crates-io" 'd["wgpu_baseline"] = {"version": "0.0.0", "source": "crates-io", "lockfile_sha256": "_unavailable", "basis": "BASIS-0"}'
good "pass: baseline git" 'd["wgpu_baseline"] = {"version": "0.0.0", "source": "git", "git_repository": "https://example.invalid/w.git", "git_tag": "example-tag", "git_commit": "_unavailable", "lockfile_sha256": "_unavailable", "basis": "BASIS-0"}'
good "pass: vulkan env" 'e = d["environment"]; del e["xcode_version"], e["metal_toolchain"]; e["driver_version"] = "0.0.1"; e["sdk_versions"] = {"vulkan-sdk": "0.0.2"}; d["machine_combination"] = "vulkan-node-a"; d["machine"] = "node-a"'
good "pass: cuda env nulls" 'e = d["environment"]; del e["xcode_version"], e["metal_toolchain"]; e["driver_version"] = "_unavailable"; e["sdk_versions"] = None; d["machine_combination"] = "cuda-node-b"; d["machine"] = "node-b"'
good "pass: gpu sample unavailable" 'd["body"]["gpu_ns"]["measured"][1] = None; d["body"]["stats"]["gpu_ns"] = None'
good "pass: unavailable strings and nulls" 'e = d["environment"]; e["gpu"] = "_unavailable"; e["feature_set"] = None; e["before"]["low_power_mode"] = None; e["before"]["loadavg"] = None; d["evidence"]["output_sha256"] = "_no-output"; d["evidence"]["kernel_sha256"] = None'
good "pass: processed count and instructions" 'd["body"]["processed_count"] = 7; d["body"]["instructions_found"] = {"example-insn": True}'
good "pass: median with half" 'd["body"]["stats"]["cpu_ns"]["median"] = 20.5'
good "pass: equal start and end" 'd["ended_utc"] = d["started_utc"]'

# ---- 形の検査: 欄の集合 ----

for f in schema_version run_id task_ids behavior_ids machine_combination machine label body_kind \
  started_utc ended_utc session_ref evidence environment body; do
  bad "set: missing ${f}" "del d['${f}']" "field ${f}: missing"
done
for f in adapter_backend adapter_name kernel_sha256 artifact_sha256 input_sha256 output_sha256; do
  bad "set: missing evidence.${f}" "del d['evidence']['${f}']" "field evidence.${f}: missing"
done
for f in gpu cpu os_name os_version rustc_version repo_commit cargo_lock_sha256 build_profile \
  feature_set target_features shader_compile_options library_versions validation_layers \
  xcode_version metal_toolchain before after; do
  bad "set: missing environment.${f}" "del d['environment']['${f}']" "field environment.${f}: missing"
done
for f in utc power_source low_power_mode thermal_warning loadavg; do
  bad "set: missing environment.before.${f}" "del d['environment']['before']['${f}']" "field environment.before.${f}: missing"
done
for f in sample_counts submission_count dispatch_count processed_count instructions_found cpu_ns gpu_ns stats; do
  bad "set: missing body.${f}" "del d['body']['${f}']" "field body.${f}: missing"
done
bad "set: extra top-level field" 'd["zzz-extra-key"] = 1' "1 field(s) not in the table" "!zzz-extra-key"
bad "set: extra nested field" 'd["environment"]["zzz-extra-key"] = 1' "1 field(s) not in the table at environment" "!zzz-extra-key"
bad "set: label_reason without reason label" 'd["label_reason"] = "threshold-unapproved"' "1 field(s) not in the table"
bad "set: reason label without label_reason" 'd["label"] = "pending"' "field label_reason: missing"
bad "set: wrong reason for label" 'd["label"] = "pending"; d["label_reason"] = "permission-missing"' "field label_reason: invalid value"
bad "set: vulkan fields on metal combination" 'd["environment"]["driver_version"] = "0.0.1"' "1 field(s) not in the table at environment"
bad "set: metal fields on vulkan combination" 'd["machine_combination"] = "vulkan-node-a"' "field environment.driver_version: missing"
bad "set: git fields on crates-io baseline" 'd["wgpu_baseline"] = {"version": "0.0.0", "source": "crates-io", "git_tag": "t", "lockfile_sha256": "_unavailable", "basis": "BASIS-0"}' "1 field(s) not in the table at wgpu_baseline"
bad "set: git baseline lacks git fields" 'd["wgpu_baseline"] = {"version": "0.0.0", "source": "git", "lockfile_sha256": "_unavailable", "basis": "BASIS-0"}' "field wgpu_baseline.git_tag: missing"
bad "set: baseline basis unavailable word" 'd["wgpu_baseline"] = {"version": "0.0.0", "source": "crates-io", "lockfile_sha256": "_unavailable", "basis": "_unavailable"}' "field wgpu_baseline.basis: invalid value"
bad "set: stats key missing" 'del d["body"]["stats"]["cpu_ns"]["p95"]' "field body.stats.cpu_ns.p95: missing"
bad "set: sample_counts extra" 'd["body"]["sample_counts"]["x"] = 1' "1 field(s) not in the table at body.sample_counts"

# ---- 形の検査: 型・値の形 ----

bad "type: submission_count bool" 'd["body"]["submission_count"] = True' "field body.submission_count: invalid value"
bad "type: submission_count string" 'd["body"]["submission_count"] = "5"' "field body.submission_count: invalid value"
bad "type: submission_count float" 'd["body"]["submission_count"] = 5.5' "field body.submission_count: invalid value"
bad "type: submission_count negative" 'd["body"]["submission_count"] = -1' "field body.submission_count: invalid value"
bad "type: submission_count too large" 'd["body"]["submission_count"] = 1 << 64' "field body.submission_count: invalid value"
bad "type: sample bool" 'd["body"]["cpu_ns"]["measured"][0] = True' "field body.cpu_ns.measured: invalid value"
bad "type: cpu sample null" 'd["body"]["cpu_ns"]["measured"][0] = None' "field body.cpu_ns.measured: invalid value"
bad "type: gpu sample float" 'd["body"]["gpu_ns"]["measured"][0] = 1.5' "field body.gpu_ns.measured: invalid value"
good "pass: median at limit" 'd["body"]["stats"]["cpu_ns"]["median"] = 4503599627370496'
good "pass: median half below limit" 'd["body"]["stats"]["cpu_ns"]["median"] = 4503599627370495.5'
bad "type: median int over limit" 'd["body"]["stats"]["cpu_ns"]["median"] = 4503599627370497' "field body.stats.cpu_ns.median: invalid value"
bad "type: median half over limit" 'd["body"]["stats"]["cpu_ns"]["median"] = 4503599627370496.5' "field body.stats.cpu_ns.median: invalid value"
bad "type: median half over u64" 'd["body"]["stats"]["cpu_ns"]["median"] = 18446744073709551616.5' "field body.stats.cpu_ns.median: invalid value"
bad "type: median not half" 'd["body"]["stats"]["cpu_ns"]["median"] = 20.3' "field body.stats.cpu_ns.median: invalid value"
bad "type: median string" 'd["body"]["stats"]["cpu_ns"]["median"] = "20"' "field body.stats.cpu_ns.median: invalid value"
bad "type: cpu stats null" 'd["body"]["stats"]["cpu_ns"] = None' "field body.stats.cpu_ns: not an object"
bad "type: instructions value" 'd["body"]["instructions_found"] = {"a": 1}' "field body.instructions_found: invalid value"
bad "type: processed_count string" 'd["body"]["processed_count"] = "1"' "field body.processed_count: invalid value"
bad "type: bool field string" 'd["environment"]["before"]["low_power_mode"] = "false"' "field environment.before.low_power_mode: invalid value"
bad "type: loadavg wrong length" 'd["environment"]["before"]["loadavg"] = [1.000, 2.000]' "field environment.before.loadavg: invalid value"
bad "type: loadavg three digits needed" 'd["environment"]["before"]["loadavg"] = [1.0, 2.0, 3.0]' "field environment.before.loadavg: invalid value"
bad "type: body not object" 'd["body"] = []' "field body: invalid value"
bad "form: schema_version" 'd["schema_version"] = "2"' "field schema_version: invalid value"
bad "form: run_id upper" 'd["run_id"] = "Run-1"' "field run_id: invalid value"
bad "form: run_id reserved" 'd["run_id"] = "_none"' "field run_id: invalid value"
bad "form: session_ref upper" 'd["session_ref"] = "_NONE"' "field session_ref: invalid value"
bad "form: task id lower" 'd["task_ids"] = ["task-27"]' "field task_ids: invalid value"
bad "form: machine" 'd["machine"] = "laptop"' "field machine: invalid value"
bad "form: combination" 'd["machine_combination"] = "metal-node-a"' "field machine_combination: invalid value"
bad "form: label" 'd["label"] = "maybe"' "field label: invalid value"
bad "form: body_kind" 'd["body_kind"] = "other"' "field body_kind: invalid value"
# ---- 検出の結果の記録（detection-summary） ----

# 記入例（metal）の外枠のまま、本体だけを検出の結果の形にする。
DET='d["body_kind"] = "detection-summary"; d["body"] = {"route": "metal", "limitations": ["same-model-family", "new-means-suites"]}'
# 外枠を vulkan・cuda の組み合わせにする。
DET_ENV='e = d["environment"]; del e["xcode_version"], e["metal_toolchain"]; e["driver_version"] = "_unavailable"; e["sdk_versions"] = None; d["machine"] = "node-b"'
good "detection: metal" "${DET}"
good "detection: word order is free" "${DET}; d['body']['limitations'].reverse()"
for r in vulkan cuda; do
  good "detection: ${r}" "${DET}; ${DET_ENV}; d['machine_combination'] = '${r}-node-b'; d['body']['route'] = '${r}'"
done
bad "detection: limitations missing" "${DET}; del d['body']['limitations']" "field body.limitations: missing"
bad "detection: limitations null" "${DET}; d['body']['limitations'] = None" "field body.limitations: invalid value"
bad "detection: limitations empty" "${DET}; d['body']['limitations'] = []" "field body.limitations: invalid value"
bad "detection: limitations string" "${DET}; d['body']['limitations'] = 'same-model-family'" "field body.limitations: invalid value"
bad "detection: without same-model-family" "${DET}; d['body']['limitations'] = ['new-means-suites']" "field body.limitations: invalid value"
bad "detection: without new-means-suites" "${DET}; d['body']['limitations'] = ['same-model-family']" "field body.limitations: invalid value"
bad "detection: duplicated word" "${DET}; d['body']['limitations'] = ['same-model-family', 'same-model-family']" "field body.limitations: invalid value"
bad "detection: unknown word added" "${DET}; d['body']['limitations'].append('zzz-extra-word')" "field body.limitations: invalid value" "!zzz-extra-word"
bad "detection: non-string element" "${DET}; d['body']['limitations'] = ['same-model-family', 1]" "field body.limitations: invalid value"
bad "detection: route missing" "${DET}; del d['body']['route']" "field body.route: missing"
bad "detection: interop route" "${DET}; d['body']['route'] = 'interop'" "field body.route: invalid value"
bad "detection: route differs from combination" "${DET}; d['body']['route'] = 'cuda'" "field body.route: differs from machine_combination"
bad "detection: extra body field" "${DET}; d['body']['zzz-extra-key'] = 1" "1 field(s) not in the table at body" "!zzz-extra-key"
bad "detection: perf body" 'd["body_kind"] = "detection-summary"' "field body.route: missing" "field body.limitations: missing"
bad "detection: detection body under perf-samples" "${DET}; d['body_kind'] = 'perf-samples'" "field body.sample_counts: missing"
sess "detection: eligible in a session" 0 "session: eligible${NL}run 1: eligible" 'pass' "${DET}"
sess "detection: excluded on battery" 1 "session: eligible${NL}run 1: excluded: power-not-ac" 'pass' "${DET}; d['environment']['before']['power_source'] = 'battery'"

bad "form: time not a date" 'd["started_utc"] = "2000-02-30T00:00:00Z"' "field started_utc: invalid value"
bad "form: time no Z" 'd["started_utc"] = "2000-01-01T00:00:00"' "field started_utc: invalid value"
bad "form: sha upper" 'd["evidence"]["output_sha256"] = "A" * 64' "field evidence.output_sha256: invalid value"
bad "form: sha short" 'd["evidence"]["kernel_sha256"] = {"k": "00"}' "field evidence.kernel_sha256: invalid value"
bad "form: map key reserved" 'd["evidence"]["kernel_sha256"] = {"_k": "0" * 64}' "field evidence.kernel_sha256: invalid value"
bad "form: no_output outside output_sha256" 'd["environment"]["gpu"] = "_no-output"' "field environment.gpu: invalid value"
bad "form: unavailable in label" 'd["label"] = "_unavailable"' "field label: invalid value"
bad "form: commit length" 'd["environment"]["repo_commit"] = "0" * 64' "field environment.repo_commit: invalid value"
bad "form: os_name" 'd["environment"]["os_name"] = "plan9"' "field environment.os_name: invalid value"
bad "form: power_source" 'd["environment"]["before"]["power_source"] = "solar"' "field environment.before.power_source: invalid value"
bad "form: option token slash" 'd["environment"]["feature_set"] = ["a/b"]' "field environment.feature_set: invalid value"
bad "form: device name leading space" 'd["environment"]["gpu"] = " x"' "field environment.gpu: invalid value"
bad "form: baseline version leading zero" 'd["wgpu_baseline"] = {"version": "01.0.0", "source": "crates-io", "lockfile_sha256": "_unavailable", "basis": "B"}' "field wgpu_baseline.version: invalid value"
bad "form: baseline repo http" 'd["wgpu_baseline"] = {"version": "0.0.0", "source": "git", "git_repository": "http://example.invalid/w.git", "git_tag": "t", "git_commit": "_unavailable", "lockfile_sha256": "_unavailable", "basis": "B"}' "field wgpu_baseline.git_repository: invalid value"
bad "form: unknown reserved word" 'd["environment"]["os_version"] = "_other"' "field environment.os_version: invalid value"

# ---- 形の検査: 配列の長さ・時刻順・整合 ----

bad "len: cpu cold differs" 'd["body"]["cpu_ns"]["cold"] = [1, 2]' "field body.cpu_ns.cold: length differs"
bad "len: gpu measured differs" 'd["body"]["gpu_ns"]["measured"] = [1]' "field body.gpu_ns.measured: length differs"
bad "len: measured zero" 'd["body"]["sample_counts"]["measured"] = 0; d["body"]["cpu_ns"]["measured"] = []; d["body"]["gpu_ns"]["measured"] = []' "field body.sample_counts.measured: invalid value"
bad "gpu: stats present with null sample" 'd["body"]["gpu_ns"]["measured"][1] = None' "field body.stats.gpu_ns: must be null"
bad "gpu: stats null without null sample" 'd["body"]["stats"]["gpu_ns"] = None' "field body.stats.gpu_ns: must not be null"
bad "order: started after ended" 'd["ended_utc"] = "2000-01-01T00:01:00Z"' "started_utc is after ended_utc"

# ---- 入力の読み ----

printf '%s' '{"a":1,"a":2}' >"${IN_F}"
bad_raw "input: duplicate field" "duplicate field"
raw '"run_id":"example-run-a"' '"run_id":"example-run-a","run_id":"x"'
bad_raw "input: duplicate field in example" "duplicate field"
raw '"median":20' '"median":NaN'
bad_raw "input: NaN" "not valid JSON"
raw '"median":20' '"median":Infinity'
bad_raw "input: Infinity" "not valid JSON"
raw '"median":20' '"median":2e1'
bad_raw "input: exponent number" "field body.stats.cpu_ns.median: invalid value"
raw 'Example CPU' 'Exampl'$'\xc3\xa9'
bad_raw "input: non-ascii bytes" "not ASCII"
printf '%s' '[]' >"${IN_F}"
bad_raw "input: top level array" "top level is not an object"
printf '%s' '{' >"${IN_F}"
bad_raw "input: truncated" "not valid JSON"
: >"${IN_F}"
bad_raw "input: empty file" "not valid JSON"
printf '%s' '"x"' >"${IN_F}"
bad_raw "input: top level string" "top level is not an object"
python3 -I -c 'print("[" * 100000)' >"${IN_F}"
bad_raw "input: deep nesting" "not valid JSON"
head -c 9437184 /dev/zero | tr '\0' ' ' >"${IN_F}"
bad_raw "input: too large" "too large"

# ---- 誤用 ----

misuse "misuse: no arguments"
misuse "misuse: unknown option" --bogus "${RUN_EX}"
misuse "misuse: two run paths without --session" "${RUN_EX}" "${RUN_EX}"
misuse "misuse: --session without value" --session
misuse "misuse: missing path" "${work}/missing.json"
# 置き場は自分だけのディレクトリ（work の親は /tmp のような sticky の共有の場所でありうるので、work の中に作る）。
mkdir "${work}/a-dir"
run_check "${work}/a-dir"
judge "input: directory" 1 "" "not a regular file"
rmdir "${work}/a-dir"
misuse "misuse: session path missing" --session "${work}/missing.json" "${RUN_EX}"
mut "${SESSION_EX}" "${SES_F}" 'pass'
run_check --session "${SES_F}" "${work}/missing.json"
judge "misuse: run path missing in session mode" 2 "session: eligible"

# ---- 秘匿 ----

bad "secret: value not echoed" 'd["environment"]["gpu"] = "SECRET/MARKER-VALUE"' "field environment.gpu: invalid value" "!MARKER-VALUE"
bad "secret: extra key name not echoed" 'd["SECRET-MARKER-KEY"] = 1' "1 field(s) not in the table" "!SECRET-MARKER-KEY"
bad "secret: id value not echoed" 'd["run_id"] = "SECRET-MARKER-ID"' "field run_id: invalid value" "!SECRET-MARKER-ID"

# ---- 判定に使えるか（--session）----

mut "${SESSION_EX}" "${SES_F}" 'pass'
run_check --session "${SES_F}" "${RUN_EX}"
judge "session: examples are eligible" 0 "session: eligible${NL}run 1: eligible"
run_check --session "${SES_F}"
judge "session: no runs" 0 "session: eligible"
run_check --session "${SES_F}" "${work}/runs/example-run-a.json"
judge "session: run record from runs dir" 0 "session: eligible${NL}run 1: eligible"
run_check --session "${SESSION_EX}" "${RUN_EX}"
judge "session: docs examples have no runs dir" 1 "session: excluded: run-record-missing${NL}run 1: excluded: session-excluded" "run_ids[1]: run record not found" "!example-run-a"

sess "session: mismatch" 1 "session: eligible${NL}run 1: excluded: session-mismatch" 'pass' 'd["session_ref"] = "other-session"'
sess "session: run without session" 1 "session: eligible${NL}run 1: excluded: no-session" 'pass' 'd["session_ref"] = "_none"'
sess "session: window start" 1 "session: eligible${NL}run 1: excluded: outside-session-window" 'pass' 'd["started_utc"] = "2000-01-01T00:01:00Z"'
sess "session: window end" 1 "session: eligible${NL}run 1: excluded: outside-session-window" 'pass' 'd["ended_utc"] = "2000-01-01T00:04:00Z"'
sess "session: battery before" 1 "session: eligible${NL}run 1: excluded: power-not-ac" 'pass' 'd["environment"]["before"]["power_source"] = "battery"'
sess "session: power unavailable after" 1 "session: eligible${NL}run 1: excluded: power-not-ac" 'pass' 'd["environment"]["after"]["power_source"] = "_unavailable"'
sess "session: low power before" 1 "session: eligible${NL}run 1: excluded: low-power-mode" 'pass' 'd["environment"]["before"]["low_power_mode"] = True'
sess "session: low power after" 1 "session: eligible${NL}run 1: excluded: low-power-mode" 'pass' 'd["environment"]["after"]["low_power_mode"] = True'
sess "session: thermal warning" 1 "session: eligible${NL}run 1: excluded: thermal-warning" 'pass' 'd["environment"]["after"]["thermal_warning"] = True'
sess "session: validation layers" 1 "session: eligible${NL}run 1: excluded: validation-layers-enabled" 'pass' 'd["environment"]["validation_layers"] = "enabled"'
sess "session: unavailable env string" 1 "session: eligible${NL}run 1: excluded: unavailable-field" 'pass' 'd["environment"]["gpu"] = "_unavailable"'
sess "session: unavailable env null" 1 "session: eligible${NL}run 1: excluded: unavailable-field" 'pass' 'd["environment"]["before"]["thermal_warning"] = None'
sess "session: unavailable evidence null" 1 "session: eligible${NL}run 1: excluded: unavailable-field" 'pass' 'd["evidence"]["input_sha256"] = None'
sess "session: unavailable output" 1 "session: eligible${NL}run 1: excluded: unavailable-field" 'pass' 'd["evidence"]["output_sha256"] = "_unavailable"'
sess "session: no output is usable" 0 "session: eligible${NL}run 1: eligible" 'pass' 'd["evidence"]["output_sha256"] = "_no-output"'
sess "session: invalid run shape" 1 "session: eligible${NL}run 1: excluded: invalid-shape" 'pass' 'del d["body"]' "field body: missing"
sess "session: low power mode" 1 "session: excluded: low-power-mode${NL}run 1: excluded: session-excluded" 'd["low_power_mode"] = True' 'pass'
sess "session: interrupted" 1 "session: excluded: interrupted${NL}run 1: excluded: session-excluded" 'd["interrupted"] = True' 'pass'

mut "${SESSION_EX}" "${SES_F}" 'd["low_power_mode"] = True'
run_check --session "${SES_F}"
judge "session: low power mode without runs" 1 "session: excluded: low-power-mode"
mut "${SESSION_EX}" "${SES_F}" 'del d["session"]'
run_check --session "${SES_F}" "${RUN_EX}"
judge "session: invalid session record" 1 "" "field session: missing"
mut "${SESSION_EX}" "${SES_F}" 'pass'
mut "${RUN_EX}" "${IN_F}" 'pass'
run_check --session "${SES_F}" "${IN_F}" "${IN_F}"
judge "session: duplicate run id" 1 "session: eligible${NL}run 1: eligible${NL}run 2: excluded: duplicate-run-id"
mut "${RUN_EX}" "${IN2_F}" 'd["run_id"] = "example-run-b"'
run_check --session "${SES_F}" "${IN_F}" "${IN2_F}"
judge "session: two eligible runs" 0 "session: eligible${NL}run 1: eligible${NL}run 2: eligible"
mut "${RUN_EX}" "${IN2_F}" 'd["run_id"] = "example-run-b"; d["environment"]["before"]["power_source"] = "ups"'
run_check --session "${SES_F}" "${IN_F}" "${IN2_F}"
judge "session: one of two excluded" 1 "session: eligible${NL}run 1: eligible${NL}run 2: excluded: power-not-ac"
run_check --session "${SES_F}" "${IN_F}" "${work}/missing.json"
judge "session: stops with 2 on missing run path" 2 "session: eligible${NL}run 1: eligible"

# ---- 回の run_ids との突き合わせ（所属・実在。spec TASK-2947 のポインタ）----

# 走査しないことの確かめ用: run_ids に無いファイルと、ディレクトリの entry。
printf '%s' '{}' >"${work}/runs/unlisted.json"
mkdir "${work}/runs/dir-entry.json"
sess "session: run_id not in run_ids" 1 "session: eligible${NL}run 1: excluded: not-in-run-ids" 'pass' 'd["run_id"] = "orphan-run"'
mut "${SESSION_EX}" "${SES_F}" 'd["run_ids"] = []'
mut "${RUN_EX}" "${IN_F}" 'pass'
run_check --session "${SES_F}"
judge "session: empty run_ids and no run" 0 "session: eligible"
run_check --session "${SES_F}" "${IN_F}"
judge "session: empty run_ids with a run" 1 "session: eligible${NL}run 1: excluded: not-in-run-ids"
sess "session: mismatch wins over not in run_ids" 1 "session: eligible${NL}run 1: excluded: session-mismatch" 'pass' 'd["session_ref"] = "other-session"; d["run_id"] = "orphan-run"'
sess "session: not in run_ids wins over window" 1 "session: eligible${NL}run 1: excluded: not-in-run-ids" 'pass' 'd["run_id"] = "orphan-run"; d["started_utc"] = "2000-01-01T00:01:00Z"'
sess "session: subset of runs is enough" 0 "session: eligible${NL}run 1: eligible" 'pass' 'pass'
sess "session: missing run record" 1 "session: excluded: run-record-missing${NL}run 1: excluded: session-excluded" 'd["run_ids"] = ["example-run-a", "example-run-b", "secret-marker-id"]' 'pass' "run_ids[3]: run record not found" "!secret-marker-id"
sess "session: low power wins over missing record" 1 "session: excluded: low-power-mode${NL}run 1: excluded: session-excluded" 'd["low_power_mode"] = True; d["run_ids"] = ["secret-marker-id"]' 'pass' "run_ids[1]: run record not found" "!secret-marker-id"
sess "session: interrupted wins over missing record" 1 "session: excluded: interrupted${NL}run 1: excluded: session-excluded" 'd["interrupted"] = True; d["run_ids"] = ["secret-marker-id"]' 'pass' "run_ids[1]: run record not found"
sess "session: extra file in runs is ignored" 0 "session: eligible${NL}run 1: eligible" 'pass' 'pass'
sess "session: runs entry is a directory" 1 "session: excluded: run-record-missing${NL}run 1: excluded: session-excluded" 'd["run_ids"] = ["example-run-a", "dir-entry"]' 'pass' "run_ids[2]: run record not found"
mut "${SESSION_EX}" "${SES_F}" 'pass'
mut "${RUN_EX}" "${IN_F}" 'pass'
mkdir "${work}/sub"
rc=0
(cd "${work}/sub" && "${BASH}" "${CHECK}" --session ../session.json ../run.json) >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
judge "session: relative paths from another cwd" 0 "session: eligible${NL}run 1: eligible"
rmdir "${work}/sub"

# ---- CPU の時計の分解能の 1 行（--clock。TASK-2950・Issue #8489 のポインタ）----

CS="${work}/cs"
mkdir -p "${CS}/runs" "${CS}/clock" "${CS}/logs"
cp "${RUN_EX}" "${CS}/runs/example-run-a.json"
cp "${work}/runs/example-run-b.json" "${CS}/runs/example-run-b.json"
RC_BASE="${work}/rc-base.json"
PB_BEFORE="${work}/pb-before-base.json"
PB_AFTER="${work}/pb-after-base.json"
RC_F="${CS}/clock/rc.json"
RC2_F="${CS}/clock/rc2.json"
printf '%s' '{"task_id":"TASK-2950","run_id":"example-clock-a","session_ref":"example-session","started_utc":"2000-01-01T00:02:10Z","ended_utc":"2000-01-01T00:02:20Z","repo_commit":"0000000000000000000000000000000000000000","clock":"cpu-instant","readings":1000000,"resolution_ns":41,"differences":[[0,999990],[41,9]]}' >"${RC_BASE}"
printf '%s' '{"utc":"2000-01-01T00:02:00Z","power_source":"ac","low_power_mode":false,"thermal_warning":false,"loadavg":[1.5,0.25,12.0],"reference":{"sleep_minutes":1,"display_sleep_minutes":2,"disk_sleep_minutes":3},"unavailable":[],"not_probed":["resident_process_stopped","gui_login_state"]}' >"${PB_BEFORE}"
printf '%s' '{"utc":"2000-01-01T00:02:30Z","power_source":"ac","low_power_mode":false,"thermal_warning":false,"loadavg":[1.5,0.25,12.0],"reference":{"sleep_minutes":1,"display_sleep_minutes":2,"disk_sleep_minutes":3},"unavailable":[],"not_probed":["resident_process_stopped","gui_login_state"]}' >"${PB_AFTER}"

# cs_reset <rc の python 文> <前の probe の python 文> <後の probe の python 文>: 良い一式を作り直して 1 か所ずつ変える。
cs_reset() {
  rm -rf "${CS}/clock" "${CS}/logs"
  mkdir "${CS}/clock" "${CS}/logs"
  mut "${SESSION_EX}" "${CS}/session.json" 'pass'
  mut "${RC_BASE}" "${RC_F}" "$1"
  mut "${PB_BEFORE}" "${CS}/logs/probe-before.json" "$2"
  mut "${PB_AFTER}" "${CS}/logs/probe-after.json" "$3"
}

# clk <名前> <期待コード> <時計の行の期待> <rc 文> <前 probe 文> <後 probe 文> [部分一致...]
clk() {
  local name="$1" want="$2" line="$3" rce="$4" be="$5" ae="$6"
  shift 6
  cs_reset "${rce}" "${be}" "${ae}"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "${name}" "${want}" "session: eligible${NL}${line}" "$@"
}

clk "clock: eligible" 0 "clock 1: eligible" 'pass' 'pass' 'pass'
clk "clock: eligible with equal probe and run times" 0 "clock 1: eligible" 'd["started_utc"] = "2000-01-01T00:02:00Z"; d["ended_utc"] = "2000-01-01T00:02:30Z"' 'pass' 'pass'
clk "clock: loadavg with long fraction rejected as invalid probe" 1 "clock 1: excluded: probe-invalid" 'pass' 'd["loadavg"] = [1.2345, 0.25, 12.0]' 'pass'
clk "clock: loadavg integers accepted" 0 "clock 1: eligible" 'pass' 'd["loadavg"] = [1, 2, 3]' 'pass'
# ID は型と長さを先に見る（区切りの多い長大な ID でも正規表現の照合に入らず invalid-shape）。
clk "clock: a very long run_id is invalid-shape" 1 "clock 1: excluded: invalid-shape" 'd["run_id"] = "a-" * 5000000 + "a"' 'pass' 'pass' "field run_id"
clk "clock: a very long session_ref is invalid-shape" 1 "clock 1: excluded: invalid-shape" 'd["session_ref"] = "a-" * 5000000 + "a"' 'pass' 'pass' "field session_ref"
for pair in \
  'reference missing|del d["reference"]' \
  'reference not an object|d["reference"] = []' \
  'reference key missing|del d["reference"]["disk_sleep_minutes"]' \
  'reference extra key|d["reference"]["zzz"] = 1' \
  'reference negative|d["reference"]["sleep_minutes"] = -1' \
  'reference string|d["reference"]["sleep_minutes"] = "1"' \
  'not_probed missing|del d["not_probed"]' \
  'not_probed not a list|d["not_probed"] = "x"' \
  'not_probed number item|d["not_probed"] = [1]' \
  'not_probed empty|d["not_probed"] = []' \
  'not_probed lists a judged field|d["not_probed"] = ["resident_process_stopped", "gui_login_state", "power_source"]' \
  'not_probed unknown name|d["not_probed"] = ["resident_process_stopped", "power_source"]' \
  'not_probed duplicate|d["not_probed"] = ["resident_process_stopped", "resident_process_stopped"]' \
  'a field named in not_probed is present|d["gui_login_state"] = "logged-in"' \
  'a field not in the table|d["zzz"] = 1' \
  'unavailable missing|del d["unavailable"]'; do
  clk "clock: probe shape: ${pair%%|*}" 1 "clock 1: excluded: probe-invalid" 'pass' 'pass' "${pair#*|}"
done
clk "clock: probe reference key order does not matter" 0 "clock 1: eligible" 'pass' 'd["reference"] = dict(reversed(list(d["reference"].items())))' 'pass'
# probe は 16 KiB まで。整数は数に変える前に 20 桁までに限る。
clk "clock: probe over the size limit" 1 "clock 1: excluded: probe-invalid" 'pass' 'd["unavailable"] = ["x" * 20000]' 'pass'
clk "clock: probe integer over 20 digits" 1 "clock 1: excluded: probe-invalid" 'pass' 'pass' 'd["reference"]["sleep_minutes"] = 10 ** 25'
clk "clock: probe not_probed order does not matter" 0 "clock 1: eligible" 'pass' 'pass' 'd["not_probed"] = ["gui_login_state", "resident_process_stopped"]'
clk "clock: probe reference null is unavailable" 1 "clock 1: excluded: unavailable-field" 'pass' 'd["reference"]["sleep_minutes"] = None; d["unavailable"] = ["reference.sleep_minutes"]' 'pass'

# 時計の行 2 つ・run との組み合わせ
cs_reset 'pass' 'pass' 'pass'
mut "${RC_BASE}" "${RC2_F}" 'd["run_id"] = "example-clock-b"'
run_check --session "${CS}/session.json" --clock "${RC_F}" --clock "${RC2_F}"
judge "clock: two eligible lines" 0 "session: eligible${NL}clock 1: eligible${NL}clock 2: eligible"
mut "${RC_BASE}" "${RC2_F}" 'd["task_id"] = "TASK-0"'
run_check --session "${CS}/session.json" --clock "${RC2_F}" --clock "${RC_F}"
judge "clock: numbering follows the argument order" 1 "session: eligible${NL}clock 1: excluded: invalid-shape${NL}clock 2: eligible" "FAILED:"
mut "${RC_BASE}" "${RC2_F}" 'pass'
run_check --session "${CS}/session.json" --clock "${RC_F}" --clock "${RC2_F}"
judge "clock: duplicate run id between clock lines" 1 "session: eligible${NL}clock 1: eligible${NL}clock 2: excluded: duplicate-run-id"
mut "${RUN_EX}" "${IN_F}" 'pass'
run_check --session "${CS}/session.json" --clock "${RC_F}" "${IN_F}"
judge "clock: run lines come first" 0 "session: eligible${NL}run 1: eligible${NL}clock 1: eligible"
mut "${RC_BASE}" "${RC2_F}" 'd["run_id"] = "example-run-a"'
run_check --session "${CS}/session.json" --clock "${RC2_F}" "${IN_F}"
judge "clock: duplicate run id with a passed run" 1 "session: eligible${NL}run 1: eligible${NL}clock 1: excluded: duplicate-run-id"
# `--clock` と混ぜたときは、壊れた・無い run をその run の除外にして、時計の行の判定を続ける。
printf '%s' '{"run_id":' >"${work}/broken-run.json"
run_check --session "${CS}/session.json" --clock "${RC_F}" "${work}/broken-run.json" "${IN_F}"
judge "clock: a run that is not JSON is excluded and the clock line is judged" 1 "session: eligible${NL}run 1: excluded: invalid-shape${NL}run 2: eligible${NL}clock 1: eligible" "FAILED:"
run_check --session "${CS}/session.json" --clock "${RC_F}" "${work}/no-such-run.json"
judge "clock: a missing run is excluded and the clock line is judged" 1 "session: eligible${NL}run 1: excluded: invalid-shape${NL}clock 1: eligible" "FAILED:"
rm "${work}/broken-run.json"
# run の記録は待たずに開く。FIFO を渡しても書き手を待って止まらず、混ぜたときはその run の除外にする。
mkfifo "${work}/fifo-run.json"
run_check --session "${CS}/session.json" --clock "${RC_F}" "${work}/fifo-run.json"
judge "clock: a fifo run is excluded without waiting and the clock line is judged" 1 "session: eligible${NL}run 1: excluded: invalid-shape${NL}clock 1: eligible" "not a regular file"
run_check "${work}/fifo-run.json"
judge "input: a fifo run is rejected without waiting" 1 "" "not a regular file"
rm "${work}/fifo-run.json"
# JSON の整数は数に変える前に 20 桁までに限る（極端に長い整数でも時間をかけずに拒む）。
python3 -I -c '
import sys
open(sys.argv[1], "w").write("{\"run_id\":" + "1" * 1000000 + "}")' "${work}/long-int-run.json"
run_check "${work}/long-int-run.json"
judge "input: integer over 20 digits is rejected before conversion" 1 "" "integer longer than 20 digits"
run_check --session "${CS}/session.json" --clock "${RC_F}" "${work}/long-int-run.json"
judge "clock: a run with a long integer is excluded and the clock line is judged" 1 "session: eligible${NL}run 1: excluded: invalid-shape${NL}clock 1: eligible" "integer longer than 20 digits"
rm "${work}/long-int-run.json"
# 小数の中央値は整数部の桁数を先に絞る（極端に長い整数部でも例外にせず形の違反。混ぜたときは時計の行の判定まで続ける）。
mut "${RUN_EX}" "${work}/long-median-run.json" 'd["body"]["stats"]["cpu_ns"]["median"] = "__M__"'
python3 -I -c '
import sys
p = sys.argv[1]
t = open(p).read()
open(p, "w").write(t.replace("\"__M__\"", "1" * 5000 + ".5"))' "${work}/long-median-run.json"
run_check "${work}/long-median-run.json"
judge "input: a median with a very long integer part is a violation" 1 "" "field body.stats.cpu_ns.median: invalid value" "!Traceback"
run_check --session "${CS}/session.json" --clock "${RC_F}" "${work}/long-median-run.json"
judge "clock: a run with a very long median is excluded and the clock line is judged" 1 "session: eligible${NL}run 1: excluded: invalid-shape${NL}clock 1: eligible" "!Traceback"
rm "${work}/long-median-run.json"
# `--clock` なしは従来どおり、壊れた run で止まる（終了コード 1、run の行を出さない）。
printf '%s' '{"run_id":' >"${work}/broken-run.json"
run_check --session "${CS}/session.json" "${work}/broken-run.json"
judge "session: a run that is not JSON still stops without --clock" 1 "session: eligible"
rm "${work}/broken-run.json"

# --clock なしは従来のまま。logs/ は読まない（壊れた probe があっても出力は変わらない）。
printf '%s' 'not json' >"${CS}/logs/probe-before.json"
rm -f "${CS}/logs/probe-after.json"
run_check --session "${CS}/session.json" "${IN_F}"
judge "clock: without --clock output is unchanged and logs are not read" 0 "session: eligible${NL}run 1: eligible"

# 誤用: 出力の前に終了コード 2 で止まる。
cs_reset 'pass' 'pass' 'pass'
misuse "clock: --clock without --session" --clock "${RC_F}"
# 時計の行の置き場の誤用（2）は、回の記録の大きさの違反より先に出す。
cs_reset 'pass' 'pass' 'pass'
python3 -I -c '
import sys
open(sys.argv[1], "a").write(" " * (9 * 1024 * 1024))' "${CS}/session.json"
cp "${RC_F}" "${CS}/rc-outside.json"
misuse "clock: misplaced clock is reported before a too large session record" --session "${CS}/session.json" --clock "${CS}/rc-outside.json"
rm "${CS}/rc-outside.json"
# 記録を置くディレクトリを自分と root 以外が書き換えられるときは、入力の違反と区別して 2 で止める（sticky でも同じ）。
for m in 777 1777 770; do
  cs_reset 'pass' 'pass' 'pass'
  chmod "${m}" "${CS}"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: session dir with mode ${m} is refused" 2 "" "can be changed by others"
  chmod 700 "${CS}"
done
cs_reset 'pass' 'pass' 'pass'
chmod 777 "${CS}/clock"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: clock dir writable by others is refused" 2 "" "can be changed by others"
chmod 700 "${CS}/clock"
cs_reset 'pass' 'pass' 'pass'
chmod 777 "${CS}/logs"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: logs dir writable by others is refused" 2 "session: eligible" "can be changed by others"
chmod 700 "${CS}/logs"
cs_reset 'pass' 'pass' 'pass'
mkdir "${work}/open-dir"
mut "${RUN_EX}" "${work}/open-dir/run.json" 'pass'
chmod 777 "${work}/open-dir"
run_check "${work}/open-dir/run.json"
judge "input: run record in a dir writable by others is refused" 2 "" "can be changed by others"
run_check --session "${CS}/session.json" --clock "${RC_F}" "${work}/open-dir/run.json"
judge "clock: a run in a dir writable by others stops with 2 (not invalid-shape)" 2 "session: eligible" "can be changed by others" "!FAILED:"
chmod 700 "${work}/open-dir"
run_check "${work}/open-dir/run.json"
judge "input: run record in a private dir is accepted" 0 "ok: run record shape"
# パスは OS の規則で解決する（無い途中の要素の後の `..` を畳まない。通常のファイルの後の `/` は解決できない）。
misuse "input: missing component before dot-dot" "${work}/no-such-dir/../open-dir/run.json"
misuse "input: trailing slash after a regular file" "${work}/open-dir/run.json/"
# macOS では、置き場のディレクトリに拡張の ACL があれば（拒む項目だけでも）2。
if [ "$(uname -s)" = "Darwin" ]; then
  chmod +a "group:everyone deny delete" "${work}/open-dir"
  run_check "${work}/open-dir/run.json"
  judge "input: run record in a dir with an extended ACL is refused on macOS" 2 "" "can be changed by others"
  chmod -N "${work}/open-dir"
  cs_reset 'pass' 'pass' 'pass'
  chmod +a "group:everyone deny delete" "${CS}/logs"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: logs dir with an extended ACL is refused on macOS" 2 "session: eligible" "can be changed by others"
  chmod -N "${CS}/logs"
fi
rm -r "${work}/open-dir"
# 実在で回の採否を決める runs/<ID>.json も、他人が書き換えられるなら 2（位置引数で渡さなくても）。
for m in 664 646; do
  cs_reset 'pass' 'pass' 'pass'
  chmod "${m}" "${CS}/runs/example-run-a.json"
  run_check --session "${CS}/session.json"
  judge "session: runs entry with mode ${m} is refused" 2 "" "can be changed by others"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: runs entry with mode ${m} is refused" 2 "" "can be changed by others"
  chmod 600 "${CS}/runs/example-run-a.json"
done
if [ "$(uname -s)" = "Darwin" ]; then
  chmod +a "group:everyone deny delete" "${CS}/runs/example-run-a.json"
  run_check --session "${CS}/session.json"
  judge "session: runs entry with an extended ACL is refused on macOS" 2 "" "can be changed by others"
  chmod -N "${CS}/runs/example-run-a.json"
  chmod +a "user:$(id -un) deny read" "${CS}/runs/example-run-a.json"
  run_check --session "${CS}/session.json"
  judge "session: runs entry with a read-denying ACL is refused on macOS" 2 "" "can be changed by others"
  chmod -N "${CS}/runs/example-run-a.json"
fi
# runs/ の中のファイルの確かめは作業のディレクトリに依らない（読み書きも検索もできない cwd から流しても採る）。
# 版を切り替える shim（cwd を読む）を通さないように、実体の python3 だけを置いた PATH の先頭を作る。
mkdir "${work}/no-cwd" "${work}/real-python"
ln -s "$(python3 -I -c 'import sys; print(sys.executable)')" "${work}/real-python/python3"
rc=0
(cd "${work}/no-cwd" && chmod 000 . && PATH="${work}/real-python:${PATH}" "${BASH}" "${CHECK}" --session "${CS}/session.json" >"${OUT_F}" 2>"${ERR_F}" </dev/null) || rc=$?
chmod 700 "${work}/no-cwd"
judge "session: runs entries are checked regardless of the working directory" 0 "session: eligible"
rmdir "${work}/no-cwd"
rm -r "${work}/real-python"
# 開いた記述子の fstat が I/O の障害で失敗しても、他人が書けるという判定（`can be changed by others`）にせず、確かめられない
# 失敗として 2 で止める。本番の経路に口を足さず、偽の python3 が標準入力のスクリプトの前に `only_mine` からの `os.fstat` だけを
# 失敗させる差し込みを足して流す。
mkdir "${work}/fstat-shim"
real_python="$(python3 -I -c 'import sys; print(sys.executable)')"
cat >"${work}/fstat-shim/python3" <<SHIM
#!/usr/bin/env bash
shift 2
exec "${real_python}" -I -c '
import errno, os, sys
real = os.fstat
def fstat(fd):
    if sys._getframe(1).f_code.co_name == "only_mine":
        raise OSError(errno.EIO, "injected")
    return real(fd)
os.fstat = fstat
src = sys.stdin.read()
exec(compile(src, "perf-record-check", "exec"), {"__name__": "__main__"})
' "\$@"
SHIM
chmod 700 "${work}/fstat-shim/python3"
mkdir "${work}/fstat-dir"
cp "${RUN_EX}" "${work}/fstat-dir/run.json"
rc=0
PATH="${work}/fstat-shim:${PATH}" "${BASH}" "${CHECK}" "${work}/fstat-dir/run.json" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
judge "input: an fstat failure on the record dir stops with 2 as could-not-be-checked" 2 "" "could not be checked" "!can be changed by others" "!Traceback"
rm -r "${work}/fstat-shim" "${work}/fstat-dir"
# macOS で、読み取りを拒まれて開けない private なファイルを名前から ACL で確かめる経路は、作業のディレクトリに依らない
# （消えた作業のディレクトリ・検索権の無い作業のディレクトリから流しても `can be changed by others` にしない）。
if [ "$(uname -s)" = "Darwin" ]; then
  cs_reset 'pass' 'pass' 'pass'
  chmod 000 "${CS}/runs/example-run-a.json"
  run_check --session "${CS}/session.json"
  base_rc="${rc}"
  base_out="$(cat "${OUT_F}")"
  mkdir "${work}/gone-cwd" "${work}/real-python"
  ln -s "${real_python}" "${work}/real-python/python3"
  for how in removed unsearchable; do
    rc=0
    if [ "${how}" = "removed" ]; then
      (cd "${work}/gone-cwd" && rmdir "${work}/gone-cwd" && PATH="${work}/real-python:${PATH}" "${BASH}" "${CHECK}" --session "${CS}/session.json" >"${OUT_F}" 2>"${ERR_F}" </dev/null) || rc=$?
      mkdir "${work}/gone-cwd"
    else
      (cd "${work}/gone-cwd" && chmod 000 . && PATH="${work}/real-python:${PATH}" "${BASH}" "${CHECK}" --session "${CS}/session.json" >"${OUT_F}" 2>"${ERR_F}" </dev/null) || rc=$?
      chmod 700 "${work}/gone-cwd"
    fi
    if [ "${rc}" = "${base_rc}" ] && [ "${base_out}" = "$(cat "${OUT_F}")" ] && ! grep -q "can be changed by others" "${ERR_F}"; then
      report_ok "session: a private unreadable runs entry is judged the same from a ${how} working directory (macOS)"
    else
      report_fail "session: a private unreadable runs entry is judged the same from a ${how} working directory (macOS)" "rc=${rc} base_rc=${base_rc}: $(cat "${ERR_F}")"
    fi
  done
  rmdir "${work}/gone-cwd"
  rm -r "${work}/real-python"
  chmod 600 "${CS}/runs/example-run-a.json"
fi
# 名前が無いこと以外の理由で確かめられないもの（ここでは長すぎる名前）は、欠けや置き場の誤用にせず 2 で止める。
cs_reset 'pass' 'pass' 'pass'
long_name="$(python3 -I -c 'print("c" * 300)').json"
run_check --session "${CS}/session.json" --clock "${CS}/clock/${long_name}"
judge "clock: a clock name that cannot be checked stops with 2 (not misplaced)" 2 "" "could not be checked" "!must be a regular file"
# run_ids が空の回は runs/ を見ない（他人が書ける runs/ が残っていても、run を渡さなければ合格）。
cs_reset 'pass' 'pass' 'pass'
mut "${SESSION_EX}" "${CS}/session.json" 'd["run_ids"] = []'
chmod 777 "${CS}/runs"
run_check --session "${CS}/session.json"
judge "session: runs dir is not used when run_ids is empty" 0 "session: eligible"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: runs dir is not used when run_ids is empty" 0 "session: eligible${NL}clock 1: eligible"
chmod 700 "${CS}/runs"
# 回の採否を決める runs/ も、他人が名前を足せる場所なら 2（--clock の有無によらない）。
cs_reset 'pass' 'pass' 'pass'
chmod 777 "${CS}/runs"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: runs dir writable by others is refused" 2 "" "can be changed by others"
run_check --session "${CS}/session.json"
judge "session: runs dir writable by others is refused" 2 "" "can be changed by others"
chmod 700 "${CS}/runs"
# 回の記録は 1 回だけ読み、形の検査と判定に同じバイト列を使う（--clock の有無によらない）。形の検査の後に回の記録を
# 低電力モードの内容へ差し替える偽の形の検査を置き、判定が差し替えの前の内容のままであることを確かめる。
mkdir "${work}/swap"
cp "${CHECK}" "${DIR}/lib.sh" "${work}/swap/"
# 偽の形の検査は `--input-fd` で渡った記述子を読み、差し替えの前のバイト列と一致したときだけ成功する（形の検査にも
# 同じ内容が届くことを確かめる）。
cat >"${work}/swap/session-record-check.sh" <<'EOF'
#!/usr/bin/env bash
[ "$#" -eq 2 ] && [ "$1" = "--input-fd" ] || exit 3
python3 -I -c '
import json, os, sys
got = b""
while True:
    chunk = os.read(int(sys.argv[3]), 65536)
    if not chunk:
        break
    got += chunk
if got != open(sys.argv[2], "rb").read():
    sys.exit(3)
p = sys.argv[1]
d = json.load(open(p))
d["low_power_mode"] = True
open(p, "w").write(json.dumps(d))' "${SWAP_SESSION}" "${SWAP_EXPECT}" "$2"
EOF
for mode in session clock; do
  cs_reset 'pass' 'pass' 'pass'
  set -- --session "${CS}/session.json"
  want="session: eligible"
  if [ "${mode}" = "clock" ]; then
    set -- "$@" --clock "${RC_F}"
    want="session: eligible${NL}clock 1: eligible"
  fi
  cp "${CS}/session.json" "${work}/swap-expect.json"
  rc=0
  SWAP_SESSION="${CS}/session.json" SWAP_EXPECT="${work}/swap-expect.json" "${BASH}" "${work}/swap/perf-record-check.sh" "$@" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
  judge "${mode}: the session record is read once for the shape check and the verdict" 0 "${want}" "!low-power-mode"
done
# 形の検査がシグナルや契約の外の終了値で終わったときは、その値を返さず 2 にそろえる（--clock の有無によらない）。
for how in 'kill -TERM $$' 'exit 5'; do
  printf '#!/usr/bin/env bash\n%s\n' "${how}" >"${work}/swap/session-record-check.sh"
  for mode in session clock; do
    cs_reset 'pass' 'pass' 'pass'
    set -- --session "${CS}/session.json"
    if [ "${mode}" = "clock" ]; then
      set -- "$@" --clock "${RC_F}"
    fi
    rc=0
    "${BASH}" "${work}/swap/perf-record-check.sh" "$@" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
    judge "${mode}: an abnormal end of the shape check (${how}) is 2" 2 "" "session record check ended abnormally"
  done
done
rm -r "${work}/swap" "${work}/swap-expect.json"
cs_reset 'pass' 'pass' 'pass'
# 回の記録は読む段で形の検査と同じ上限を当てる（上限を超えれば形の検査を起動せずに 1）。上限の値は両スクリプトで同じ。
cs_reset 'pass' 'pass' 'pass'
python3 -I -c '
import sys
open(sys.argv[1], "a").write(" " * (1024 * 1024))' "${CS}/session.json"
run_check --session "${CS}/session.json"
judge "session: a session record over the shape check limit is refused when read" 1 "" "session record too large"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: a session record over the shape check limit is refused when read" 1 "" "session record too large"
lim_p="$(grep -E '^SESSION_MAX_BYTES = ' "${CHECK}" | sed 's/^SESSION_MAX_BYTES = //')"
lim_s="$(grep -E '^MAX_BYTES = ' "${DIR}/session-record-check.sh" | sed 's/^MAX_BYTES = //')"
if [ -n "${lim_p}" ] && [ "${lim_p}" = "${lim_s}" ]; then
  report_ok "sync: session record limit matches session-record-check"
else
  report_fail "sync: session record limit matches session-record-check" "${lim_p} vs ${lim_s}"
fi
# 権限の 2 は、大きすぎる回の記録の違反の 1 より先に出す。
python3 -I -c '
import sys
open(sys.argv[1], "a").write(" " * (9 * 1024 * 1024))' "${CS}/session.json"
chmod 664 "${CS}/session.json"
run_check --session "${CS}/session.json"
judge "session: a too large session record writable by others stops with 2" 2 "" "can be changed by others"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: a too large session record writable by others stops with 2" 2 "" "can be changed by others"
chmod 600 "${CS}/session.json"
cs_reset 'pass' 'pass' 'pass'
# 読み取りの権限が無く検索の権限だけがある置き場でも、名前は引ける（欠けにしない）。検索できなければ欠けにせず 2。
cs_reset 'pass' 'pass' 'pass'
chmod 300 "${CS}/runs"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: a search-only runs dir is used" 0 "session: eligible${NL}clock 1: eligible"
run_check --session "${CS}/session.json"
judge "session: a search-only runs dir is used" 0 "session: eligible"
# 検索のビットを外しても、権限を迂回できる実行者（root など）では検索できる。そのときは名前が引けて採ることを確かめる。
chmod 600 "${CS}/runs"
if [ -e "${CS}/runs/example-run-a.json" ]; then
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: a runs dir searchable despite the mode is used" 0 "session: eligible${NL}clock 1: eligible"
  run_check --session "${CS}/session.json"
  judge "session: a runs dir searchable despite the mode is used" 0 "session: eligible"
else
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: an unsearchable runs dir stops with 2 (not run-record-missing)" 2 "" "cannot be searched" "!run-record-missing"
  run_check --session "${CS}/session.json"
  judge "session: an unsearchable runs dir stops with 2 (not run-record-missing)" 2 "" "cannot be searched" "!run-record-missing"
fi
chmod 700 "${CS}/runs"
chmod 300 "${CS}/logs"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: a search-only logs dir is used" 0 "session: eligible${NL}clock 1: eligible"
chmod 600 "${CS}/logs"
run_check --session "${CS}/session.json" --clock "${RC_F}"
if [ -e "${CS}/logs/probe-before.json" ]; then
  judge "clock: a logs dir searchable despite the mode is used" 0 "session: eligible${NL}clock 1: eligible"
else
  judge "clock: an unsearchable logs dir stops with 2 (not probe-missing)" 2 "session: eligible" "cannot be searched" "!probe-missing"
fi
chmod 700 "${CS}/logs"
mkdir "${work}/search-dir"
mut "${RUN_EX}" "${work}/search-dir/run.json" 'pass'
chmod 300 "${work}/search-dir"
run_check "${work}/search-dir/run.json"
judge "input: run record in a search-only dir is accepted" 0 "ok: run record shape"
# run の記録の置き場を検索できなければ、`--clock` と混ぜたときもその run の除外にせず 2。
chmod 600 "${work}/search-dir"
if [ ! -e "${work}/search-dir/run.json" ]; then
  run_check "${work}/search-dir/run.json"
  judge "input: run record in an unsearchable dir stops with 2" 2 "" "cannot be searched"
  run_check --session "${CS}/session.json" --clock "${RC_F}" "${work}/search-dir/run.json"
  judge "clock: a run in an unsearchable dir stops with 2 (not invalid-shape)" 2 "session: eligible" "cannot be searched" "!FAILED:"
fi
chmod 700 "${work}/search-dir"
rm -r "${work}/search-dir"
# 採否に使うファイル自体を自分と root 以外が書き換えられるときも 2（ディレクトリに書けない他人でも中身を変えられる）。
# 読み取りの権限が無く開けないもの（222）も、開く前のメタデータで見て 2（記録の違反の 1 にしない）。
for m in 664 646 222; do
  cs_reset 'pass' 'pass' 'pass'
  mut "${RUN_EX}" "${IN_F}" 'pass'
  chmod "${m}" "${CS}/session.json"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: session record with mode ${m} is refused" 2 "" "can be changed by others"
  run_check --session "${CS}/session.json" "${IN_F}"
  judge "session: session record with mode ${m} is refused" 2 "" "can be changed by others"
  chmod 600 "${CS}/session.json"
  chmod "${m}" "${RC_F}"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: clock record with mode ${m} is refused" 2 "" "can be changed by others"
  chmod 600 "${RC_F}"
  chmod "${m}" "${CS}/logs/probe-before.json"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: probe with mode ${m} is refused" 2 "session: eligible" "can be changed by others"
  chmod 600 "${CS}/logs/probe-before.json"
  chmod "${m}" "${IN_F}"
  run_check "${IN_F}"
  judge "input: run record with mode ${m} is refused" 2 "" "can be changed by others"
  run_check --session "${CS}/session.json" "${IN_F}"
  judge "session: run record with mode ${m} is refused" 2 "session: eligible" "can be changed by others"
  run_check --session "${CS}/session.json" --clock "${RC_F}" "${IN_F}"
  judge "clock: run record with mode ${m} stops with 2 (not invalid-shape)" 2 "session: eligible" "can be changed by others" "!FAILED:"
  chmod 600 "${IN_F}"
done
cs_reset 'pass' 'pass' 'pass'
run_check --session "${CS}/session.json" --clock "${RC_F}" "${IN_F}"
judge "clock: files without write bits for others are accepted" 0 "session: eligible${NL}run 1: eligible${NL}clock 1: eligible"
# macOS では、ファイルに拡張の ACL があれば（拒む項目だけでも）2。
if [ "$(uname -s)" = "Darwin" ]; then
  chmod +a "group:everyone deny delete" "${IN_F}"
  run_check "${IN_F}"
  judge "input: run record with an extended ACL is refused on macOS" 2 "" "can be changed by others"
  chmod -N "${IN_F}"
  chmod +a "group:everyone deny delete" "${RC_F}"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: clock record with an extended ACL is refused on macOS" 2 "" "can be changed by others"
  chmod -N "${RC_F}"
  # 読み取りを拒む ACL で開けないファイルも、中身を読まずに ACL を見て 2（invalid-shape・probe-invalid にしない）。
  me="$(id -un)"
  chmod +a "user:${me} deny read" "${RC_F}"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: clock record with a read-denying ACL is refused on macOS" 2 "" "can be changed by others"
  chmod -N "${RC_F}"
  chmod +a "user:${me} deny read" "${CS}/logs/probe-before.json"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: probe with a read-denying ACL is refused on macOS" 2 "session: eligible" "can be changed by others" "!probe-invalid"
  chmod -N "${CS}/logs/probe-before.json"
  chmod +a "user:${me} deny read" "${IN_F}"
  run_check "${IN_F}"
  judge "input: run record with a read-denying ACL is refused on macOS" 2 "" "can be changed by others"
  run_check --session "${CS}/session.json" --clock "${RC_F}" "${IN_F}"
  judge "clock: run record with a read-denying ACL stops with 2 (not invalid-shape)" 2 "session: eligible" "can be changed by others" "!FAILED:"
  chmod -N "${IN_F}"
fi
# --clock なしでも、runs/ は回の記録の親を OS の解決の順で開いて見る（途中のリンクの後の `..` を字句で畳んだ先の
# runs/ は見ない）。`l/../s/session.json` は OS では `x/s/session.json` で、字句では `s/session.json`。
mkdir -p "${work}/lex/x/inner" "${work}/lex/x/s/runs" "${work}/lex/s/runs"
ln -s x/inner "${work}/lex/l"
cp "${CS}/session.json" "${work}/lex/x/s/session.json"
cp "${CS}/runs/"*.json "${work}/lex/s/runs/"
run_check --session "${work}/lex/l/../s/session.json"
judge "session: runs next to the record resolved by the OS (not the lexical one)" 1 "session: excluded: run-record-missing" "run record not found"
cp "${CS}/runs/"*.json "${work}/lex/x/s/runs/"
run_check --session "${work}/lex/l/../s/session.json"
judge "session: runs next to the record resolved by the OS are found" 0 "session: eligible"
rm -r "${work}/lex"
# 記述子が尽きたときは、どの段（置き場・回の記録・run の記録・probe）でも入力の違反にせず 2 で止める。
# 記述子の上限を下げ、時計の行の数を変えて尽きる段をずらす（尽きたと出たら終了コード 2 で、標準出力に行を出さない）。
cs_reset 'pass' 'pass' 'pass'
mut "${RUN_EX}" "${IN_F}" 'pass'
fd_ok=1
fd_hit=0
fd_normal=0
for n in $(seq 1 40); do
  set -- --session "${CS}/session.json"
  for _ in $(seq 1 "${n}"); do set -- "$@" --clock "${RC_F}"; done
  # 尽きずに判定まで進んだときの全行と終了コード（同じ時計の行を重ねるので、2 本目からは run_id の重複で除外され 1）。
  fd_want='session: eligible|run 1: eligible|clock 1: eligible|'
  fd_rc=0
  # `seq 2 1` は逆向きに数える実装があるので、while で数える。
  k=2
  while [ "${k}" -le "${n}" ]; do
    fd_want="${fd_want}clock ${k}: excluded: duplicate-run-id|"
    fd_rc=1
    k=$((k + 1))
  done
  rc=0
  (ulimit -n 32 && "${BASH}" "${CHECK}" "$@" "${IN_F}" >"${OUT_F}" 2>"${ERR_F}" </dev/null) || rc=$?
  # 結果は「尽きて 2 で止まる（標準出力は空）」か「全部の行と終了コードが期待どおり」のどちらかに限る（尽きた記録を
  # invalid-shape や欠けとして出す形や、途中までの判定を残して止まる形は、どちらにも当たらず失敗になる）。
  if grep -q "too many open files" "${ERR_F}" && [ "${rc}" -eq 2 ] && [ ! -s "${OUT_F}" ]; then
    fd_hit=1
  elif [ "$(tr '\n' '|' <"${OUT_F}")" = "${fd_want}" ] && [ "${rc}" -eq "${fd_rc}" ]; then
    fd_normal=1
  else
    fd_ok=0
  fi
  if grep -q "Traceback" "${ERR_F}"; then
    fd_ok=0
  fi
done
set --
# 試験が素通りしないよう、尽きた回と尽きずに判定まで進んだ回の両方があることも確かめる。
if [ "${fd_ok}" -eq 1 ] && [ "${fd_hit}" -eq 1 ] && [ "${fd_normal}" -eq 1 ]; then
  report_ok "clock: running out of descriptors stops with 2 at every stage"
else
  report_fail "clock: running out of descriptors stops with 2 at every stage" "ok=${fd_ok} hit=${fd_hit} normal=${fd_normal}"
fi
# 上限を下げる形だけでは、記述子を多く使う前の段で尽きやすく、後の段（run の記録・probe を開く段）で尽きる場合を
# 確かめきれない。名前を指定して開くときだけ EMFILE を返す偽の python3 を PATH の先頭に置き、段ごとに尽きさせる
# （検査の本体はそのまま流す。偽の python3 は `-I -` で受けた本体の前に os.open の差し替えを足すだけ）。
# 本物の python3 のパスは、生成するシェルのソースに埋め込まず、環境変数 EMFILE_REAL_PY の値として渡す。
EMFILE_REAL_PY="$(command -v python3)"
export EMFILE_REAL_PY
mkdir "${work}/emfile"
cat >"${work}/emfile/python3" <<'WRAP'
#!/bin/sh
[ "$1" = "-I" ] && [ "$2" = "-" ] || exec "${EMFILE_REAL_PY}" "$@"
shift 2
exec "${EMFILE_REAL_PY}" -I -c '
import errno, os, sys
_real_open = os.open
_name = os.environ.get("FAIL_OPEN_NAME", "")
def _open(path, *a, **k):
    if _name and os.path.basename(os.fsdecode(path)) == _name:
        raise OSError(errno.EMFILE, os.strerror(errno.EMFILE))
    return _real_open(path, *a, **k)
os.open = _open
src = sys.stdin.read()
sys.argv = ["-"] + sys.argv[1:]
exec(compile(src, "-", "exec"), {"__name__": "__main__"})' "$@"
WRAP
chmod 700 "${work}/emfile/python3"
cs_reset 'pass' 'pass' 'pass'
mut "${RUN_EX}" "${IN_F}" 'pass'
# 差し替えが効いていて、指定していない名前は普段どおりに開くことを先に確かめる。
rc=0
FAIL_OPEN_NAME=none PATH="${work}/emfile:${PATH}" "${BASH}" "${CHECK}" --session "${CS}/session.json" --clock "${RC_F}" "${IN_F}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
judge "clock: the descriptor fault wrapper leaves other opens alone" 0 "session: eligible${NL}run 1: eligible${NL}clock 1: eligible"
for stage in "$(basename "${IN_F}")" probe-before.json probe-after.json; do
  rc=0
  FAIL_OPEN_NAME="${stage}" PATH="${work}/emfile:${PATH}" "${BASH}" "${CHECK}" --session "${CS}/session.json" --clock "${RC_F}" "${IN_F}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
  judge_stop "clock: running out of descriptors when opening ${stage} stops with 2" "too many open files"
done
rc=0
FAIL_OPEN_NAME="$(basename "${IN_F}")" PATH="${work}/emfile:${PATH}" "${BASH}" "${CHECK}" --session "${CS}/session.json" "${IN_F}" >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
judge_stop "session: running out of descriptors when opening the run record stops with 2" "too many open files"
rm -r "${work}/emfile"
unset EMFILE_REAL_PY
# `--clock` は 1 回に 64 まで（記述子を読むまで持つため）。64 は通り、65 は誤用。
cs_reset 'pass' 'pass' 'pass'
set -- --session "${CS}/session.json"
for _ in $(seq 1 64); do set -- "$@" --clock "${RC_F}"; done
run_check "$@"
if [ "${rc}" -eq 1 ] && head -2 "${OUT_F}" | tr '\n' '|' | grep -qx 'session: eligible|clock 1: eligible|' && grep -q '^clock 64: excluded: duplicate-run-id$' "${OUT_F}"; then
  report_ok "clock: 64 clock records are judged"
else
  report_fail "clock: 64 clock records are judged" "rc=${rc}"
fi
set -- "$@" --clock "${RC_F}"
run_check "$@"
judge "clock: 65 clock records are a misuse" 2 "" "at most 64 --clock records"
set --
cp "${RC_F}" "${CS}/rc-outside.json"
misuse "clock: file outside clock dir" --session "${CS}/session.json" --clock "${CS}/rc-outside.json"
mkdir "${CS}/clock/nested"
cp "${RC_F}" "${CS}/clock/nested/rc.json"
misuse "clock: file in a subdirectory of clock" --session "${CS}/session.json" --clock "${CS}/clock/nested/rc.json"
ln -s "${CS}/rc-outside.json" "${CS}/clock/link.json"
misuse "clock: symlink in clock dir pointing outside" --session "${CS}/session.json" --clock "${CS}/clock/link.json"
misuse "clock: missing file in clock dir" --session "${CS}/session.json" --clock "${CS}/clock/missing.json"
misuse "clock: directory in clock dir" --session "${CS}/session.json" --clock "${CS}/clock/nested"
misuse "clock: --clock without value" --session "${CS}/session.json" --clock
rm -rf "${CS}/clock/nested" "${CS}/clock/link.json" "${CS}/rc-outside.json"
# 途中のリンクと `..` を含むパスは、OS の解決の順で親を開いて照らす（文字列で `..` を畳んだ先の同名のファイルを判定しない）。
mkdir -p "${work}/cs-elsewhere/inner"
cp "${RC_F}" "${work}/cs-elsewhere/rc.json"
ln -s "${work}/cs-elsewhere/inner" "${CS}/clock/lnk"
misuse "clock: path with a symlink and dot-dot resolving outside" --session "${CS}/session.json" --clock "${CS}/clock/lnk/../rc.json"
rm "${CS}/clock/lnk"
rm -rf "${work}/cs-elsewhere"
# 回のディレクトリそのものがリンクでも、その先の回の clock/ の行は判定できる。
ln -s "${CS}" "${work}/cs-link"
run_check --session "${work}/cs-link/session.json" --clock "${work}/cs-link/clock/rc.json"
judge "clock: session directory reached through a symlink" 0 "session: eligible${NL}clock 1: eligible"
rm "${work}/cs-link"
# --clock があるとき、回の記録は回のディレクトリの直下のリンクでない通常のファイルに限る。
cs_reset 'pass' 'pass' 'pass'
mv "${CS}/session.json" "${work}/cs-session-real.json"
ln -s "${work}/cs-session-real.json" "${CS}/session.json"
misuse "clock: session record is a symlink" --session "${CS}/session.json" --clock "${RC_F}"
# --clock が無くても、回の記録は回のディレクトリの直下のリンクでない通常のファイルに限る（runs/ と同じ記述子から引く）。
run_check --session "${CS}/session.json"
judge "session: session record is a symlink" 2 "" "regular file (not a link) in the session directory"
rm "${CS}/session.json"
mkfifo "${CS}/session.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: session record is a fifo" 2 "" "!Traceback"
run_check --session "${CS}/session.json"
judge "session: a fifo session record is refused without waiting" 2 "" "!Traceback"
rm "${CS}/session.json"
mv "${work}/cs-session-real.json" "${CS}/session.json"
# --clock があるとき、runs/<ID>.json が回の外を指すリンクなら、run の記録は無いものとして回を除外する。
cs_reset 'pass' 'pass' 'pass'
mv "${CS}/runs/example-run-a.json" "${work}/cs-run-a.json"
ln -s "${work}/cs-run-a.json" "${CS}/runs/example-run-a.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: run record reached through a symlink is missing" 1 "session: excluded: run-record-missing${NL}clock 1: excluded: session-excluded"
# --clock が無くても、runs/<ID>.json のリンクはたどらない。
run_check --session "${CS}/session.json"
judge "session: run record reached through a symlink is missing" 1 "session: excluded: run-record-missing"
rm "${CS}/runs/example-run-a.json"
mv "${work}/cs-run-a.json" "${CS}/runs/example-run-a.json"
# clock/ 自体が回の外を指すリンクなら、その先のファイルは置き場の検査を通らない。
mkdir "${work}/cs-outside-clock"
cp "${RC_F}" "${work}/cs-outside-clock/rc.json"
mv "${CS}/clock" "${CS}/clock-real"
ln -s "${work}/cs-outside-clock" "${CS}/clock"
misuse "clock: clock dir is a symlink pointing outside" --session "${CS}/session.json" --clock "${CS}/clock/rc.json"
rm "${CS}/clock"
mv "${CS}/clock-real" "${CS}/clock"
rm -rf "${work}/cs-outside-clock"
rc=0
(cd "${CS}/clock" && "${BASH}" "${CHECK}" --session ../session.json --clock rc.json) >"${OUT_F}" 2>"${ERR_F}" </dev/null || rc=$?
judge "clock: relative paths from another cwd" 0 "session: eligible${NL}clock 1: eligible"

# 形（invalid-shape）
for pair in \
  'missing key|del d["clock"]' \
  'extra key|d["zzz-extra-key"] = 1' \
  'reordered keys|d = dict(reversed(list(d.items())))' \
  'task id|d["task_id"] = "TASK-1"' \
  'run id upper|d["run_id"] = "Run-1"' \
  'session_ref number|d["session_ref"] = 1' \
  'session_ref empty|d["session_ref"] = ""' \
  'session_ref not an id|d["session_ref"] = "Bad Ref"' \
  'resolution over u64|d["resolution_ns"] = 2**64; d["differences"] = [[0, 999990], [2**64, 9]]' \
  'difference over u64|d["differences"] = [[0, 999990], [41, 8], [2**64, 1]]' \
  'count over u64|d["differences"] = [[0, 2**64], [41, 9]]' \
  'started format|d["started_utc"] = "2000-01-01T00:02:10"' \
  'started after ended|d["started_utc"] = "2000-01-01T00:02:30Z"' \
  'repo_commit short|d["repo_commit"] = "abc"' \
  'repo_commit upper|d["repo_commit"] = "A" * 40' \
  'clock name|d["clock"] = "gpu"' \
  'readings small|d["readings"] = 999999' \
  'readings bool|d["readings"] = True' \
  'resolution zero|d["resolution_ns"] = 0' \
  'resolution mismatch|d["resolution_ns"] = 42' \
  'resolution float|d["resolution_ns"] = 41.5' \
  'differences not list|d["differences"] = 1' \
  'differences descending|d["differences"] = [[41, 9], [0, 999990]]' \
  'differences repeated value|d["differences"] = [[0, 999990], [0, 9]]' \
  'differences sum|d["differences"] = [[0, 999990], [41, 8]]' \
  'differences zero count|d["differences"] = [[0, 999999], [41, 0]]' \
  'differences negative|d["differences"] = [[-1, 1], [41, 999998]]' \
  'differences all zero|d["differences"] = [[0, 999999]]' \
  'differences pair length|d["differences"] = [[0, 999990, 1], [41, 9]]' \
  'differences bool|d["differences"] = [[0, 999990], [True, 9]]'; do
  clk "clock: invalid shape: ${pair%%|*}" 1 "clock 1: excluded: invalid-shape" "${pair#*|}" 'pass' 'pass' "FAILED:"
done
clk "clock: shape accepts no diff-0 pair" 0 "clock 1: eligible" 'd["differences"] = [[41, 999999]]' 'pass' 'pass'
# 差と回数の積の累計（最後と最初の読みの差）は u64 の最大まで。ちょうど最大は採り、1 多ければ形の違反。
clk "clock: span of exactly u64 max is accepted" 0 "clock 1: eligible" 'd["differences"] = [[0, 999990], [41, 8], [2**64 - 1 - 328, 1]]' 'pass' 'pass'
clk "clock: span over u64 max is invalid shape" 1 "clock 1: excluded: invalid-shape" 'd["differences"] = [[0, 999990], [41, 8], [2**64 - 328, 1]]' 'pass' 'pass' "FAILED:"
clk "clock: secret value not echoed" 1 "clock 1: excluded: invalid-shape" 'd["clock"] = "SECRET-MARKER-VALUE"' 'pass' 'pass' "!SECRET-MARKER-VALUE" "!${CS}"
cs_reset 'pass' 'pass' 'pass'
printf '%s' '{"task_id":' >"${RC_F}"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: not json is invalid shape" 1 "session: eligible${NL}clock 1: excluded: invalid-shape" "not valid JSON" "FAILED:"
printf '%s' '{"run_id":"a","run_id":"b"}' >"${RC_F}"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: duplicate field is invalid shape" 1 "session: eligible${NL}clock 1: excluded: invalid-shape" "duplicate field"

# 時計の行は物理的に 1 行（末尾の改行は 1 つまで）。整形し直した複数行・CR・空行の追加は形の違反。
cs_reset 'pass' 'pass' 'pass'
printf '\n' >>"${RC_F}"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: one trailing newline is accepted" 0 "session: eligible${NL}clock 1: eligible"
for pair in \
  'pretty-printed|json.dumps(json.loads(t), indent=2)' \
  'two trailing newlines|t + "\n\n"' \
  'leading newline|"\n" + t' \
  'crlf ending|t + "\r\n"' \
  'cr inside|t.replace(",", ",\r", 1)'; do
  cs_reset 'pass' 'pass' 'pass'
  python3 -I -c '
import json, sys
t = open(sys.argv[1]).read()
out = eval(sys.argv[2])
open(sys.argv[1], "w", newline="").write(out)' "${RC_F}" "${pair#*|}"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: not a single line: ${pair%%|*}" 1 "session: eligible${NL}clock 1: excluded: invalid-shape" "not a single line" "FAILED:"
done
# 時計の 1 行の大きさの上限は run の記録（8 MiB）でなく、書き出しの形から出した上限（約 30 MB）。
# 末尾の空白で 9 MiB にした 1 行は採り、上限を超えた 1 行は形の違反にする。
for pair in '9 MiB|0|clock 1: eligible|' '31 MB|1|clock 1: excluded: invalid-shape|too large'; do
  size="${pair%%|*}"; rest="${pair#*|}"
  want="${rest%%|*}"; rest="${rest#*|}"
  line="${rest%%|*}"; part="${rest#*|}"
  cs_reset 'pass' 'pass' 'pass'
  python3 -I -c '
import sys
n = 9 * 1024 * 1024 if sys.argv[2] == "9 MiB" else 31000000
t = open(sys.argv[1]).read().rstrip("\n")
open(sys.argv[1], "w").write(t + " " * (n - len(t)) + "\n")' "${RC_F}" "${size}"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  if [ -n "${part}" ]; then
    judge "clock: size limit: ${size}" "${want}" "session: eligible${NL}${line}" "${part}"
  else
    judge "clock: size limit: ${size}" "${want}" "session: eligible${NL}${line}"
  fi
done
# 展開する前の構造の上限（書き出しの形から出したもの）。超える 1 行は中身を展開せずに形の違反にする。
for pair in \
  'two objects|d["differences"] = [[41, {}]]' \
  'nested four deep|d["differences"] = [[[41], 1]]' \
  'number over 20 digits|d["resolution_ns"] = 10 ** 21' \
  'too many strings|d["differences"] = [["x", 1]] * 40' \
  'too many arrays|d["differences"] = [[]] * 1000001' \
  'too many commas|d["differences"] = [0] * 2000020'; do
  clk "clock: written-form limit: ${pair%%|*}" 1 "clock 1: excluded: invalid-shape" "${pair#*|}" 'pass' 'pass' "exceeds the limits of the written form" "FAILED:"
done
# 文字列の中の括弧・カンマ・引用符（エスケープしたもの）は数えない（値の形の違反として見る）。
clk "clock: written-form limit: brackets inside a string are not counted" 1 "clock 1: excluded: invalid-shape" 'd["clock"] = "a[[[[{{,,"' 'pass' 'pass' "field clock: invalid value" "!exceeds the limits"
# 書き出しは逃がしを出さない。逃がしを含む行と閉じていない文字列は、文字列を探す前に拒む（数え上げは線形）。
clk "clock: written-form limit: backslash" 1 "clock 1: excluded: invalid-shape" 'd["clock"] = "a\\\"b"' 'pass' 'pass' "exceeds the limits of the written form"
for pair in \
  'unclosed string with many escaped quotes|t.rstrip("\n") + "\"" + "\\\"" * 1000000' \
  'unclosed string|t.rstrip("\n")[:-1] + ",\"x}"'; do
  cs_reset 'pass' 'pass' 'pass'
  python3 -I -c '
import sys
t = open(sys.argv[1]).read()
open(sys.argv[1], "w").write(eval(sys.argv[2]))' "${RC_F}" "${pair#*|}"
  run_check --session "${CS}/session.json" --clock "${RC_F}"
  judge "clock: written-form limit: ${pair%%|*}" 1 "session: eligible${NL}clock 1: excluded: invalid-shape" "exceeds the limits of the written form" "FAILED:"
done
# オプションに似た名前の回の記録でも、親が開いて 1 回だけ読んだバイト列が子の形の検査に `--input-fd` で渡る（名前を
# 子のオプションとして読ませない）。
cs_reset 'pass' 'pass' 'pass'
mut "${SESSION_EX}" "${CS}/--input-fd" 'd["run_ids"] = []'
rc=0
(cd "${CS}" && "${BASH}" "${CHECK}" --session=--input-fd >"${OUT_F}" 2>"${ERR_F}" </dev/null) || rc=$?
judge "session: a path like a child option is checked as a path" 0 "session: eligible"
mut "${SESSION_EX}" "${CS}/--input-fd" 'd["run_ids"] = []; d["zzz"] = 1'
rc=0
(cd "${CS}" && "${BASH}" "${CHECK}" --session=--input-fd >"${OUT_F}" 2>"${ERR_F}" </dev/null) || rc=$?
judge "session: a path like a child option is shape-checked" 1 "" "FAILED:"
rm "${CS}/--input-fd"
# 回の記録はパイプで形の検査へ渡す。パイプの容量を超える大きさ（末尾の空白で 256 KiB）でも同じバイト列で判定する。
cs_reset 'pass' 'pass' 'pass'
python3 -I -c '
import sys
open(sys.argv[1], "a").write(" " * (256 * 1024))' "${CS}/session.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: large session record passes through the pipe" 0 "session: eligible${NL}clock 1: eligible"
python3 -I -c '
import sys
open(sys.argv[1], "a").write(" " * (1024 * 1024))' "${CS}/session.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
# 上限を超える回の記録は、読む段で止まり、形の検査（パイプ）へは渡さない。
judge "clock: session record over the shape check limit is not passed to the pipe" 1 "" "session record too large" "!input too large"
mut "${SESSION_EX}" "${CS}/session.json" 'd["zzz"] = 1'
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: session shape violation through the pipe" 1 "" "FAILED:"

# 置き場を確かめた後に読めない行は、その行の除外にして次の行の判定を続ける（標準出力を途中で打ち切らない）。
cs_reset 'pass' 'pass' 'pass'
mut "${RC_BASE}" "${RC2_F}" 'd["run_id"] = "example-clock-b"'
printf '\377\376' >"${RC_F}"
run_check --session "${CS}/session.json" --clock "${RC_F}" --clock "${RC2_F}"
judge "clock: line not readable as JSON is excluded and the next line is judged" 1 "session: eligible${NL}clock 1: excluded: invalid-shape${NL}clock 2: eligible" "FAILED:"
# 開けない 1 行（読みの権限を外す）。権限を迂回できる環境では読めるので、その環境で読めるかに合わせて期待を決める。
mut "${RC_BASE}" "${RC_F}" 'pass'
chmod 000 "${RC_F}"
if [ -r "${RC_F}" ]; then
  want_first="clock 1: eligible"
  want_code=0
else
  want_first="clock 1: excluded: invalid-shape"
  want_code=1
fi
run_check --session "${CS}/session.json" --clock "${RC_F}" --clock "${RC2_F}"
chmod 600 "${RC_F}"
judge "clock: unopenable line is excluded and the next line is judged" "${want_code}" "session: eligible${NL}${want_first}${NL}clock 2: eligible"
rm -f "${RC2_F}"

# logs/ や probe のファイルが回の外を指すリンクなら、probe は無いものとして扱う。
cs_reset 'pass' 'pass' 'pass'
mkdir "${work}/cs-outside-logs"
cp "${CS}/logs/probe-before.json" "${CS}/logs/probe-after.json" "${work}/cs-outside-logs/"
rm -rf "${CS}/logs"
ln -s "${work}/cs-outside-logs" "${CS}/logs"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: logs dir is a symlink pointing outside" 1 "session: eligible${NL}clock 1: excluded: probe-missing"
rm "${CS}/logs"
mkdir "${CS}/logs"
cp "${work}/cs-outside-logs/probe-before.json" "${CS}/logs/probe-before.json"
ln -s "${work}/cs-outside-logs/probe-after.json" "${CS}/logs/probe-after.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: probe file is a symlink pointing outside" 1 "session: eligible${NL}clock 1: excluded: probe-missing"
rm -rf "${work}/cs-outside-logs"

# 回の側・突き合わせ
cs_reset 'pass' 'pass' 'pass'
mut "${SESSION_EX}" "${CS}/session.json" 'd["interrupted"] = True'
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: session excluded" 1 "session: excluded: interrupted${NL}clock 1: excluded: session-excluded"
clk "clock: no session" 1 "clock 1: excluded: no-session" 'd["session_ref"] = "_none"' 'pass' 'pass'
clk "clock: session mismatch" 1 "clock 1: excluded: session-mismatch" 'd["session_ref"] = "other-session"; d["run_id"] = "secret-marker-id"' 'pass' 'pass' "!secret-marker-id" "!other-session"
clk "clock: run id listed in run_ids" 1 "clock 1: excluded: in-run-ids" 'd["run_id"] = "example-run-b"' 'pass' 'pass'
clk "clock: session window start" 1 "clock 1: excluded: outside-session-window" 'd["started_utc"] = "2000-01-01T00:01:59Z"' 'pass' 'pass'
clk "clock: session window end" 1 "clock 1: excluded: outside-session-window" 'd["ended_utc"] = "2000-01-01T00:03:01Z"' 'pass' 'pass'
clk "clock: no-session wins over run_ids" 1 "clock 1: excluded: no-session" 'd["session_ref"] = "_none"; d["run_id"] = "example-run-b"' 'pass' 'pass'
clk "clock: in-run-ids wins over window" 1 "clock 1: excluded: in-run-ids" 'd["run_id"] = "example-run-b"; d["started_utc"] = "2000-01-01T00:01:00Z"' 'pass' 'pass'

# probe の有無・形
cs_reset 'pass' 'pass' 'pass'
rm "${CS}/logs/probe-before.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: before probe missing" 1 "session: eligible${NL}clock 1: excluded: probe-missing" "!probe-before"
cs_reset 'pass' 'pass' 'pass'
rm "${CS}/logs/probe-after.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: after probe missing" 1 "session: eligible${NL}clock 1: excluded: probe-missing"
cs_reset 'pass' 'pass' 'pass'
rm "${CS}/logs/probe-after.json"
mkdir "${CS}/logs/probe-after.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: probe is a directory" 1 "session: eligible${NL}clock 1: excluded: probe-missing"
cs_reset 'pass' 'pass' 'pass'
rm -rf "${CS}/logs"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: logs directory missing" 1 "session: eligible${NL}clock 1: excluded: probe-missing"
cs_reset 'pass' 'pass' 'pass'
printf '%s' 'not json' >"${CS}/logs/probe-after.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: probe not json" 1 "session: eligible${NL}clock 1: excluded: probe-invalid"
cs_reset 'pass' 'pass' 'pass'
rm "${CS}/logs/probe-before.json"
printf '%s' 'not json' >"${CS}/logs/probe-after.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: missing wins over invalid" 1 "session: eligible${NL}clock 1: excluded: probe-missing"
cs_reset 'pass' 'pass' 'pass'
printf '%s' '[]' >"${CS}/logs/probe-before.json"
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: probe top level array" 1 "session: eligible${NL}clock 1: excluded: probe-invalid"
for pair in \
  'missing power_source|del d["power_source"]' \
  'missing unavailable|del d["unavailable"]' \
  'unavailable not list|d["unavailable"] = "utc"' \
  'unavailable item not string|d["unavailable"] = [1]' \
  'power_source value|d["power_source"] = "solar"' \
  'low_power_mode string|d["low_power_mode"] = "false"' \
  'thermal_warning number|d["thermal_warning"] = 0' \
  'utc format|d["utc"] = "2000-01-01 00:02:00"' \
  'loadavg two items|d["loadavg"] = [1.5, 0.25]' \
  'loadavg string item|d["loadavg"] = [1.5, "x", 3.0]' \
  'loadavg bool item|d["loadavg"] = [1.5, True, 3.0]' \
  'loadavg negative|d["loadavg"] = [-1.5, 0.25, 3.0]'; do
  clk "clock: invalid before probe: ${pair%%|*}" 1 "clock 1: excluded: probe-invalid" 'pass' "${pair#*|}" 'pass'
done
clk "clock: invalid after probe" 1 "clock 1: excluded: probe-invalid" 'pass' 'pass' 'd["power_source"] = "solar"'

# 取得不能
clk "clock: probe unavailable list" 1 "clock 1: excluded: unavailable-field" 'pass' 'd["unavailable"] = ["thermal_warning"]' 'pass'
clk "clock: after probe unavailable list" 1 "clock 1: excluded: unavailable-field" 'pass' 'pass' 'd["unavailable"] = ["loadavg"]'
clk "clock: null utc" 1 "clock 1: excluded: unavailable-field" 'pass' 'd["utc"] = None; d["unavailable"] = ["utc"]' 'pass'
clk "clock: null utc without a listing" 1 "clock 1: excluded: unavailable-field" 'pass' 'd["utc"] = None' 'pass'
clk "clock: null thermal warning" 1 "clock 1: excluded: unavailable-field" 'pass' 'pass' 'd["thermal_warning"] = None'
clk "clock: null low power mode" 1 "clock 1: excluded: unavailable-field" 'pass' 'd["low_power_mode"] = None' 'pass'
clk "clock: null loadavg" 1 "clock 1: excluded: unavailable-field" 'pass' 'd["loadavg"] = None' 'pass'
clk "clock: null power source" 1 "clock 1: excluded: unavailable-field" 'pass' 'd["power_source"] = None' 'pass'
clk "clock: null repo_commit" 1 "clock 1: excluded: unavailable-field" 'd["repo_commit"] = None' 'pass' 'pass'
clk "clock: unavailable wins over a battery" 1 "clock 1: excluded: unavailable-field" 'pass' 'd["power_source"] = "battery"; d["unavailable"] = ["utc"]' 'pass'

# probe の時間帯（回の前の probe <= 開始 かつ 終了 <= 後の probe）
clk "clock: starts before the before probe" 1 "clock 1: excluded: outside-probe-window" 'd["started_utc"] = "2000-01-01T00:02:00Z"' 'd["utc"] = "2000-01-01T00:02:01Z"' 'pass'
clk "clock: ends after the after probe" 1 "clock 1: excluded: outside-probe-window" 'd["ended_utc"] = "2000-01-01T00:02:30Z"' 'pass' 'd["utc"] = "2000-01-01T00:02:29Z"'
clk "clock: probes in reverse order" 1 "clock 1: excluded: outside-probe-window" 'pass' 'd["utc"] = "2000-01-01T00:02:40Z"' 'pass'
clk "clock: window wins over a battery" 1 "clock 1: excluded: outside-probe-window" 'd["started_utc"] = "2000-01-01T00:02:00Z"' 'd["utc"] = "2000-01-01T00:02:01Z"; d["power_source"] = "battery"' 'pass'

# 電源・低電力・熱
clk "clock: battery before" 1 "clock 1: excluded: power-not-ac" 'pass' 'd["power_source"] = "battery"' 'pass'
clk "clock: ups after" 1 "clock 1: excluded: power-not-ac" 'pass' 'pass' 'd["power_source"] = "ups"'
clk "clock: low power before" 1 "clock 1: excluded: low-power-mode" 'pass' 'd["low_power_mode"] = True' 'pass'
clk "clock: low power after" 1 "clock 1: excluded: low-power-mode" 'pass' 'pass' 'd["low_power_mode"] = True'
clk "clock: thermal warning before" 1 "clock 1: excluded: thermal-warning" 'pass' 'd["thermal_warning"] = True' 'pass'
clk "clock: thermal warning after" 1 "clock 1: excluded: thermal-warning" 'pass' 'pass' 'd["thermal_warning"] = True'
clk "clock: power wins over low power" 1 "clock 1: excluded: power-not-ac" 'pass' 'd["power_source"] = "battery"; d["low_power_mode"] = True' 'pass'
clk "clock: low power wins over thermal" 1 "clock 1: excluded: low-power-mode" 'pass' 'd["low_power_mode"] = True; d["thermal_warning"] = True' 'pass'

# 値・経路を出さない
cs_reset 'd["run_id"] = "secret-marker-id"; d["session_ref"] = "_none"' 'd["power_source"] = "battery"' 'pass'
run_check --session "${CS}/session.json" --clock "${RC_F}"
judge "clock: ids and paths are not printed" 1 "session: eligible${NL}clock 1: excluded: no-session" "!secret-marker-id" "!rc.json" "!${CS}"

# ---- 入力を変更しない ----

before="$(cksum <"${RUN_EX}")"
files_before="$(find "${work}" | wc -l)"
run_check "${RUN_EX}"
after="$(cksum <"${RUN_EX}")"
files_after="$(find "${work}" | wc -l)"
if [ "${before}" = "${after}" ] && [ "${files_before}" = "${files_after}" ] && [ "${rc}" -eq 0 ]; then
  report_ok "invariant: input and directory unchanged"
else
  report_fail "invariant: input and directory unchanged" "changed"
fi

echo "passed: ${passed}, failed: ${failed}"
if [ "${failed}" -ne 0 ]; then
  exit 1
fi
