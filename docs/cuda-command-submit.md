# CUDA の背後実装の投入（TASK-604）の所在と本リポの現状

TASK-604 の作業のうち、CUDA の背後実装の `CommandQueue` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-604。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_cuda.rs` の 1 ファイル | `crates/contract/src/backend_cuda.rs` |
| 口 | `CudaDevice` の `CommandQueue` の `create_encoder`・`submit` | `grep -n 'fn submit\|fn create_encoder' crates/contract/src/backend_cuda.rs` |
| cfg | feature `backend-cuda` かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |

## 記録先の集合と submit（1/5）

### create_encoder

- 記録先の識別子を払い出し、device の開いている集合に入れる。何も投入しない
- 投入せずに破棄した記録先は、集合から外れる
- 識別子が尽きたときは id 0 の記録先を返し、集合には入れない

### submit

検査の順と返す値:

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | 投入済みの表の回収 | 返す値なし |
| 2 | 空でない `wait` | `Unsupported { op: "submit(wait)", backend: Cuda }` |
| 3 | この device で開いていない記録先（別 device の記録先・投入済みの記録先・id 0） | `InvalidArgument` |
| 4 | 通し番号が尽きた | `BackendFailure { op: "submit" }` |
| 5 | event の記録の失敗 | `BackendFailure { op: "record_event" }` |
| - | 上のどれにも当たらない | 印 |

- 拒んだ・失敗した呼び出しは通し番号を消費しない
- 通し番号は device ごとに 1 から払い出す。印の世代は device の世代
- `submit` は完了を待たずに返す

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `the_first_sequence_is_one_and_a_failed_issue_does_not_consume_a_number` | 最初の番号は 1。失敗した払い出しは番号を消費しない |
| `an_exhausted_sequence_does_not_call_make` | 番号が尽きると記録を呼ばずに `BackendFailure` |
| `reclaim_stops_at_a_pending_head_and_moves_failures_aside` | 未完了の先頭で回収が止まり、失敗は別の集合へ移る |
| `claim_rejects_unknown_zero_and_duplicate_ids_without_changing_the_set` | 開いていない・0・重複は `InvalidArgument` で集合を変えない |
| `close_removes_an_open_id_and_ignores_unknown_ones` | 破棄で集合から外れ、無い id は何もしない |
| `a_nonempty_wait_is_unsupported` | 空の `wait` は通り、空でなければ `Unsupported` |
| `state_ex_distinguishes_pending_complete_failed_and_unissued` | 未完了・完了・失敗・払い出していない番号を区別する |
| `take_ready_keeps_pending_callbacks_and_releases_terminal_ones` | 終端の callback だけを外へ出し、未完了は残す |

### 完了の問合せ

- `poll`・`poll_ex` は投入済みの表を回収して答える。別 device・世代違いの印は `Lost`
- 失敗した列は `poll` で `Lost`、`poll_ex` で `RuntimeError`。払い出していない番号（0 を含む）は `poll` で `Lost`、`poll_ex` で `Unknown`
- `on_complete` は終端ならその場で、未完了なら登録して `submit`・`poll`・`poll_ex`・`on_complete` の中で終端と分かった時に、錠の外で 1 回呼ぶ

## 投入の完了の問い合わせ（2/5）

`CommandQueue::poll` は投入済みの表から 3 値で答える。待たない。

| 状況 | `poll` の値 |
| ---- | ----------- |
| 自分の印で未完了 | `Pending` |
| 自分の印で完了 | `Complete` |
| 回収済み | `Complete` |
| event の問い合わせの失敗 | `Lost` |
| 別 device の印・世代違いの印 | `Lost` |
| 払い出していない番号（0 を含む） | `Lost` |

- `poll_ex` はこの背後実装で上書きせず、共通の crate の既定の本体が `poll` の 3 値を写す
- 投入済みの表の回収は `submit`・`poll`・`on_complete` の中で行う
- `poll` は錠を放してから、終端になった登録済みの callback を呼ぶ
- 印の持ち主の照合は `check_token_owner` で行い、別 device は `DeviceMismatch`、世代違いは `DeviceLost`（印の世代）を返す

| 試験 | 確かめること |
| ---- | ------------ |
| `states_cover_pending_complete_failed_reclaimed_and_unissued` | 未完了・完了・失敗・回収済み・払い出していない番号の値 |
| `the_owner_check_rejects_foreign_and_stale_tokens` | 別 device と世代違いの印の照合の結果 |
| `a_stalled_head_stays_pending_even_if_the_group_reads_complete_afterwards` | 止まった先頭が `Pending` のままであること |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda`

