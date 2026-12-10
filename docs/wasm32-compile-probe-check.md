# wasm32 のコンパイル試験の検査（TASK-239）の所在と本リポの現状

wasm32 向けの feature の組で、呼べない呼び出しがコンパイルで落ち、呼べる呼び出しが通ることを確かめる検査の所在と、
本リポの現状の事実をまとめる。

## 記録の所在

記録の正は private spec 側（`docs/spec/05-tasks.md` の TASK-239。ポインタのみ）。本文は転記しない
（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## wasm32 のコンパイル試験の検査と回帰テスト（1/4）

### 所在

| 物 | 場所 |
| -- | ---- |
| 検査の本体 | `scripts/wasm-compile-probe-check.sh`（`make wasm-compile-probe-check`） |
| 回帰テスト | `scripts/test-wasm-compile-probe-check.sh`（`make test-wasm-compile-probe-check`） |
| cargo の出力先 | `target/wasm-compile-probe`（リポジトリのファイルは変更しない） |

### wasm32 の組

`scripts/build-profiles.sh` の `WASM_SETS` のうち、背後実装の feature を含まない行（`WASM_SETS=(` の次の行。下の確かめ方の `grep` で出る 2 行目）の引用符の中身を組とする。本体は `build-profiles.sh` を読むだけで、
実行も source もしない。確かめ方: `grep -n -A1 '^WASM_SETS=(' scripts/build-profiles.sh | sed 's/ *#.*//'`。

### 試験の行

試験の表は本体の `probe_table` の 1 か所で、snippet は `snippet_<鍵>` の関数に 1 つずつ置く。行を足せる形になっている。

| 行 | wasm32 の組に足す feature | 期待 | 確かめ方 |
| -- | ------------------------ | ---- | -------- |
| `download_blocking` | なし | fail | `MemoryOps::download_blocking` を呼ぶ snippet が `error[E0599]` と識別子 `download_blocking` で落ちる |
| `wait_blocking` | なし | fail | `CommandQueue::wait_blocking` を呼ぶ snippet が `error[E0599]` と識別子 `wait_blocking` で落ちる |
| `nonblocking_readback` | なし | pass | `download_async` と `on_complete` を呼ぶ snippet が通る |
| `download_blocking_gate_open` | `native-blocking-wait` | pass | 1 行目と同じ snippet が通る（陽性対照） |
| `wait_blocking_gate_open` | `native-blocking-wait` | pass | 2 行目と同じ snippet が通る（陽性対照） |

手元の実行の出力は「確かめ方」の節（記録時点 `473b99b`）にある。

### 一時の crate と流し方

行ごとに `mktemp -d` の下へ一時の crate を作る。依存は `fandhe-silicon-contract`（`default-features = false` と組の feature）と
`fandhe-silicon-core`（feature なし）を path で指し、空の `[workspace]` を持ち、リポジトリの `Cargo.lock` を写して版を固定する。行を流す前に、リポジトリ本体の `Cargo.toml` に対して `cargo fetch --locked` を 1 回だけ流して依存を取得する（取得済みでない環境ではネットワークが要る。失敗は終了コード 2）。一時の crate では取得せず、写した `Cargo.lock` と `--offline` の check だけで流す。流すコマンドは
`cargo check --offline --manifest-path <一時の Cargo.toml> --target wasm32-unknown-unknown --target-dir target/wasm-compile-probe`。
`RUSTFLAGS` 系・`CARGO_TARGET_DIR`・`CARGO_BUILD_TARGET` は外して呼ぶ。確かめ方: `grep -n 'cargo check' scripts/wasm-compile-probe-check.sh`。

### 判定

- pass の行: cargo の終了コードが 0 なら ok。
- fail の行: 終了コードが 0 でなく、かつ出力に `error[<コード>]:` で始まり `` `<識別子>` `` を含む行があれば ok。終了コード 0・別のコード・別の識別子は ng。
- 出力に `may not be installed` があれば行を判定せず終了コード 2 で止める。

### 終了コードと出力

| 終了コード | 意味 |
| ---------- | ---- |
| 0 | 全行 ok |
| 1 | どれかの行が ng |
| 2 | 誤用・前提の不足（cargo が無い・wasm32 の target が無い）・読めない入力（注記の行が 0 行か 2 行以上・引用符が無い・組の文字が不正） |

標準出力は行ごとに `record: probe=<名前> target=wasm32-unknown-unknown features=<組> expect=<pass|fail> code=<コード|-> result=<ok|ng>`、
全行 ok なら最後に `wasm-compile-probe-check: all probes passed`。ng のときは標準エラーに cargo の `error` で始まる行と
`wasm-compile-probe-check: <n> probe(s) failed` を出す。

### native の側の対応

