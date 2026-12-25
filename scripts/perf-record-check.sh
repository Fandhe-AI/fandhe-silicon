#!/usr/bin/env bash
# run ごとの記録（`measure/` の測定の道具が書く JSON 1 ファイル）の形を検査し、
# 回の記録と突き合わせて「判定に使えるか」を確かめる（spec TASK-27・TASK-28 のポインタ）。
# 呼び出し元: 手元の確認（実機の回の記録を持ち帰ったあと）と、回帰テスト
# `scripts/test-perf-record-check.sh`・`measure/crates/perf/tests/repeat.rs`。
#
# 使い方:
#   scripts/perf-record-check.sh <run の記録のパス>
#   scripts/perf-record-check.sh --session <回の記録のパス> [--clock <CPU の時計の分解能の 1 行のパス> ...] [<run の記録のパス> ...]
# 終了コード: 0 合格 / 1 違反または判定に使えない / 2 誤用・前提の不足（パスが無い場合を含む）
# 判定に使えない記録を成功扱いにしない（fail-closed）。
#
# make ターゲットを持たない理由: 引数（検査する記録）が要る。既定の入力を持たせると
# 「実物を検査した」と誤解させるため、直接実行だけにする。
#
# 形の検査: 欄の集合（過不足）・型・値の形・配列の長さの一致・条件付きの欄の有無・時刻順・
# 組み合わせと環境の背後実装の整合。欄の定義はこのファイルの定数表が唯一の正で、
# 書く側は measure/crates/perf の record・evidence・json。食い違いは repeat.rs が検出する。
# 本体の種類は `perf-samples` と `detection-summary`（検出の結果。1 つの経路につき 1 件。TASK-1088 のポインタ）の 2 つで、
# 外枠は同じ。`detection-summary` の本体の欄は `route`（組み合わせの背後実装と同じ語。相互運用は受けない）と
# `limitations`（`DETECTION_LIMITATIONS` の語を 1 回ずつ全部。欠け・重複・表に無い語は違反）。書き出す道具はまだ無い。
# 判定に使えるかの検査（--session）: 回の記録の形（session-record-check.sh）を先に通し、
# 回の側の除外条件と run ごとの除外条件（回への参照・回の run_ids への所属・時間帯・電源・熱・
# 検証レイヤー・取得不能）を見る（spec TASK-2947 のポインタ）。
#   実在: run_ids の各 ID について、回の記録と同じディレクトリの `runs/<ID>.json` がリンクでない通常のファイルとして
#         あるかだけを見る（中身は読まない。ディレクトリの走査もしない）。無ければ回の側を除外する。
#   所属: 渡した run の run_id が回の run_ids に載っていること。run_ids が空の回に run を渡すと失敗になる。
#         渡した run の集合と run_ids の集合の一致は見ない（一部の run だけを渡しても検査できる）。
# CPU の時計の分解能の 1 行（`--clock`。bin `clock-resolution` の出力。TASK-2950・Issue #8489 のポインタ）:
#   `--clock` を 1 つ以上渡したときだけ見る（渡さなければ出力は従来と同じで、`logs/` も読まない）。
#   `--session` なしの `--clock` は誤用（終了コード 2）。各ファイルは回の記録のディレクトリ直下の
#   `clock/`（リンクでない実体のディレクトリ）の通常のファイルでなければならない（実パスで比べる。違えば終了コード 2・
#   出力の前に止める）。中身は 1 行（末尾の改行は 1 つまで。CR を含まない）で、複数行は invalid-shape。大きさの上限は
#   run の記録（8 MiB）でなく、書き出しの形から出した時計の 1 行の上限（定数 `CLOCK_MAX_BYTES`。約 30 MB）。
#   JSON として展開する前に、同じく書き出しの形から出した構造の上限（オブジェクト・入れ子・配列・カンマ・文字列の数と
#   数値の桁数。定数 `CLOCK_MAX_*`）を字句で数え、超えれば invalid-shape。書き出しは逃がしを出さないので、バックスラッシュ・
#   閉じていない文字列も invalid-shape（数え上げは入力の長さに線形）。`--clock` と run を混ぜたときは、読めない・JSON として
#   解けない run もその run の invalid-shape にして、時計の行の判定を続ける。回のディレクトリ（それ自体のリンクはたどる）・`clock/`・`logs/` は記述子で開いて持ち、
#   回の記録（直下のリンクでない通常のファイルに限り、1 回だけ読んだバイト列をパイプで形の検査〔`--input-fd`〕に
#   渡し、判定にも同じバイト列を使う）・`runs/`（`runs/` も `<ID>.json` もリンクをたどらない）・
#   時計の行・probe はその記述子から参照する。`--clock` が無いときも、回のディレクトリを同じく 1 回だけ開いて持ち、
#   回の記録（直下のリンクでない通常のファイルに限る）と `runs/` をその記述子から参照し、回の記録は 1 回だけ読んだ
#   バイト列で形の検査と判定をする（パスを開き直さない）。
#   回の記録・時計の行・probe は、開く前に lstat で型を見て（リンク・装置・FIFO などは開かない）、リンクをたどらず・待たずに
#   開き、型の判定は開いた記述子の fstat を正にして、その記述子の中身だけを読む（名前を開き直さない）。時計の行は置き場の
#   検査のときに開いて読むまで記述子を持つので、`--clock` は 1 回に 64 まで（超えれば終了コード 2。記述子が尽きたときも
#   入力の違反と区別して 2。判定の行は貯めて最後にまとめて書き、記述子が尽きて止まるときは途中までの行も標準出力に出さない）。渡したパスの親は OS の解決の順で開いて照らす。開けない・読めないときはその行を
#   invalid-shape にして次の行へ進む。run の記録は、渡したパスを OS の規則で解決して実体の身元を控え、リンクを解いた
#   実体の親ディレクトリを開いて持ち、その直下の名前を lstat で型を見て、リンクをたどらず・待たずに開いた記述子で型と
#   身元を確かめてから読む。
#   記録を読むディレクトリ（回のディレクトリ・`runs/`・`clock/`・`logs/`・run の記録とパスで渡した回の記録の実体の親）は、
#   持った記述子で、持ち主が自分か root で group・other の書き込みのビットが無く（sticky でも同じ）、macOS では拡張の ACL が
#   無いことを確かめ、満たさなければ終了コード 2（混ぜて渡した run でも 2。型を確かめてから開くまでの間に名前を装置などへ
#   差し替えさせず、`runs/`・`logs/` に名前を足させない）。採否に使うファイル（回の記録・run の記録・時計の行・probe）も、
#   開いた記述子で同じ条件を確かめ、満たさなければ 2（ディレクトリに書けない他人にファイルの中身を書き換えさせない）。
#   `runs/` は `--clock` の有無によらず、回の記録のパスの親を OS の解決の順で開いた記述子から開く（字句で畳まない）。
#   読み取りの権限が無く検索の権限だけがあるディレクトリは検索だけの記述子で開き、検索できなければ欠けにせず 2。
#   回の記録は開いて記述子を持ったまま時計の行の置き場を確かめ、その後に読む（置き場の誤用の 2 を先に出す）。probe の欄の
#   集合は `metal-session.sh probe` の出力（8 つ）と完全に一致させる。
#   probe は 16 KiB まで（定数 `PROBE_MAX_BYTES`。超えれば probe-invalid）で、回との突き合わせを通った行でだけ読む。
#   どの記録も、JSON を解く段で整数は数に変える前に 20 桁までに限る（超えれば形の違反。桁数の制限で、値の範囲は
#   欄ごとの検査で別に見る）。
#   守るのは、置き場の確かめと読みの間に名前を別のものへ差し替えられても、置き場の直下で開いた通常のファイルの中身しか
#   読まないことまで。回のディレクトリに書ける者がファイルの中身を書き換えることは防がない（回のディレクトリは測る人の
#   ものを前提にする）。
#   回の前後の環境は `logs/probe-before.json`・`logs/probe-after.json`（`metal-session.sh probe` の出力）から読む
#   （`logs/` も同じくリンクでない実体のディレクトリに限り、その直下のリンクでない通常のファイルでない probe は
#   probe-missing。`reference`〔3 つの整数または null〕・`unavailable`・`not_probed`〔`resident_process_stopped`・`gui_login_state` の
#   2 つ。順は問わない〕の欄と型も見る）。
#   `resolution_ns`・差・回数は u64 の範囲で、差と回数の積の累計（最後と最初の読みの差）も u64 の最大まで、
#   `session_ref` は `_none` か ID の形。
#   形の検査（invalid-shape。JSON として読めない場合も同じ）→ 回の側の除外（session-excluded）→
#   duplicate-run-id（ほかの `--clock` の行または渡した run と同じ run_id）→ no-session → session-mismatch →
#   in-run-ids（時計の行は回の run_ids に載らない）→ outside-session-window → probe-missing → probe-invalid →
#   unavailable-field（probe の `unavailable` が空でない・必須の値が null・時計の行の repo_commit が null）→
#   outside-probe-window（前の probe の utc <= 開始 かつ 終了 <= 後の probe の utc）→ power-not-ac →
#   low-power-mode → thermal-warning。欠けて比べられない値は先に除外し、通さない（fail-closed）。
#   結果は run の行の後に `clock N: eligible` / `clock N: excluded: <理由>`（N は `--clock` の並び順）。
# 入れない検査: 統計値の再計算、run 間の突き合わせ、ホスト情報の置き換えの有無、
# 渡した run と run_ids の集合の一致、`runs/<ID>.json` の中身の検査、機材と組み合わせの対応。
#
# 入力の値と表に無い欄の名前は出力に出さない。ファイルを作らず、ネットワークを使わない。
# 実行環境: 実機（macOS）でも流すので bash 3.2 互換・Python 3.8 以上の標準ライブラリだけ。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

