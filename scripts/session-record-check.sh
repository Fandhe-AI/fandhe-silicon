#!/usr/bin/env bash
# 回ごとの記録（専有の確かめと時間帯の調整の記録。JSON 1 ファイル）の形を検査する
# （spec TASK-19・TASK-28 のポインタ）。
# 呼び出し元: `docs/metal-run-procedure.md` の手順（記録を持ち帰る前の確認）と、
# 回帰テスト `scripts/test-session-record-check.sh`。
#
# 使い方: scripts/session-record-check.sh <記録のパス>
#         scripts/session-record-check.sh --input-fd <番号>（呼び出し側が開いて渡した記述子から終わりまで読む。
#         パイプでもよく、通常のファイルかどうかは見ない。番号は 3 以上〔0 は Python 本体を渡すヒアドキュメントに
#         置き換わり、1・2 は出力〕。perf-record-check.sh が 1 回だけ読んだバイト列を渡す）
#         `-` で始まるパスは `--` の後に置く（`scripts/session-record-check.sh -- <記録のパス>`）
# 終了コード: 0 合格 / 1 違反 / 2 誤用・前提の不足（パスが無い場合を含む。成功扱いにしない）
#
# make ターゲットを持たない理由: 引数（検査する記録）が要る。既定の入力を持たせると
# 「実物を検査した」と誤解させるため、直接実行だけにする。
#
# 検査するのは形（欄の集合・型・値の形）だけで、欄の定義はこのファイルの定数表が唯一の正。
# 欄の意味と決定の所在は spec 側（TASK-19・TASK-28）。resident_process_stopped と
# gui_login_state は、語の形を見たあとに、定数表の値の一覧に在る語だけを受ける
# （一覧に無い語は違反。値の一覧は private spec 側の記録に従う。ポインタのみ）。
# JSON を解く段で、整数は数に変える前に 20 桁までに限り、超えれば違反（桁数の制限。`owner_answer` は正の整数であることだけを
# 見るので、20 桁までなら u64 の最大を超える値も通る）。
# 入れない検査: 欄どうしの前後関係、run ごとの記録との突き合わせ、低電力モードの値による採否。
#
# パスで受けた記録は、置き場のディレクトリ（リンクを解いた実体の親）の持ち主が自分か root で group・other の書き込みの
# ビットが無く、macOS では拡張の ACL が無いときだけ読む（満たさなければ 2）。開いたファイル自体も同じ条件で確かめる。
# 置き場が読み取りの権限を持たず検索の権限だけを持つときは、検索だけの記述子で開く。権限の 2 は大きさの違反の 1 より先。
# 入力の値と表に無い欄の名前は出力に出さない。ファイルを作らず、ネットワークを使わない。
# 実行環境: 実機（macOS）でも流すので bash 3.2 互換・Python 3.8 以上の標準ライブラリだけ。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

require_cmd python3 || exit 2
# シェルは入力の値に触れない。値の扱いはすべて Python の中で行う。
exec python3 -I - "$@" <<'PY'
import argparse
import datetime
import errno
import json
import os
import re
import stat
import sys

MAX_BYTES = 1024 * 1024

if sys.version_info < (3, 8):
    print("error: python 3.8 or later is required", file=sys.stderr)
    sys.exit(2)

ID_RE = re.compile(r"[a-z0-9]+(-[a-z0-9]+)*")
TIME_RE = re.compile(r"([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})Z")

SCHEMA_VERSIONS = ("1",)
# 綴りは crates/core/src/test_frame/combination.rs の Machine::name に揃える。
MACHINES = ("mac-mini",)

# 種別 word の欄ごとに許す語の一覧（欄を取り違えた語も違反にする）。
WORD_VALUES = {
    "resident_process_stopped": ("stopped", "not-stopped", "not-running"),
    "gui_login_state": ("logged-in", "logged-out"),
}

# 欄名 -> 種別。種別: version / id / machine / time / posint / ids / bool / word
FIELDS = {
    "schema_version": "version",
    "session": "id",
    "machine": "machine",
    "asked_utc": "time",
    "answered_utc": "time",
    "started_utc": "time",
    "ended_utc": "time",
    "owner_answer": "posint",
    "run_ids": "ids",
    "interrupted": "bool",
    "low_power_mode": "bool",
    "resident_process_stopped": "word",
    "gui_login_state": "word",
}


class Dup(Exception):
    pass


class Const(Exception):
    pass


class LongNumber(Exception):
    pass


# JSON の整数の桁数の上限（解く段の桁数の制限。値の範囲は欄ごとに別に見る）。
MAX_INT_DIGITS = 20