native の側では `crates/contract/src/cfg_gate_doctest.rs` の `DownloadBlockingGate`・`WaitBlockingGate`・`NonBlockingReadbackGate`
（TASK-233）が同じ 3 つの snippet を doctest として持つ。詳細は [feature-gate-compile-check](feature-gate-compile-check.md)。

## wasm-verify からの呼び出し（2/4）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換えた。以下の記録の `wasm-macos`・check 名 `wasm32 build + size + node (macos-latest)` は当時のジョブ名）

`scripts/wasm-verify.sh` が `scripts/wasm-compile-probe-check.sh` を引数なしで呼ぶ。呼ぶ位置は、contract の試験の wasm32 の型検査の後・`wasm/` の `cargo test` の前。
`wasm-verify.sh` は `set -euo pipefail` なので、本体が失敗すると `make wasm-verify` も失敗する。`ci.yml` の step は増やしていない。

| ジョブ（check 名） | runner | step | 本体が流れる位置 |
| ------------------ | ------ | ---- | ---------------- |
| `deny`（`make deny (cargo-deny)`） | `ubuntu-latest` | `make wasm-verify` | `wasm-verify.sh` の中 |
| `wasm-arm64`（`wasm32 build + size + node (ubuntu-24.04-arm)`） | `ubuntu-24.04-arm`（Linux arm64） | `make wasm-verify` | `wasm-verify.sh` の中 |

確かめ方: `grep -n 'wasm-compile-probe-check' scripts/wasm-verify.sh`

手元の実行（`origin/main` の `76e52b6` の上の作業ツリー）の `make wasm-verify`（終了コード 0）から抜いた行:

```text
record: probe=download_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
record: probe=wait_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
record: probe=nonblocking_readback target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=download_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
record: probe=wait_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
wasm-compile-probe-check: all probes passed
```

PR の CI の run `41412398011`（`8e4f92d`）の `make deny (cargo-deny)` と `wasm32 build + size + node (macos-latest)` の `make wasm-verify` の step のログにも、上と同じ `record:` の 5 行と `wasm-compile-probe-check: all probes passed` が出ている。

## CI への組み込み（3/4）

足したのは既存の `deny` ジョブの step 1 つで、ジョブ・make ターゲット・スクリプトは足していない（`ci-complete` の `needs` と check 名は変わらない）。step に `continue-on-error`・`|| true`・`if:` は付けていないので、回帰テストの失敗はそのまま `deny` ジョブの失敗になる。`wasm-macos` には足していない。本体は 2/4 のとおり `make wasm-verify` の中で流れる。

| ジョブ（check 名） | runner | step（make ターゲット） | 流すもの |
| ------------------ | ------ | ----------------------- | -------- |
| `deny`（`make deny (cargo-deny)`） | `ubuntu-latest` | `make test-wasm-compile-probe-check` | 回帰テスト（合成の `build-profiles.sh` と偽の cargo。実物の cargo とネットワークは使わない） |

確かめ方: `grep -n 'test-wasm-compile-probe-check' .github/workflows/ci.yml` と `make ci-frame-check`

手元の実行（`origin/main` の `8ec33a8` の上の作業ツリー）の `make test-wasm-compile-probe-check` の最終行:

```text
test-wasm-compile-probe-check: 23 passed, 0 failed
```

PR の CI の run `41414895973`（`fac357a`）の `make deny (cargo-deny)` の `make test-wasm-compile-probe-check` の step のログにも、上と同じ最終行が出ている。

## 完了の条件の確かめ（4/4）

1/4〜3/4 の検査・回帰テスト・`wasm-verify` からの呼び出し・CI への組み込みを、手元の実行と `main` の push の CI の出力で確かめた。結果の欄は出力をそのまま写している。

手元の実行は `origin/main` の `7129b17` の上の作業ツリー。CI は run `41416189346`（headSha `7129b1783631959aaf0c03ef0b35097b6a8c62d5`、conclusion `success`）のジョブ `make deny (cargo-deny)`（job `125180496225`）と `wasm32 build + size + node (macos-latest)`（job `125180496408`）。

