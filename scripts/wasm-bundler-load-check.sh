#!/usr/bin/env bash
# wasm-bindgen の `--target bundler` の出力を Rspack で束ね、束ねた出力を Node で流して 7 名の export を固定の入力で
# 1 回ずつ呼んだ戻りを 4 組 × 11 項目の行で出す検査の本体（TASK-249 のポインタ）。
# 呼び出し元: `make wasm-bundler-load-check`（直接実行も可）。回帰テストは `make test-wasm-bundler-load-check`
# ＝scripts/test-wasm-bundler-load-check.sh。
#
# 使い方:
#   scripts/wasm-bundler-load-check.sh                  wasm/ の glue を 4 組でビルドし、wasm-bindgen の CLI で bundler の出力を作って判定する
#   scripts/wasm-bundler-load-check.sh --from-dir <dir> 生成済みの出力を読む（1 回だけ）。置き方は `<dir>/<組>/bundler/` の下の
#               `wasm_glue.js`・`wasm_glue_bg.js`・`wasm_glue_bg.wasm`。cargo も CLI も呼ばない
#
# 前提の照らし（外れたら判定・cargo より前に終了コード 2。ネットワーク・npm は使わない）: python3 3.8 以上・node の版・
#   wasm/node/bundler の package.json の固定の版と node_modules の @rspack/core の版と package-lock.json の一致。
#   ビルドの経路はさらに cargo・rustc・wasm32-unknown-unknown の target・依存が手元にある（ビルドは --locked --offline）・
#   PATH の wasm-bindgen が wasm/crates/glue/Cargo.toml の版と厳密に一致。
# ビルド: 組ごとに `cargo build --manifest-path wasm/Cargo.toml -p wasm-glue --target wasm32-unknown-unknown --profile <release|wasm-size>
#   --locked --offline`、続けて `wasm-bindgen --target bundler --out-dir <一時>/out/<組>/bundler <wasm>`。成果物は cargo の
#   target_directory 配下の専用ディレクトリ（glue-bundler-load）に出す。RUSTFLAGS は子に渡さず、simd128 の組だけ
#   CARGO_ENCODED_RUSTFLAGS で命令の指定を渡す。ビルドか生成に失敗した組は not-run（reason: build-failed / bindgen-failed）。
# 束ねと実行: 組ごとに `node wasm/node/bundler/build.mjs <wasm_glue.js> <一時>/bundle/<組>` で束ね、
#   `node <一時>/bundle/<組>/bundle.cjs <結果のファイル>` で流す。束ねに失敗した組は not-run（reason: bundle-failed）。
#   流した node が非 0・結果が無い・結果が {"init":"failed"} の組は init が ng（項目は not-run reason=init-failed）。
# 標準出力: 先頭に `tool:` 行、組ごとの `init:` 行、項目ごとの `item:` 行、最後の `summary:` 行（終了コード 2 のときは何も出さない）
# 標準エラー: `error:`（2）・`FAILED:`（1）
# 終了コード: 0 4 組とも init が ok で 44 項目とも ok / 1 ng か not-run が 1 つ以上 /
#   2 誤用・前提の不足（node の版違いを含む）・読めない入力・不正な結果
#
# 役割の分担: wasm/node/bundler/ の .mjs は観測するだけで判定を持たない。判定は本スクリプトの python3
# （標準ライブラリだけ・-I）にあり、入力の値をシェルに展開しない。node の出力は捨てる（パスを含みうるため）。
# `ok` は呼んだ戻りが期待どおりの項目に付く（detect-isa-bits は組の命令に合う値、計算の 10 項目は戻りの 0）。
# 計算の 10 項目の出力の値は読まない・比べない。
# ホストの絶対パス・環境変数の値は出力に出さない。生成物は mktemp -d の一時ディレクトリと専用のディレクトリにだけ出す。
# bash 3.2 互換（mapfile・連想配列・空配列の "${arr[@]}" を使わない）。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