require_cmd python3 || exit 2
# シェルは入力の値に触れない。値の扱いはすべて Python の中で行う（先頭の引数はこのディレクトリ）。
exec python3 -I - "${DIR}" "$@" <<'PY'
import argparse
import datetime
import errno
import json
import os
import re
import stat
import subprocess
import sys

# 標本の配列が入るため回の記録より大きく取る。標本数の上限を道具が持たないので、
# 読み込む量の上限をここで決める（資源の枯渇を防ぐ）。
MAX_BYTES = 8 * 1024 * 1024
# 回の記録の大きさの上限。`session-record-check.sh` の `MAX_BYTES` と同じ値に保つ（回帰テストが突き合わせる）。読む段で
# この上限を当て、超えると分かっている記録を全部は読まず、形の検査も起動しない。
SESSION_MAX_BYTES = 1024 * 1024
U64_MAX = (1 << 64) - 1
# 中央値の上限。書き出し側（measure の stats の MAX_EXACT_NS）と同じ 1 << 52。
MAX_EXACT_NS = 1 << 52

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)

UNAV = "_unavailable"
NO_OUTPUT = "_no-output"
NO_SESSION = "_none"

SCHEMA_VERSIONS = ("1",)
# 綴りは measure/crates/perf/src/record.rs・evidence.rs に揃える（core の test_frame と突き合わせ済み）。
MACHINES = ("mac-mini", "node-a", "node-b", "amd", "intel")
COMBO_BACKEND = {
    "metal-mac-mini": "metal",
    "vulkan-node-b": "vulkan",
    "vulkan-node-a": "vulkan",
    "vulkan-amd": "vulkan",
    "vulkan-intel": "vulkan",
    "cuda-node-b": "cuda",
    "cuda-node-a": "cuda",
}
LABELS = ("ok", "ng", "pending", "not-run", "indeterminate")
REASONS = {
    "pending": ("threshold-unapproved",),
    "not-run": (
        "not-configured",
        "invalid-combination-setting",
        "invalid-permission-setting",
        "combination-not-declared",
        "permission-missing",
    ),
    "indeterminate": (
        "device-mismatch",
        "machine-unreachable",
        "evidence-missing",
        "environment-differs",
    ),
}
BODY_KINDS = ("perf-samples", "detection-summary")
# 検出の結果の記録に必ず書く限界の語（順は問わない）。
# same-model-family: 対象・試験・検出の道具を書いた担当が同じ系統のモデルで、共通する見落としは分けられない。
# new-means-suites: 新しい手段（D8・D9）の試験群にも同じ限界が残る。
DETECTION_LIMITATIONS = ("new-means-suites", "same-model-family")
BACKENDS = ("metal", "vulkan", "cuda")
OS_NAMES = ("macos", "linux", "windows")
PROFILES = ("dev", "release", "test", "bench")
VALIDATION = ("enabled", "disabled")
POWER = ("ac", "battery", "ups")
PHASES = ("cold", "warmup", "measured")
STAT_KEYS = ("median", "q1", "q3", "p95", "min", "max")

ID_RE = re.compile(r"[a-z0-9]+(-[a-z0-9]+)*")
REF_RE = re.compile(r"[A-Z]+(-[A-Z0-9]+)+")
TIME_RE = re.compile(r"([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})Z")
SHA_RE = re.compile(r"[0-9a-f]{64}")
COMMIT_RE = re.compile(r"[0-9a-f]{40}")
SEMVER_RE = re.compile(r"(0|[1-9][0-9]{0,8})(\.(0|[1-9][0-9]{0,8})){2}")
VERSION_RE = re.compile(r"[A-Za-z0-9][A-Za-z0-9.+-]{0,63}")
NAME_RE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}")
DEVICE_RE = re.compile(
    r"[A-Za-z0-9.()+,-]([A-Za-z0-9 ._()+,-]{0,126}[A-Za-z0-9._()+,-])?"
)
MEDIAN_RE = re.compile(r"[0-9]+\.5")
MILLI_RE = re.compile(r"[0-9]{1,6}\.[0-9]{3}")
OPT_BAD = set("\"'`\\/~")
REPO_BAD = set("\"'`\\@?#")


class Dec(str):
    """JSON の小数。文字列のまま持ち、float に丸めない。"""


class Dup(Exception):
    pass


class Const(Exception):
    pass


class LongNumber(Exception):
    pass


# JSON の整数の桁数の上限（u64 の最大が 20 桁なので、どの欄の値の範囲もこの桁数に収まる。値の範囲は欄ごとに別に見る）。
MAX_INT_DIGITS = 20


def bounded_int(t):
    """JSON の整数を数に変える前に桁数を見る。Python 3.8 には整数の桁数の制限が無く、極端に長い整数の変換に入力の長さの
    二乗の時間がかかるので、変換の前に拒む。"""
    if len(t) - t.startswith("-") > MAX_INT_DIGITS:
        raise LongNumber()
    return int(t)


class Fatal(Exception):
    def __init__(self, code, msg):
        Exception.__init__(self)
        self.code = code
        self.msg = msg


class OutOfFds(Fatal):
    """記述子が尽きた（前提の不足。入力の欠けや形の違反と区別して、どの経路でも終了コード 2 で止める）。"""

    def __init__(self):
        Fatal.__init__(self, 2, "error: too many open files")


class UnsafeDir(Fatal):
    """記録を置くディレクトリを自分と root 以外が書き換えられる（前提の不足。入力の違反と区別して終了コード 2 で止める）。"""

    def __init__(self):
        Fatal.__init__(self, 2, "error: a directory holding a record can be changed by others")


class NoAccess(Fatal):
    """記録を置くディレクトリを検索できない（権限の不足。欠けと区別して終了コード 2 で止める）。"""

    def __init__(self):
        Fatal.__init__(self, 2, "error: a directory holding a record cannot be searched")


class CheckFailed(Fatal):
    """記録の置き場やファイルの有無を、欠け・権限の不足以外の理由（I/O の障害など）で確かめられない（欠けと区別して
    終了コード 2 で止める）。"""

    def __init__(self):
        Fatal.__init__(self, 2, "error: a record or its directory could not be checked")


# 名前が無いことを表す errno（これだけを欠けにする。権限の不足は [`NoAccess`]、ほかは [`CheckFailed`]）。
ABSENT_ERRNOS = (errno.ENOENT, errno.ENOTDIR, errno.ELOOP)


def lookup_failed(e):
    """名前を引く段の OSError `e` を振り分ける。欠けなら戻り、記述子の枯渇・権限の不足・それ以外はそれぞれの Fatal。"""
    if e.errno in (errno.EMFILE, errno.ENFILE):
        raise OutOfFds()
    if e.errno in (errno.EACCES, errno.EPERM):
        raise NoAccess()
    if e.errno not in ABSENT_ERRNOS:
        raise CheckFailed()


class UnsafeFile(UnsafeDir):
    """採否に使う記録のファイル自体を自分と root 以外が書き換えられる（[`UnsafeDir`] と同じく終了コード 2 で止める）。"""

    def __init__(self):
        Fatal.__init__(self, 2, "error: a record can be changed by others")


# macOS の拡張 ACL の種類（`sys/acl.h` の `ACL_TYPE_EXTENDED`）。
ACL_TYPE_EXTENDED = 0x00000100


def fd_has_acl(fd):
    """macOS で、記述子 `fd` のディレクトリかファイルに拡張の ACL が付いているか（`acl_get_fd_np`。付いていなければ
    ENOENT）。確かめられなければ None（呼び出し側は付いているものと同じに扱う）。macOS 以外は常に偽（mode のビットだけで
    判定する）。"""
    if sys.platform != "darwin":
        return False
    import ctypes

    try:
        libc = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)
        get = libc.acl_get_fd_np
        get.restype = ctypes.c_void_p
        get.argtypes = [ctypes.c_int, ctypes.c_int]
        libc.acl_free.argtypes = [ctypes.c_void_p]
    except (OSError, AttributeError):
        return None
    ctypes.set_errno(0)
    acl = get(fd, ACL_TYPE_EXTENDED)
    if acl:
        libc.acl_free(acl)
        return True
    if ctypes.get_errno() == errno.ENOENT:
        return False
    return None


