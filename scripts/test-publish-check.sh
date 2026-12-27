#!/usr/bin/env bash
# publish-check.sh の回帰テスト（spec TASK-1519 のポインタ）。
# 一時ディレクトリに、製品と同じ名前の依存の無い 4 crate を持つ git のリポジトリを作り、スクリプトの写しを流して、
# 終了コード・標準出力・標準エラーの文言を確かめる。private spec は合成の文書で代える（`docs/spec` の取得は要らない）。
# 呼び出し元: `make test-publish-check`（直接実行も可。CI の `test-hooks` ジョブも呼ぶ）。
# 前提: python3・cargo・git（無ければ失敗にし、skip しない）。ネットワークを使わず、リポジトリのファイルを変更しない。
#
# 判定は「終了コード + 出力の部分一致」で行い、`!` を付けた文言は出ないことを見る。終了コードだけでは別の理由で
# 落ちても気付けないため。終了コード 2 の行は `ok:` と `record:` が出ないことも必ず見る。
# 検出させる例示値は実行時に組み立てる（このファイルのコミットが secret-scan に止められないように）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"
reject_args "$(basename "$0")" "$@"

require_cmd python3
require_cmd cargo
require_cmd git

work="$(private_test_dir test-publish-check)"
trap 'rm -rf "${work:?}"' EXIT
OUT_F="${work}/out.txt"
passed=0
failed=0

# 開発者・CI の git の設定と、呼び出し側のリポジトリを指す環境変数から切り離す。
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.invalid
export CARGO_TARGET_DIR="${work}/target"

ws="${work}/ws"
mkdir -p "${ws}/scripts/hooks" "${ws}/docs/contract"
cp "${DIR}/lib.sh" "${DIR}/publish-check.sh" "${DIR}/metal-session.sh" "${DIR}/public-api-check.sh" "${DIR}/public-api-diff.sh" "${ws}/scripts/"
cp "${DIR}/hooks/secret-scan.sh" "${ws}/scripts/hooks/"
# toolchain は製品と同じものを使う。
cp "${ROOT_DIR}/rust-toolchain.toml" "${ws}/"
printf 'target\n' >"${ws}/.gitignore"
printf '# sample\n' >"${ws}/README.md"
printf '# contract\n' >"${ws}/docs/contract/README.md"
printf '# other\n' >"${ws}/docs/other.md"
printf '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n' >"${ws}/Cargo.toml"
for c in core contract exec upper; do
  mkdir -p "${ws}/crates/${c}/src" "${ws}/crates/${c}/tests"
  printf '[package]\nname = "fandhe-silicon-%s"\nversion = "0.1.0"\nedition = "2024"\n' "${c}" >"${ws}/crates/${c}/Cargo.toml"
  printf '//! sample\npub fn f() {}\n' >"${ws}/crates/${c}/src/lib.rs"
  printf '#[test]\nfn t() {}\n' >"${ws}/crates/${c}/tests/t.rs"
done
# 抽出の道具が contract に渡す feature の列（public-api-check.sh の CONTRACT_PRODUCTION）を、空の feature として宣言する。
python3 -I - "${DIR}/public-api-check.sh" >>"${ws}/crates/contract/Cargo.toml" <<'PY'
import ast
import re
import sys

with open(sys.argv[1], encoding="utf-8") as f:
    m = re.search(r"^CONTRACT_PRODUCTION = (\(.*?\))$", f.read(), re.S | re.M)
if not m:
    sys.exit("error: CONTRACT_PRODUCTION not found")
print("\n[features]")
for name in ast.literal_eval(m.group(1)).split(","):
    print(name + " = []")
PY
(cd "${ws}" && cargo generate-lockfile --offline --quiet)
git -C "${ws}" -c init.defaultBranch=main init -q
git -C "${ws}" add -A
git -C "${ws}" commit -q -m base
base="$(git -C "${ws}" rev-parse HEAD)"

words="${work}/words.txt"
printf 'example-host\t<host>\n' >"${words}"

# 合成の spec。長い行は 60 字と 59 字の、互いに違う漢字の並び（記号と英数字を間に挟む）。
spec="${work}/spec"
mkdir -p "${spec}/04-behavior"
python3 -I - "${work}" <<'PY'
import sys

work = sys.argv[1]
long60 = "".join(chr(0x4E00 + i) for i in range(60))
short59 = "".join(chr(0x5E00 + i) for i in range(59))
task = "".join(chr(0x6E00 + i) for i in range(80))


def put(path, text):
    with open(work + "/" + path, "w", encoding="utf-8") as f:
        f.write(text)


put("spec/04-behavior/a.md", "# a\n| X-1 | " + long60[:20] + "、`code_name`" + long60[20:] + "。 |\n" + short59 + "\n")
put("spec/05-tasks.md", "# t\n" + "fn dispatch(encoder: &mut CommandEncoder, pipeline: &PipelineHandle, bindings: &[Binding]) " * 3 + "\n")
put("spec/05-tasks-a.md", "## b\n- **x**: " + task + "\n")
# コメントの折り返しで 3 行に分けた写し・59 字だけの写し・型の名前だけの写し
put("copied.rs", "//! sample\n// " + long60[:25] + "\n// " + long60[25:50] + "\n// " + long60[50:] + "\n")
# 前に置く字の数を変えて、写しの始まりを索引の歩幅のどの位置にも置く
put("aligned.rs", "".join("// " + chr(0x7E00 + i) + long60 + "\n" for i in range(31)))
put("short.rs", "// " + long60[:59] + "\n// x\n// " + short59 + "\n")
put("code.rs", "// " + "fn dispatch(encoder: &mut CommandEncoder, pipeline: &PipelineHandle, bindings: &[Binding]) " * 3 + "\n")
put("task.md", "# contract\n\n- " + task + "\n")
PY

