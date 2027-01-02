#!/usr/bin/env bash
# publish-config-check.sh の回帰テスト（TASK-1517 のポインタ。親 Issue #2963）。
# 節の構成:
#   1. 合成の節: 小さい metadata の JSON・公開の試行の返事・索引の返事を --metadata-dir / --dry-run-dir /
#      --index-dir で渡し、合格と、違反の種類ごと、索引の「在る」「無い」「読めない」を確かめる
#   2. script の字面: 公開の操作の引数の並びが --dry-run を持ち、ほかに公開の並びが無いこと
#   3. 偽のコマンド: PATH の先頭に置いた偽の cargo / git で、cargo を流す経路（--part config）を通し、
#      公開の操作に渡る引数と環境を確かめる。2 の --dry-run が確かめられないときは通さない
# 実物の cargo もネットワークも使わない。追跡しているファイルは変更しない。
# 一時フォルダは target/ の下に置き、消さない（cargo clean で消える）。
# 判定は「終了コード + 出力の部分一致」。違反の場面は `violation: check=<種類>` の行と違反の件数でも照らす
# （別の理由で落ちて合格になるのを防ぐ）。期待値を緩めない。
# 前提: python3（無ければ失敗にし、skip しない）。
# 呼び出し元: `make test-publish-config-check`、CI の `deny` ジョブ。
# 途中で止めず、最後に件数を出す。bash 3.2 互換。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"
reject_args "$(basename "$0")" "$@"
require_cmd python3

CHECK="${DIR}/publish-config-check.sh"
mkdir -p "${ROOT_DIR}/target/publish-config-check"
work="$(mktemp -d "${ROOT_DIR}/target/publish-config-check/test.XXXXXX")"
passed=0
failed=0

# 合格する入力の組を作る。各場面はこの写しの一部を書き換える。
python3 -I - "${work}/base" <<'PY'
import json
import os
import sys

base = sys.argv[1]
root = "/synthetic"
io = "registry+https://github.com/rust-lang/crates.io-index"
for sub in ("md", "dry", "idx"):
    os.makedirs(os.path.join(base, sub))


def write(rel, text):
    with open(os.path.join(base, rel), "w", encoding="utf-8") as f:
        f.write(text)


def dep(name, path=None, source=None, kind=None):
    return {"name": name, "path": path, "source": source, "kind": kind, "registry": None}


def local(short, kind=None):
    return dep("fandhe-silicon-" + short, root + "/crates/" + short, kind=kind)


product = [
    ("core", []),
    ("contract", [local("core"), dep("ext", source=io)]),
    ("exec", [local("core")]),
    ("upper", [local("core"), local("exec"), local("contract", kind="dev")]),
    ("wasm-abi", [local("contract")]),
]
workspaces = {
    "product": ("", [("fandhe-silicon-" + s, "crates/" + s, d) for s, d in product]),
    "measure": ("measure", [("measure-a", "measure/crates/a", [])]),
    "wasm": ("wasm", [("wasm-a", "wasm/crates/a", [])]),
    "baseline-wgpu": ("baseline-wgpu", [("baseline-a", "baseline-wgpu/crates/a", [])]),
}
manifests = []
for label, (sub, members) in workspaces.items():
    ws_root = os.path.join(root, sub) if sub else root
    manifests.append(os.path.join(sub, "Cargo.toml"))
    packages = []
    for name, where, deps in members:
        manifests.append(where + "/Cargo.toml")
        packages.append({"id": name, "name": name, "publish": [], "dependencies": deps,
                          "manifest_path": "%s/%s/Cargo.toml" % (root, where)})
        write("dry/" + name, "101\nerror: `%s` cannot be published.\n"
              "`package.publish` must be set to `true` or a non-empty list in Cargo.toml to publish.\n" % name)
    write("md/%s.json" % label, json.dumps(
        {"workspace_root": ws_root, "workspace_members": [p["id"] for p in packages], "packages": packages}))
write("md/manifests.txt", "\n".join(manifests + [".agents/skills/x/Cargo.toml"]) + "\n")

write("idx/serde", '200\n{"name":"serde"}\n')
for short in ("core", "contract", "exec", "upper"):
    for a in "-_":
        for b in "-_":
            write("idx/fandhe%ssilicon%s%s" % (a, b, short), "404\n")
PY

D=""
# new_case <名前>: 合格する組の写しを作り、D に置き場を入れる。
new_case() {
  D="${work}/$1"
  cp -R "${work}/base" "${D}"
}