# `name_has_acl` の子の終了コード（子から親へ結果を返す印。ACL の有無・確かめられない・記述子の枯渇・作業のディレクトリの
# 移動の失敗）。
ACL_CHILD_HAS = 10
ACL_CHILD_NONE = 11
ACL_CHILD_UNKNOWN = 12
ACL_CHILD_OUT_OF_FDS = 13
ACL_CHILD_NO_CHDIR = 14


def acl_child(libc, get, dir_fd, name):
    """`name_has_acl` が fork した子の本体。子の作業のディレクトリだけを `dir_fd` にして名前の ACL を引き、結果を終了
    コードで返す（戻らない。親の作業のディレクトリには何も及ばない）。"""
    code = ACL_CHILD_UNKNOWN
    try:
        import ctypes

        try:
            os.fchdir(dir_fd)
        except OSError:
            code = ACL_CHILD_NO_CHDIR
        else:
            ctypes.set_errno(0)
            acl = get(os.fsencode(name), ACL_TYPE_EXTENDED)
            err = ctypes.get_errno()
            if acl:
                libc.acl_free(acl)
                code = ACL_CHILD_HAS
            elif err == errno.ENOENT:
                code = ACL_CHILD_NONE
            elif err in (errno.EMFILE, errno.ENFILE):
                code = ACL_CHILD_OUT_OF_FDS
    finally:
        os._exit(code)


def name_has_acl(dir_fd, name):
    """macOS で、記述子 `dir_fd` の直下の `name` に拡張の ACL が付いているかを、中身を読む権限に依らずに見る
    （`acl_get_link_np`。読み取りを拒む ACL で開けないファイルも見落とさない）。名前で引く API なので、fork した子の
    作業のディレクトリだけを `dir_fd` にして引き、結果を終了コードで受ける（親の作業のディレクトリに依らず、保存も復元も
    要らない。パスを引き直さないので差し替えの窓も増えない）。確かめられなければ None。macOS 以外は常に偽。fork の失敗・
    子の異常終了・作業のディレクトリの移動の失敗は [`CheckFailed`]、記述子の枯渇は [`OutOfFds`]。"""
    if sys.platform != "darwin":
        return False
    import ctypes

    try:
        libc = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)
        get = libc.acl_get_link_np
        get.restype = ctypes.c_void_p
        get.argtypes = [ctypes.c_char_p, ctypes.c_int]
        libc.acl_free.argtypes = [ctypes.c_void_p]
    except (OSError, AttributeError):
        return None
    try:
        sys.stdout.flush()
        sys.stderr.flush()
        pid = os.fork()
    except OSError as e:
        if e.errno in (errno.EMFILE, errno.ENFILE):
            raise OutOfFds()
        raise CheckFailed()
    if pid == 0:
        acl_child(libc, get, dir_fd, name)
    try:
        _, status = os.waitpid(pid, 0)
    except OSError:
        raise CheckFailed()
    if not os.WIFEXITED(status):
        raise CheckFailed()
    code = os.WEXITSTATUS(status)
    if code == ACL_CHILD_HAS:
        return True
    if code == ACL_CHILD_NONE:
        return False
    if code == ACL_CHILD_UNKNOWN:
        return None
    if code == ACL_CHILD_OUT_OF_FDS:
        raise OutOfFds()
    raise CheckFailed()


def open_denied(dir_fd, name):
    """所有者と書き込みのビットを確かめた後に、`dir_fd` の直下の `name` を読み取りで開けなかった（`EACCES`・`EPERM`）。
    macOS で ACL が付いている・確かめられないなら、記録の違反にせず [`UnsafeFile`]（終了コード 2）。"""
    if name_has_acl(dir_fd, name) is not False:
        raise UnsafeFile()


def require_private_entry(dir_fd, name, st):
    """`dir_fd` の直下の通常のファイル `name`（lstat の結果 `st`）を、他人が書き換えられないことを確かめる（満たさなければ
    [`UnsafeFile`]）。持ち主と書き込みのビットはメタデータで、macOS の ACL は開いた記述子で見る（作業のディレクトリに
    依らない）。読み取りを拒まれて開けないときだけ、名前から ACL を見る（[`open_denied`]）。記述子が尽きたときは
    [`OutOfFds`]。"""
    if not mode_only_mine(st):
        raise UnsafeFile()
    if sys.platform != "darwin":
        return
    try:
        fd = os.open(name, FILE_FLAGS, dir_fd=dir_fd)
    except OSError as e:
        if e.errno in (errno.EMFILE, errno.ENFILE):
            raise OutOfFds()
        if e.errno in (errno.EACCES, errno.EPERM):
            open_denied(dir_fd, name)
            return
        raise CheckFailed()
    try:
        try:
            fst = os.fstat(fd)
        except OSError:
            raise CheckFailed()
        if (fst.st_dev, fst.st_ino) != (st.st_dev, st.st_ino) or fd_has_acl(fd) is not False:
            raise UnsafeFile()
    finally:
        os.close(fd)


def mode_only_mine(st):
    """stat の結果 `st` の持ち主が自分か root で、group・other の書き込みのビットが無いか（ACL は見ない）。開く前に
    メタデータで見て、読み取りの権限が無いために開けないファイルでも、他人が書き換えられるものを見落とさない。"""
    return st.st_uid in (os.geteuid(), 0) and not st.st_mode & 0o022


def only_mine(fd):
    """開いて持った記述子 `fd` の実体が、持ち主が自分か root で、group・other の書き込みのビットが無く、macOS では
    拡張の ACL が付いていないか（ACL を確かめられなければ偽。fstat できなければ [`CheckFailed`]）。"""
    try:
        st = os.fstat(fd)
    except OSError:
        # I/O の障害は権限の判定ではないので、他人が書けるものと同じに扱わず確かめられなかった扱いにする。
        raise CheckFailed()
    return st.st_uid in (os.geteuid(), 0) and not st.st_mode & 0o022 and fd_has_acl(fd) is False


def require_private_dir(fd):
    """開いて持ったディレクトリの記述子 `fd` を [`only_mine`] で確かめる（満たさなければ [`UnsafeDir`]）。名前を引く
    ディレクトリを他人が書き換えられなければ、型を確かめてから開くまでの間に名前を装置などへ差し替えられず、名前を足して
    置くこともできない。"""
    if not only_mine(fd):
        raise UnsafeDir()


def require_private_file(fd):
    """開いて持った記録のファイルの記述子 `fd` を [`only_mine`] で確かめる（満たさなければ [`UnsafeFile`]）。ディレクトリに
    書けない他人でも、ファイル自体に書ければ中身を変えられるので、採否に使うファイルも同じ条件に限る。"""
    if not only_mine(fd):
        raise UnsafeFile()


def pairs_hook(pairs):
    seen = set()
    for k, _ in pairs:
        if k in seen:
            raise Dup()
        seen.add(k)
    return dict(pairs)


def bad_const(_):
    raise Const()


def load(path, what):
    """ファイルを厳格に読んで JSON の値を返す（読むのは [`load_raw`]）。失敗は Fatal（値は出さない）。"""
    return parse_bytes(load_raw(path, what), what)