| 確かめ | コマンド | 結果 |
| ------ | -------- | ---- |
| (1) 5 つの試験が記録の行と最終行を出す | `make wasm-compile-probe-check` | 下の (1) のブロック |
| (2) ゲートを開けた 2 つの試験が通る | 同上 | 下の (2) のブロック |
| (3) 検査が使う feature の組と、wasm 側に `native-blocking-wait` の記述が無いこと | `scripts/build-profiles.sh` の `WASM_SETS` の、背後実装の feature を含まない行を `grep -n` で出す（行末の注記で 1 行に決まる。注記は記録に写さない） と `git grep -c native-blocking-wait -- crates/wasm-abi wasm; echo "rc=$?"` | 下の (3) のブロック |
| (4) 回帰テスト | `make test-wasm-compile-probe-check` | 下の (4) のブロック |
| (5) main の push の CI | `gh run view --job <job> -R Fandhe-AI/fandhe-silicon --log` を `record: probe=`・`wasm-compile-probe-check: `・`test-wasm-compile-probe-check: ` で絞る | 下の (5) のブロック |
| (6) ゲートの型の所在 | `grep -n 'DownloadBlockingGate\|WaitBlockingGate\|NonBlockingReadbackGate' crates/contract/src/cfg_gate_doctest.rs` | 下の (6) のブロック（TASK-233 の試験。[feature-gate-compile-check.md](feature-gate-compile-check.md)） |
| (7) `crates`・`scripts/build-profiles.sh`・`wasm` の変更 | `git diff --stat 473b99b..HEAD -- crates scripts/build-profiles.sh wasm` | 出力なし |
| (8) 依存の変更 | `git diff --stat 473b99b..HEAD -- Cargo.lock deps-approved.toml wasm/Cargo.lock` | 出力なし |

(1)

```text
[wasm-compile-probe-check.sh] cargo check --target wasm32-unknown-unknown (probe=download_blocking features=contract-core,cpu-isa,cpu-ops)
record: probe=download_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
[wasm-compile-probe-check.sh] cargo check --target wasm32-unknown-unknown (probe=wait_blocking features=contract-core,cpu-isa,cpu-ops)
record: probe=wait_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
[wasm-compile-probe-check.sh] cargo check --target wasm32-unknown-unknown (probe=nonblocking_readback features=contract-core,cpu-isa,cpu-ops)
record: probe=nonblocking_readback target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
[wasm-compile-probe-check.sh] cargo check --target wasm32-unknown-unknown (probe=download_blocking_gate_open features=contract-core,cpu-isa,cpu-ops,native-blocking-wait)
record: probe=download_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
[wasm-compile-probe-check.sh] cargo check --target wasm32-unknown-unknown (probe=wait_blocking_gate_open features=contract-core,cpu-isa,cpu-ops,native-blocking-wait)
record: probe=wait_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
wasm-compile-probe-check: all probes passed
```

(2)

```text
record: probe=download_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
record: probe=wait_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
```

(3)

```text
52:  "contract-core,cpu-isa,cpu-ops"
rc=1
```

記録した時の出力。行末の注記は省いた（行番号は記録した時の base の値）。今の `scripts/build-profiles.sh` では、確かめ方の `grep` は `WASM_SETS=(` の行と、その次の組の行の 2 行を出す。

`git grep -c` の出力は無く、終了コードは 1。

(4)

```text
test-wasm-compile-probe-check: 23 passed, 0 failed
```

(5)

```text
== make deny (cargo-deny)（job 125180496225）
make deny (cargo-deny)	make wasm-verify	2026-11-02T08:53:07.0477322Z record: probe=download_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
make deny (cargo-deny)	make wasm-verify	2026-11-02T08:53:07.1203021Z record: probe=wait_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
make deny (cargo-deny)	make wasm-verify	2026-11-02T08:53:07.1846391Z record: probe=nonblocking_readback target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
make deny (cargo-deny)	make wasm-verify	2026-11-02T08:53:07.4578256Z record: probe=download_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
make deny (cargo-deny)	make wasm-verify	2026-11-02T08:53:07.5220618Z record: probe=wait_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
make deny (cargo-deny)	make wasm-verify	2026-11-02T08:53:07.5221196Z wasm-compile-probe-check: all probes passed
make deny (cargo-deny)	make test-wasm-compile-probe-check	2026-11-02T08:57:57.7323891Z test-wasm-compile-probe-check: 23 passed, 0 failed
== wasm32 build + size + node (macos-latest)（job 125180496408）
wasm32 build + size + node (macos-latest)	make wasm-verify	2026-11-02T08:53:08.4983230Z record: probe=download_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
wasm32 build + size + node (macos-latest)	make wasm-verify	2026-11-02T08:53:08.6480760Z record: probe=wait_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
wasm32 build + size + node (macos-latest)	make wasm-verify	2026-11-02T08:53:08.7862860Z record: probe=nonblocking_readback target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
wasm32 build + size + node (macos-latest)	make wasm-verify	2026-11-02T08:53:09.3300730Z record: probe=download_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
wasm32 build + size + node (macos-latest)	make wasm-verify	2026-11-02T08:53:09.4873260Z record: probe=wait_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
wasm32 build + size + node (macos-latest)	make wasm-verify	2026-11-02T08:53:09.4876360Z wasm-compile-probe-check: all probes passed
```

(6)

```text
37:pub struct DownloadBlockingGate;
49:pub struct WaitBlockingGate;
64:pub struct NonBlockingReadbackGate;
```

## 対応するテスト