# edit_md <workspace のラベル> <python の文>: D の metadata を書き換える。md は全体、pkg(名前) は package、
# add(名前, 置き場) は member の追加、dep(...) は依存 1 件。
edit_md() {
  python3 -I - "${D}/md/$1.json" "$2" <<'PY'
import json
import sys

path, code = sys.argv[1:3]
with open(path, encoding="utf-8") as f:
    md = json.load(f)


def pkg(name):
    return next(p for p in md["packages"] if p["name"] == name)


def dep(name, path=None, source=None, kind=None, registry=None):
    return {"name": name, "path": path, "source": source, "kind": kind, "registry": registry}


def add(name, where):
    md["packages"].append({"id": name, "name": name, "publish": [], "dependencies": [],
                            "manifest_path": "/synthetic/%s/Cargo.toml" % where})
    md["workspace_members"].append(name)


exec(code)
with open(path, "w", encoding="utf-8") as f:
    json.dump(md, f)
PY
}

# judge <名前> <期待する終了コード> <実際の終了コード> <パターン>...: D/out と D/err を確かめる。
# パターンは "o:<部分文字列>"（標準出力）・"e:<部分文字列>"（標準エラー）・"!<部分文字列>"（どちらにも無い）。
judge() {
  local name="$1" want="$2" rc="$3" p ok=1
  shift 3
  [ "${rc}" -eq "${want}" ] || ok=0
  for p in "$@"; do
    case "${p}" in
      o:*) grep -qF -- "${p#o:}" "${D}/out" || ok=0 ;;
      e:*) grep -qF -- "${p#e:}" "${D}/err" || ok=0 ;;
      !*) if grep -qF -- "${p#!}" "${D}/out" "${D}/err"; then ok=0; fi ;;
      *) ok=0 ;;
    esac
  done
  if [ "${ok}" -eq 1 ]; then
    passed=$((passed + 1))
  else
    failed=$((failed + 1))
    echo "FAIL: ${name}: exit ${rc} (want ${want}); see ${D}" >&2
  fi
}

# run <名前> <期待する終了コード> <パターン>...: D の入力で検査を流す。
run() {
  local name="$1" want="$2" rc=0
  shift 2
  "${CHECK}" --metadata-dir "${D}/md" --dry-run-dir "${D}/dry" --index-dir "${D}/idx" \
    >"${D}/out" 2>"${D}/err" || rc=$?
  judge "${name}" "${want}" "${rc}" "$@"
}

# violates <名前> <violation: の行の check= 以降>: 違反がその 1 件だけで終了コード 1 になることを確かめる。
violates() {
  run "$1" 1 "e:violation: check=$2" "e:FAILED: publish config check: 1 violation(s)" "!ok: "
}

# ---- 合成の節: 合格 ----
new_case ok
run ok 0 \
  "o:record: part=config inputs=injected members=8 listed=4 private=4 manifests=12 listed_deps=5 dry_run_refused=4" \
  "o:record: part=names inputs=injected queried=16 registered=0 unreadable=no" \
  "o:ok: publish config check passed (part=all)" "!violation" "!error:"

# ---- 合成の節: 公開できる設定と数え漏れ ----
new_case publishable_null
edit_md product 'pkg("fandhe-silicon-wasm-abi")["publish"] = None'
violates publishable_null "publishable workspace=product package=fandhe-silicon-wasm-abi"

new_case publishable_list
edit_md measure 'pkg("measure-a")["publish"] = ["crates-io"]'
violates publishable_list "publishable workspace=measure package=measure-a"

new_case unclassified
edit_md product 'add("fandhe-silicon-new", "crates/new")'
printf 'crates/new/Cargo.toml\n' >>"${D}/md/manifests.txt"
violates unclassified "unclassified workspace=product package=fandhe-silicon-new"

new_case listed_name_elsewhere
edit_md wasm 'add("fandhe-silicon-core", "wasm/crates/core")'
printf 'wasm/crates/core/Cargo.toml\n' >>"${D}/md/manifests.txt"
violates listed_name_elsewhere "unclassified workspace=wasm package=fandhe-silicon-core"

new_case listed_missing
edit_md product 'md["workspace_members"].remove("fandhe-silicon-upper"); md["packages"].remove(pkg("fandhe-silicon-upper"))'
run listed_missing 1 "e:violation: check=listed-missing package=fandhe-silicon-upper found=0" \
  "e:violation: check=uncounted-manifest manifest=crates/upper/Cargo.toml" \
  "e:FAILED: publish config check: 2 violation(s)" "!ok: "

new_case uncounted_manifest
printf 'tools/x/Cargo.toml\n' >>"${D}/md/manifests.txt"
violates uncounted_manifest "uncounted-manifest manifest=tools/x/Cargo.toml"

# ---- 合成の節: 依存の向き ----
new_case dep_reverse
edit_md product 'pkg("fandhe-silicon-core")["dependencies"].append(dep("fandhe-silicon-exec", "/synthetic/crates/exec"))'
violates dep_reverse "dep-direction package=fandhe-silicon-core kind=normal dependency=fandhe-silicon-exec"

