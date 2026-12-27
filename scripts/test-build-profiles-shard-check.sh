#!/usr/bin/env bash
# `scripts/build-profiles-shard-check.sh` の回帰テスト。一時ディレクトリの合成の木（ダミーの package 名の
# build-profiles.sh・Makefile・ci.yml）と実物の木の写しで、終了コードと文言を確かめる。実物の cargo とネットワークは使わない。
# 呼び出し元: `make test-build-profiles-shard-check`、CI の `verify` ジョブ。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

reject_args "$(basename "$0")" "$@"
require_cmd make
require_cmd python3

TOOL="${DIR}/build-profiles-shard-check.sh"
work="$(mktemp -d "${TMPDIR:-/tmp}/test-build-profiles-shard-check.XXXXXX")"
trap 'rm -rf "${work:?}"' EXIT

passed=0
failed=0

# 合成の基準の木を作る。
make_tree() {
  local t="$1"
  mkdir -p "${t}/scripts" "${t}/.github/workflows"
  cp "${DIR}/lib.sh" "${t}/scripts/lib.sh"
  cat >"${t}/scripts/build-profiles.sh" <<'BP'
#!/usr/bin/env bash
set -euo pipefail
readonly SHARD_COUNT=2
shard="${2:-}"
in_shard() { [ -z "${shard}" ] || [ "${shard}" = "$1" ]; }
if in_shard 1; then cargo test -p aa; fi
if in_shard 2; then cargo test -p bb; fi
BP
  chmod +x "${t}/scripts/build-profiles.sh"
  printf 'build-profiles:\n\t@scripts/build-profiles.sh\nbuild-profiles-shard-1:\n\t@scripts/build-profiles.sh --shard 1\nbuild-profiles-shard-2:\n\t@scripts/build-profiles.sh --shard 2\n' >"${t}/Makefile"
  printf 'jobs:\n  a:\n    steps:\n      # run: make build-profiles-shard-9\n      - run: x\n        run: make build-profiles-shard-1\n        run: make build-profiles-shard-2\n' >"${t}/.github/workflows/ci.yml"
}

# expect <name> <rc> <pattern> <root>
expect() {
  local name="$1" want="$2" pattern="$3" rc=0
  "${BASH}" "${TOOL}" --root "$4" >"${work}/out" 2>&1 || rc=$?
  if [ "${rc}" -eq "${want}" ] && grep -qF -- "${pattern}" "${work}/out"; then
    passed=$((passed + 1))
    echo "ok: ${name}"
  else
    failed=$((failed + 1))
    echo "FAILED: ${name} (rc=${rc}, want ${want})" >&2
    cat "${work}/out" >&2
  fi
}

# mutate <case> <file> <sed-script>: 基準の写しを変える。変わらなければ失敗にする。
mutate() {
  local t="${work}/$1"
  make_tree "${t}"
  sed "$3" "${t}/$2" >"${work}/mutated"
  if cmp -s "${work}/mutated" "${t}/$2"; then
    echo "error: mutation did not change $2 for case $1" >&2
    exit 1
  fi
  cat "${work}/mutated" >"${t}/$2"
}

make_tree "${work}/base"
expect "pass: synthetic base" 0 "ok: build-profiles shards" "${work}/base"
expect "pass: real tree" 0 "ok: build-profiles shards" "${ROOT_DIR}"

mutate missing scripts/build-profiles.sh 's/^if in_shard 2; then cargo test -p bb; fi$/if in_shard 3; then cargo test -p bb; fi/'
# shellcheck disable=SC2016 # 合成の script へそのまま書く
printf 'if [ -z "${shard}" ]; then cargo test -p cc; fi\n' >>"${work}/missing/scripts/build-profiles.sh"
expect "S3: a command in no shard" 1 "S3" "${work}/missing"

mutate twice scripts/build-profiles.sh 's/^if in_shard 2; then cargo test -p bb; fi$/cargo test -p bb/'
expect "S3: a command in every shard" 1 "S3" "${work}/twice"

mutate dup scripts/build-profiles.sh 's/cargo test -p bb/cargo test -p aa/'
expect "S1: the same command listed twice" 1 "S1" "${work}/dup"

mutate empty scripts/build-profiles.sh 's/in_shard 2; then/in_shard 1; then/'
expect "S2: an empty shard" 1 "S2 shard 2" "${work}/empty"

mutate wrongarg Makefile 's/--shard 2$/--shard 1/'
expect "S3: a make target calls the wrong shard" 1 "S3" "${work}/wrongarg"

mutate nocall .github/workflows/ci.yml '/^        run: make build-profiles-shard-2$/d'
expect "S4: ci.yml does not run a shard" 1 "S4" "${work}/nocall"

mutate twocall .github/workflows/ci.yml 's/^        run: make build-profiles-shard-2$/        run: make build-profiles-shard-1/'
expect "S4: ci.yml runs a shard twice" 1 "S4" "${work}/twocall"

mutate nocount scripts/build-profiles.sh '/^readonly SHARD_COUNT=/d'
expect "misuse: no shard count" 2 "SHARD_COUNT" "${work}/nocount"

expect "misuse: missing files" 2 "missing input file" "${work}"

# 実物の build-profiles.sh は、知らない引数を終了コード 2 で断る。
for args in "--shard" "--shard 0" "--shard 3" "--shard x" "--other 1" "extra"; do
  rc=0
  # shellcheck disable=SC2086
  "${BASH}" "${DIR}/build-profiles.sh" ${args} >"${work}/out" 2>&1 || rc=$?
  if [ "${rc}" -eq 2 ]; then
    passed=$((passed + 1))
    echo "ok: usage error: ${args}"
  else
    failed=$((failed + 1))
    echo "FAILED: usage error: ${args} (rc=${rc})" >&2
  fi
done

echo "passed: ${passed}, failed: ${failed}"
[ "${failed}" -eq 0 ]