def load_raw(path, what):
    """ファイルを上限つきで 1 回だけ読んでバイト列を返す。失敗は Fatal（値は出さない）。

    渡したパスを OS の規則で stat して（解決できなければ終了コード 2・通常のファイルでなければ 1）、その実体の身元を
    控える（置き場を検索できなければ [`NoAccess`]）。リンクを解いた実体の親ディレクトリを開いて持ち、自分と root 以外が書き換えられないことを確かめてから
    （[`require_private_dir`]。満たさなければ終了コード 2）、その記述子の直下の名前を lstat で通常のファイルと確かめ
    （装置などを開く副作用を起こさない）、リンクをたどらず・待たずに開いた記述子を fstat でもう一度確かめ、身元が
    最初の stat と同じで、ファイル自体も自分と root 以外が書き換えられないとき（[`require_private_file`]。満たさなければ
    終了コード 2）だけ上限つきで読む（[`read_raw`]）。"""
    try:
        st0 = os.stat(path)
    except OSError as e:
        # 名前が無いときだけ欠け。置き場を検索できない・確かめられないものは区別する（[`lookup_failed`]。`--clock` と
        # 混ぜたときもその run の除外にしない）。
        lookup_failed(e)
        raise Fatal(2, "error: %s not found or unreadable" % what)
    if not stat.S_ISREG(st0.st_mode):
        raise Fatal(1, "error: %s is not a regular file" % what)
    real = os.path.realpath(path)
    parent_fd = open_dir(os.path.dirname(real) or ".", follow=True)
    if parent_fd is None:
        raise Fatal(2, "error: %s not found or unreadable" % what)
    try:
        require_private_dir(parent_fd)
        name = os.path.basename(real)
        try:
            st = os.stat(name, dir_fd=parent_fd, follow_symlinks=False)
        except OSError as e:
            lookup_failed(e)
            raise Fatal(2, "error: %s not found or unreadable" % what)
        if not stat.S_ISREG(st.st_mode) or (st.st_dev, st.st_ino) != (st0.st_dev, st0.st_ino):
            raise Fatal(2, "error: %s not found or unreadable" % what)
        # 開く前にメタデータで持ち主と書き込みのビットを見る（読み取りの権限が無く開けないものも見落とさない）。
        if not mode_only_mine(st):
            raise UnsafeFile()
        try:
            fd = os.open(name, FILE_FLAGS, dir_fd=parent_fd)
        except OSError as e:
            if e.errno in (errno.EMFILE, errno.ENFILE):
                raise OutOfFds()
            if e.errno in (errno.EACCES, errno.EPERM):
                open_denied(parent_fd, name)
                raise Fatal(2, "error: %s not found or unreadable" % what)
            # 欠け・読み取りの権限の不足のほかの理由（I/O の障害など）で開けないものは、確かめられないとして 2。
            lookup_failed(e)
            raise Fatal(2, "error: %s not found or unreadable" % what)
    finally:
        os.close(parent_fd)
    try:
        try:
            st = os.fstat(fd)
        except OSError:
            raise CheckFailed()
        if (st.st_dev, st.st_ino) != (st0.st_dev, st0.st_ino):
            raise Fatal(2, "error: %s not found or unreadable" % what)
        require_private_file(fd)
        return read_raw(fd, what)
    finally:
        os.close(fd)


def parse_bytes(raw, what, limit=MAX_BYTES):
    """読んだバイト列（`limit` バイトまで）を厳格に JSON として解く。失敗は Fatal（値は出さない）。"""
    if len(raw) > limit:
        raise Fatal(1, "error: %s too large" % what)
    try:
        text = raw.decode("ascii")
    except UnicodeDecodeError:
        raise Fatal(1, "error: %s is not ASCII" % what)
    try:
        return json.loads(
            text,
            object_pairs_hook=pairs_hook,
            parse_constant=bad_const,
            parse_float=Dec,
            parse_int=bounded_int,
        )
    except Dup:
        raise Fatal(1, "error: %s has a duplicate field" % what)
    except LongNumber:
        raise Fatal(1, "error: %s has an integer longer than %d digits" % (what, MAX_INT_DIGITS))
    except (Const, ValueError, RecursionError):
        raise Fatal(1, "error: %s is not valid JSON" % what)


# ---- 値の形の述語（型を `type(v) is` で厳密に見る。bool は int として通さない）----

def s_re(rx):
    return lambda v: type(v) is str and rx.fullmatch(v) is not None


def s_in(values):
    return lambda v: type(v) is str and v in values


def unav(pred):
    return lambda v: type(v) is str and (v == UNAV or pred(v))


def is_time(v):
    if type(v) is not str or len(v) != 20:
        return False
    m = TIME_RE.fullmatch(v)
    if m is None:
        return False
    try:
        datetime.datetime(*[int(g) for g in m.groups()])
    except ValueError:
        return False
    return True


def is_uint(v):
    return type(v) is int and 0 <= v <= U64_MAX


def is_opt_uint(v):
    return v is None or is_uint(v)


def is_bool(v):
    return type(v) is bool


def is_opt_bool(v):
    return v is None or type(v) is bool


def is_median(v):
    if type(v) is int:
        return 0 <= v <= MAX_EXACT_NS
    if type(v) is Dec and MEDIAN_RE.fullmatch(v) is not None:
        # 整数部で比べる（浮動小数にしない）。N.5 は N < 上限のときだけ上限以下。桁数を先に絞ってから整数に変える
        # （極端に長い整数部を変換しない。整数の桁数に制限のある Python でも例外にせず形の違反にする）。
        whole = v.split(".")[0]
        return len(whole) <= len(str(MAX_EXACT_NS)) and int(whole) < MAX_EXACT_NS
    return False


def is_option(v):
    return (
        type(v) is str
        and 1 <= len(v) <= 128
        and v[0] != "_"
        and all(0x21 <= ord(c) <= 0x7E and c not in OPT_BAD for c in v)
    )


def is_repo(v):
    return (
        type(v) is str
        and len(v) <= 256
        and v.startswith("https://")
        and len(v) > len("https://")
        and all(0x21 <= ord(c) <= 0x7E and c not in REPO_BAD for c in v)
    )


def opt_list(item):
    return lambda v: v is None or (type(v) is list and all(item(x) for x in v))


def opt_map(item):
    return lambda v: v is None or (
        type(v) is dict and all(NAME_RE.fullmatch(k) for k in v) and all(item(x) for x in v.values())
    )


def ref_list(v):
    return type(v) is list and all(type(x) is str and len(x) <= 64 and s_re(REF_RE)(x) for x in v)


def is_id(v):
    # 型と長さを先に見てから正規表現を当てる（長大な文字列で正規表現の照合に時間とメモリをかけない）。
    return type(v) is str and len(v) <= 64 and s_re(ID_RE)(v)


def is_loadavg(v):
    return v is None or (
        type(v) is list and len(v) == 3 and all(type(x) is Dec and MILLI_RE.fullmatch(x) for x in v)
    )


VERSION = s_re(VERSION_RE)
DEVICE = s_re(DEVICE_RE)
SHA = s_re(SHA_RE)
COMMIT = s_re(COMMIT_RE)

# ---- 欄の定数表（欄名 -> 述語、入れ子は表）----

SNAPSHOT = {
    "utc": unav(is_time),
    "power_source": unav(s_in(POWER)),
    "low_power_mode": is_opt_bool,
    "thermal_warning": is_opt_bool,
    "loadavg": is_loadavg,
}

ENV_COMMON = {
    "gpu": unav(DEVICE),
    "cpu": unav(DEVICE),
    "os_name": unav(s_in(OS_NAMES)),
    "os_version": unav(VERSION),
    "rustc_version": unav(VERSION),
    "repo_commit": unav(COMMIT),
    "cargo_lock_sha256": unav(SHA),
    "build_profile": unav(s_in(PROFILES)),
    "feature_set": opt_list(is_option),
    "target_features": opt_list(is_option),
    "shader_compile_options": opt_list(is_option),
    "library_versions": opt_map(VERSION),
    "validation_layers": unav(s_in(VALIDATION)),
    "before": SNAPSHOT,
    "after": SNAPSHOT,
}
ENV_BACKEND = {
    "metal": {"xcode_version": unav(VERSION), "metal_toolchain": unav(VERSION)},
    "vulkan": {"driver_version": unav(VERSION), "sdk_versions": opt_map(VERSION)},
    "cuda": {"driver_version": unav(VERSION), "sdk_versions": opt_map(VERSION)},
}

EVIDENCE = {
    "adapter_backend": unav(s_in(BACKENDS)),
    "adapter_name": unav(DEVICE),
    "kernel_sha256": opt_map(SHA),
    "artifact_sha256": opt_map(SHA),
    "input_sha256": opt_map(SHA),
    "output_sha256": lambda v: type(v) is str and (v in (UNAV, NO_OUTPUT) or SHA(v)),
}

BASELINE_COMMON_HEAD = {"version": unav(s_re(SEMVER_RE)), "source": s_in(("crates-io", "git"))}
BASELINE_GIT = {
    "git_repository": unav(is_repo),
    "git_tag": unav(s_re(NAME_RE)),
    "git_commit": unav(COMMIT),
}
BASELINE_TAIL = {"lockfile_sha256": unav(SHA), "basis": s_re(NAME_RE)}

ENVELOPE = {
    "schema_version": s_in(SCHEMA_VERSIONS),
    "run_id": is_id,
    "task_ids": ref_list,
    "behavior_ids": ref_list,
    "machine_combination": s_in(tuple(COMBO_BACKEND)),
    "machine": s_in(MACHINES),
    "label": s_in(LABELS),
    "body_kind": s_in(BODY_KINDS),
    "started_utc": is_time,
    "ended_utc": is_time,
    "session_ref": lambda v: v == NO_SESSION or is_id(v),
}

PHASE_UINT = {p: lambda v: type(v) is list and all(is_uint(x) for x in v) for p in PHASES}
PHASE_OPT = {p: lambda v: type(v) is list and all(is_opt_uint(x) for x in v) for p in PHASES}
STATS = {k: (is_median if k == "median" else is_uint) for k in STAT_KEYS}
BODY = {
    "sample_counts": {p: is_uint for p in PHASES},
    "submission_count": is_uint,
    "dispatch_count": is_uint,
    "processed_count": is_opt_uint,
    "instructions_found": lambda v: type(v) is dict
    and all(NAME_RE.fullmatch(k) for k in v)
    and all(type(x) is bool for x in v.values()),
    "cpu_ns": PHASE_UINT,
    "gpu_ns": PHASE_OPT,
    "stats": {"cpu_ns": STATS, "gpu_ns": lambda v: v is None},
}


