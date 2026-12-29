# 投入まわりの公開の型と `CommandQueue`（TASK-588）の所在と本リポの現状

TASK-588 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-588。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 公開に足した名前

| 名前 | 場所 | 種類 |
| ---- | ---- | ---- |
| `SubmitToken` | `crates/core/src/execution/submit.rs`（`execution` から公開） | 構造体（`#[non_exhaustive]`。`generation`・`sequence` が公開、device の識別子は非公開） |
| `GpuTiming` | 同上 | enum（`#[non_exhaustive]`。`Eq` は持たない） |
| `CommandEncoder` | 同上 | 構造体（フィールド非公開。`Clone` なし。`Drop` で背後実装の hook の `close`。`Send + Sync`） |
| `CommandQueue` | 同上 | trait |
| `ImportedSemaphoreHandle` | `crates/core/src/execution.rs` | 構造体（非公開の `id` だけ） |
| `__BackendEncoderCloser`・`__BackendSharedEncoderCloser` | `submit.rs`（`#[doc(hidden)]`） | 背後実装向けの hook の trait。共有する版は feature `graphics` の `RenderEncoder` も使う（[graphics-types-supplements.md](graphics-types-supplements.md)） |

`ImportedSemaphoreHandle` の定義を `execution` の直下に置くのは、公開 API の検査（`scripts/public-api-webgpu-check.sh`）が定義のパスを `execution` の中に限るため。

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `create_encoder` | `Result` でなく `CommandEncoder` を返す。必須のメソッドは `create_encoder`・`submit`・`submit_many`・`submit_with_residency_sets`・`poll`・`on_complete` | `crates/core/tests/submit_types.rs` |
| `on_complete` | native では callback に `Send` を要求し、`target_arch = "wasm32"` では外す | 同上、wasm32 向けのビルド |
| 既定の本体 | `poll_ex`（`poll` の 3 値を写す）・`submit_ex`・`submit_exportable`（`submit` に委ねる）・`gpu_timing`（`Unavailable`） | 同上（呼べることまで） |
| feature | `wait_blocking` は `native-blocking-wait`、`submit_exportable` は `ext-interop` の裏。`ext-interop` は `core` にも置き、`contract` の同名 feature が転送する | `crates/core/Cargo.toml`、`crates/contract/Cargo.toml`、`make core-deps-check` |
| 範囲の外 | `dispatch` 系・束縛の検査は本書の範囲に含まれない。`Device` は `queue(&self) -> &dyn CommandQueue` を持ち、投入の窓口を取り出せる | `crates/core/src/device.rs` |
| 一括投入 | `submit_many(Vec<CommandEncoder>, &[SubmitToken], &[ImportedSemaphoreHandle])` を足した（TASK-592）。既定の本体を持たない必須のメソッドで、共通の crate は宣言だけを持つ | `crates/core/tests/submit_types.rs`（`dyn CommandQueue` 越しに呼べることまで） |
| 常駐の集合を付ける投入 | `submit_with_residency_sets(Vec<CommandEncoder>, &[SubmitToken], &[ImportedSemaphoreHandle], &[&ResidencySetHandle])`（TASK-1826）。既定の本体を持たない必須のメソッド。詳しくは [memory-residency](memory-residency.md) | `crates/core/tests/memory_residency.rs` |
| `Device::queue` | `Device` の必須のメソッドとして `queue(&self) -> &dyn CommandQueue` を足した（TASK-592）。既定の本体は無い | `crates/core/tests/device_trait_shape.rs`（`device_exposes_the_command_queue`） |
| 追加の queue | `Device::create_queue(&QueueDescriptor)` は、device を借りる `Box<dyn CommandQueue>` を返す（TASK-326 のポインタ）。既定の本体は `Unsupported { op: "create_queue", backend }`。記述子は欄を持たない。厳しい旗 `STRICT_WEBGPU_COMPLIANCE` の包みは、鍵 `cap:MULTI_QUEUE` に照らして `Unsupported`。Metal の振る舞いは [metal-multi-queue](metal-multi-queue.md) | `crates/core/tests/device_trait_shape.rs`（`create_queue_is_unsupported_by_default`）・`crates/core/tests/added_queue.rs`（包む型の転送） |
| 記録先の識別子の源 | 背後実装向けの隠した口 `__backend_next_encoder_id() -> Option<u64>` を足した（1 から、背後実装・device をまたいで重ならず、0 を返さず、尽きたら `None`） | `crates/core/tests/submit_types.rs`（`backend_encoder_ids_are_unique_and_never_zero_across_threads`） |
| 外部依存 | 足していない（`Cargo.lock`・`deps-approved.toml` は変更なし） | `make deps-check` |