# expect <名前> <終了コード> <出力の文言。先頭が ! なら出ないこと>...
expect() {
  local name="$1" want="$2" ok=1 text out
  shift 2
  out="$(cat "${OUT_F}")"
  [ "${rc}" -eq "${want}" ] || ok=0
  if [ "${want}" -eq 2 ]; then
    set -- "$@" '!ok: ' '!record: ' 'error: '
  fi
  for text in "$@"; do
    case "${text}" in
      '!'*) case "${out}" in *"${text#!}"*) ok=0 ;; esac ;;
      *) case "${out}" in *"${text}"*) ;; *) ok=0 ;; esac ;;
    esac
  done
  if [ "${ok}" -eq 1 ]; then
    passed=$((passed + 1))
    echo "ok: ${name}"
  else
    failed=$((failed + 1))
    echo "NG: ${name} (exit ${rc}, expected ${want})"
    sed 's/^/    /' "${OUT_F}"
  fi
}

run_tool() {
  rc=0
  "${BASH}" "${ws}/scripts/publish-check.sh" "$@" >"${OUT_F}" 2>&1 || rc=$?
}

# text <--words などの引数>...: いまの作業ツリーをコミットして照らし、元のコミットへ戻す。
text() {
  git -C "${ws}" add -A
  git -C "${ws}" commit -q --allow-empty -m case
  run_tool text "$@"
  restore
}

restore() {
  git -C "${ws}" reset -q --hard "${base}"
  git -C "${ws}" clean -fdq
}

std() { text --words "${words}" --spec "${spec}"; }

# ---- text: 当たりなし ----
std
expect "text: clean" 0 "ok: nothing found in 16 file(s)" "record: commit=" "files=16 words=0 shapes=0 secrets=0 spec=0"

# ---- text: 照らす間に中身が変わる ----
# 秘密情報の照らしを差し替え、ファイルを読んだ後にコミットを進めるか、作業ツリーを変える。
printf '#!/usr/bin/env bash\ngit commit -q --allow-empty -m moved\n' >"${ws}/scripts/hooks/secret-scan.sh"
std
expect "a commit made during the check" 2 "the commit changed during the check"

printf '#!/usr/bin/env bash\necho changed >>README.md\n' >"${ws}/scripts/hooks/secret-scan.sh"
std
expect "a work tree changed during the check" 2 "the work tree has uncommitted or untracked files"

# ---- text: 語 ----
printf '//! runs on example-host\npub fn f() {}\n' >"${ws}/crates/core/src/lib.rs"
std
expect "words: in a source file" 1 "finding: kind=words file=crates/core/src/lib.rs count=1 lines=1" "words=1 shapes=0 secrets=0 spec=0" "FAILED: 1 finding(s)" '!example-host' '!ok: '
printf '// example-host\n#[test]\nfn t() {}\n' >"${ws}/crates/upper/tests/t.rs"
std
expect "words: in a test file of a package" 1 "kind=words file=crates/upper/tests/t.rs"
printf '\nexample-host\n' >>"${ws}/docs/contract/README.md"
printf '\nexample-host\n' >>"${ws}/README.md"
printf '# changes\nexample-host\n' >"${ws}/CHANGELOG.md"
std
expect "words: in the public documents" 1 "file=docs/contract/README.md count=1 lines=3" "file=README.md count=1 lines=3" "file=CHANGELOG.md count=1 lines=2" "files=17 words=3"
mkdir -p "${ws}/docs/contract/sub"
printf 'example-host\n' >"${ws}/docs/contract/sub/a.md"
std
expect "words: in a nested contract document" 1 "file=docs/contract/sub/a.md"
printf '\n[workspace.package]\ndescription = "example-host"\n' >>"${ws}/Cargo.toml"
printf 'description = "example-host"\n' >>"${ws}/crates/exec/Cargo.toml"
std
expect "words: in the manifests" 1 "file=Cargo.toml count=1" "file=crates/exec/Cargo.toml count=1"
printf 'example-host\n' >>"${ws}/docs/other.md"
std
expect "words: documents outside the target are not read" 0 "ok: "
printf '//! Example-Host\n' >"${ws}/crates/core/src/lib.rs"
std
expect "words: case sensitive" 0 "ok: "

# ---- text: 形 ----
printf '//! a 192.0.2.%s\n//! b\n//! /home/%s/x and /Users/%s\n' 7 someone someone >"${ws}/crates/core/src/lib.rs"
std
expect "shapes: IPv4 and home paths" 1 "kind=shapes file=crates/core/src/lib.rs count=3 lines=1,3" "shapes=3" '!count=1 lines=1' '!192.0.2' '!someone'
printf '//! 123e4567-e89b-12d3-a456-%s\n' 426614174000 >"${ws}/crates/core/src/lib.rs"
std
expect "shapes: UUID" 1 "shapes=1" '!123e4567'
i=0
for addr in "2001:db8::1" "::1" "fe80::1:" "[fd00::12]:80" "dead:beef::cafe" "1:2:3:4:5:6:7:8" "::ffff:192.0.2.1"; do
  i=$((i + 1))
  printf '//! at %s now\n' "${addr}" >"${ws}/crates/core/src/lib.rs"
  std
  # IPv4 を含む形は、IPv4 の分と合わせて 2。
  want=1
  case "${addr}" in *192.0.2.*) want=2 ;; esac
  expect "shapes: IPv6 form ${i}" 1 "kind=shapes file=crates/core/src/lib.rs count=${want} lines=1" '!ok: '
done
# `ラベル:` の直後。16 進の英字だけのラベルは、候補に取り込まれる形も含む。
for addr in "addr:2001:db8::1" "ip:fe80::1" "src:2001:db8:0:0:0:0:0:1" "IPv6:2001:db8::5" "- host:fd00::12" \
  "addr:fe80::1" "host:2001:db8::1" "IP:fd00::12" "addr:::1" "add:2001:db8:0:0:0:0:0:1" "abcde:2001:db8::1" \
  'アドレス:2001:db8::1' "\`addr\`:fe80::1" '(host):fd00::12' '**host**:fd00::12'; do
  printf '//! %s now\n' "${addr}" >"${ws}/crates/core/src/lib.rs"
  std
  expect "shapes: IPv6 after a label (${addr})" 1 "kind=shapes file=crates/core/src/lib.rs count=1 lines=1" '!ok: '