def bounded_int(t):
    """JSON の整数を数に変える前に桁数を見る。Python 3.8 には整数の桁数の制限が無く、極端に長い整数の変換に入力の長さの
    二乗の時間がかかるので、変換の前に拒む。"""
    if len(t) - t.startswith("-") > MAX_INT_DIGITS:
        raise LongNumber()
    return int(t)


def pairs_hook(pairs):
    seen = set()
    for k, _ in pairs:
        if k in seen:
            raise Dup()
        seen.add(k)
    return dict(pairs)


def bad_const(_):
    raise Const()


def is_id(v):
    return (
        type(v) is str
        and 1 <= len(v) <= 64
        and ID_RE.fullmatch(v) is not None
    )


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


def check(kind, v):
    if kind == "version":
        return type(v) is str and v in SCHEMA_VERSIONS
    if kind == "machine":
        return type(v) is str and v in MACHINES
    if kind in ("id", "word"):
        return is_id(v)
    if kind == "time":
        return is_time(v)
    if kind == "posint":
        return type(v) is int and v >= 1
    if kind == "bool":
        return type(v) is bool
    if kind == "ids":
        return (
            type(v) is list
            and all(is_id(x) for x in v)
            and len(set(v)) == len(v)
        )
    return False


def fail(messages):
    for m in messages:
        print(m, file=sys.stderr)
    print("FAILED: %d violation(s)" % len(messages), file=sys.stderr)
    sys.exit(1)


def unreadable():
    print("error: input not found or unreadable", file=sys.stderr)
    sys.exit(2)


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

# macOS の拡張 ACL の種類（`sys/acl.h` の `ACL_TYPE_EXTENDED`）。
ACL_TYPE_EXTENDED = 0x00000100


def unsafe_dir():
    print("error: the directory holding the input can be changed by others", file=sys.stderr)
    sys.exit(2)


def unsafe_file():
    print("error: the input can be changed by others", file=sys.stderr)
    sys.exit(2)


def only_mine(st, fd, on_error):
    """fstat の結果 `st` の実体（記述子 `fd`）が、持ち主が自分か root で group・other の書き込みのビットが無く、macOS では
    拡張の ACL が無いか。"""
    return st.st_uid in (os.geteuid(), 0) and not st.st_mode & 0o022 and not fd_has_acl(fd, on_error)


def fd_has_acl(fd, on_error):
    """macOS で、記述子 `fd` のディレクトリかファイルに拡張の ACL が付いているか（`acl_get_fd_np`。付いていなければ
    ENOENT）。確かめられなければ `on_error()`（終了コード 2）。macOS 以外は常に偽。"""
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
        on_error()
    ctypes.set_errno(0)
    acl = get(fd, ACL_TYPE_EXTENDED)
    if acl:
        libc.acl_free(acl)
        return True
    if ctypes.get_errno() == errno.ENOENT:
        return False
    on_error()


def read_path(path):
    """パスの記録を上限つきで読む。渡したパスを OS の規則で stat して（解決できなければ終了コード 2・通常のファイルで
    なければ 1）実体の身元を控え、リンクを解いた実体の親ディレクトリを開いて持ち、持ち主が自分か root で group・other の
    書き込みのビットが無く、macOS では拡張の ACL が無いことを確かめ（満たさなければ終了コード 2）、その記述子の直下の
    名前を lstat で通常のファイルと確かめてから、リンクをたどらず・待たずに開いて、開いた記述子の fstat で型と身元を
    もう一度確かめ、ファイル自体も同じ条件（持ち主・書き込みのビット・ACL。満たさなければ終了コード 2）を満たすときだけ
    読む（型を確かめてから開くまでの間に、名前を装置などへ差し替えられない。ディレクトリに書けない他人がファイルに書いて
    中身を変えることもできない）。"""
    try:
        st0 = os.stat(path)
    except OSError:
        unreadable()
    if not stat.S_ISREG(st0.st_mode):
        fail(["error: input is not a regular file"])
    real = os.path.realpath(path)
    parent = os.path.dirname(real) or "."
    try:
        try:
            parent_fd = os.open(parent, os.O_RDONLY | getattr(os, "O_DIRECTORY", 0))
        except PermissionError:
            # 読み取りの権限が無く検索の権限だけがある置き場は、検索だけの記述子で開く（名前の一覧は読まない）。
            if SEARCH_FLAGS is None:
                raise
            parent_fd = os.open(parent, SEARCH_FLAGS)
    except OSError:
        unreadable()
    try:
        try:
            st = os.fstat(parent_fd)
        except OSError:
            unreadable()
        if not only_mine(st, parent_fd, unsafe_dir):
            unsafe_dir()
        name = os.path.basename(real)
        try:
            st = os.stat(name, dir_fd=parent_fd, follow_symlinks=False)
        except OSError:
            unreadable()
        if not stat.S_ISREG(st.st_mode) or (st.st_dev, st.st_ino) != (st0.st_dev, st0.st_ino):
            unreadable()
        # 開く前にメタデータで持ち主と書き込みのビットを見る（読み取りの権限が無く開けないものも見落とさない）。
        if st.st_uid not in (os.geteuid(), 0) or st.st_mode & 0o022:
            unsafe_file()
        flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
        try:
            fd = os.open(name, flags, dir_fd=parent_fd)
        except OSError:
            unreadable()
    finally:
        os.close(parent_fd)
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode) or (st.st_dev, st.st_ino) != (st0.st_dev, st0.st_ino):
            unreadable()
        if not only_mine(st, fd, unsafe_file):
            unsafe_file()
        # 大きさは型・身元・権限を確かめてから見る（権限の 2 を、記録の違反の 1 より先に出す）。
        if st.st_size > MAX_BYTES:
            fail(["error: input too large"])
        chunks, total = [], 0
        while total <= MAX_BYTES:
            chunk = os.read(fd, MAX_BYTES + 1 - total)
            if not chunk:
                break
            chunks.append(chunk)
            total += len(chunk)
    except OSError:
        unreadable()
    finally:
        os.close(fd)
    return b"".join(chunks)