def check_obj(v, spec, path, viol):
    """欄の集合が表と過不足なく一致し、各値が述語を満たすことを見る。表に無い欄は件数だけ報告。"""
    if type(v) is not dict:
        viol.append("error: field %s: not an object" % path)
        return False
    ok = True
    for name, pred in spec.items():
        sub = "%s.%s" % (path, name) if path else name
        if name not in v:
            viol.append("error: field %s: missing" % sub)
            ok = False
        elif isinstance(pred, dict):
            ok = check_obj(v[name], pred, sub, viol) and ok
        elif pred is not None and not pred(v[name]):
            viol.append("error: field %s: invalid value" % sub)
            ok = False
    extra = sum(1 for k in v if k not in spec)
    if extra:
        viol.append("error: %d field(s) not in the table%s" % (extra, " at " + path if path else ""))
        ok = False
    return ok


def check_run(data):
    """run ごとの記録の形を検査して違反の文言の一覧を返す。"""
    viol = []
    if type(data) is not dict:
        return ["error: top level is not an object"]

    label = data.get("label")
    combo = data.get("machine_combination")
    backend = COMBO_BACKEND.get(combo) if type(combo) is str else None

    spec = dict(ENVELOPE)
    if type(label) is str and label in REASONS:
        spec["label_reason"] = s_in(REASONS[label])
    spec.update({"evidence": EVIDENCE, "body": lambda v: type(v) is dict})
    spec_env = dict(ENV_COMMON)
    if backend is not None:
        spec_env.update(ENV_BACKEND[backend])
    else:
        # 組み合わせが不正なら背後実装ごとの欄を特定できない。環境の欄は共通部分だけ見る。
        for fields in ENV_BACKEND.values():
            spec_env.update(fields)
    spec["environment"] = spec_env
    if "wgpu_baseline" in data:
        base = dict(BASELINE_COMMON_HEAD)
        wb = data["wgpu_baseline"]
        if type(wb) is dict and wb.get("source") == "git":
            base.update(BASELINE_GIT)
        base.update(BASELINE_TAIL)
        spec["wgpu_baseline"] = base
    check_obj(data, spec, "", viol)

    # 時刻順（両方が正しい形のときだけ。固定長なので文字列順が時刻順）。
    s, e = data.get("started_utc"), data.get("ended_utc")
    if is_time(s) and is_time(e) and s > e:
        viol.append("error: started_utc is after ended_utc")
    # 環境の背後実装の欄が組み合わせの背後実装に合うこと（欄の集合の過不足で既に見ている）。

    body = data.get("body")
    if isinstance(body, dict):
        if data.get("body_kind") == "detection-summary":
            check_detection_body(body, backend, viol)
        else:
            check_body(body, viol)
    return viol


def is_detection_limitations(v):
    """限界の語を 1 回ずつ全部持つ配列なら真。要素の型を先に見てから並べて比べる。"""
    return (
        type(v) is list
        and len(v) == len(DETECTION_LIMITATIONS)
        and all(type(x) is str for x in v)
        and sorted(v) == sorted(DETECTION_LIMITATIONS)
    )


def check_detection_body(body, backend, viol):
    """`detection-summary` の本体を検査する。`backend` は外枠の組み合わせの背後実装（組み合わせが不正なら None）。"""
    spec = {"route": s_in(BACKENDS), "limitations": is_detection_limitations}
    if not check_obj(body, spec, "body", viol):
        return
    if backend is not None and body["route"] != backend:
        viol.append("error: field body.route: differs from machine_combination")


def check_body(body, viol):
    spec = dict(BODY)
    # 統計の gpu_ns は null か統計の表。構造だけ先に見る。
    stats = body.get("stats")
    if isinstance(stats, dict) and isinstance(stats.get("gpu_ns"), dict):
        spec["stats"] = {"cpu_ns": STATS, "gpu_ns": STATS}
    sub = []
    ok = check_obj(body, spec, "body", sub)
    viol.extend(sub)
    if not ok:
        return
    counts = body["sample_counts"]
    if counts["measured"] < 1:
        viol.append("error: field body.sample_counts.measured: invalid value")
    for key in ("cpu_ns", "gpu_ns"):
        for p in PHASES:
            if len(body[key][p]) != counts[p]:
                viol.append("error: field body.%s.%s: length differs from sample_counts" % (key, p))
    gpu_measured = body["gpu_ns"]["measured"]
    has_null = any(x is None for x in gpu_measured)
    gpu_stats = body["stats"]["gpu_ns"]
    if has_null and gpu_stats is not None:
        viol.append("error: field body.stats.gpu_ns: must be null when a measured gpu sample is null")
    if not has_null and gpu_stats is None and len(gpu_measured) > 0:
        viol.append("error: field body.stats.gpu_ns: must not be null")


# ---- 判定に使えるかの検査 ----

def walk_unavailable(v):
    """None または予約語 `_unavailable` が 1 つでもあれば真。"""
    if v is None or (type(v) is str and v == UNAV):
        return True
    if isinstance(v, dict):
        return any(walk_unavailable(x) for x in v.values())
    if isinstance(v, list):
        return any(walk_unavailable(x) for x in v)
    return False


def exclusion(run, session):
    """判定に使えない最初の理由（固定の語）。使えるなら None。"""
    ref = run["session_ref"]
    if ref == NO_SESSION:
        return "no-session"
    if ref != session["session"]:
        return "session-mismatch"
    if run["run_id"] not in session["run_ids"]:
        return "not-in-run-ids"
    if run["started_utc"] < session["started_utc"] or run["ended_utc"] > session["ended_utc"]:
        return "outside-session-window"
    env = run["environment"]
    for snap in (env["before"], env["after"]):
        if snap["power_source"] != "ac":
            return "power-not-ac"
    if env["before"]["low_power_mode"] is True or env["after"]["low_power_mode"] is True:
        return "low-power-mode"
    if env["before"]["thermal_warning"] is True or env["after"]["thermal_warning"] is True:
        return "thermal-warning"
    if env["validation_layers"] == "enabled":
        return "validation-layers-enabled"
    if walk_unavailable(run["evidence"]) or walk_unavailable(env):
        return "unavailable-field"
    return None


# ---- CPU の時計の分解能の 1 行（--clock）----

CLOCK_KEYS = [
    "task_id",
    "run_id",
    "session_ref",
    "started_utc",
    "ended_utc",
    "repo_commit",
    "clock",
    "readings",
    "resolution_ns",
    "differences",
]
CLOCK_TASK_ID = "TASK-2950"
CLOCK_NAME = "cpu-instant"
CLOCK_READINGS = 1000000
# 時計の 1 行の大きさの上限。書き出し（`write_summary_json`）の形から出す: 差の組は値の昇順で重複せず、回数の和が
# 読みの数 - 1 なので組は高々 999,999 個。1 組は区切りを含めて高々 `[<u64 の最大 20 桁>,<回数の最大 6 桁>],` の 30 バイト。
# 組の外の欄（鍵と、長さの決まった値・64 文字までの ID）は 1 KiB に収まるので、余裕を見て 4 KiB を足す。
CLOCK_MAX_BYTES = (CLOCK_READINGS - 1) * len("[18446744073709551615,999999],") + 4096
# JSON として展開する前に、書き出しの形から出した構造の上限で字句を数える（上限の内の大きさでも、短い配列や文字列を
# 大量に並べた 1 行を展開してメモリを使い切らせない）。正規の 1 行は、オブジェクトが 1 つ・入れ子は 3 段
# （`{` `[` `[`）・配列は高々 1 + 999,999 個・区切りのカンマは高々 9 + 999,998 + 999,999 個・文字列は鍵 10 と値 7 の
# 17 個・数値は 20 桁まで。書き出す値は ID・時刻・16 進・固定の語だけなので、逃がし（バックスラッシュ）は出ない。
CLOCK_MAX_OBJECTS = 1
# 1 回に渡せる `--clock` の数（置き場の検査から読むまで記述子を持つため。記述子の上限〔macOS の既定は 256〕より十分小さく）。
CLOCK_MAX_ARGS = 64
CLOCK_MAX_DEPTH = 3
CLOCK_MAX_ARRAYS = CLOCK_READINGS
CLOCK_MAX_COMMAS = 2 * (CLOCK_READINGS - 1) + 16
CLOCK_MAX_STRINGS = 32
CLOCK_MAX_DIGITS = 20
LONG_DIGITS_RE = re.compile(rb"[0-9]{%d,}" % (CLOCK_MAX_DIGITS + 1))
BRACKET_RE = re.compile(rb"[\[\]{}]")