done
# `.` の直後と、識別子でない字で終わるラベルの `:` に `::` 始まりが続く形。末尾の 2 つは、`.` の直後と
# `ラベル:` の直後の両方から読み始められる行で、当たりを落とさず 1 件と数える。
for addr in 'x.fe80::1' 'x.fe80:0:0:0:0:0:0:1' '...fe80::1' '..::1' 'アドレス:::1' '(host):::1' '**host**:::1' \
  'a.b:2001:db8::1' 'a.b:c:1:2:3:4:5:6:7:8'; do
  printf '//! %s now\n' "${addr}" >"${ws}/crates/core/src/lib.rs"
  std
  expect "shapes: IPv6 after a dot or a non-identifier label (${addr})" 1 \
    "kind=shapes file=crates/core/src/lib.rs count=1 lines=1" "shapes=1" '!ok: '
done
# IPv4 の形にも当たるので、件数は IPv6 の分と合わせて 2。
printf '//! アドレス:::ffff:192.0.2.%s now\n' 1 >"${ws}/crates/core/src/lib.rs"
std
expect "shapes: IPv4-mapped IPv6 after a non-identifier label" 1 "shapes=2" '!ok: '
cat >"${ws}/crates/core/src/lib.rs" <<'EOF'
//! a::b::c, Vec::<u8>::new(), add::<T>(1), "::", f32::MAX, abcd::ef, e::{x}, std::fmt
//! 12:34:56, 1.2.3, a:b, key: 1, <usize as Add>::add, /home/<name>, 10:20:
//! x:b::c, key:12:34:56, host:8080, mac:00:11:22:33:44:55, crate::a::b, add:<T>::f
//! (x):a::b, "k":12:34:56
//! use std::f32::{consts};, 0..f32::MAX, ..::Default::default(), dead::beef, v0.1.0:
pub fn f() {}
EOF
std
expect "shapes: Rust paths, times and versions are not addresses" 0 "ok: "

# 形 × 前の文脈 × 後ろの文脈の総当たり。1 行に 1 例を置き、行番号の欄が 20 行で切れないよう 1 ファイル 20 行にする。
# 文脈の `\t` などは、ファイル上も `\` と字の並び（生の文字列で書き出す）。
cat >"${work}/matrix.py" <<'PY'
import os
import re
import sys

mode, path = sys.argv[1:3]
forms = [
  "2001:db8::1", "fe80::1", "::1", "fd00::12", "fe80::", "fd00::", "2001:db8::", "2001:db8:0:0:0:0:0:1",
  "fe80::1c2b:3d4e:5f60:7182", "fd12:3456:789a:1::1", "2001:db8:dead:beef::cafe", "FE80::AB1",
  "fd00:0:0:0:0:0:0:a",
]
before = [
  "", "at ", '"', "`", "(", "[", "=", "x.", "...", "..", "addr:", "ip:", "add:", "a:b:", "cafe:beef:",
  "a.b:", "アドレス:", "アドレス", "(host):", "**host**:", "_", r'"\t', r'"\n', r'"\r', r'"\\n', r"\0",
  r"\b", r"\f", r"\x1b", r"\u001b", r"\x1b[32m", r"\033[0m", "%0A",
]
after = [
  "", " now", ":", ": x", "::", ":: now", ":::", ":::80", ":80", ".", "]", '"', r'\n"', r"\t", "%eth0",
  "/64", ", x", "です", "_",
]
# `addr::` の直後は、Rust のパスに無い形（単独の `:` か数字始まりの組を持つもの）だけを当てる。
cases = [b + f + a for f in forms for b in before for a in after]
cases += ["addr::" + f + a for f in ("2001:db8::1", "fe80::1", "fd00::12") for a in after]
files = [cases[i:i + 20] for i in range(0, len(cases), 20)]
if mode == "write":
    for n, lines in enumerate(files):
        with open(os.path.join(path, "m%04d.rs" % n), "w", encoding="utf-8") as f:
            f.write("".join(x + "\n" for x in lines))
else:
    hit = {}
    with open(path, encoding="utf-8") as f:
        for m in re.finditer(r"kind=shapes file=crates/core/src/m([0-9]{4})\.rs count=([0-9]+) lines=([0-9,]+)", f.read()):
            hit[int(m.group(1))] = (int(m.group(2)), {int(x) for x in m.group(3).split(",")})
    missed = []
    extra = 0
    for n, lines in enumerate(files):
        count, found = hit.get(n, (0, set()))
        missed += [x for i, x in enumerate(lines, 1) if i not in found]
        extra += count - len(found)
    for x in missed[:10]:
        print("    missed: " + x)
    print("matrix: cases=%d missed=%d extra=%d" % (len(cases), len(missed), extra))
PY
python3 -I "${work}/matrix.py" write "${ws}/crates/core/src"
std
python3 -I "${work}/matrix.py" check "${OUT_F}" >"${work}/matrix.out"
cp "${work}/matrix.out" "${OUT_F}"
cat "${OUT_F}"
expect "shapes: IPv6 forms in every context" 1 " missed=0 extra=0"
# 当てない形は、エスケープと下線の隣に置いても当たらない。
cat >"${ws}/crates/core/src/lib.rs" <<'EOF'
//! "\tstd::f32::MAX", "\nuse std::f32::{consts};", "\x1b[32mf32::MAX", _f32::MAX_, __init__::add
//! a::f32::consts::PI, de::f64::<T>, x::e1::*, "\n12:34:56", "\tkey: 1"
//! use u32::{MAX}, IPfe80::1, IP_fe80::1
EOF
std
expect "shapes: paths next to escapes and underscores are not addresses" 0 "ok: "
printf 'use a32::{MAX};\n' >"${ws}/crates/core/src/lib.rs"
std
expect "shapes: a path segment of hex letters and digits is an address" 1 "kind=shapes file=crates/core/src/lib.rs count=1 lines=1"
printf '//! /home/%s/x\n//! C:\\Users\\%s and "C:\\\\Users\\\\%s"\n' 山田 someone someone >"${ws}/crates/core/src/lib.rs"
std
expect "shapes: non-ASCII and backslash home paths" 1 "shapes=3" '!someone' '!山田'
# shellcheck disable=SC2016 # $USER は展開させない例示
printf '//! /home/<name>, C:\\Users\\<name>, /Users/$USER\n' >"${ws}/crates/core/src/lib.rs"
std
expect "shapes: placeholders are not home paths" 0 "ok: "
printf '//! a\0b\n' >"${ws}/crates/core/src/lib.rs"
std
expect "a file with NUL" 2 "has a NUL byte"