`scripts/test-wasm-compile-probe-check.sh` は合成の `build-profiles.sh` と PATH の先頭に置く偽の cargo で判定を確かめる。
実物の cargo は流さず、リポジトリのファイルを変更しない。

| 場面 | 期待の終了コード | 見る出力 |
| ---- | ---------------- | -------- |
| `good` | 0 | `record:` の 5 行と `all probes passed` |
| `good-args` / `good-manifest` | - | cargo の引数（`--offline`・`--target`・`--manifest-path`・`--target-dir`、`--locked` なし）と一時の Cargo.toml の依存 |
| `env-unset` | 0 | `RUSTFLAGS`・`CARGO_TARGET_DIR` が cargo に渡らない |
| `fail-row-passes` / `fail-row-other-code` / `fail-row-other-ident` | 1 | fail の行が通る・別のコード・別の識別子で `result=ng` |
| `pass-row-fails` / `control-row-fails` | 1 | pass の行と陽性対照の行が落ちると `result=ng` |
| `no-target` | 2 | target が無い旨 |
| `note-zero` / `note-two` / `no-quote` / `bad-char` | 2 | 注記の行・引用符・文字の誤り（cargo を呼ばない） |
| `unknown-arg` / `missing-value` / `missing-path` | 2 | usage と読めない入力 |
| `no-cargo` | 2 | cargo が無い旨 |

## 確かめ方

```sh
make wasm-compile-probe-check
make test-wasm-compile-probe-check
```

記録時点のコミットは `473b99b` の上の作業ツリー。`make wasm-compile-probe-check` の出力:

```text
record: probe=download_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
record: probe=wait_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
record: probe=nonblocking_readback target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=download_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
record: probe=wait_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
wasm-compile-probe-check: all probes passed
```

`make test-wasm-compile-probe-check` の最終行:

```text
test-wasm-compile-probe-check: 23 passed, 0 failed
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | wasm32 のコンパイル試験の検査と回帰テスト | #3944 |
| 2/4 | wasm-verify からの呼び出し | #3945 |
| 3/4 | CI への組み込み | #3946 |
| 4/4 | 完了の条件の確かめ | #3947 |

親 Issue は #463。

## wasm32 の組の `Send`・`Sync` の行（TASK-553）

この節の行は、型が `Send + Sync` の境界を満たすことと、満たさない値を包む・trait を実装する呼び出しが `E0277` で落ちることを確かめる。

### 記録の所在

記録の正は private spec 側（`docs/spec/05-tasks.md` の TASK-553。ポインタのみ）。

### 試験の行と回帰テスト（1/2）

`scripts/wasm-compile-probe-check.sh` の試験の表に 6 行を足した。足す feature は 6 行とも無し（wasm32 の組そのまま）。

| 行 | wasm32 の組に足す feature | 期待 | 確かめ方 |
| -- | ------------------------- | ---- | -------- |
| `native_handle_send_sync` | なし | pass | `NativeDeviceHandle`・`DeviceOwnership`・`DeviceRequest` が `Send + Sync` の境界を満たし、`Arc` の値を包める snippet が通る |
| `native_handle_rejects_not_send` | なし | fail（`E0277`・`Rc<u8>`） | `NativeDeviceHandle::new` に `Rc<u8>` を渡す snippet が `error[E0277]` と `` `Rc<u8>` `` で落ちる |
| `encoder_closer_send_sync` | なし | pass | `__BackendEncoderCloser`・`__BackendSharedEncoderCloser` を実装した型で `CommandEncoder` を作る snippet が通る |
| `encoder_closer_rejects_not_send` | なし | fail（`E0277`・`Rc<()>`） | `Rc<()>` を持つ型に `__BackendEncoderCloser` を実装する snippet が `error[E0277]` と `` `Rc<()>` `` で落ちる |
| `shared_closer_rejects_not_sync` | なし | fail（`E0277`・`Cell<u32>`） | `Cell<u32>` を持つ型に `__BackendSharedEncoderCloser` を実装する snippet が `error[E0277]` と `` `Cell<u32>` `` で落ちる |
| `command_encoder_send_sync` | なし | pass | `CommandEncoder` が `Send + Sync` の境界を満たす snippet が通る |

試験の表は 11 行になった。TASK-239 の節の 5 行の表と `record:` の 5 行は記録時点の値で、補足はこの節に置く。native の側の所在は `crates/core/tests/encoder_send_sync.rs`（TASK-590）。native の側では、`NativeDeviceHandle::new`（`crates/core/src/device.rs`）と `__BackendEncoderCloser`・`__BackendSharedEncoderCloser`（`crates/core/src/execution/submit.rs`）の rustdoc の `compile_fail,E0277` が `Rc`・`Cell` を持つ型を拒むことを、`make verify` の doctest で確かめる（[contract-submit-types](contract-submit-types.md)）。

回帰テスト（`scripts/test-wasm-compile-probe-check.sh`）で足した場面:

| 場面 | 期待の終了コード | 見る出力 |
| ---- | ---------------- | -------- |
| `bound-other-type` | 1 | `shared_closer_rejects_not_sync` の行が `result=ng`、`1 probe(s) failed` |
| `bounds-relaxed` | 1 | `native_handle_send_sync`・`command_encoder_send_sync` の行、`5 probe(s) failed`、`all probes passed` が出ない |

手元の実行（ベース `b6c80bb` の上の作業ツリー）の `make wasm-compile-probe-check` の出力:

```text
record: probe=download_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
record: probe=wait_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
record: probe=nonblocking_readback target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=download_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
record: probe=wait_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
record: probe=native_handle_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=native_handle_rejects_not_send target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
record: probe=encoder_closer_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=encoder_closer_rejects_not_send target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
record: probe=shared_closer_rejects_not_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
record: probe=command_encoder_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
wasm-compile-probe-check: all probes passed
```

`make test-wasm-compile-probe-check` の最終行:

```text
test-wasm-compile-probe-check: 25 passed, 0 failed
```

### 完了の条件の確かめ（2/2）

1/2 の試験の行と回帰テストを、手元の実行と `main` の push の CI の出力で確かめた。結果の欄は出力をそのまま写している。

手元の実行は `origin/main` の `4a4a3e0` の上の作業ツリー。CI は run `41433953714`（headSha `4a4a3e04dcb803317e311aa77b4b76d597fa0adc`、conclusion `success`）のジョブ `make deny (cargo-deny)`（job `125239083058`）、`wasm32 build + size + node (macos-latest)`（job `125239082977`）、`make verify (fmt + clippy + test)`（job `125239083135`）。

| 確かめ | コマンド | 結果 |
| ------ | -------- | ---- |
| (1) `NativeDeviceHandle` の行 | `make wasm-compile-probe-check` | 下の (1) のブロック |
| (2) 記録先の後始末のフックの行 | 同上 | 下の (2) のブロック |
| (3) `CommandEncoder` の行 | 同上と `make wasm-verify` と `grep -n 'require_send_sync' crates/core/tests/encoder_send_sync.rs`（TASK-590 の試験の所在） | 下の (3) のブロック |
| (4) 型の定義の所在 | `grep -n -B1 'inner: Box<dyn Any + Send + Sync>\|pub fn new<T: Any + Send + Sync>' crates/core/src/device.rs` と `grep -n -B3 'pub trait __BackendEncoderCloser: Send + Sync\|pub trait __BackendSharedEncoderCloser: Send + Sync' crates/core/src/execution/submit.rs` | 下の (4) のブロック |
| (5) wasm32 向けのビルド | `make build-profiles; echo "rc=$?"` と、CI の verify ジョブのログを絞った行 | 下の (5) のブロック |
| (6) main の push の CI | `gh run view --job <job> -R Fandhe-AI/fandhe-silicon --log` を `record: probe=`・`wasm-compile-probe-check: `・`test-wasm-compile-probe-check: ` で絞る | 下の (6) のブロック |
| (7) `crates`・`scripts/build-profiles.sh`・`scripts/wasm-verify.sh`・`wasm`・`.github` の変更 | `git diff --stat b6c80bb 4a4a3e0 -- crates scripts/build-profiles.sh scripts/wasm-verify.sh wasm .github` | 出力なし |
| (8) 依存の変更 | `git diff --stat b6c80bb 4a4a3e0 -- Cargo.lock deps-approved.toml wasm/Cargo.lock` | 出力なし |

(1)

```text
record: probe=native_handle_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=native_handle_rejects_not_send target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
```

(2)

```text
record: probe=encoder_closer_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=encoder_closer_rejects_not_send target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
record: probe=shared_closer_rejects_not_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
```

(3)

```text
record: probe=command_encoder_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
[wasm-verify.sh] cargo check (crates/core tests, wasm32-unknown-unknown, default features)
9:fn require_send_sync<T: Send + Sync>() {}
19:    require_send_sync::<CommandEncoder>();
```

`make wasm-verify` の終了コードは 0。

(4)

```text
68-pub struct NativeDeviceHandle {
69:    inner: Box<dyn Any + Send + Sync>,
--
89-    /// ```
90:    pub fn new<T: Any + Send + Sync>(value: T) -> Self {
128-/// ```
129-#[doc(hidden)]
130-#[allow(non_camel_case_types)]
131:pub trait __BackendEncoderCloser: Send + Sync {
--
161-/// ```
162-#[doc(hidden)]
163-#[allow(non_camel_case_types)]
164:pub trait __BackendSharedEncoderCloser: Send + Sync {
```

(5)

手元の `make build-profiles` の終了コード:

```text
rc=0
```

CI の `make verify (fmt + clippy + test)` のログから絞った行:

```text
== make verify (fmt + clippy + test)（job 125239083135）
2026-11-02T11:09:32.6829936Z [build-profiles.sh] cargo check -p fandhe-silicon-contract --target wasm32-unknown-unknown --no-default-features --features contract-core,cpu-isa,cpu-ops
2026-11-02T11:09:33.5908563Z [build-profiles.sh] wasm-abi scalar: cargo build -p fandhe-silicon-wasm-abi --target wasm32-unknown-unknown --release --locked --target-dir /home/runner/work/fandhe-silicon/fandhe-silicon/target
2026-11-02T11:09:35.2200029Z [build-profiles.sh] wasm-abi simd128: cargo build -p fandhe-silicon-wasm-abi --target wasm32-unknown-unknown --release --locked --target-dir /home/runner/work/fandhe-silicon/fandhe-silicon/target/wasm32-simd128
```

(6)

```text
== make deny (cargo-deny)（job 125239083058）
2026-11-02T11:06:28.9512315Z record: probe=download_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
2026-11-02T11:06:29.0133748Z record: probe=wait_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
2026-11-02T11:06:29.0678112Z record: probe=nonblocking_readback target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
2026-11-02T11:06:29.3334963Z record: probe=download_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
2026-11-02T11:06:29.3865399Z record: probe=wait_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
2026-11-02T11:06:29.4383517Z record: probe=native_handle_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
2026-11-02T11:06:29.5121768Z record: probe=native_handle_rejects_not_send target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
2026-11-02T11:06:29.5640210Z record: probe=encoder_closer_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
2026-11-02T11:06:29.6201389Z record: probe=encoder_closer_rejects_not_send target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
2026-11-02T11:06:29.6777737Z record: probe=shared_closer_rejects_not_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
2026-11-02T11:06:29.7278154Z record: probe=command_encoder_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
2026-11-02T11:06:29.7278845Z wasm-compile-probe-check: all probes passed
2026-11-02T11:11:15.0870188Z test-wasm-compile-probe-check: 25 passed, 0 failed
== wasm32 build + size + node (macos-latest)（job 125239082977）
2026-11-02T11:06:04.9590540Z record: probe=download_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
2026-11-02T11:06:05.2339710Z record: probe=wait_blocking target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0599 result=ok
2026-11-02T11:06:05.4305270Z record: probe=nonblocking_readback target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
2026-11-02T11:06:06.2751550Z record: probe=download_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
2026-11-02T11:06:06.4484520Z record: probe=wait_blocking_gate_open target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,native-blocking-wait expect=pass code=- result=ok
2026-11-02T11:06:06.6098650Z record: probe=native_handle_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
2026-11-02T11:06:06.8084870Z record: probe=native_handle_rejects_not_send target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
2026-11-02T11:06:06.9806120Z record: probe=encoder_closer_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
2026-11-02T11:06:07.2279810Z record: probe=encoder_closer_rejects_not_send target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
2026-11-02T11:06:07.4411340Z record: probe=shared_closer_rejects_not_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=fail code=E0277 result=ok
2026-11-02T11:06:07.6219810Z record: probe=command_encoder_send_sync target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
2026-11-02T11:06:07.6299740Z wasm-compile-probe-check: all probes passed
```

回帰テストは `deny` のジョブだけが流すので、`wasm-macos` のログには回帰テストの最終行が無い。

手元の `make test-wasm-compile-probe-check` の最終行:

```text
test-wasm-compile-probe-check: 25 passed, 0 failed
```

### 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | wasm32 のコンパイル試験に `Send`・`Sync` の行を足す | #7736 |
| 2/2 | 完了の条件の確かめ | #7737 |

親 Issue は #1166。

## 検査の関数とハッシュの関数の行（TASK-479 の 1/2）

この節の行は、`crates/core` の検査の 3 関数とハッシュの 2 関数を wasm32 の組 4 つで `cargo check` する。

### 5 つの関数の所在

| 関数 | 定義のファイル | 公開のパス |
| ---- | -------------- | ---------- |
| `validate_operands` | `crates/core/src/execution/operand_check.rs` | `fandhe_silicon_core::execution` |
| `validate_declared_operands` | `crates/core/src/execution/declared_check.rs` | `fandhe_silicon_core::execution` |
| `validate_dispatch_operands` | `crates/core/src/execution/dispatch_check.rs` | `fandhe_silicon_core::execution` |
| `sha256_bytes` | `crates/core/src/hash.rs` | `fandhe_silicon_core::hash` |
| `sha256_u64` | `crates/core/src/hash.rs` | `fandhe_silicon_core::hash` |

確かめ方（基準は `11763c52`）:

```sh
git grep -n -E 'pub fn (validate_operands|validate_declared_operands|validate_dispatch_operands|sha256_bytes|sha256_u64)\b' -- crates/core/src
git grep -n 'pub use' -- crates/core/src/execution.rs
```

5 つの関数は cfg・feature の裏に無い。

```sh
git grep -n 'cfg' -- crates/core/src/hash.rs
git grep -n 'cfg' -- crates/core/src/execution/operand_check.rs crates/core/src/execution/declared_check.rs crates/core/src/execution/dispatch_check.rs
git grep -n -B1 -E '^pub mod (execution|hash);' -- crates/core/src/lib.rs
```

1 つ目は 0 件。2 つ目は各ファイルの末尾の `#[cfg(test)]` の 3 件だけ。3 つ目は `pub mod execution;`・`pub mod hash;` に cfg が付いていない。

### 足した 4 行

| 行 | wasm32 の組に足す feature | 期待 | 確かめ方 |
| -- | ------------------------- | ---- | -------- |
| `validation_and_hash_cpu_only` | なし | pass | 5 つの関数を 1 回ずつ呼ぶ snippet（`snippet_validation_hash`）が通る |
| `validation_and_hash_backend_metal` | `backend-metal` | pass | 同上 |
| `validation_and_hash_backend_vulkan` | `backend-vulkan` | pass | 同上 |
| `validation_and_hash_backend_cuda` | `backend-cuda` | pass | 同上 |

試験の表は 15 行になった。TASK-239 の節の「試験の行」の表（5 行）と TASK-553 の節の表は記録時点の値で、この 4 行の表はこの節に置く。

### 回帰テストの場面

| 場面 | 見るもの |
| ---- | -------- |
| `good` | 足した 4 行の `record:`（`result=ok`） |
| `good-manifest-validation-hash` | 一時の Cargo.toml の contract の feature が `backend-metal`・`backend-vulkan`・`backend-cuda` を足した組になる |
| `validation-hash-row-fails` | 足した行が失敗すると `result=ng` と終了コード 1 になる |

### 確かめ

`make wasm-compile-probe-check`（基準は `11763c52`）の足した 4 行と末尾:

```text
record: probe=validation_and_hash_cpu_only target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=validation_and_hash_backend_metal target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,backend-metal expect=pass code=- result=ok
record: probe=validation_and_hash_backend_vulkan target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,backend-vulkan expect=pass code=- result=ok
record: probe=validation_and_hash_backend_cuda target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,backend-cuda expect=pass code=- result=ok
wasm-compile-probe-check: all probes passed
```

`make test-wasm-compile-probe-check` の最終行:

```text
test-wasm-compile-probe-check: 31 passed, 0 failed
```

### 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | wasm32 のコンパイル試験に検査の関数とハッシュの関数を呼ぶ行を足す | #13993 |
| 2/2 | 完了の条件の確かめ | #13994 |

親 Issue は #1210。

## 完了の条件の確かめ（TASK-479 の 2/2）

private spec 側の記録に従う（ポインタ: `docs/spec` の TASK-479）。この節は #13994 の確かめで、1/2 の試験の行を CI の出力から引いた。

時点のコミットは 1/2 の squash の `170e6d558a92a9ff28af7d0710ce96f2ca529fb6`（PR #21994）。CI は、これを祖先に持つ main の push の run `48430554474`（`ci.yml`、headSha `c9cb6ec53c19bee62fc69d1b162e6e0438621376`、conclusion `success`）。ジョブは `make deny (cargo-deny)`（job `148758804500`）と `wasm32 build + size + node (ubuntu-24.04-arm)`（job `148758804710`）。以下の `S` は時点のコミット。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 5 つの関数の所在と `hash.rs` の `cfg` | `git grep -n` | 5 行・`cfg` は 0 件 |
| (2) | 足した 4 行の宣言 | `probe_table` の行を `grep -n` | 4 行（50〜53 行目） |
| (3) | CI の `make wasm-verify` の段の 4 行と末尾 | 2 ジョブのログを段で絞る | 各ジョブで 4 行とも `result=ok`・末尾 `all probes passed`。`record: probe=` は 15 行、`result=ng` は 0 行 |
| (4) | 回帰テスト | `make deny` のジョブの段 `make test-wasm-compile-probe-check` の最終行 | `31 passed, 0 failed` |
| (5) | 依存・製品のコード・CI の定義の差と `unsafe` | `git diff --stat` と `git diff -U0` | 差は出力なし・`unsafe` は 0 |
| (6) | ジョブの環境 | `Set up job` の段の `Image:` の行と `runs-on:` | deny は `ubuntu-latest`（`ubuntu-26.04`）、wasm32 は `ubuntu-24.04-arm`（`ubuntu-24.04-arm`） |

`wasm-arm64` のジョブでは `make test-wasm-compile-probe-check` の段は流れない。(4) は deny のジョブだけの値。

### (1) 5 つの関数の所在

```console
$ git grep -n -E "pub fn (validate_operands|validate_declared_operands|validate_dispatch_operands|sha256_bytes|sha256_u64)" "$S" -- crates/core/src
170e6d558a92a9ff28af7d0710ce96f2ca529fb6:crates/core/src/execution/declared_check.rs:23:pub fn validate_declared_operands(
170e6d558a92a9ff28af7d0710ce96f2ca529fb6:crates/core/src/execution/dispatch_check.rs:66:pub fn validate_dispatch_operands<F>(
170e6d558a92a9ff28af7d0710ce96f2ca529fb6:crates/core/src/execution/operand_check.rs:23:pub fn validate_operands<F>(
170e6d558a92a9ff28af7d0710ce96f2ca529fb6:crates/core/src/hash.rs:77:pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
170e6d558a92a9ff28af7d0710ce96f2ca529fb6:crates/core/src/hash.rs:107:pub fn sha256_u64(data: &[u8]) -> u64 {
$ git grep -n cfg "$S" -- crates/core/src/hash.rs | wc -l
0
```

### (2) 足した 4 行の宣言

```console
$ git show "${S}:scripts/wasm-compile-probe-check.sh" | grep -n 'validation_and_hash'
50:validation_and_hash_cpu_only|-|pass|-|-|validation_hash
51:validation_and_hash_backend_metal|backend-metal|pass|-|-|validation_hash
52:validation_and_hash_backend_vulkan|backend-vulkan|pass|-|-|validation_hash
53:validation_and_hash_backend_cuda|backend-cuda|pass|-|-|validation_hash
```

### (3) CI の `make wasm-verify` の段

ログの行頭の時刻を除いて写している。

```console
$ gh run view 48430554474 --job 148758804500 --log | awk -F'\t' '$2=="make wasm-verify"' | grep -E 'record: probe=validation_and_hash|wasm-compile-probe-check: all probes passed' | cut -f3
== make deny (cargo-deny)（job 148758804500）
record: probe=validation_and_hash_cpu_only target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=validation_and_hash_backend_metal target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,backend-metal expect=pass code=- result=ok
record: probe=validation_and_hash_backend_vulkan target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,backend-vulkan expect=pass code=- result=ok
record: probe=validation_and_hash_backend_cuda target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,backend-cuda expect=pass code=- result=ok
wasm-compile-probe-check: all probes passed
$ gh run view 48430554474 --job 148758804710 --log | awk -F'\t' '$2=="make wasm-verify"' | grep -E 'record: probe=validation_and_hash|wasm-compile-probe-check: all probes passed' | cut -f3
== wasm32 build + size + node (ubuntu-24.04-arm)（job 148758804710）
record: probe=validation_and_hash_cpu_only target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops expect=pass code=- result=ok
record: probe=validation_and_hash_backend_metal target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,backend-metal expect=pass code=- result=ok
record: probe=validation_and_hash_backend_vulkan target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,backend-vulkan expect=pass code=- result=ok
record: probe=validation_and_hash_backend_cuda target=wasm32-unknown-unknown features=contract-core,cpu-isa,cpu-ops,backend-cuda expect=pass code=- result=ok
wasm-compile-probe-check: all probes passed
```

`==` の行は見出しで、ログの行ではない。同じ段の件数（各ジョブ）:

```console
$ ... | grep -c 'record: probe='
15
$ ... | grep -c 'result=ng'
0
```

### (4) 回帰テスト

```console
$ gh run view 48430554474 --job 148758804500 --log | awk -F'\t' '$2=="make test-wasm-compile-probe-check"' | tail -1 | cut -f3
test-wasm-compile-probe-check: 31 passed, 0 failed
```

### (5) 依存・製品のコード・CI の定義の差

```console
$ git diff --stat "${S}^" "$S" -- Cargo.lock deps-approved.toml crates wasm .github scripts/wasm-verify.sh scripts/build-profiles.sh
$ git diff -U0 "${S}^" "$S" | grep '^+' | grep -v '^+++ ' | grep -c unsafe
0
```

### (6) ジョブの環境

```console
$ git show "${S}:.github/workflows/ci.yml" | grep -n 'runs-on:'
84:    runs-on: ubuntu-latest
164:    runs-on: ubuntu-latest
250:    runs-on: macos-latest
289:    runs-on: ubuntu-latest
374:    runs-on: ubuntu-latest
594:    runs-on: ubuntu-24.04-arm
709:    runs-on: macos-latest
759:    runs-on: ubuntu-latest
787:    runs-on: ubuntu-latest
$ gh run view 48430554474 --job <job> --log | awk -F'\t' '$2=="Set up job"' | grep 'Image:' | cut -f3
Image: ubuntu-26.04          # job 148758804500
Image: ubuntu-24.04-arm      # job 148758804710
```