今の値の補い:

- 1/5 の節の `poll_ex` の行（失敗した列は `RuntimeError`、払い出していない番号は `Unknown`）は、この段のあとは `poll` と同じく `Lost`
- 1/5 の節の試験の表の `state_ex_distinguishes_pending_complete_failed_and_unissued` は、この段で `states_cover_pending_complete_failed_reclaimed_and_unissued` に替わった

## 一括投入（3/5）

`submit_many` は複数の記録先を 1 回で投入し、印を 1 つ返す。検査の順と返す値は次のとおり。どれも何も投入せず、番号を消費しない。

| 順 | 入力 | 返す値 |
| -- | ---- | ------ |
| 1 | `after` の別 device の印 | `DeviceMismatch` |
| 1 | `after` の世代違いの印 | `DeviceLost`（印の世代） |
| 2 | 空の列 | `InvalidArgument` |
| 3 | 空でない `wait` | `Unsupported` |
| 4 | 開いていない記録先・重複を含む列 | `InvalidArgument`（開いている集合は変えない） |

- 検査の前に投入済みの表を回収する（回収は `submit`・`submit_many`・`poll`・`on_complete` の中で行う）
- 通れば全記録先を集合から外し、event を 1 つ記録して印を 1 つ返す。番号は 1 つだけ使う
- `after` は照合だけで、待ちは足さない（1 つの stream に順に積む）
- 通れば、錠を放してから終端になった登録済みの callback を呼ぶ（`submit` と同じ）

| 試験 | 確かめること |
| ---- | ------------ |
| `submit_many_checks_after_then_empty_then_wait` | `after`、空の列、`wait` の検査の順と値 |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda`

## device の要る試験（4/5）

device に触る試験を、すべて `#[ignore = "requires a CUDA device"]` 付きで足した。`--ignored` を付けたときだけ走る。

統合試験 `crates/contract/tests/backend_cuda_submit.rs`（feature `backend-cuda`）:

| 試験 | 確かめること |
| ---- | ------------ |
| `submit_returns_a_token_of_the_device_generation_without_waiting` | 印の世代が device の世代で、直後の `poll` が `Pending` か `Complete`、最後は `Complete` |
| `creating_and_dropping_encoders_submits_nothing` | 記録先を作って捨てたあとの最初の投入の番号が 1 |
| `submit_ex_with_an_empty_wait_returns_a_token_that_completes` | 空の `wait` の `submit_ex` が印を返し `Complete` になる |
| `foreign_encoders_and_a_nonempty_wait_are_rejected_without_consuming_a_sequence` | 別 device の記録先は `InvalidArgument`、空でない `wait` は `Unsupported`、番号を消費しない |
| `submit_many_returns_one_token_for_the_whole_list` | 3 つの記録先の一括投入が印を 1 つ返し、番号が 1 つ進んで `Complete` になる |
| `submit_many_rejects_bad_lists_without_consuming_a_sequence` | 空の列・別 device の `after`・別 device の記録先を含む列を拒み、番号を消費しない |
| `poll_of_a_foreign_or_unissued_token_is_lost` | 別 device の印と払い出していない番号の `poll` が `Lost` |

lib の `device_tests` に足した 2 本（`#[cfg(test)]` の数の口 `test_submitted_count`・`test_open_encoder_count` を使う）:

| 試験 | 確かめること |
| ---- | ------------ |
| `dropping_an_encoder_closes_it_and_submits_nothing` | 記録先を捨てると開いている数が戻り、投入は 0 回 |
| `rejected_submissions_do_not_change_the_submitted_count` | 拒まれた投入が投入の回数と開いている数を変えない |

確かめ方:

- `cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_submit` が `0 passed; 0 failed; 7 ignored` で通る
- `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` が `11 ignored` で通る

## 完了の条件の確かめ（5/5）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-604。ポインタのみ）。

時点のコミット: `371a82d`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 単体 | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` | 28 passed; 0 failed; 11 ignored、終了コード 0 |
| 2 | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_submit` | 0 passed; 0 failed; 7 ignored、終了コード 0 |
| 3 | 個数テスト | `cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count` | 1 passed、終了コード 0 |
| 4 | 公開 API | `make public-api-sdk-check` | `sdk_type_refs_total=0`、終了コード 0 |
| 5 | 依存の検査 | `make deps-check`、`grep -c '^\[\[approval\]\]' deps-approved.toml` | 終了コード 0、件数 5 |
| 6 | feature の組の clippy | `cargo clippy -p fandhe-silicon-contract --all-targets --features <組> -- -D warnings`（`backend-cuda`、`backend-cuda,native-blocking-wait`、`backend-cuda,fault-injection`） | 3 組とも終了コード 0 |
| 7 | CI | `gh run view 42475946787 --json conclusion,headSha,jobs`（main の push の run） | conclusion success、headSha `371a82d97296979a98969bbc84e0838b81bd7b9c`、`make verify (fmt + clippy + test)` success、`make verify + build-profiles (macos-latest)` success、`make deny (cargo-deny)` success |

(1) の出力。

```text
running 39 tests
test result: ok. 28 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out; finished in 0.01s
```

(2) の出力。

```text
running 7 tests
test result: ok. 0 passed; 0 failed; 7 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(3) の出力。

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
```

(4) の出力。

```text
record: commit=371a82d97296979a98969bbc84e0838b81bd7b9c documents=10 public_items_total=13838 sdk_type_refs_total=0 sdk_other_refs_total=0 common_declared_deps=0 common_chip_deps=0
```

(5) の出力。

```text
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
5
```

## request で得た device の dispatch を含む投入の device の要る試験（6/7）