## 対応するテスト

| テスト | 内容 |
| ------ | ---- |
| `crates/core/tests/submit_types.rs` | ダミーの queue、`dyn CommandQueue`、`CommandEncoder` の `Send + Sync`・`Clone` なし・`Drop` と `__backend_disarm_closer`、`SubmitToken`・`GpuTiming` の derive、feature ごとのメソッド |
| `crates/core/tests/poll_ex_default.rs` | `poll_ex` を上書きしない queue で `poll` の `Pending`・`Complete`・`Lost` が対応する `CompletionStateEx` に写り、`RuntimeError`・`Unknown` が出ないこと（TASK-270） |
| `crates/core/tests/submit_default_impls.rs`（`submit_ex`） | `RetryPolicy` の両方の値で、内側の `submit` がちょうど 1 回呼ばれ `Ok`・`Err` をそのまま返すこと（TASK-589。`fault-injection` の裏） |
| `crates/core/tests/submit_default_impls.rs`（`submit_exportable`） | `exportable` の真・偽の両方で、内側の `submit` が 1 回呼ばれ戻り値をそのまま返すこと（TASK-589。`fault-injection` と `ext-interop` の裏） |
| `crates/core/tests/gpu_timing_default.rs` | `gpu_timing` を上書きしない queue がどの印でも `GpuTiming::Unavailable` を返すこと（TASK-589） |
| `SubmitToken`・`CommandEncoder`・`CommandQueue::on_complete` の rustdoc（`compile_fail`） | 外からの構造体式の構築、`Clone`、native で `Send` でない callback が拒まれること |
| `CommandQueue::submit` の rustdoc（`compile_fail,E0382`） | `submit` に渡した `CommandEncoder` の変数を再び使うと所有権の移動のエラーになること（TASK-590） |
| `CommandEncoder` の rustdoc（`compile_fail`） | `Send + Sync` でない型（`Rc<()>`）が同じ境界で拒まれること。`Send + Sync` を確かめる検査が外れると落ちることの陽性対照（TASK-590） |
| `CommandEncoder` の rustdoc（`compile_fail,E0106`） | 寿命の引数を持つ `ConstantBinding` を寿命の指定の無い構造体の欄に置くと拒まれること。`CommandEncoder` が寿命の引数を持たないことの対照（TASK-772） |
| `crates/core/tests/encoder_send_sync.rs` | `CommandEncoder` が `Send + Sync` の境界を満たすこと、別スレッドへ移せること、複数スレッドから共有参照できること（TASK-590。スレッドを使う部分は wasm32 を除く） |