def clock_prescan(raw):
    """時計の 1 行のバイト列を展開する前に、構造の上限（上の定数）を超えていないかを字句で数える。超えれば Fatal。

    どの段も入力の長さに線形（バイト列の数え上げと分割と、括弧の数の上限の内での走査）。逃がしを含む・引用符が
    上限より多い・閉じていない文字列は、文字列を探す前に拒む。文字列の中身は数えない（括弧やカンマを数えない）。"""
    quotes = raw.count(b'"')
    over = b"\\" in raw or quotes > 2 * CLOCK_MAX_STRINGS or quotes % 2 != 0
    # 逃がしが無いので、引用符で分けた偶数番目の部分が文字列の外。
    s = b"".join(raw.split(b'"')[0::2]) if not over else b""
    over = over or (
        s.count(b",") > CLOCK_MAX_COMMAS
        or s.count(b"{") > CLOCK_MAX_OBJECTS
        or s.count(b"[") > CLOCK_MAX_ARRAYS
        or LONG_DIGITS_RE.search(s) is not None
    )
    if not over:
        depth = 0
        for m in BRACKET_RE.finditer(s):
            if m.group() in (b"[", b"{"):
                depth += 1
                if depth > CLOCK_MAX_DEPTH:
                    over = True
                    break
            else:
                depth -= 1
    if over:
        raise Fatal(1, "error: clock record exceeds the limits of the written form")
LOAD_RE = re.compile(r"[0-9]{1,6}(\.[0-9]{1,3})?")
PROBE_KEYS = ("utc", "power_source", "low_power_mode", "thermal_warning", "loadavg")


def check_clock(data):
    """時計の 1 行の形を検査して違反の文言の一覧を返す。"""
    if type(data) is not dict:
        return ["error: top level is not an object"]
    if list(data.keys()) != CLOCK_KEYS:
        return ["error: fields differ from the table (set or order)"]
    viol = []

    def bad(name):
        viol.append("error: field %s: invalid value" % name)

    if data["task_id"] != CLOCK_TASK_ID:
        bad("task_id")
    if not is_id(data["run_id"]):
        bad("run_id")
    if not (data["session_ref"] == NO_SESSION or is_id(data["session_ref"])):
        bad("session_ref")
    if not is_time(data["started_utc"]):
        bad("started_utc")
    if not is_time(data["ended_utc"]):
        bad("ended_utc")
    if is_time(data["started_utc"]) and is_time(data["ended_utc"]) and data["started_utc"] > data["ended_utc"]:
        viol.append("error: started_utc is after ended_utc")
    if data["repo_commit"] is not None and not COMMIT(data["repo_commit"]):
        bad("repo_commit")
    if data["clock"] != CLOCK_NAME:
        bad("clock")
    readings, res, diffs = data["readings"], data["resolution_ns"], data["differences"]
    if type(readings) is not int or readings != CLOCK_READINGS:
        bad("readings")
    if not is_uint(res) or res == 0:
        bad("resolution_ns")
    ok = type(diffs) is list
    prev = -1
    total = 0
    span = 0
    least = None
    if ok:
        for item in diffs:
            if (
                type(item) is not list
                or len(item) != 2
                or not is_uint(item[0])
                or not is_uint(item[1])
                or item[0] <= prev
                or item[1] < 1
            ):
                ok = False
                break
            prev = item[0]
            total += item[1]
            # 差は単調非減少の読みの隣どうしなので、差と回数の積の累計（最後と最初の読みの差）は u64 に収まる。
            span += item[0] * item[1]
            if span > U64_MAX:
                ok = False
                break
            if item[0] > 0 and least is None:
                least = item[0]
    if ok and type(readings) is int and (total != readings - 1 or least is None or least != res):
        ok = False
    if not ok:
        bad("differences")
    return viol


# 置き場を確かめたものと読むものを一致させるため、回のディレクトリ・`clock/`・`logs/` は記述子で開いて持ち、
# ファイルはその記述子を基準に 1 部品の名前で開く。リンクはたどらず（O_NOFOLLOW）、FIFO などで待たない（O_NONBLOCK）。
DIR_FLAGS = os.O_RDONLY | getattr(os, "O_DIRECTORY", 0)
NOFOLLOW = getattr(os, "O_NOFOLLOW", 0)
FILE_FLAGS = os.O_RDONLY | NOFOLLOW | getattr(os, "O_NONBLOCK", 0)
# 読み取りの権限が無く検索の権限だけがあるディレクトリを開く旗（Linux は O_PATH、macOS は O_SEARCH〔O_EXEC と
# O_DIRECTORY の組。定数の無い版の Python では値を直に使う〕）。どちらも無い OS では None。
if hasattr(os, "O_PATH"):
    SEARCH_FLAGS = os.O_PATH | getattr(os, "O_DIRECTORY", 0)
elif hasattr(os, "O_SEARCH"):
    SEARCH_FLAGS = os.O_SEARCH | getattr(os, "O_DIRECTORY", 0)
elif sys.platform == "darwin":
    SEARCH_FLAGS = 0x40000000 | getattr(os, "O_DIRECTORY", 0)
else:
    SEARCH_FLAGS = None


def open_dir(name, dir_fd=None, follow=False):
    """ディレクトリを開いて記述子を返す（`dir_fd` があればその直下の 1 部品）。`follow` が偽なら末尾のリンクはたどらない。
    読み取りの権限が無ければ検索だけの記述子で開き直す（[`SEARCH_FLAGS`]。名前の一覧は読まないので検索の権限で足りる）。
    無ければ None。権限が足りず開けないときは [`NoAccess`]、記述子が尽きたときは [`OutOfFds`]（どちらも入力の欠けと
    区別して終了コード 2）。"""
    extra = 0 if follow else NOFOLLOW
    try:
        try:
            fd = os.open(name, DIR_FLAGS | extra, dir_fd=dir_fd)
        except PermissionError:
            if SEARCH_FLAGS is None:
                raise
            fd = os.open(name, SEARCH_FLAGS | extra, dir_fd=dir_fd)
    except OSError as e:
        lookup_failed(e)
        return None
    try:
        is_dir = stat.S_ISDIR(os.fstat(fd).st_mode)
    except OSError:
        # 開いた記述子のメタデータを取れないものは欠けにしない。
        os.close(fd)
        raise CheckFailed()
    if is_dir:
        return fd
    os.close(fd)
    return None


def placed_identity(dir_fd, name):
    """`dir_fd` の直下の `name` が、リンクでない通常のファイルとして今あれば、その身元（dev と inode）。無ければ None。
    権限が足りず確かめられなければ [`NoAccess`]（欠けと区別する）。ファイルを他人が書き換えられることがメタデータで
    分かれば、開く前に [`UnsafeFile`]（読み取りの権限が無く開けないものも、記録の違反にせず 2）。"""
    try:
        st = os.stat(name, dir_fd=dir_fd, follow_symlinks=False)
    except OSError as e:
        lookup_failed(e)
        return None
    if not stat.S_ISREG(st.st_mode):
        return None
    if not mode_only_mine(st):
        raise UnsafeFile()
    return (st.st_dev, st.st_ino)


def open_placed(dir_fd, name):
    """`dir_fd` の直下の `name` を、リンクでない通常のファイルとして開く。("ok"|"missing"|"unreadable", 記述子)。

    開く前に lstat で型を見て、リンク・装置・FIFO などは開かない（開く副作用を起こさない）。開くのはリンクをたどらず・
    待たずにで、型と身元の判定は開いた記述子の fstat を正にする（開く前の確かめと開くまでの間に差し替えられたものは、
    開いた記述子が通常のファイルでなければ拒み、通常のファイルならその記述子の中身だけを読む）。開いたファイル自体を
    自分と root 以外が書き換えられるときは [`UnsafeFile`]（終了コード 2）。記述子が尽きたときは、
    入力の欠けや形の違反と区別して Fatal（終了コード 2）。"""
    if dir_fd is None or name in ("", ".", ".."):
        return "missing", None
    require_private_dir(dir_fd)
    if placed_identity(dir_fd, name) is None:
        return "missing", None
    try:
        fd = os.open(name, FILE_FLAGS, dir_fd=dir_fd)
    except OSError as e:
        if e.errno in (errno.EMFILE, errno.ENFILE):
            raise OutOfFds()
        if e.errno in (errno.EACCES, errno.EPERM):
            open_denied(dir_fd, name)
            return "unreadable", None
        if e.errno in ABSENT_ERRNOS:
            return "missing", None
        raise CheckFailed()
    try:
        regular = stat.S_ISREG(os.fstat(fd).st_mode)
    except OSError:
        os.close(fd)
        raise CheckFailed()
    if not regular:
        os.close(fd)
        return "missing", None
    if not only_mine(fd):
        os.close(fd)
        raise UnsafeFile()
    return "ok", fd