class Parser(argparse.ArgumentParser):
    def error(self, message):
        # argparse の既定は入力の語を含む文言を出すので、固定の文言に置き換える。
        print("usage: session-record-check.sh [--] <path> | --input-fd <n>", file=sys.stderr)
        sys.exit(2)


def main():
    ap = Parser(prog="session-record-check.sh")
    ap.add_argument("path", nargs="?")
    ap.add_argument("--input-fd", action="append")
    try:
        args = ap.parse_args(sys.argv[1:])
    except SystemExit as e:
        sys.exit(0 if e.code in (0, None) else 2)
    # `--input-fd` は 1 回だけ（重ねると最後の値だけが残り、先の入力を見ないため）。
    if (args.path is None) == (args.input_fd is None) or (args.input_fd is not None and len(args.input_fd) != 1):
        print("error: give exactly one of <path> or --input-fd <n>", file=sys.stderr)
        sys.exit(2)
    if args.input_fd is not None:
        # 記述子の番号は 3 以上の 10 進（0 は Python 本体を渡すヒアドキュメント、1・2 は出力）。値は出力に出さない。
        fd = args.input_fd[0]
        # 先頭のゼロは除いて桁数を見る（`0000000003` も 3）。9 桁までなら記述子の型に収まる。
        digits = fd.lstrip("0") if fd.isascii() and fd.isdigit() else None
        if digits is None or len(digits) > 9 or int(digits or "0") < 3:
            print("error: --input-fd needs a descriptor number of 3 or more", file=sys.stderr)
            sys.exit(2)
        fd = int(digits)
        # 呼び出し側が開いて渡した記述子（パイプでもよい）から終わりまで読む。通常のファイルかどうかは見ない。
        try:
            chunks, total = [], 0
            while total <= MAX_BYTES:
                chunk = os.read(fd, MAX_BYTES + 1 - total)
                if not chunk:
                    break
                chunks.append(chunk)
                total += len(chunk)
        except (OSError, OverflowError):
            print("error: input not found or unreadable", file=sys.stderr)
            sys.exit(2)
        raw = b"".join(chunks)
    else:
        raw = read_path(args.path)
    if len(raw) > MAX_BYTES:
        fail(["error: input too large"])
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        text = None
    if text is None or text.startswith("﻿"):
        fail(["error: input is not strict UTF-8 without BOM"])
    try:
        data = json.loads(text, object_pairs_hook=pairs_hook, parse_constant=bad_const, parse_int=bounded_int)
    except Dup:
        fail(["error: duplicate field"])
    except LongNumber:
        fail(["error: integer longer than %d digits" % MAX_INT_DIGITS])
    except (Const, ValueError, RecursionError):
        fail(["error: input is not valid JSON"])
    if type(data) is not dict:
        fail(["error: top level is not an object"])
    viol = []
    for name, kind in FIELDS.items():
        if name not in data:
            viol.append("error: field %s: missing" % name)
        elif not check(kind, data[name]):
            viol.append("error: field %s: invalid %s" % (name, kind))
        elif kind == "word" and data[name] not in WORD_VALUES[name]:
            viol.append("error: field %s: not in the value list" % name)
    extra = sum(1 for k in data if k not in FIELDS)
    if extra:
        viol.append("error: %d field(s) not in the table" % extra)
    if viol:
        fail(viol)
    print("ok: session record shape")


main()
PY