new_case dep_upper_contract
edit_md product 'pkg("fandhe-silicon-upper")["dependencies"].append(dep("fandhe-silicon-contract", "/synthetic/crates/contract"))'
violates dep_upper_contract "dep-direction package=fandhe-silicon-upper kind=normal dependency=fandhe-silicon-contract"

new_case dep_unlisted
edit_md product 'pkg("fandhe-silicon-exec")["dependencies"].append(dep("fandhe-silicon-wasm-abi", "/synthetic/crates/wasm-abi"))'
violates dep_unlisted "dep-direction package=fandhe-silicon-exec kind=normal dependency=fandhe-silicon-wasm-abi"

new_case dep_build
edit_md product 'pkg("fandhe-silicon-exec")["dependencies"].append(dep("helper", "/synthetic/tools/helper", kind="build"))'
violates dep_build "dep-direction package=fandhe-silicon-exec kind=build dependency=helper"

new_case dep_path_elsewhere
edit_md product 'pkg("fandhe-silicon-exec")["dependencies"][0]["path"] = "/synthetic/tools/core"'
violates dep_path_elsewhere \
  "dep-direction package=fandhe-silicon-exec kind=normal dependency=fandhe-silicon-core reason=path-outside-listed-crate"

new_case dep_git
edit_md product 'pkg("fandhe-silicon-core")["dependencies"].append(dep("x", source="git+https://example.invalid/x"))'
violates dep_git "dep-source package=fandhe-silicon-core kind=normal dependency=x"

# 許可した向きの名前でも、取得元が違えば落ちる（向きの違反は出ない）。
alt="sparse+https://example.invalid/index/"
for kind in normal build; do
  [ "${kind}" = normal ] && py_kind=None || py_kind='"build"'
  for form in git registry path_registry; do
    case "${form}" in
      git) args='source="git+https://example.invalid/core"' ;;
      registry) args="source=\"${alt}\", registry=\"${alt}\"" ;;
      path_registry) args="path=\"/synthetic/crates/core\", registry=\"${alt}\"" ;;
    esac
    new_case "dep_source_${form}_${kind}"
    edit_md product "pkg(\"fandhe-silicon-exec\")[\"dependencies\"] = [dep(\"fandhe-silicon-core\", ${args}, kind=${py_kind})]"
    violates "dep_source_${form}_${kind}" "dep-source package=fandhe-silicon-exec kind=${kind} dependency=fandhe-silicon-core"
  done
done

# 許可した名前を crates.io から取るのは通る。
new_case dep_listed_from_crates_io
edit_md product 'pkg("fandhe-silicon-exec")["dependencies"] = [dep("fandhe-silicon-core", source="registry+https://github.com/rust-lang/crates.io-index")]'
run dep_listed_from_crates_io 0 "o:ok: " "!violation"

# 向きと取得元の両方に外れたら、両方を出す。
new_case dep_direction_and_source
edit_md product 'pkg("fandhe-silicon-core")["dependencies"].append(dep("fandhe-silicon-exec", source="git+https://example.invalid/exec"))'
run dep_direction_and_source 1 \
  "e:violation: check=dep-source package=fandhe-silicon-core kind=normal dependency=fandhe-silicon-exec" \
  "e:violation: check=dep-direction package=fandhe-silicon-core kind=normal dependency=fandhe-silicon-exec" \
  "e:FAILED: publish config check: 2 violation(s)" "!ok: "

# ---- 合成の節: 公開の試行がほかの結果になる ----
new_case dry_other_reason
printf '101\nerror: failed to load manifest\n' >"${D}/dry/measure-a"
violates dry_other_reason "dry-run workspace=measure package=measure-a exit=101 reason=not-refused-by-publish-setting"

new_case dry_success
printf '0\n' >"${D}/dry/measure-a"
violates dry_success "dry-run workspace=measure package=measure-a exit=0 reason=not-refused-by-publish-setting"

new_case dry_half_message
# shellcheck disable=SC2016
printf '101\nerror: `wasm-a` cannot be published.\n' >"${D}/dry/wasm-a"
violates dry_half_message "dry-run workspace=wasm package=wasm-a exit=101 reason=not-refused-by-publish-setting"

# ---- 合成の節: 索引の返事 ----
for name in fandhe-silicon-core fandhe_silicon-upper; do
  new_case "registered_${name}"
  printf '200\n{"name":"%s"}\n' "${name}" >"${D}/idx/${name}"
  violates "registered_${name}" "name-registered name=${name}"
done