# ---- text: 秘密情報の型 ----
token="gh""p_$(printf 'A1b2C3d4E5f6G7h8I9j0K1l2')"
printf '//! x\n//! %s\n' "${token}" >"${ws}/crates/contract/src/lib.rs"
std
expect "secrets: token" 1 "finding: kind=secrets file=crates/contract/src/lib.rs count=1 lines=2" "secrets=1" "!${token}"

# ---- text: spec の行との一致 ----
cp "${work}/copied.rs" "${ws}/crates/core/src/lib.rs"
std
expect "spec: a copy folded over comment lines" 1 "finding: kind=spec file=crates/core/src/lib.rs count=1 lines=2" "spec=1"
cp "${work}/task.md" "${ws}/docs/contract/README.md"
std
expect "spec: a copy from a task record in a contract document" 1 "finding: kind=spec file=docs/contract/README.md count=1 lines=3"
cp "${work}/aligned.rs" "${ws}/crates/core/src/lib.rs"
std
expect "spec: a copy is found wherever it starts" 1 "finding: kind=spec file=crates/core/src/lib.rs count=31 lines=1,2,3" "spec=31"
cp "${work}/short.rs" "${ws}/crates/core/src/lib.rs"
std
expect "spec: one character short is not a match" 0 "spec=0" "ok: "
cp "${work}/code.rs" "${ws}/crates/core/src/lib.rs"
std
expect "spec: shared code names are not a match" 0 "spec=0" "ok: "

# ---- text: 4 種が同時に当たる ----
{ cat "${work}/copied.rs"; printf '// example-host 192.0.2.%s %s\n' 7 "${token}"; } >"${ws}/crates/core/src/lib.rs"
std
expect "all kinds are counted separately" 1 "words=1 shapes=1 secrets=1 spec=1" "FAILED: 4 finding(s)"

# ---- text: 読み切れない入力・前提の不足 ----
text --words "${work}/missing.txt" --spec "${spec}"
expect "words file missing" 2 "words file is missing"
printf 'example-host\t<host>\n' >"${ws}/w.txt"
text --words "${ws}/w.txt" --spec "${spec}"
expect "words file inside a work tree" 2 "metal-session.sh scan"
: >"${work}/empty-words.txt"
text --words "${work}/empty-words.txt" --spec "${spec}"
expect "words file without words" 2 "metal-session.sh scan"
text --words "${words}"
expect "default spec directory is not there" 2 "spec work tree is missing or incomplete"
mkdir -p "${work}/spec-a/04-behavior" "${work}/spec-b" "${work}/spec-c/04-behavior"
cp "${spec}/04-behavior/a.md" "${work}/spec-a/04-behavior/"
cp "${spec}/05-tasks.md" "${work}/spec-b/"
printf 'x\n' >"${work}/spec-c/04-behavior/a.md"
printf 'x\n' >"${work}/spec-c/05-tasks.md"
text --words "${words}" --spec "${work}/spec-a"
expect "spec without the task list" 2 "spec work tree is missing or incomplete"
text --words "${words}" --spec "${work}/spec-b"
expect "spec without the behavior files" 2 "spec work tree is missing or incomplete"
text --words "${words}" --spec "${work}/spec-c"
expect "spec without a line to compare" 2 "no line long enough"
# 語と形の判定（metal-session.sh scan）の出力が読めない形に変わったら、当たりなしとは読まない。
for line in 'error: something else' 'FAILED: 2 residual occurrence(s)'; do
  printf '#!/usr/bin/env bash\necho "%s" >&2\nexit 1\n' "${line}" >"${ws}/scripts/metal-session.sh"
  std
  expect "unknown output of the word scan (${line%%:*})" 2 "metal-session.sh scan"
done
printf '#!/usr/bin/env bash\nexit 1\n' >"${ws}/scripts/hooks/secret-scan.sh"
std
expect "the secret scan fails without a finding" 2 "secret-scan.sh --files result and exit code disagree"
printf '\n' >>"${ws}/README.md"
run_tool text --words "${words}" --spec "${spec}"
restore
expect "changed work tree" 2 "uncommitted or untracked"
printf 'x\n' >"${ws}/crates/core/src/new.rs"
run_tool text --words "${words}" --spec "${spec}"
restore
expect "untracked file" 2 "uncommitted or untracked"
# 追跡外のファイルを隠す git の設定があっても止まる（restore は .git/config を戻さないので後で外す）。
git -C "${ws}" config status.showUntrackedFiles no
printf 'x\n' >"${ws}/crates/core/src/new.rs"
run_tool text --words "${words}" --spec "${spec}"
restore
git -C "${ws}" config --unset status.showUntrackedFiles
expect "untracked file hidden by git config" 2 "uncommitted or untracked"
printf '//! caf\xe9\n' >"${ws}/crates/core/src/lib.rs"
std
expect "non-UTF-8 file" 2 "not UTF-8"
git -C "${ws}" rm -rq docs/contract
std
expect "no contract document" 2 "docs/contract has no document"
git -C "${ws}" rm -q README.md
std
expect "no root README" 2 "missing or not a regular file"
git -C "${ws}" rm -rq crates/upper
(cd "${ws}" && cargo generate-lockfile --offline --quiet)
std
expect "a package is not in the workspace" 2 "package not found in the workspace: fandhe-silicon-upper"
mkdir -p "${work}/shim"
# shellcheck disable=SC2016 # 置き換えのスクリプトの中で展開させる
printf '#!/bin/sh\nif [ "$1" = package ]; then exit 101; fi\nexec "%s" "$@"\n' "$(command -v cargo)" >"${work}/shim/cargo"
chmod +x "${work}/shim/cargo"
rc=0
PATH="${work}/shim:${PATH}" "${BASH}" "${ws}/scripts/publish-check.sh" text --words "${words}" --spec "${spec}" >"${OUT_F}" 2>&1 || rc=$?
expect "cargo package --list fails" 2 "cargo package --list for fandhe-silicon-core failed"