門の口（`arm_gate`・`open_gate`）の所在は [cuda-fault-gate](cuda-fault-gate.md) を引く。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_freed_input_of_a_gated_dispatch_is_held_and_the_output_matches_the_cpu_reference` | `CudaDeviceProvider::request` で得た device の `compute`・`memory`・`queue`・`fault_hooks` | 64 語の入力を束縛した dispatch を記録して `submit` し、入力を `free` した直後は `pending_release_count` が `Some(1)`、`poll` が `Pending`。`open_gate` の後の `wait_blocking`（期限なし）が `Ok`、その後 `pending_release_count` が `Some(0)`。出力 256 バイトが CPU の参照（各値の `wrapping_mul(3).wrapping_add(7)`）とバイトで一致 |

| 項目 | 値 |
| ---- | -- |
| module | `requested_dispatch_device_tests`（`crates/contract/src/backend_cuda.rs`） |
| `cfg` | `#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]` |
| `#[ignore]` | `requires a CUDA device` |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait,test-support --lib backend_cuda::requested_dispatch_device_tests
```

1 件が `ignored` と数えられる。

## 完了の条件の確かめ（7/7）

記録の正は private spec 側にある（`TASK-604`。ポインタのみ）。

時点のコミット: `0d781e51`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `requested_dispatch_device_tests` の module の中の `#[test]`・`#[ignore` の行の数（awk と `grep -c`） | `#[test]` が 1、`#[ignore` が 1 |
| 2 | 試験の名前 | `git grep -n "fn a_freed_input_of_a_gated_dispatch_is_held_and_the_output_matches_the_cpu_reference" -- crates` | 下の出力 |
| 3 | device に触らない試験 | `cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait,test-support --lib backend_cuda::requested_dispatch_device_tests`、`cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count` | `0 passed; 0 failed; 1 ignored`、`1 passed; 0 failed; 0 ignored` |
| 4 | 依存 0・unsafe 0 | `git diff --stat fbe325e2..0d781e51 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/contract/tests/backend_cuda_unsafe_count.rs`、`git diff fbe325e2..0d781e51 -- crates/contract/src/backend_cuda.rs` の追加行の `unsafe` の語の数、`make deps-check` | diff は出力なし、0 行、`make deps-check` は終了コード 0 |
| 5 | 変えない本体 | `git diff --numstat fbe325e2..0d781e51 -- crates/contract/src/backend_cuda.rs` の 1・2 列目 | 追加 107、削除 0 |
| 6 | CI | `gh run view 47130131165 --json status,conclusion,headSha,jobs`（`0d781e51` の main の push の run）、`verify` のジョブのログの `requested_dispatch_device_tests` の行 | conclusion `success`、headSha `0d781e51eb896e976b9826d970e3cbcd9c7b005e`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success`。ログの行は下の出力 |

(4)・(5) の `fbe325e2` は、6/7 の 1 つ前のコミット。

(2) の出力。

```text
$ git grep -n "fn a_freed_input_of_a_gated_dispatch_is_held_and_the_output_matches_the_cpu_reference" -- crates
crates/contract/src/backend_cuda.rs:13553:    fn a_freed_input_of_a_gated_dispatch_is_held_and_the_output_matches_the_cpu_reference() {
```

(3) の出力。

```text
running 1 test
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 332 filtered out; finished in 0.00s

running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```

(6) の出力（`gh run view 47130131165 --job 144337248643 --log | grep 'requested_dispatch_device_tests' | sed 's/^.*Z //' | sort | uniq -c`）。

```text
      2 test backend_cuda::requested_dispatch_device_tests::a_freed_input_of_a_gated_dispatch_is_held_and_the_output_matches_the_cpu_reference ... ignored, requires a CUDA device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/5 | 記録先の集合と submit | #5184 |
| 2/5 | 投入の完了の問い合わせ | #5185 |
| 3/5 | 複数の記録先の一括投入 | #5186 |
| 4/5 | 投入の device の要る試験 | #5187 |
| 5/5 | 完了の条件の確かめ | #5188 |
| 6/7 | request で得た device の dispatch を含む投入の device の要る試験 | #20797 |
| 7/7 | 完了の条件の確かめ | #20798 |

## 今の値の補い（base 788d89a）

記録時点の表と既存の節は書き換えない。以下は base `788d89a` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 完了の callback を呼ぶ呼び出しの列 | `submit`・`poll`・`poll_ex`・`on_complete` → feature `fault-injection` のビルドでは `FaultHooks::simulate_device_lost` の 1 回目も、登録の世代が古い callback を `Lost` で呼ぶ | `grep -n 'take_stale' crates/contract/src/backend_cuda.rs` |
| 登録の callback の値 | 列の状態 → 登録の世代が駆動の読んだ世代より小さければ列の状態に関わらず `Lost` | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-cuda --lib backend_cuda::tests::take_ready` |

## 今の値の補い（base 1417dc5）

記録時点の表と既存の節は書き換えない。以下は base `1417dc5` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「完了の条件の確かめ（5/5）」の (1) の行と出力 | `28 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out` → `50 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out`（`running 61 tests`）。11 ignored は変わらない | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |

## 今の値の補い（base 70ab958）

記録時点の表と既存の節は書き換えない。以下は base `70ab958` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「完了の条件の確かめ（5/5）」の (1) の行と出力 | `50 passed; 0 failed; 11 ignored`（`running 61 tests`）→ `57 passed; 0 failed; 19 ignored; 0 measured; 13 filtered out`（`running 76 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |
| 「投入の完了の問い合わせ（2/5）」の節の `on_complete` の行（終端と分かった時に呼ぶ場所の列挙: `submit`・`poll`・`poll_ex`・`on_complete`） | その 4 つ → 登録している完了の callback を呼ぶ場所は、`submit`・`submit_many`・`poll`・`on_complete`（どれも `drive_callbacks` か `on_complete` 自身が呼ぶ）に加えて（`poll_ex` は `CommandQueue` の既定の本体が `poll` を 1 回呼ぶので、`poll` の経路に含まれる）、`Drop`（同期を確かめたら `take_ready` と同じ判定で呼ぶ）と `destroy`（登録している全部を待たずに `Lost` で呼ぶ）の経路にもある。feature `fault-injection` のビルドでは `FaultHooks::simulate_device_lost` の 1 回目も、登録の世代が古い callback を `Lost` で呼ぶ | `grep -n 'run_callbacks(\|drive_callbacks()' crates/contract/src/backend_cuda.rs`（`Drop` は 1302 行目、`destroy` は 1684 行目付近、`simulate_device_lost` は 1773 行目付近） |

## 今の値の補い（base 5b71dda）

記録時点の表と既存の節は書き換えない。以下は base `5b71dda` に対するこの変更の後の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「完了の条件の確かめ（5/5）」の (1) の行と出力 | `57 passed; 0 failed; 19 ignored`（`running 76 tests`）→ `80 passed; 0 failed; 24 ignored; 0 measured; 13 filtered out`（`running 104 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |

## 今の値の補い（base 90b8b4e）

記録時点の表と既存の節は書き換えない。以下は base `90b8b4e` に対するこの変更の後の今の値。所在は [cuda-copy-clear](cuda-copy-clear.md) の 2/3 の節（TASK-624）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「記録先の集合と submit（1/5）」の `submit` の表 | 記録したコピー・クリアの扱いの記述なし → 記録の後に元を `free` すると `InvalidArgument` で、投入の数と次の通し番号は変わらない。1 つの記録先の記録は記録の順に効く | `freeing_a_recorded_buffer_before_submit_rejects_the_submit`・`records_take_effect_in_record_order` |
| 「一括投入（3/5）」 | 記録したコピー・クリアの扱いの記述なし → 渡した記録先の順に効く | `submit_many_runs_each_encoder_in_the_given_order` |

## 今の値の補い（base 25769d1）

記録時点の表と既存の節は書き換えない。以下は base `25769d1` に対するこの変更の後の今の値。所在は [cuda-wait-blocking](cuda-wait-blocking.md) の 1/3 と 2/3 の節（TASK-606）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「一括投入（3/5）」の、投入済みの表を回収する場所の列挙（`submit`・`submit_many`・`poll`・`on_complete`） | その 4 つ → feature `native-blocking-wait` のビルドでは `wait_blocking` も、待つ前と待った後に投入済みの表を回収し、待った後に終端になった登録済みの callback を呼ぶ | `the_wait_releases_held_buffers_and_calls_registered_callbacks`（device の要る試験） |

## 今の値の補い（base 931ba492）

記録時点の表と既存の節は書き換えない。以下は base `931ba492` に対するこの変更の後の今の値。所在は [cuda-sticky-error](cuda-sticky-error.md) の 1/2 の節（TASK-194）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「記録先の集合と submit（1/5）」の順 5（event の記録の失敗） | `BackendFailure { op: "record_event" }` → sticky error は移した後の世代の `DeviceLost { generation }` で device をロストへ移す。ほかは `BackendFailure { op: "record_event" }` | `every_sticky_code_is_reported_with_its_own_name`・`a_non_sticky_error_keeps_the_device`（device の要る試験） |
| 「投入の完了の問い合わせ（2/5）」の event の問い合わせの失敗 | `Lost` → `Lost`。失敗が sticky error なら device をロストへ移す | `a_sticky_error_from_the_event_query_loses_the_device`（device の要る試験） |

## 今の値の補い（TASK-191 の追加）

記録時点の表と既存の節は書き換えない。以下は、明示の破棄で待っている完了の callback に渡す値を替えた後の値（説明は [cuda-device-drop](cuda-device-drop.md)）。

| 表の行 | 前の値 → 今の値 |
| ------ | --------------- |
| 「今の値の補い（base 70ab958）」の `on_complete` の行の `destroy` | 登録している全部を待たずに `Lost` で呼ぶ → `Cancelled` で呼ぶ。破棄の前にロストしていれば `Lost` |

## 今の値の補い（TASK-807 の追加）

記録時点の表と既存の節は書き換えない。以下は、グループの数をバッファから読む dispatch を足した後の値（説明は [dispatch-indirect](dispatch-indirect.md) の「CUDA の動き」）。

| 記録時点の行 | 前の値 → 今の値 |
| ------------ | --------------- |
| 「記録先の集合と submit（1/5）」の節の、`submit` が戻る時 | 完了を待たずに返す → 投入した仕事の全部の完了は今も待たない。`dispatch_indirect_ex` の記録があるときは、その記録ごとに、手前までに stream に積んだ仕事の完了を待ってグループの数を読む。`submit_many` も同じ |

## 記録先を後で別のスレッドから投入する試験（TASK-628）

記録を終えた `CommandEncoder` を持ち続け、後で別のスレッドへ移して `submit` する。下の表の後ろの 3 行は、投入の直後に求めるバッファの対応付け（[対応付けの操作](./buffer-map-ports.md)）の試験。カーネルは CUDA C の 1 本で、先頭の 50 語に `x[i] = x[i] * k + (i + 1)` を当てる。

| 試験 | GPU | 確かめること |
| ---- | --- | ------------ |
| `a_kept_encoder_runs_once_when_another_thread_submits_it` | 要る | 記録の後に別の投入が完了しても、投入の回数は 1、開いている記録先は 1、語は初期の値のまま。別のスレッドで投入して待つと、完了の callback に渡る値は `Complete` の 1 つだけで、投入の回数は 2、開いている記録先は 0、64 語が CPU の参照と一致する |
| `kept_encoders_take_effect_in_submission_order` | 要る | 同じバッファに書く 2 つの記録先を、記録と逆の順に別々のスレッドから投入すると、64 語が投入した順の参照と一致する |
| `the_types_of_a_deferred_submission_are_send_and_sync` | 要らない | `CudaDevice`・`PipelineHandle`・`BufferHandle`・`CommandEncoder`・`SubmitToken` が `Send + Sync` |
| `the_two_orders_have_different_references` | 要らない | 2 つの順の参照が、書く 50 語の全部で違う |
| `a_mapping_requested_after_submit_shows_the_last_submission` | 要る | 同じバッファに書く 2 つの投入の直後に `map_async` と、後の投入の `on_complete` を呼ぶ。先の投入が完了しても、門で止めた後の投入が `Pending` の間は、どちらの callback も呼ばれず、`mapped_range` は `InvalidArgument`。門を開けて待つと、`Ok(())` と `Complete` が 1 回ずつ届き、ビューの 64 語が両方を当てた参照と一致する。2 つの callback の順は見ない |
| `a_mapping_requested_after_submit_many_shows_every_encoder` | 要る | 2 つの記録先を `submit_many` で 1 回に投入したときの、上の行と同じこと（先の投入は無い） |
| `the_mapped_words_need_both_kernels` | 要らない | 両方を当てた参照が、初期の語・片方だけの参照と、書く 50 語の全部で違う |

| 項目 | 値 |
| ---- | -- |
| module | `backend_cuda::encoder_handoff_device_tests`（`crates/contract/src/backend_cuda/encoder_handoff_device_tests.rs`） |
| `cfg` | `#[cfg(all(test, feature = "native-blocking-wait"))]`。対応付けの GPU の要る 2 本は、feature `fault-injection` も要る |
| `#[ignore]` | GPU の要る 4 本に `requires a CUDA device` |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,fault-injection --lib backend_cuda::encoder_handoff_device_tests
```

GPU の無い環境では 3 件が通り、4 件が `ignored` と数えられる。