# 404 以外の失敗・本文の崩れ・別の名前の本文・通信の失敗は、どれも読めない扱い。
i=0
for reply in '500' '410' '301' '200\n<html>' '200\n{"name":"other"}' 'error'; do
  i=$((i + 1))
  new_case "unreadable_${i}"
  printf '%b\n' "${reply}" >"${D}/idx/fandhe-silicon-exec"
  run "unreadable_${i}" 2 "e:error: cannot read the crates.io index: name=fandhe-silicon-exec" \
    "o:registered=0 unreadable=yes" "e:name collision is not checked" "!violation" "!ok: "
done

new_case control_unreadable
printf '404\n' >"${D}/idx/serde"
run control_unreadable 2 "e:error: cannot read the crates.io index (control lookup failed)" \
  "o:queried=0 registered=0 unreadable=yes" "!violation" "!ok: "

# 違反と読めないの両方が在るときは、違反の終了コードにする。
new_case violation_and_unreadable
edit_md product 'pkg("fandhe-silicon-wasm-abi")["publish"] = None'
printf '500\n' >"${D}/idx/fandhe-silicon-exec"
run violation_and_unreadable 1 "e:violation: check=publishable" "e:error: cannot read the crates.io index" \
  "e:FAILED: publish config check: 1 violation(s)" "!ok: "

# 実物と合成の入力が混ざる指定は、誤用にする。
new_case partial_injection
rc=0
"${CHECK}" --metadata-dir "${D}/md" >"${D}/out" 2>"${D}/err" || rc=$?
judge partial_injection 2 "${rc}" "e:error: --metadata-dir requires --dry-run-dir" "!record: "

# ---- script の字面 ----
# expect <名前> <コマンド>...: コマンドが成功することを確かめる。
expect() {
  local name="$1"
  shift
  if "$@"; then
    passed=$((passed + 1))
  else
    failed=$((failed + 1))
    echo "FAIL: ${name}" >&2
  fi
}
count_lines() { grep -c -- "$1" "$2" || true; }

# 公開の操作の引数の並びは 1 つで、--dry-run を持つ。
dry_run_args='DRY_RUN_ARGS = ["cargo", "publish", "--dry-run", "--offline", "--locked"]'
expect source_dry_run_args grep -qxF "${dry_run_args}" "${CHECK}"
expect source_single_publish test "$(count_lines '"cargo", "publish"' "${CHECK}")" = 1

# 字面で --dry-run が確かめられないときは、cargo を流す経路を通さない。
if ! grep -qxF "${dry_run_args}" "${CHECK}"; then
  echo "passed=${passed} failed=${failed} (cargo path not exercised)"
  exit 1
fi

# ---- 偽のコマンド ----
# 偽の cargo は metadata に合成の JSON を返し、publish は引数と認証まわりの環境を記録して断る。
# 索引は引かない（--part config）。認証の情報の値は、子へ渡らないことを見るためのダミー。
new_case fake_commands
mkdir "${D}/bin"
cat >"${D}/bin/cargo" <<'SH'
#!/usr/bin/env bash
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
sub="$1"
all="$*"
manifest="" package=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --manifest-path) manifest="$2"; shift ;;
    --package) package="$2"; shift ;;
  esac
  shift
done
case "${sub}" in
  metadata)
    label="$(basename "$(dirname "${manifest}")")"
    case "${label}" in measure | wasm | baseline-wgpu) ;; *) label=product ;; esac
    cat "${here}/md/${label}.json"
    ;;
  publish)
    echo "${all}" >>"${here}/publish-args"
    echo "${CARGO_HOME-unset}" >>"${here}/cargo-home"
    env | { grep -E '^CARGO_REGISTR' || true; } >>"${here}/registry-env"
    tail -n +2 "${here}/dry/${package}" >&2
    exit 101
    ;;
  *) exit 99 ;;
esac
SH
cat >"${D}/bin/git" <<'SH'
#!/usr/bin/env bash
here="$(cd "$(dirname "$0")/.." && pwd)"
tr '\n' '\0' <"${here}/md/manifests.txt"
SH
chmod +x "${D}/bin/cargo" "${D}/bin/git"
rc=0
PATH="${D}/bin:${PATH}" CARGO_REGISTRY_TOKEN=dummy CARGO_REGISTRIES_X_TOKEN=dummy \
  "${CHECK}" --part config >"${D}/out" 2>"${D}/err" || rc=$?
judge fake_commands 0 "${rc}" "o:inputs=workspace members=8" "o:dry_run_refused=4" "o:ok: " "!violation"

expect fake_publish_calls test "$(count_lines '' "${D}/publish-args")" = 4
expect fake_publish_dry_run test \
  "$(count_lines '^publish --dry-run --offline --locked --manifest-path ' "${D}/publish-args")" = 4
expect fake_cargo_home test \
  "$(count_lines '/target/publish-config-check/cargo-home$' "${D}/cargo-home")" = 4
expect fake_registry_env test ! -s "${D}/registry-env"

echo "passed=${passed} failed=${failed}"
[ "${failed}" -eq 0 ]