# ---- text: 集め方の抜け ----
mkdir -p "${ws}/docs/contract/.dir"
printf 'example-host\n' >"${ws}/docs/contract/.hidden.md"
printf 'example-host\n' >"${ws}/docs/contract/.dir/a.md"
printf 'example-host\n' >"${ws}/docs/contract/b.MD"
std
expect "collect: hidden files and directories in docs/contract" 1 "file=docs/contract/.hidden.md" "file=docs/contract/.dir/a.md" "file=docs/contract/b.MD" "words=3"
ln -s .. "${ws}/docs/contract/up"
std
expect "collect: a directory link in docs/contract" 2 "symbolic link"
printf 'x\n' >"${ws}/docs/target.txt"
ln -sf docs/target.txt "${ws}/README.md"
std
expect "collect: a file to check is a symbolic link" 2 "symbolic link"
printf '//! x\n' >"${ws}/crates/core/src/example-host.rs"
printf 'x\n' >"${ws}/crates/core/src/192.0.2.9.txt"
std
expect "collect: words and shapes in file names" 1 "finding: kind=words file=(names) count=1" "finding: kind=shapes file=(names) count=1" '!example-host' '!192.0.2'
printf 'example-host\n' >"${ws}/crates/core/src/example-host.rs"
std
expect "collect: a name with a finding is not printed" 1 "finding: kind=words file=(withheld-" "words=2" '!example-host'
# 秘密情報の型・ホームのパス・IPv6 を含む名前。中身の語の当たりの行でも名前を出さない。
printf 'example-host\n' >"${ws}/crates/core/src/${token}.rs"
std
expect "collect: a secret in a file name" 1 "finding: kind=secrets file=(names) count=1 " "finding: kind=words file=(withheld-" "secrets=1" "!${token}"
for value in "home/someone" "fd00::$((12))"; do
  mkdir -p "$(dirname "${ws}/docs/contract/${value}.md")"
  printf 'example-host\n' >"${ws}/docs/contract/${value}.md"
  std
  expect "collect: a shape in a file name (${value%%/*})" 1 "finding: kind=shapes file=(names) count=1 " "finding: kind=words file=(withheld-" "shapes=1" "!${value##*/}"
done
# 名前の当たりが多くても、行番号の欄の上限に関わらず全部の名前を伏せる（語・IPv4・UUID の形）。
for value in example-host "192.0.2.$((9))" "123e4567-e89b-12d3-a456-$((426614174000))"; do
  mkdir -p "${ws}/docs/contract/many" "${ws}/docs/contract/${value}-dir"
  for n in $(seq 10 34); do
    printf '%s\n' "${value}" >"${ws}/docs/contract/many/${value}-${n}.md"
    printf 'example-host\n' >"${ws}/docs/contract/${value}-dir/${n}.md"
  done
  std
  kind=words
  [ "${value}" = example-host ] || kind=shapes
  expect "collect: more names with a finding than the line list holds (${kind} ${value%%-*})" 1 \
    "finding: kind=${kind} file=(names) count=50 " "file=(withheld-" "!${value}"
done
# 子のスクリプトへは分けて渡す。2 回目より後に渡る中身と名前の当たりも、同じファイルを指す。
mkdir -p "${ws}/docs/contract/bulk"
for n in $(seq 1000 1249); do
  printf 'x\n' >"${ws}/docs/contract/bulk/${n}.md"
done
printf 'x\nexample-host\n' >"${ws}/docs/contract/bulk/1240.md"
printf 'x\nx\n%s\n' "${token}" >"${ws}/docs/contract/bulk/1245.md"
printf 'x\n' >"${ws}/docs/contract/bulk/1249-example-host.md"
std
expect "collect: findings past the first batch of inputs" 1 \
  "finding: kind=words file=docs/contract/bulk/1240.md count=1 lines=2" \
  "finding: kind=secrets file=docs/contract/bulk/1245.md count=1 lines=3" \
  "finding: kind=words file=(names) count=1 " "words=2 shapes=0 secrets=1 spec=0" '!example-host' "!${token}"
printf 'x\n' >"${ws}/docs/contract/"$'a\nb.md'
std
expect "collect: a name with a newline" 2 "newline"
for flag in assume-unchanged skip-worktree; do
  git -C "${ws}" update-index "--${flag}" README.md
  printf 'changed\n' >"${ws}/README.md"
  run_tool text --words "${words}" --spec "${spec}"
  git -C "${ws}" update-index "--no-${flag}" README.md
  restore
  expect "collect: a change hidden by ${flag}" 2 "hides changes"
done
git init -q "${work}/other"
git -C "${work}/other" commit -q --allow-empty -m other
printf 'x\n' >"${ws}/crates/core/src/new.rs"
rc=0
GIT_DIR="${work}/other/.git" GIT_WORK_TREE="${work}/other" "${BASH}" "${ws}/scripts/publish-check.sh" text --words "${words}" --spec "${spec}" >"${OUT_F}" 2>&1 || rc=$?
restore
expect "collect: git variables of the caller are ignored" 2 "uncommitted or untracked"
mkdir -p "${work}/spec-h/04-behavior/.dir"
cp "${spec}/05-tasks.md" "${work}/spec-h/"
cp "${spec}/04-behavior/a.md" "${work}/spec-h/04-behavior/.dir/"
cp "${work}/copied.rs" "${ws}/crates/core/src/lib.rs"
text --words "${words}" --spec "${work}/spec-h"
expect "collect: a hidden behavior file of the spec" 1 "kind=spec file=crates/core/src/lib.rs count=1"

# ---- tag ----
# 実物の `.crate` を cargo package で作る。作るたびに変わるのは、コミットと作業ツリーの変更の有無だけ。
crates_dir="${work}/crates-out"
mkdir -p "${crates_dir}"
# pack <package の短い名前> <写す先の名前> [cargo package の追加の引数]
pack() {
  local c="$1" to="$2"
  shift 2
  (cd "${ws}" && cargo package --quiet --offline --no-verify -p "fandhe-silicon-${c}" "$@" 2>/dev/null)
  cp "${CARGO_TARGET_DIR}/package/fandhe-silicon-${c}-0.1.0.crate" "${crates_dir}/${to}"
}
for c in core contract exec upper; do
  pack "${c}" "${c}.crate"