# 要求する Node の版（宣言点はここ 1 か所）。
NODE_EXPECTED="v24.13.0"
BUNDLER_DIR="${ROOT_DIR}/wasm/node/bundler"
USAGE="usage: $(basename "$0") [--from-dir <dir>]"
GLUE_MANIFEST="${ROOT_DIR}/wasm/crates/glue/Cargo.toml"

abspath() {
  case "$1" in
    /*) printf '%s\n' "$1" ;;
    *) printf '%s/%s\n' "${PWD}" "$1" ;;
  esac
}

die2() {
  echo "error: $1" >&2
  exit 2
}

need() {
  command -v "$1" >/dev/null 2>&1 || die2 "required command not found on PATH: $1"
}

# 検査と判定（固定の文字列）。引数: from-dir <from-dir> <work> <bundler-dir> <node-version> / build <repo-root> <work> <bundler-dir> <node-version> <glue-manifest>。
read -r -d '' PY_CODE <<'PY' || true
import json
import os
import re
import shutil
import stat
import subprocess
import sys

if sys.version_info < (3, 8):
    print("error: python3 3.8 or newer is required", file=sys.stderr)
    sys.exit(2)

# 組の綴り（宣言点はここ 1 か所）。出力先は bundler だけ。
COMBOS = ("release-scalar", "release-simd128", "wasm-size-scalar", "wasm-size-simd128")
TARGET_DIR = "bundler"
WASM_TARGET = "wasm32-unknown-unknown"
GLUE_PACKAGE = "wasm-glue"
STEM = "wasm_glue"
# 専用のディレクトリの名前（wasm-size.sh の glue-size・web の検査と別）。
WORK_SUBDIR = "glue-bundler-load"
# 組 → (profile, CARGO_ENCODED_RUSTFLAGS)。
BUILD_SETS = (
    ("release-scalar", "release", ""),
    ("release-simd128", "release", "-C\x1ftarget-feature=+simd128"),
    ("wasm-size-scalar", "wasm-size", ""),
    ("wasm-size-simd128", "wasm-size", "-C\x1ftarget-feature=+simd128"),
)
JS_FILE = "wasm_glue.js"
BG_JS_FILE = "wasm_glue_bg.js"
WASM_FILE = "wasm_glue_bg.wasm"
RSPACK = "@rspack/core"
VERSION_RE = re.compile(r"^\d+\.\d+\.\d+$")
REGISTRY = "https://registry.npmjs.org/"
BINDINGS = (
    "@rspack/binding-linux-x64-gnu",
    "@rspack/binding-linux-arm64-gnu",
    "@rspack/binding-darwin-arm64",
)
# 許可表（observe.mjs と同じ集合）。
EXPORTS = (
    "gemm_scalar",
    "gemm_simd",
    "topk_scalar",
    "topk_simd",
    "elementwise_scalar",
    "elementwise_simd",
    "detect_isa_bits",
)
# 11 項目 → export（宣言点はここ 1 か所）。
ITEMS = (
    ("gemm-scalar-1", "gemm_scalar"),
    ("gemm-scalar-2", "gemm_scalar"),
    ("gemm-simd-1", "gemm_simd"),
    ("gemm-simd-2", "gemm_simd"),
    ("topk-scalar", "topk_scalar"),
    ("topk-simd", "topk_simd"),
    ("elementwise-scalar-relu", "elementwise_scalar"),
    ("elementwise-scalar-add", "elementwise_scalar"),
    ("elementwise-simd-relu", "elementwise_simd"),
    ("elementwise-simd-add", "elementwise_simd"),
    ("detect-isa-bits", "detect_isa_bits"),
)
ISA_ITEM = "detect-isa-bits"
U32_MAX = 4294967295


def die(msg):
    print("error: " + msg, file=sys.stderr)
    sys.exit(2)


def lstat_or_none(p):
    try:
        return os.lstat(p)
    except FileNotFoundError:
        return None
    except OSError:
        die("cannot inspect an input")


def plain_dir(p):
    # None なら無い。シンボリックリンク・ディレクトリでない物は読めない入力。
    st = lstat_or_none(p)
    if st is None:
        return False
    if stat.S_ISLNK(st.st_mode) or not stat.S_ISDIR(st.st_mode):
        die("input is not a plain directory")
    return True


def expected_isa(combo):
    return 0 if combo.endswith("-scalar") else 1


def check_input(root, combo):
    # 返り値: (組の bundler ディレクトリ, 欠けの理由 | None)
    cdir = os.path.join(root, combo)
    if not plain_dir(cdir):
        return None, "missing-directory"
    wdir = os.path.join(cdir, TARGET_DIR)
    if not plain_dir(wdir):
        return None, "missing-directory"
    reason = None
    for name in (JS_FILE, BG_JS_FILE, WASM_FILE):
        st = lstat_or_none(os.path.join(wdir, name))
        if st is None:
            reason = reason or "missing-file"
            continue
        if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
            die("input is not a regular file")
        if st.st_size == 0:
            reason = reason or "empty-file"
    return wdir, reason


def load_result(path):
    # 結果のファイルが無ければ None。在って不正なら終了コード 2。
    if lstat_or_none(path) is None:
        return None
    try:
        with open(path, "r", encoding="utf-8") as f:
            data = json.loads(f.read())
    except (OSError, ValueError):
        die("node result is missing or not valid JSON")
    if not isinstance(data, dict):
        die("node result is not an object")
    init = data.get("init")
    if init == "failed":
        if set(data) != {"init"}:
            die("node result has unexpected fields")
        return data
    if init != "ok":
        die("node result has an unknown init")
    exports = data.get("exports")
    if not isinstance(exports, list) or not all(isinstance(e, str) for e in exports):
        die("node result exports is not a list of strings")
    if len(set(exports)) != len(exports) or any(e not in EXPORTS for e in exports):
        die("node result exports has a duplicate or an unknown name")
    has_isa = "detect_isa_bits" in exports
    calc_names = [n for n, e in ITEMS if e != "detect_isa_bits" and e in exports]
    expected_keys = {"init", "exports"}
    if has_isa:
        expected_keys.add("detect_isa_bits")
    if calc_names:
        expected_keys.add("calls")
    if set(data) != expected_keys:
        die("node result has unexpected fields")
    if has_isa:
        v = data["detect_isa_bits"]
        if v != "call-failed":
            if isinstance(v, bool) or not isinstance(v, int) or not 0 <= v <= U32_MAX:
                die("node result detect_isa_bits is invalid")
    if calc_names:
        calls = data["calls"]
        if not isinstance(calls, dict) or set(calls) != set(calc_names):
            die("node result calls has unexpected keys")
        for v in calls.values():
            if v != "call-failed":
                if isinstance(v, bool) or not isinstance(v, int) or not 0 <= v <= U32_MAX:
                    die("node result calls has an invalid value")
    return data


def run_node(args):
    # 子プロセスは引数の並び（shell=False）で呼び、出力は捨てる（ホストのパスを含みうるため）。
    try:
        return subprocess.run(
            ["node"] + args,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        ).returncode
    except OSError:
        die("cannot run node")


def read_json(path, what):
    try:
        with open(path, "r", encoding="utf-8") as f:
            data = json.loads(f.read())
    except (OSError, ValueError):
        die(what + " is missing or not valid JSON")
    if not isinstance(data, dict):
        die(what + " is not an object")
    return data


def check_tool(bundler_dir, node_version):
    # 道具の版の照らし。ネットワーク・npm は使わない。返り値は固定の版。
    pkg = read_json(os.path.join(bundler_dir, "package.json"), "package.json")
    deps = pkg.get("dependencies")
    if not isinstance(deps, dict) or set(deps) != {RSPACK}:
        die("package.json dependencies is not exactly one entry")
    want = deps[RSPACK]
    if not isinstance(want, str) or not VERSION_RE.match(want):
        die("package.json version is not an exact version")
    inst = os.path.join(bundler_dir, "node_modules", "@rspack", "core", "package.json")
    if lstat_or_none(inst) is None:
        die("@rspack/core is not installed (run `npm ci --ignore-scripts` in wasm/node/bundler)")
    if read_json(inst, "installed package.json").get("version") != want:
        die("installed @rspack/core version does not match package.json")
    lock = read_json(os.path.join(bundler_dir, "package-lock.json"), "package-lock.json")
    pk = lock.get("packages")
    if lock.get("lockfileVersion") != 3 or not isinstance(pk, dict):
        die("package-lock.json is not lockfileVersion 3")
    root = pk.get("")
    if not isinstance(root, dict) or root.get("dependencies") != {RSPACK: want}:
        die("package-lock.json root dependencies does not match package.json")
    for name in (RSPACK,) + BINDINGS:
        ent = pk.get("node_modules/" + name)
        if not isinstance(ent, dict) or ent.get("version") != want:
            die("package-lock.json is missing a package or has a different version")
    for key, ent in pk.items():
        if key == "":
            continue
        if not isinstance(ent, dict):
            die("package-lock.json has a malformed package")
        res, integ = ent.get("resolved"), ent.get("integrity")
        if not isinstance(res, str) or not res.startswith(REGISTRY):
            die("package-lock.json has a package without a registry resolved")
        if not isinstance(integ, str) or not integ.startswith("sha512-"):
            die("package-lock.json has a package without a sha512 integrity")
    for fname in ("build.mjs", "entry.mjs", "observe.mjs"):
        st = lstat_or_none(os.path.join(bundler_dir, fname))
        if st is None or not stat.S_ISREG(st.st_mode):
            die(fname + " is missing")
    if not re.match(r"^v\d+\.\d+\.\d+$", node_version):
        die("unexpected node version")
    return want


def judge(root, work, bundler_dir, overrides, tool_line):
    # overrides: {組: 理由}。入力の検査より先に not-run にし、node を流さない。
    st = lstat_or_none(root)
    if st is None or stat.S_ISLNK(st.st_mode) or not stat.S_ISDIR(st.st_mode):
        die("--from-dir must be an existing plain directory")
    # 入力を全部検査してから node を流す。
    inputs = [
        (combo, None, overrides[combo]) if combo in overrides else (combo,) + check_input(root, combo)
        for combo in COMBOS
    ]
    judged = []
    for combo, wdir, reason in inputs:
        if reason is not None:
            judged.append((combo, "not-run", reason, None))
            continue
        bdir = os.path.join(work, "bundle", combo)
        rc = run_node([os.path.join(bundler_dir, "build.mjs"), os.path.join(wdir, JS_FILE), bdir])
        bundle = os.path.join(bdir, "bundle.cjs")
        bst = lstat_or_none(bundle)
        if rc != 0 or bst is None or not stat.S_ISREG(bst.st_mode):
            judged.append((combo, "not-run", "bundle-failed", None))
            continue
        out = os.path.join(work, combo + ".json")
        rc = run_node([bundle, out])
        res = load_result(out) if rc == 0 else None
        judged.append((combo, "run", None, res if res is not None else {"init": "failed"}))

    lines = [tool_line]
    counts = {"ok": 0, "ng": 0, "not-run": 0}

    def item(combo, name, exp, label, reason=None, value=None):
        counts[label] += 1
        s = "item: combo=%s item=%s export=%s label=%s" % (combo, name, exp, label)
        if reason:
            s += " reason=" + reason
        if value is not None:
            s += " value=%s" % value
        lines.append(s)

    for combo, kind, reason, res in judged:
        if kind == "not-run":
            lines.append("init: combo=%s target=bundler result=not-run reason=%s" % (combo, reason))
            for name, exp in ITEMS:
                item(combo, name, exp, "not-run", reason)
            continue
        if res["init"] == "failed":
            lines.append("init: combo=%s target=bundler result=ng" % combo)
            for name, exp in ITEMS:
                item(combo, name, exp, "not-run", "init-failed")
            continue
        lines.append("init: combo=%s target=bundler result=ok" % combo)
        for name, exp in ITEMS:
            if exp not in res["exports"]:
                item(combo, name, exp, "not-run", "missing-export")
            elif name == ISA_ITEM:
                v = res["detect_isa_bits"]
                if v == "call-failed":
                    item(combo, name, exp, "ng", "call-failed")
                elif v == expected_isa(combo):
                    item(combo, name, exp, "ok", None, v)
                else:
                    item(combo, name, exp, "ng", None, v)
            else:
                v = res["calls"][name]
                if v == "call-failed":
                    item(combo, name, exp, "ng", "call-failed")
                elif v == 0:
                    item(combo, name, exp, "ok", None, v)
                else:
                    item(combo, name, exp, "ng", None, v)

    # tool 行が先頭で、init 行は組ごとに、項目行がその後ろに続く並びで出ている。
    for ln in lines:
        print(ln)
    total = len(COMBOS) * len(ITEMS)
    print("summary: combos=%d items=%d ok=%d ng=%d not-run=%d" % (len(COMBOS), total, counts["ok"], counts["ng"], counts["not-run"]))
    ok_init = all(k == "run" and r["init"] == "ok" for _, k, _, r in judged)
    if counts["ok"] == total and ok_init:
        return 0
    print("FAILED: ng=%d not-run=%d" % (counts["ng"], counts["not-run"]), file=sys.stderr)
    return 1


def run(cmd, cwd, env=None):
    # 子プロセスは引数の並び（shell=False）で呼び、出力は捨てる（ホストのパスを出さないため）。
    try:
        return subprocess.run(
            cmd, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
    except OSError:
        die("cannot run a command")


def text(r):
    return r.stdout.decode("utf-8", "replace").strip()


def glue_bindgen_version(manifest):
    try:
        with open(manifest, "r", encoding="utf-8") as f:
            lines = f.read().splitlines()
    except (OSError, UnicodeDecodeError):
        die("cannot read the glue manifest")
    found = []
    for ln in lines:
        m = re.match(r'^wasm-bindgen = "=(\d+\.\d+\.\d+)"$', ln.strip())
        if m:
            found.append(m.group(1))
    if len(found) != 1:
        die("wasm-bindgen version is not exactly once in the glue manifest")
    return found[0]


def check_prerequisites(root, manifest):
    # cargo build の前に済ませる。戻り値は cargo の target_directory。
    for tool in ("cargo", "rustc", "wasm-bindgen"):
        if shutil.which(tool) is None:
            die("required command not found on PATH: " + tool)
    want = glue_bindgen_version(manifest)
    first = (text(run(["wasm-bindgen", "--version"], root)).splitlines() or [""])[0]
    if first != "wasm-bindgen " + want:
        die("wasm-bindgen version does not match the glue manifest")
    r = run(["rustc", "--print", "sysroot"], root)
    if r.returncode != 0 or not os.path.isdir(os.path.join(text(r), "lib", "rustlib", WASM_TARGET)):
        die("target %s is not installed" % WASM_TARGET)
    meta = ["cargo", "metadata", "--format-version", "1", "--locked", "--offline"]
    meta += ["--filter-platform", WASM_TARGET, "--manifest-path", "wasm/Cargo.toml"]
    r = run(meta, root)
    if r.returncode != 0:
        die("cargo metadata failed (run `make wasm-verify` first to fetch dependencies)")
    try:
        tdir = json.loads(text(r))["target_directory"]
    except (ValueError, KeyError, TypeError):
        die("cannot read target_directory from cargo metadata")
    if not isinstance(tdir, str) or not os.path.isabs(tdir):
        die("malformed target_directory")
    return tdir


def build_and_generate(root, tdir, work):
    # 戻り値は (bundler の出力のルート, {組: 理由})。消すのは target_directory 直下の専用ディレクトリだけ。
    wdir = os.path.join(tdir, WORK_SUBDIR)
    if os.path.dirname(os.path.abspath(wdir)) != os.path.abspath(tdir) or os.path.basename(wdir) != WORK_SUBDIR:
        die("refusing to clean an unexpected directory")
    if os.path.islink(wdir):
        die("work directory is a symlink")
    if os.path.isdir(wdir):
        shutil.rmtree(wdir)
    out_root = os.path.join(work, "out")
    os.makedirs(out_root)
    failures = {}
    for combo, profile, flags in BUILD_SETS:
        env = dict(os.environ)
        env.pop("RUSTFLAGS", None)
        env["CARGO_ENCODED_RUSTFLAGS"] = flags
        isa = "simd128" if combo.endswith("-simd128") else "scalar"
        target_dir = os.path.join(wdir, "target", isa)
        build = ["cargo", "build", "--manifest-path", "wasm/Cargo.toml", "-p", GLUE_PACKAGE]
        build += ["--target", WASM_TARGET, "--profile", profile, "--locked", "--offline"]
        build += ["--target-dir", target_dir]
        r = run(build, root, env)
        wasm = os.path.join(target_dir, WASM_TARGET, profile, STEM + ".wasm")
        if r.returncode != 0 or not os.path.isfile(wasm):
            failures[combo] = "build-failed"
            continue
        dest = os.path.join(out_root, combo, TARGET_DIR)
        os.makedirs(dest)
        r = run(["wasm-bindgen", "--target", "bundler", "--out-dir", dest, wasm], root)
        if r.returncode != 0:
            failures[combo] = "bindgen-failed"
    return out_root, failures


def main():
    mode = sys.argv[1]
    try:
        bundler_dir, node_version = sys.argv[4], sys.argv[5]
        version = check_tool(bundler_dir, node_version)
        tool_line = "tool: bundler=%s version=%s node=%s" % (RSPACK, version, node_version)
        if mode == "from-dir":
            return judge(sys.argv[2], sys.argv[3], bundler_dir, {}, tool_line)
        root, work, manifest = sys.argv[2], sys.argv[3], sys.argv[6]
        tdir = check_prerequisites(root, manifest)
        out_root, failures = build_and_generate(root, tdir, work)
        return judge(out_root, work, bundler_dir, failures, tool_line)
    except OSError:
        # ホストのパスを含む例外の文言は出さず、固定の文言にする。
        die("filesystem or process operation failed")


sys.exit(main())
PY

main() {
  local from_dir="" have_from=0
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --from-dir)
        [ "${have_from}" = 0 ] || { echo "${USAGE}" >&2; exit 2; }
        [ "$#" -ge 2 ] && [ -n "$2" ] || { echo "${USAGE}" >&2; exit 2; }
        from_dir="$(abspath "$2")"
        have_from=1
        shift 2
        ;;
      *)
        echo "${USAGE}" >&2
        exit 2
        ;;
    esac
  done

  need python3
  need node
  need mktemp
  local node_actual
  node_actual="$(node --version)" || die2 "node --version failed"
  [ "${node_actual}" = "${NODE_EXPECTED}" ] || die2 "node version mismatch: expected ${NODE_EXPECTED}, got ${node_actual}"

  # EXIT の trap から参照するので関数のローカルにしない。
  work=""
  work="$(mktemp -d "${TMPDIR:-/tmp}/wasm-bundler-load-check.XXXXXX")"
  trap 'rm -rf "${work:?}"' EXIT

  local rc=0
  if [ "${have_from}" = 1 ]; then
    python3 -I -c "${PY_CODE}" from-dir "${from_dir}" "${work}" "${BUNDLER_DIR}" "${node_actual}" || rc=$?
  else
    python3 -I -c "${PY_CODE}" build "${ROOT_DIR}" "${work}" "${BUNDLER_DIR}" "${node_actual}" "${GLUE_MANIFEST}" || rc=$?
  fi
  exit "${rc}"
}

main "$@"