def same_dir(fd_a, path):
    """`path` を OS の解決の順でディレクトリとして開き、記述子 `fd_a` と同じディレクトリか（dev と inode）。"""
    fd_b = open_dir(path, follow=True)
    if fd_a is None or fd_b is None:
        if fd_b is not None:
            os.close(fd_b)
        return False
    try:
        a, b = os.fstat(fd_a), os.fstat(fd_b)
    except OSError:
        raise CheckFailed()
    finally:
        os.close(fd_b)
    return (a.st_dev, a.st_ino) == (b.st_dev, b.st_ino)


def read_raw(fd, what, limit=MAX_BYTES):
    """開いた記述子 `fd` が通常のファイルであることを fstat で確かめてから、先頭から上限つきで 1 回だけ読んで
    バイト列を返す。違う・大きすぎる・読めないときは Fatal（値は出さない）。"""
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode):
            raise Fatal(1, "error: %s is not a regular file" % what)
        if st.st_size > limit:
            raise Fatal(1, "error: %s too large" % what)
        os.lseek(fd, 0, os.SEEK_SET)
        chunks, total = [], 0
        while total <= limit:
            chunk = os.read(fd, limit + 1 - total)
            if not chunk:
                break
            chunks.append(chunk)
            total += len(chunk)
    except OSError:
        # 開いた後の fstat・lseek・read の失敗（I/O の障害など）は、確かめられないとして 2（記録の違反にしない）。
        raise CheckFailed()
    raw = b"".join(chunks)
    if len(raw) > limit:
        raise Fatal(1, "error: %s too large" % what)
    return raw


def pass_by_pipe(checker, raw):
    """`checker` を `--input-fd <番号>` で起動し、`raw` をパイプで渡して終わるのを待つ（ファイルを作らない）。
    相手が読み終える前に終わったとき（書き込みが EPIPE）は、相手の終了コードに任せる。起動できないときは Fatal
    （記述子が尽きたときは [`OutOfFds`]）。"""
    try:
        rfd, wfd = os.pipe()
    except OSError as e:
        if e.errno in (errno.EMFILE, errno.ENFILE):
            raise OutOfFds()
        raise Fatal(2, "error: session record could not be passed to the shape check")
    try:
        try:
            proc = subprocess.Popen(
                ["bash", checker, "--input-fd", str(rfd)],
                stdout=subprocess.DEVNULL,
                pass_fds=(rfd,),
            )
        except OSError as e:
            if e.errno in (errno.EMFILE, errno.ENFILE):
                raise OutOfFds()
            raise Fatal(2, "error: session record could not be passed to the shape check")
        finally:
            os.close(rfd)
        try:
            view = memoryview(raw)
            while view:
                view = view[os.write(wfd, view):]
        except BrokenPipeError:
            pass
        except OSError:
            proc.kill()
            proc.wait()
            raise Fatal(2, "error: session record could not be passed to the shape check")
    finally:
        os.close(wfd)
    proc.wait()
    return proc


REFERENCE_KEYS = ["sleep_minutes", "display_sleep_minutes", "disk_sleep_minutes"]
# `metal-session.sh probe` が取らない欄の名前（その出力の `not_probed`）。判定に使う欄が載る probe は矛盾として退ける。
NOT_PROBED = ["resident_process_stopped", "gui_login_state"]
# probe の大きさの上限。`metal-session.sh probe` の出力は数百バイトの決まった形（`unavailable` に欄の名前を並べても
# 1 KiB ほど）なので、run の記録の 8 MiB でなく小さな上限で読む。
PROBE_MAX_BYTES = 16 * 1024


def read_probe(logs_fd, name):
    """probe の JSON を読む。("missing"|"invalid"|"ok", 値)。失敗は理由の語だけで、値や経路は出さない。

    `logs/` が回のディレクトリの直下のリンクでない実体のディレクトリで、`name` がその直下のリンクでない通常のファイルの
    ときだけ読む（回の外を指すリンクは無いものとして扱う）。読むのは確かめた記述子からの 1 部品の名前。"""
    state, fd = open_placed(logs_fd, name)
    if state == "missing":
        return "missing", None
    if state != "ok":
        return "invalid", None
    try:
        d = parse_bytes(read_raw(fd, "probe", PROBE_MAX_BYTES), "probe", PROBE_MAX_BYTES)
    except CheckFailed:
        raise
    except Fatal:
        return "invalid", None
    finally:
        os.close(fd)
    # 欄の集合は `metal-session.sh probe` の出力と完全に一致させる（順は問わない。表に無い欄があれば矛盾として退ける）。
    if type(d) is not dict or sorted(d.keys()) != sorted(PROBE_KEYS + ("reference", "unavailable", "not_probed")):
        return "invalid", None
    un = d["unavailable"]
    if type(un) is not list or not all(type(x) is str for x in un):
        return "invalid", None
    ref = d["reference"]
    if type(ref) is not dict or sorted(ref.keys()) != sorted(REFERENCE_KEYS) or not all(is_opt_uint(v) for v in ref.values()):
        return "invalid", None
    np = d["not_probed"]
    if type(np) is not list or not all(type(x) is str for x in np) or sorted(np) != sorted(NOT_PROBED):
        return "invalid", None
    checks = {
        "utc": is_time,
        "power_source": s_in(POWER),
        "low_power_mode": is_bool,
        "thermal_warning": is_bool,
        "loadavg": lambda v: type(v) is list
        and len(v) == 3
        and all(
            (type(x) is Dec and LOAD_RE.fullmatch(x) is not None)
            or (type(x) is int and 0 <= x <= 999999)
            for x in v
        ),
    }
    for k in PROBE_KEYS:
        # null は「読めなかった値」で、形の違反でなく unavailable-field にする。
        if d[k] is not None and not checks[k](d[k]):
            return "invalid", None
    return "ok", d


def clock_exclusion(rc, session, get_probes):
    """時計の 1 行が判定に使えない最初の理由。使えるなら None。回の側・重複は呼び側が先に見る。

    probe は回との突き合わせ（no-session から outside-session-window まで）を通った行でだけ `get_probes()` で読む
    （probe を読む段の失敗で、先に決まる理由を隠さない）。"""
    if rc["session_ref"] == NO_SESSION:
        return "no-session"
    if rc["session_ref"] != session["session"]:
        return "session-mismatch"
    if rc["run_id"] in session["run_ids"]:
        return "in-run-ids"
    if rc["started_utc"] < session["started_utc"] or rc["ended_utc"] > session["ended_utc"]:
        return "outside-session-window"
    probes = get_probes()
    states = [p[0] for p in probes]
    if "missing" in states:
        return "probe-missing"
    if "invalid" in states:
        return "probe-invalid"
    before, after = probes[0][1], probes[1][1]
    if (
        before["unavailable"]
        or after["unavailable"]
        or any(p[k] is None for p in (before, after) for k in PROBE_KEYS)
        or any(v is None for p in (before, after) for v in p["reference"].values())
        or rc["repo_commit"] is None
    ):
        return "unavailable-field"
    if rc["started_utc"] < before["utc"] or rc["ended_utc"] > after["utc"]:
        return "outside-probe-window"
    if before["power_source"] != "ac" or after["power_source"] != "ac":
        return "power-not-ac"
    if before["low_power_mode"] is True or after["low_power_mode"] is True:
        return "low-power-mode"
    if before["thermal_warning"] is True or after["thermal_warning"] is True:
        return "thermal-warning"
    return None


def clock_verdict(fd, session_ok, seen, session, get_probes):
    """時計の 1 行を記述子 `fd`（None は開けなかった行）から読んで判定し、(違反の一覧, 除外の理由, run_id) を返す。

    読んだバイト列と展開した値はこの関数の中だけで持ち、次の行へは判定の結果と重複の検査に使う run_id だけを渡す
    （上限近くの大きな行を続けて渡しても、展開した値が二重に残らない）。記述子はここで閉じる。"""
    try:
        if fd is None:
            raise Fatal(2, "error: clock record not found or unreadable")
        try:
            raw = read_raw(fd, "clock record", CLOCK_MAX_BYTES)
        finally:
            os.close(fd)
        # bin が書くのは 1 行（末尾の改行は 1 つまで）。整形し直した複数行は形の違反にする。
        body = raw[:-1] if raw.endswith(b"\n") else raw
        if b"\n" in body or b"\r" in body:
            raise Fatal(1, "error: clock record is not a single line")
        clock_prescan(raw)
        data = parse_bytes(raw, "clock record", CLOCK_MAX_BYTES)
        viol = check_clock(data)
    except CheckFailed:
        # 読む段の I/O の障害などは、その行の除外にせず 2 で止める。
        raise
    except Fatal as f:
        # 置き場は確かめ済みなので、読めない（権限・形）ことはその行の除外にして、次の行の判定を続ける。
        return [f.msg], None, None
    if viol:
        return viol, None, None
    if not session_ok:
        reason = "session-excluded"
    elif data["run_id"] in seen:
        reason = "duplicate-run-id"
    else:
        reason = clock_exclusion(data, session, get_probes)
    return [], reason, data["run_id"]