done
all=("${crates_dir}/core.crate" "${crates_dir}/contract.crate" "${crates_dir}/exec.crate" "${crates_dir}/upper.crate")
run_tool tag "${all[@]}"
expect "tag: no tag" 1 "name=fandhe-silicon-core-v0.1.0 crate_commit=${base} tag_commit=- result=tag-missing" "record: crates=4 mismatched=4" "FAILED: 4 crate(s)" '!ok: '
# 呼び出し側の git の変数が別のリポジトリ（tag を持つ写し）を指しても、このリポジトリの tag を見る。
git clone -q "${ws}" "${work}/tagged"
git -C "${work}/tagged" tag fandhe-silicon-core-v0.1.0
rc=0
GIT_DIR="${work}/tagged/.git" GIT_WORK_TREE="${work}/tagged" "${BASH}" "${ws}/scripts/publish-check.sh" tag "${crates_dir}/core.crate" >"${OUT_F}" 2>&1 || rc=$?
expect "tag: git variables of the caller are ignored" 1 "tag_commit=- result=tag-missing" '!ok: '
git -C "${ws}" tag fandhe-silicon-core-v0.1.0
git -C "${ws}" tag -a -m annotated fandhe-silicon-contract-v0.1.0
git -C "${ws}" tag fandhe-silicon-exec-v0.1.0
git -C "${ws}" branch fandhe-silicon-upper-v0.1.0
run_tool tag "${all[@]}"
expect "tag: a branch of the same name is not a tag" 1 "fandhe-silicon-upper-v0.1.0 crate_commit=${base} tag_commit=- result=tag-missing" "record: crates=4 mismatched=1"
git -C "${ws}" tag fandhe-silicon-upper-v0.1.0
run_tool tag "${all[@]}"
expect "tag: all match, lightweight and annotated" 0 "fandhe-silicon-contract-v0.1.0 crate_commit=${base} tag_commit=${base} result=match" "record: crates=4 mismatched=0" "ok: 4 crate(s)"
# index の印が付いていると、変更のある作業ツリーから作った `.crate` に dirty が立たないことがある。
for flag in assume-unchanged skip-worktree; do
  git -C "${ws}" update-index "--${flag}" README.md
  run_tool tag "${crates_dir}/core.crate"
  git -C "${ws}" update-index "--no-${flag}" README.md
  expect "tag: the index hides changes (${flag})" 2 "hides changes"
done
printf '// changed\n' >>"${ws}/crates/core/src/lib.rs"
pack core dirty.crate --allow-dirty
run_tool tag "${crates_dir}/dirty.crate"
expect "tag: packaged from a changed work tree" 1 "tag_commit=${base} result=dirty" '!ok: '
git -C "${ws}" commit -qam later
pack core later.crate
run_tool tag "${crates_dir}/later.crate"
expect "tag: packaged from another commit" 1 "tag_commit=${base} result=commit-differs" '!ok: '
restore
run_tool tag "${crates_dir}/core.crate" "${crates_dir}/later.crate"
expect "tag: the same package twice" 2 "given twice"
run_tool tag "${work}/missing.crate"
expect "tag: file missing" 2 "input 1: not a readable .crate file"
run_tool tag "${crates_dir}/core.crate" "${ws}/README.md"
expect "tag: not a .crate" 2 "input 2: not a readable .crate file"
# 合成の .crate: vcs の情報が無い・壊れている・別の package
python3 -I - "${crates_dir}" "${base}" <<'PY'
import io
import json
import sys
import tarfile

out, base = sys.argv[1:]


def crate(name, top, info):
    with tarfile.open(out + "/" + name, "w:gz") as tar:
        files = {"Cargo.toml": b""}
        if info is not None:
            files[".cargo_vcs_info.json"] = info.encode("utf-8")
        for path, data in files.items():
            m = tarfile.TarInfo(top + "/" + path)
            m.size = len(data)
            tar.addfile(m, io.BytesIO(data))


good = json.dumps({"git": {"sha1": base}})
crate("no-vcs.crate", "fandhe-silicon-core-0.1.0", None)
crate("short-sha.crate", "fandhe-silicon-core-0.1.0", json.dumps({"git": {"sha1": base[:12]}}))
crate("bad-dirty.crate", "fandhe-silicon-core-0.1.0", json.dumps({"git": {"sha1": base, "dirty": "no"}}))
crate("bad-json.crate", "fandhe-silicon-core-0.1.0", "[")
crate("other.crate", "other-0.1.0", good)
crate("no-version.crate", "fandhe-silicon-core", good)
PY
for c in no-vcs short-sha bad-dirty bad-json other no-version; do
  run_tool tag "${crates_dir}/${c}.crate"
  expect "tag: unusable .crate (${c})" 2 "error: input 1: "
done
git -C "${ws}" tag -d fandhe-silicon-core-v0.1.0 >/dev/null
git -C "${ws}" tag fandhe-silicon-core-v0.1.0 "$(git -C "${ws}" rev-parse "${base}^{tree}")"
run_tool tag "${crates_dir}/core.crate"
expect "tag: the tag points to a tree" 2 "does not point to a commit"

# ---- api-record・api-diff ----
# 実物の rustdoc の JSON を、合成の 4 crate から作る。
rec="${work}/rec"
mkdir -p "${rec}"
lib="${ws}/crates/core/src/lib.rs"
# record_as <名前>: いまの作業ツリーをコミットして記録を作り、元のコミットへ戻す。
record_as() {
  git -C "${ws}" add -A
  git -C "${ws}" commit -q --allow-empty -m case
  run_tool api-record "${rec}/$1"
  restore
}
printf '//! sample\npub fn f() {}\npub fn g(a: u8) -> u8 { a }\npub struct S;\n' >"${lib}"
record_as old
expect "api-record: writes the record" 0 "record: commit=" "files=8 rustc=" "format_version=" "ok: wrote record.json"
if python3 -I - "${rec}/old" <<'PY'
import hashlib
import json
import os
import sys