`__BackendEncoderCloser` は `Rc` を持つ型で、`__BackendSharedEncoderCloser` は `Cell` を持つ型で実装できない（各 trait の rustdoc の `compile_fail,E0277`。`Arc`・`Mutex` を持つ型の通る例と対）。`NativeDeviceHandle::new` に `Rc` を渡せないことも `device.rs` の rustdoc の `compile_fail,E0277` で確かめる。wasm32 の組で同じ境界を確かめる行は [wasm32-compile-probe-check](wasm32-compile-probe-check.md) の TASK-553 の節にある。

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --all-features
cargo test -p fandhe-silicon-core --no-default-features
cargo build -p fandhe-silicon-core --target wasm32-unknown-unknown
make verify && make check && make deny
make public-api-check && make public-name-check && make public-api-webgpu-check && make core-deps-check
```

## 今の値の補い（base 2b3b38b）

「所在」の表の `CommandQueue` の「必須のメソッドは …」の行は記録時点の値で、書き換えない。今は `CommandQueue` に、必須の `max_buffer_bytes` と、既定の本体を持つ `dispatch_checked` が足されている（[dispatch-checked-default.md](dispatch-checked-default.md)、TASK-569）。

## device 全体の値を集める関数（TASK-1879）

`crates/core/src/execution/device_wide.rs` の 3 つの関数を `execution` から公開する。

| 関数 | 動き |
| ---- | ---- |
| `fold_device_poll` | 完了の値の列を 1 つにする。`Pending` と `Lost` が混ざると `Pending` を返す。空の列は `Complete` |
| `fold_instance_poll` | device ごとの値の列を同じ順位で 1 つにする。空の列は `Complete` |
| `wait_each` | 要素を渡された順に閉包で待つ。2 つ目が `Timeout` を返すと、その値を返して 3 つ目を呼ばない |

`wait_each` だけは feature `native-blocking-wait` の裏にある。各関数の rustdoc の例で動きを確かめる。

```bash
cargo test -p fandhe-silicon-core --doc --all-features
```

## Device の全体の確かめと待ちの操作（TASK-1879）

`Device` に、device が持つ投入全体についての操作を 2 つ足す。どちらも既定の本体を持つ。

| 操作 | 既定の本体 |
| ---- | ---------- |
| `Device::poll_device` | `CompletionStateEx::Unknown` を返す |
| `Device::wait_device` | `ContractError::Unsupported` を返す。feature `native-blocking-wait` の裏にある |

包む型 `ScopedDevice` と、契約の crate の試験用の包みは、2 つの操作を中の device へ 1 回だけ渡す。転送は既存の試験 `every_declared_method_is_forwarded` と `the_probe_forwards_every_method_of_the_traits` が確かめる。`poll_device` の既定の本体は rustdoc の例で確かめる。

```bash
cargo test -p fandhe-silicon-core --doc --all-features
```

## 集める関数と待ちの関数の試験（TASK-1879）

試験は `crates/core/tests/device_wide_rules.rs` にある。公開 API だけで次の動きを確かめる。

| 対象 | 確かめる動き |
| ---- | ------------ |
| `fold_device_poll` | 空の列と全部 `Complete` の列は `Complete`。順位の 4 段（`Pending` が `Lost` に勝つ、`Lost` が `Unknown` と `RuntimeError` に勝つ、`Unknown` が `RuntimeError` に勝つ、`RuntimeError` が `Complete` に勝つ）を 1 つずつ。並びを逆にしても同じ値 |
| `fold_instance_poll` | 空の列は `Complete`。device ごとの値の列も同じ順位で、`fold_device_poll` の同じ列と同じ値 |
| `wait_each` | 全部 `Ok` なら各要素を 1 回ずつ渡された順に呼ぶ。`Timeout` と `DeviceLost` は受けた時点で返し、後の要素を呼ばない。ほかの失敗は最初の 1 つを覚えて全部を呼んだ後に返す。`None` は `None` のまま、`Some(Duration::ZERO)` は同じ値で渡す。`Some(d)` では渡す残りが `d` 以下で、後の呼び出しほど小さいか等しい。空の列は `Ok(())` で 1 回も呼ばない |

`wait_each` の試験は feature `native-blocking-wait` の裏にある。時刻に依って揺れる期待は置かない。

```bash
cargo test -p fandhe-silicon-core --test device_wide_rules
cargo test -p fandhe-silicon-core --test device_wide_rules --all-features
```

## Device の全体の操作の試験（TASK-1879）

試験は `crates/core/tests/device_wide_device.rs` にある。ファイルの中だけの最小の device、試験用の device、`__backend_scoped` で包んだ device を、公開のパスだけで確かめる。

| 対象 | 確かめる動き |
| ---- | ------------ |
| 最小の device の `poll_device` | 上書きしなければ `Unknown`。2 種の背後実装の値で確かめる |
| 最小の device の `wait_device` | 上書きしなければ `Unsupported`。`op` は `wait_device`、`backend` はその device の `backend()` の値。`None` でも `Some(Duration::ZERO)` でも同じ |
| 試験用の device | `poll_device` は `Complete`、`wait_device` は `Ok(())`。投入を 1 つ流した後も同じ |
| 包んだ device | 包む前の device で先に取った値と、包んだ後の値が同じ |
| 払い出していない番号の印 | `poll` は `Lost`、`poll_ex` は `CompletionStateEx::Lost` |

`wait_device` の試験は feature `native-blocking-wait` の裏にある。眠って時刻を測る試験は置かない。

```bash
cargo test -p fandhe-silicon-core --test device_wide_device --features test-support
cargo test -p fandhe-silicon-core --test device_wide_device --all-features
```

## 確かめの結果（コードと試験の現状。TASK-1879）

### 名前ごとの件数

`git grep -nE '^ *(pub )?fn <name>\b' HEAD -- <5 ファイル>` の行数。5 ファイルは `crates/core/src/` の `execution/device_wide.rs`・`device.rs`・`stub_device.rs`・`scoped_device.rs` と `crates/contract/src/dispatch_call_probe.rs`。

`fold_device_poll` 1・`fold_instance_poll` 1・`wait_each` 1・`poll_device` 4・`wait_device` 4（`poll_device`・`wait_device` は `device.rs`・`stub_device.rs`・`scoped_device.rs`・`dispatch_call_probe.rs` に 1 つずつ）

### 試験

試験の関数の名前を `git grep -nE 'fn <name>\b' HEAD -- <ファイル>` で 1 つずつ引いた。どれも 1 件。

- `device_wide_fold.rs`（`#[test]` 11）: `empty_input_is_complete`・`rank_order_holds_for_every_pair`・`single_values_are_returned_as_is`・`pending_wins_anywhere_in_the_list`・`empty_slice_is_ok_without_calling_wait`・`device_lost_short_circuits`・`device_lost_wins_over_earlier_non_fatal_error`・`first_non_fatal_error_is_kept_and_rest_still_run`・`none_timeout_is_passed_as_none`・`remaining_shrinks_and_saturates_at_zero`・`zero_timeout_passes_zero`
- `device_wide_rules.rs`（`#[test]` 17）: `fold_device_empty_is_complete`・`fold_device_all_complete_is_complete`・`fold_device_pending_beats_lost`・`fold_device_lost_beats_unknown_and_runtime_error`・`fold_device_unknown_beats_runtime_error`・`fold_device_runtime_error_beats_complete`・`fold_instance_empty_is_complete`・`fold_instance_follows_the_same_order_as_fold_device`・`wait_each_all_ok_calls_each_once_in_order`・`wait_each_timeout_returns_at_once`・`wait_each_device_lost_returns_at_once`・`wait_each_other_failures_keep_the_first_and_continue`・`wait_each_immediate_failure_after_ordinary_failure_wins_and_stops`・`wait_each_none_timeout_passes_none`・`wait_each_zero_timeout_passes_zero`・`wait_each_remaining_never_exceeds_the_timeout_and_never_grows`・`wait_each_empty_is_ok_and_calls_nothing`
- `device_wide_device.rs`（`#[test]` 7）: `bare_device_poll_device_is_unknown`・`stub_device_poll_device_is_complete_before_and_after_submit`・`scoped_device_poll_device_matches_inner`・`unissued_token_is_lost_through_poll_and_poll_ex`・`bare_device_wait_device_is_unsupported_with_its_backend`・`stub_device_wait_device_is_ok_before_and_after_submit`・`scoped_device_wait_device_matches_inner`
- `stub_device.rs` の `mod tests`: `poll_device_is_complete_when_nothing_pending`・`wait_device_returns_ok_when_nothing_pending`
- `native_kernel_device_default.rs`: `wait_device_defaults_to_unsupported`

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --all-features --test device_wide_fold --test device_wide_rules --test device_wide_device` | 11 passed・17 passed・7 passed。どれも 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --test device_wide_rules`（feature の指定なし） | 8 passed; 0 failed; 0 ignored |

### ignore・依存・unsafe・公開面

- `make public-api-webgpu-check`: 終了コード 0。最後の行は `ok: 2 public API document(s) checked, no blocking-wait names, pipeline input ok, ext-interop ok, submit token ops ok`
- 3 つの `device_wide_*.rs` の行頭の `#[ignore`: 0
- `crates/core/Cargo.toml` の `[[test]]` に `device_wide_device` の 1 項目（4 行）がある。依存の欄（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`）にこの確かめで足した行は無い
- この確かめで足した `crates/` の行に unsafe は無い

private spec 側の記録に従う（ポインタのみ。TASK-1879）。