class Parser(argparse.ArgumentParser):
    def error(self, message):
        # argparse の既定は入力の語を含む文言を出すので、固定の文言に置き換える。
        print(
            "usage: perf-record-check.sh <run.json> | --session <session.json> [--clock <clock.json> ...] [<run.json> ...]",
            file=sys.stderr,
        )
        sys.exit(2)


def report(viol):
    for m in viol:
        print(m, file=sys.stderr)
    print("FAILED: %d violation(s)" % len(viol), file=sys.stderr)


def run_shape(path):
    return check_run(load(path, "run record"))


def main():
    here = sys.argv[1]
    ap = Parser(prog="perf-record-check.sh", add_help=True)
    ap.add_argument("--session")
    ap.add_argument("--clock", action="append", default=[])
    ap.add_argument("paths", nargs="*")
    try:
        args = ap.parse_args(sys.argv[2:])
    except SystemExit as e:
        sys.exit(0 if e.code in (0, None) else 2)

    clocks = args.clock
    if clocks and args.session is None:
        ap.error("")
    # 時計の行の記述子は読むまで持つので、並べられる数を決めておく（記述子の上限に届かせない）。
    if clocks and len(clocks) > CLOCK_MAX_ARGS:
        raise Fatal(2, "error: at most %d --clock records at once" % CLOCK_MAX_ARGS)
    if args.session is None:
        if len(args.paths) != 1:
            ap.error("")
        viol = run_shape(args.paths[0])
        if viol:
            report(viol)
            sys.exit(1)
        print("ok: run record shape")
        return

    # 時計の行の置き場の検査は出力の前に済ませる（誤用は標準出力を空のまま終了コード 2）。`clock/` は回のディレクトリの
    # 直下の実体のディレクトリに限り（回の外を指すリンクは拒む）、後で読むのは置き場を確かめた実パス。
    # `--clock` の有無によらず、回のディレクトリを OS の解決の順で 1 回だけ開いて持ち（回のディレクトリ自体のリンクは
    # たどる）、回の記録・`runs/`・`clock/`・`logs/` をすべてこの記述子から参照する（途中で入れ替わった別の回と混ぜない）。
    # 回の記録は、回のディレクトリの直下のリンクでない通常のファイルに限って開いて記述子を持ち、時計の行の置き場の
    # 検査（誤用は 2）を済ませてから上限つきで 1 回だけ読む（大きさなどの違反で置き場の誤用を隠さない）。
    base_fd = open_dir(os.path.dirname(args.session) or ".", follow=True)
    state, session_fd = open_placed(base_fd, os.path.basename(args.session))
    if state == "missing":
        raise Fatal(2, "error: session record must be a regular file (not a link) in the session directory")
    if state != "ok":
        raise Fatal(2, "error: session record not found or unreadable")
    clock_fd = open_dir("clock", dir_fd=base_fd) if clocks else None
    placed = []
    for c in clocks:
        # 渡したパスの親を OS の解決の順で開いて、持っている `clock/` と同じディレクトリであることを確かめ、名前をその直下の
        # リンクでない通常のファイルとして開いて（[`open_placed`]）、読むまでその記述子を持つ（名前を開き直さない）。
        # 開けない（権限など）ものは記述子を持たず、その行の判定で invalid-shape にする。
        if clock_fd is None or not same_dir(clock_fd, os.path.dirname(c) or "."):
            state = "missing"
        else:
            state, fd = open_placed(clock_fd, os.path.basename(c))
        if state == "missing":
            raise Fatal(2, "error: --clock must be a regular file directly under clock/ next to the session record")
        placed.append(fd if state == "ok" else None)
    try:
        session_raw = read_raw(session_fd, "session record", SESSION_MAX_BYTES)
    finally:
        os.close(session_fd)

    # 回の記録の形は session-record-check.sh に任せる（同じ検査を二重に書かない）。1 回だけ読んだバイト列をパイプで
    # `--input-fd <番号>` に渡し（ファイルを作らない）、形の検査と判定に同じバイト列を使う（パスを開き直して、形の検査を
    # 通っていない別の内容で判定しない）。
    checker = os.path.join(here, "session-record-check.sh")
    r = pass_by_pipe(checker, session_raw)
    if r.returncode == 1:
        sys.exit(1)
    if r.returncode != 0:
        # 形の検査の 2（誤用・読めない入力）と、シグナルや想定外の終了値は、どれも契約の 2 にそろえる。
        if r.returncode != 2:
            print("error: the session record check ended abnormally", file=sys.stderr)
        sys.exit(2)
    session = parse_bytes(session_raw, "session record", SESSION_MAX_BYTES)

    # 実在の検査。パスは回の記録の場所から決め（cwd に依存しない）、ID も番号でしか出力しない。`runs/` は回の記録を開いた
    # 回のディレクトリの記述子から開く（開き直さない。字句で `..` を畳んだパスも使わない）。`runs/` の中の名前の有無で
    # 回の採否を決めるので、`runs/` も他人が名前を足せない場所に限る（満たさなければ 2。回のディレクトリは回の記録を
    # 開くときに確かめた）。`<ID>.json` のリンクはたどらない。
    # `run_ids` が空なら `runs/` を見ない（開かず、権限も確かめない）。
    runs_fd = open_dir("runs", dir_fd=base_fd) if session["run_ids"] else None
    if runs_fd is not None:
        require_private_dir(runs_fd)
    missing = []
    for n, rid in enumerate(session["run_ids"], 1):
        if not is_id(rid):
            raise Fatal(1, "error: session record has an invalid run id")
        found = False
        if runs_fd is not None:
            try:
                st = os.stat(rid + ".json", dir_fd=runs_fd, follow_symlinks=False)
                found = stat.S_ISREG(st.st_mode)
            except OSError as e:
                # 名前が無いときだけ欠けにする（権限の不足と I/O の障害などは 2 で止める）。
                lookup_failed(e)
        # 実在で回の採否を決める run の記録も、他人が書き換えられるなら 2（持ち主・書き込みのビット・macOS の ACL）。
        if found:
            require_private_entry(runs_fd, rid + ".json", st)
        if not found:
            missing.append(n)
            print(
                "error: run_ids[%d]: run record not found next to the session record" % n,
                file=sys.stderr,
            )

    out = OUT
    bad = 0
    if session["low_power_mode"] is True:
        out.append("session: excluded: low-power-mode")
        bad += 1
    elif session["interrupted"] is True:
        out.append("session: excluded: interrupted")
        bad += 1
    elif missing:
        out.append("session: excluded: run-record-missing")
        bad += 1
    else:
        out.append("session: eligible")
    session_ok = bad == 0

    seen = set()
    for i, path in enumerate(args.paths, 1):
        try:
            data = load(path, "run record")
        except Fatal as f:
            if not placed or isinstance(f, (OutOfFds, UnsafeDir, NoAccess, CheckFailed)):
                raise
            # `--clock` と混ぜたときは、読めない・JSON として解けない run をその run の除外にして、時計の行の判定まで続ける。
            data, viol = None, [f.msg]
        else:
            viol = check_run(data)
        if viol:
            out.append("run %d: excluded: invalid-shape" % i)
            report(viol)
            bad += 1
            continue
        reason = None
        if not session_ok:
            reason = "session-excluded"
        elif data["run_id"] in seen:
            reason = "duplicate-run-id"
        else:
            reason = exclusion(data, session)
        seen.add(data["run_id"])
        if reason is None:
            out.append("run %d: eligible" % i)
        else:
            out.append("run %d: excluded: %s" % (i, reason))
            bad += 1

    probes = []

    def get_probes():
        # probe は最初に要ったときに 1 回だけ読む。
        if not probes:
            logs_fd = open_dir("logs", dir_fd=base_fd)
            probes.extend(read_probe(logs_fd, n) for n in ("probe-before.json", "probe-after.json"))
        return probes

    for i, fd in enumerate(placed, 1):
        viol, reason, rid = clock_verdict(fd, session_ok, seen, session, get_probes)
        if viol:
            out.append("clock %d: excluded: invalid-shape" % i)
            report(viol)
            bad += 1
            continue
        seen.add(rid)
        if reason is None:
            out.append("clock %d: eligible" % i)
        else:
            out.append("clock %d: excluded: %s" % (i, reason))
            bad += 1
    if bad:
        sys.exit(1)


# 判定の行は貯めておき、終わるときにまとめて標準出力へ書く。記述子が尽きて 2 で止まるときだけ書かない（途中までの
# 判定を残さない）。ほかの理由で止まるときは、それまでの行を書いてから止める（従来どおり）。
OUT = []


def flush_out():
    sys.stdout.write("".join(line + "\n" for line in OUT))


try:
    main()
except OutOfFds as f:
    print(f.msg, file=sys.stderr)
    sys.exit(f.code)
except Fatal as f:
    flush_out()
    print(f.msg, file=sys.stderr)
    sys.exit(f.code)
except SystemExit:
    flush_out()
    raise
flush_out()
PY