d = sys.argv[1]
with open(d + "/record.json", encoding="utf-8") as f:
    r = json.load(f)
names = {"fandhe_silicon_%s.%s.json" % (c, k) for c in ("core", "contract", "exec", "upper") for k in ("production", "all-features")}
assert set(os.listdir(d)) == names | {"record.json"}
assert set(r["files"]) == names and set(r["versions"].values()) == {"0.1.0"} and len(r["versions"]) == 4
for name, digest in r["files"].items():
    with open(d + "/" + name, "rb") as f:
        assert hashlib.sha256(f.read()).hexdigest() == digest
assert len(r["rustc"]["commit_hash"]) == 40 and r["rustc"]["release"] and r["rustc"]["host"]
PY
then rc=0; else rc=1; fi
: >"${OUT_F}"
expect "api-record: the record matches the files" 0
if python3 -I - "${rec}/old" "${work}" "${HOME}" "$(rustc --print sysroot)" <<'PY'
import json
import os
import sys

d = sys.argv[1]
needles = [s.encode() for s in sys.argv[2:]] + [b"/home/", b"/Users/"]
for name in os.listdir(d):
    with open(d + "/" + name, "rb") as f:
        data = f.read()
    assert not any(n in data for n in needles), name
    if name != "record.json":
        crates = json.loads(data)["external_crates"]
        assert crates and all("path" not in c and c["name"] for c in crates.values()), name
PY
then rc=0; else rc=1; fi
: >"${OUT_F}"
expect "api-record: no host path in the record" 0
printf '//! sample\npub fn f() {}\npub fn g(a: u16) -> u16 { a }\npub struct N;\n' >"${lib}"
record_as new
expect "api-record: second record" 0 "ok: wrote record.json"
run_tool api-diff "${rec}/old" "${rec}/new"
expect "api-diff: removed, changed and added are counted" 1 \
  "crate: name=fandhe-silicon-core features=production removed=" "  removed: kind=struct path=fandhe_silicon_core::S" \
  "  changed: kind=function path=fandhe_silicon_core::g parts=sig" "  added: kind=struct path=fandhe_silicon_core::N" \
  "crate: name=fandhe-silicon-upper features=all-features removed=0 changed=0 added=0" \
  "total: features=production removed=" "total: features=all-features removed=" " changed=1 " \
  "record: old commit=" "record: new commit=" "fandhe-silicon-core@0.1.0" "DIFFERENT: " '!ok: ' '!path=fandhe_silicon_core::f'
printf '//! other words\npub fn f() { let _ = 1; }\npub fn g(b: u8) -> u8 { b }\npub struct S;\n' >"${lib}"
record_as same
run_tool api-diff "${rec}/old" "${rec}/same"
expect "api-diff: no difference between commits with the same API" 0 "total: features=production removed=0 changed=0 added=0" "total: features=all-features removed=0 changed=0 added=0" "ok: no public API differences"
run_tool api-record "${rec}/old"
expect "api-record: a used directory" 2 "record directory is not empty"
printf '\n' >>"${lib}"
run_tool api-record "${rec}/dirty"
restore
expect "api-record: changed work tree" 2 "uncommitted or untracked"
printf 'pub fn broken( {}\n' >"${lib}"
record_as broken
expect "api-record: the crate does not build" 2 "public-api-check.sh --emit-json failed"
if [ -e "${rec}/broken" ] || [ -e "${rec}/dirty" ]; then rc=1; else rc=0; fi
: >"${OUT_F}"
expect "api-record: nothing is left after a failure" 0
# 抽出の子は、呼び出し側の指定にかかわらず CARGO_NET_OFFLINE=true で流す。
# shellcheck disable=SC2016 # 展開は写しの中で行う
printf '#!/usr/bin/env bash\nprintf %%s "${CARGO_NET_OFFLINE-unset}" >"%s"\nexit 1\n' "${work}/offline" \
  >"${ws}/scripts/public-api-check.sh"
CARGO_NET_OFFLINE=false record_as offline
if [ "$(cat "${work}/offline")" = true ]; then rc=0; else rc=1; fi
: >"${OUT_F}"
expect "api-record: the extraction runs with cargo offline" 0
# 書き込みの途中の失敗は、ファイルの大きさの上限（ulimit -f）で 3 本目を書けなくして起こす。
cat >"${ws}/scripts/public-api-check.sh" <<'STUB'
#!/usr/bin/env bash
ulimit -S -f unlimited
exec python3 -I - "$2" <<'PY'
import json
import sys

names = [c + "." + k for k in ("production", "all-features") for c in ("core", "contract", "exec", "upper")]
for i, name in enumerate(names):
    with open("%s/fandhe_silicon_%s.json" % (sys.argv[1], name), "w") as f:
        json.dump({"format_version": 1, "external_crates": {}, "pad": "x" * (300000 if i == 2 else 1)}, f)
PY
STUB
git -C "${ws}" add -A
git -C "${ws}" commit -q -m case
mkdir "${rec}/partial-empty"
for out in partial-new partial-empty partial-deep/a/b; do
  rc=0
  (ulimit -S -f 128 && exec "${BASH}" "${ws}/scripts/publish-check.sh" api-record "${rec}/${out}") >"${OUT_F}" 2>&1 || rc=$?
  expect "api-record: a write fails (${out})" 2 "cannot write the record"
done
restore
if [ ! -e "${rec}/partial-new" ] && [ ! -e "${rec}/partial-deep" ] && [ -d "${rec}/partial-empty" ] && [ -z "$(ls -A "${rec}/partial-empty")" ]; then rc=0; else rc=1; fi
: >"${OUT_F}"
expect "api-record: partial files are removed" 0
# 抽出の間にコミットが変われば、記録を書かない。
printf '#!/usr/bin/env bash\ngit commit -q --allow-empty -m moved\n' >"${ws}/scripts/public-api-check.sh"
record_as moved
expect "api-record: a commit made during the extraction" 2 "HEAD moved while the record was made"
if [ -e "${rec}/moved" ]; then rc=1; else rc=0; fi
: >"${OUT_F}"
expect "api-record: no record of a moved commit" 0
# 記録にも、text・tag と同じ前提を当てる（呼び出し側の git の変数・追跡外を隠す設定・index の印）。
printf 'x\n' >"${ws}/crates/core/src/new.rs"
rc=0
GIT_DIR="${work}/other/.git" GIT_WORK_TREE="${work}/other" "${BASH}" "${ws}/scripts/publish-check.sh" api-record "${rec}/env" >"${OUT_F}" 2>&1 || rc=$?
restore
expect "api-record: git variables of the caller are ignored" 2 "uncommitted or untracked"
git -C "${ws}" config status.showUntrackedFiles no
printf 'x\n' >"${ws}/crates/core/src/new.rs"
run_tool api-record "${rec}/untracked"
restore
git -C "${ws}" config --unset status.showUntrackedFiles
expect "api-record: untracked file hidden by git config" 2 "uncommitted or untracked"
for flag in assume-unchanged skip-worktree; do
  git -C "${ws}" update-index "--${flag}" crates/core/src/lib.rs
  printf 'pub fn hidden() {}\n' >>"${lib}"
  run_tool api-record "${rec}/${flag}"
  git -C "${ws}" update-index "--no-${flag}" crates/core/src/lib.rs
  restore
  expect "api-record: a change hidden by ${flag}" 2 "hides changes"
done
# 同じディレクトリは、書き方が違っても 2（直前の版の記録と比べないまま 0 にしない）。中身が同じでも別の場所なら比べる。
ln -s old "${rec}/old-link"
for other in "${rec}/old" "${rec}/old/." "${rec}/old/" "${rec}/new/../old" "${rec}/old-link"; do
  run_tool api-diff "${rec}/old" "${other}"
  expect "api-diff: the same directory (${other#"${rec}/"})" 2 "the same directory" '!total: '
done
# 大文字小文字を区別しないファイルシステムでは同じ実体、区別するファイルシステムでは無いディレクトリになる。
run_tool api-diff "${rec}/old" "${rec}/OLD"
expect "api-diff: a case variant of the directory" 2 '!total: '
cp -R "${rec}/old" "${rec}/copy"
run_tool api-diff "${rec}/old" "${rec}/copy"
expect "api-diff: a copy of the record" 0 "ok: no public API differences"
# symlink の後の `..` は、文字列で畳まずにリンク先の親を指す（dd/link/.. は dd/real）。
mkdir -p "${rec}/dd/real/sub" "${rec}/dd/real/used"
cp -R "${rec}/old" "${rec}/dd/real/old"
ln -s real/sub "${rec}/dd/link"
run_tool api-diff "${rec}/dd/link/../old" "${rec}/copy"
expect "api-diff: .. after a symlink" 0 "ok: no public API differences"
printf 'x\n' >"${rec}/dd/real/used/f"
for out in dd/link/../used dd/missing/../real/used; do
  run_tool api-record "${rec}/${out}"
  expect "api-record: a used directory (${out})" 2 "record directory is not empty"
done

# broken_record <名前> <Python の文（r は record.json の中身、d はディレクトリ）> <標準エラーの文言>
broken_record() {
  mkdir "${rec}/$1"
  cp "${rec}/old/"* "${rec}/$1/"
  python3 -I - "${rec}/$1" "$2" <<'PY'
import json
import os
import sys

d = sys.argv[1]
with open(d + "/record.json", encoding="utf-8") as f:
    r = json.load(f)
exec(sys.argv[2])
if os.path.exists(d + "/record.json"):
    with open(d + "/record.json", "w", encoding="utf-8") as f:
        json.dump(r, f)
PY
  run_tool api-diff "${rec}/$1" "${rec}/new"
  expect "api-diff: $1" 2 "$3" '!total: '
}
broken_record no-record 'os.remove(d + "/record.json")' "record.json is missing or unreadable"
broken_record no-file 'os.remove(d + "/fandhe_silicon_exec.production.json")' "missing or unreadable"
broken_record edited-file 'open(d + "/fandhe_silicon_core.production.json", "a").write(" ")' "sha256 differs from record.json: fandhe_silicon_core.production.json"
broken_record short-list 'del r["files"]["fandhe_silicon_core.production.json"]' "record.json is malformed"
broken_record no-version 'del r["versions"]["fandhe-silicon-core"]' "record.json is malformed"
broken_record other-schema 'r["schema"] = 2' "record.json is malformed"
broken_record other-format 'r["format_version"] += 1' "format_version differs between the records"
broken_record other-host 'r["rustc"]["host"] = "other"' "different hosts"
# sha256 まで合う記録でも、public-api-diff.sh が比べられない JSON（終了コード 2）なら 2。
broken_record uncomparable-json 'import hashlib, pathlib; n = "fandhe_silicon_core.production.json"; p = pathlib.Path(d, n); j = json.loads(p.read_bytes()); j["includes_private"] = True; p.write_bytes(json.dumps(j).encode()); r["files"][n] = hashlib.sha256(p.read_bytes()).hexdigest()' "public-api-diff.sh for fandhe_silicon_core.production.json failed"
run_tool api-diff "${rec}/old" "${rec}/missing"
expect "api-diff: directory missing" 2 "record.json is missing or unreadable"

# ---- 誤用 ----
# 誤用は usage を出して 2 で終わる（`error:` の行は無いことがある）。
misuse() {
  local name="$1"
  shift
  run_tool "$@"
  echo "error: (test) appended" >>"${OUT_F}"
  expect "${name}" 2 "usage:"
}
misuse "no subcommand"
misuse "unknown subcommand" other
misuse "text without --words" text
misuse "text with an unknown option" text --words "${words}" --skip secrets
misuse "text with an abbreviated option" text --word "${words}"
misuse "text with --words twice" text --words "${words}" --words "${words}"
misuse "text with --spec twice" text --words "${words}" --spec "${spec}" --spec "${spec}"
misuse "tag without a file" tag
misuse "api-record without a directory" api-record
misuse "api-record with two directories" api-record a b
misuse "api-diff with one directory" api-diff "${rec}/old"

echo "passed=${passed} failed=${failed}"
[ "${failed}" -eq 0 ]
