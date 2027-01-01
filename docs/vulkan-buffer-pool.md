# Vulkan の背後実装のバッファの確保・再利用の一覧・ゼロ化（TASK-327）の所在と本リポの現状

TASK-327 の作業のうち、Vulkan の背後実装の確保の上限 `max_buffer_bytes`、`allocate`・`upload`・`download_blocking`・`free`、再利用の一覧とゼロ化の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-327。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | `crates/contract/src/backend_vulkan.rs` |
| 部品 | `capture_buffer_limits`・`select_memory_type`・`memory_type_for`・`buffer_usage_flags`・`allocation_failure`・`access_range`・`ReusePool`・`remove_issued`・`RawBuffer`・`destroy_raw_buffer` | `grep -n 'fn capture_buffer_limits\|fn select_memory_type\|fn memory_type_for\|fn buffer_usage_flags\|fn allocation_failure\|fn access_range\|struct ReusePool\|fn remove_issued\|struct RawBuffer\|fn destroy_raw_buffer' crates/contract/src/backend_vulkan.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。`download_blocking` は feature `native-blocking-wait` の下。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module。device に触るのは `#[ignore = "requires a Vulkan device"]` 付きの試験だけで、通常の `cargo test` では流れない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan` |

## 確保の上限・確保・ゼロ化・再利用の一覧（1/3）

### 確保の上限

device を作る時点（`request`）で 1 回だけ捕捉し、`limits().max_buffer_bytes` と `CommandQueue::max_buffer_bytes` は同じ値を返す。

| 実効の版（instance に指定した版と物理 device の `apiVersion` の小さいほう） | 呼び出し | `max_buffer_bytes` |
| ---- | -------- | ------------------ |
| 1.3 以上 | `get_physical_device_properties2`（`pNext` に `VkPhysicalDeviceMaintenance3Properties` と `VkPhysicalDeviceMaintenance4Properties`） | `maxStorageBufferRange`・`maxBufferSize`・`maxMemoryAllocationSize` の最小 |
| 1.3 未満（variant が 0 以外の版を含む） | 呼ばない | 0 |

- `maxMemoryAllocationSize` は 1 回の確保の上限としても持つ
- `max_buffer_bytes` は `isize::MAX` を超えない

### 確保の部品

| 部品 | 振る舞い |
| ---- | -------- |
| `buffer_usage_flags` | バッファの旗は 1.0 core の値だけ。`TRANSFER_SRC`・`TRANSFER_DST` は常に付け、`STORAGE`・`UNIFORM`・`VERTEX`・`INDEX`・`INDIRECT` をそれぞれ `STORAGE_BUFFER`・`UNIFORM_BUFFER`・`VERTEX_BUFFER`・`INDEX_BUFFER`・`INDIRECT_BUFFER` に写す。ほかの用途は旗を足さない |
| `select_memory_type` | 要るメモリ型のビットが許す型のうち `HOST_VISIBLE` と `HOST_COHERENT` を両方持つ最初のもの。無ければ `None` |
| `memory_type_for` | 要る大きさが 1 回の確保の上限を超えると `AllocationFailed { requested_bytes: byte_len }`、上限ちょうどは通る。合うメモリ型が無いと `BackendFailure { op: "allocate", .. }` |
| `allocation_failure` | `ERROR_OUT_OF_HOST_MEMORY`・`ERROR_OUT_OF_DEVICE_MEMORY` は `AllocationFailed { requested_bytes: byte_len }`、ほかの `VkResult` は `BackendFailure { op: "allocate", detail: "<呼び出し>: <VkResult>", .. }` |
| `plan_allocation_count` | 使用中の数と再利用の一覧の数の合計が `maxMemoryAllocationCount` より小さければ確保へ進む。届いていて、一覧が空でなく使用中だけでは届かないなら一覧を解放する。それ以外は尽きた扱い |
| `access_range` | 表に記録した用途を範囲（`validate_buffer_range`）より先に照らす |

### 再利用の一覧

`ReusePool` の鍵は (確保の長さ, 申告の用途のビット)。同じ鍵の中は後に入れたものから取り出す。件数の上限 `POOL_MAX_ENTRIES`（16）と合計の上限 `POOL_MAX_BYTES`（64 MiB）を超える `put` はバッファを返す。

試験（device に触らない）:

| 試験 | 確かめること |
| ---- | ------------ |
| `buffer_limits_take_the_minimum_of_the_three_values_from_1_3` | 版 1.3・1.4 で性質を 1 回だけ読み、3 つの値のどれが最小でもその値になり、1 回の確保の上限を持つ |
| `buffer_limits_stay_zero_below_1_3_without_reading` | 版 1.0・1.1・1.2・variant が 0 以外の 1.3 で性質を読まず、どちらの値も 0 |
| `buffer_limits_never_exceed_isize_max` | 3 つの値が `u32::MAX` と `u64::MAX` でも `max_buffer_bytes` が `isize::MAX` 以下 |
| `select_memory_type_requires_host_visible_and_coherent_within_the_type_bits` | `type_bits` が許す型の中から 2 つの性質を両方持つ最初の型を選び、無ければ `None` |
| `memory_type_for_rejects_an_oversized_requirement_before_choosing_a_type` | 要る大きさが 1 回の確保の上限を超えると `AllocationFailed`、上限ちょうどは通り、合う型が無いと `BackendFailure` |
| `buffer_usage_flags_use_only_1_0_core_flags` | 用途の 13 の値ごとの旗と、2^13 通りの組のすべてで旗が 1.0 core の範囲に収まり `TRANSFER_SRC`・`TRANSFER_DST` を含む |
| `allocation_failure_maps_out_of_memory_to_allocation_failed` | メモリ不足の 2 つが `AllocationFailed`、ほかが呼び出しの名前を前置した `BackendFailure` |
| `allocation_count_plan_follows_max_memory_allocation_count` | 合計が上限より小さければ確保へ進み、届いていて一覧に空きを作れるなら一覧の解放、使用中だけで届くときと上限 0 は尽きた扱い |
| `access_range_checks_the_usage_before_the_range` | 用途を範囲より先に照らし、確保長ちょうどまで通し、範囲の超過と `u64` のあふれを拒む |
| `reuse_pool_takes_the_same_key_last_in_first_and_counts` | 同じ鍵のバッファだけを後に入れたものから取り出し、再利用の回数と、直前に入れたものと同じ番号だった回数を数える |
| `reuse_pool_is_bounded_and_drains` | 件数の上限と合計の上限を超える `put` がバッファを返し、`drain` が全部を返して空にする |
| `reuse_pool_len_tracks_entries` | 一覧の件数が `put`・`take`・`drain` に合わせて 0・2・1・0 と動く |
| `remove_issued_matches_the_id_and_the_generation` | 識別子と払い出しの世代がともに合う項目だけを外す |

device の要る試験（`#[ignore]`）:

| 試験 | 確かめること |
| ---- | ------------ |
| `max_buffer_bytes_of_an_opened_device_follows_an_independent_query` | `open_device` が保持した物理 device から独立に取得した 3 つの値の最小が `limits().max_buffer_bytes` と `max_buffer_bytes()` に等しく、1 回の確保の上限も等しい（実効の版が 1.3 未満ならどちらも 0）。値を 1 行で標準出力に出す |
| `crates/contract/tests/backend_vulkan_device.rs` の `allocate_follows_the_limit_and_queue_operations_are_unsupported` | 上限が 4 以上なら 4 バイトの確保が通り、0 なら `InvalidArgument`。記録の操作 `dispatch_ex` は `Unsupported` |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan`。

unsafe の block の数は、期待値を管理する試験 `crates/contract/tests/backend_vulkan_unsafe_count.rs` が確かめる（`cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count`）。

## device の要る試験（2/3）

同じファイルの `memory_device_tests` module に置く。読み戻しに `download_blocking` を使うので、feature `native-blocking-wait` の下だけにある。
どの試験も `#[ignore = "requires a Vulkan device"]` 付きで、既定では流れない。1 つの試験で開く device は 1 つで、確保するバッファは 1 本あたり 64 KiB 以下。
再利用の回数と番号の一致の回数は、試験のビルドだけにある読み口（`test_pool_reuse_count`・`test_pool_slot_match_count`・`test_pool_len`・`test_slot_of`）で読む。

| 試験 | 確かめること |
| ---- | ------------ |
| `a_fresh_allocation_reads_back_all_zero` | 再利用の一覧が空の device で、長さ 1・4・4097・65536 の新しいバッファの全バイトが 0 で読め、再利用の回数が 0 |
| `allocate_upload_and_download_blocking_round_trip` | 長さ 4097 のバッファへの `upload` の内容が `download_blocking` で同じに読め、offset 4000 からの 97 バイトも同じに読める |
| `reused_buffers_never_expose_previous_contents_over_1000_rounds` | `upload` → `free` → `allocate` を 1,000 回くり返し、再利用したバッファの 0 以外のバイトが 0 件、再利用の回数と番号の一致の回数がどちらも 1 以上。`vulkan pool rounds=1000 reuse_count=<回数> slot_match_count=<回数> nonzero_bytes=<件数>` の 1 行を標準出力に出す |
| `a_different_usage_is_not_reused` | 同じ長さでも用途の違うバッファは再利用せず、用途の同じ確保が元の番号のバッファを取り出す |
| `a_freed_handle_does_not_alias_the_reused_buffer` | 解放したハンドルと同じ値の偽のハンドルへの `upload` が `InvalidArgument` で、その `free` は何もせず、再利用したバッファは 0 のまま |
| `the_pool_is_bounded_and_matches_only_the_same_length` | 17 本を解放しても一覧は 16 件までで、長さの違う確保は再利用せず、同じ長さの確保だけが 1 件取り出す |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --lib backend_vulkan` の `test result:` の行の `ignored` は 8（`native-blocking-wait` が無いと 2）。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-327。ポインタのみ）。

時点のコミット: `74133529`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | `backend-vulkan` の lib の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan` | `35 passed; 0 failed; 2 ignored` |
| 2 | `backend-vulkan,native-blocking-wait` の lib の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --lib backend_vulkan` | `35 passed; 0 failed; 8 ignored` |
| 3 | `backend-vulkan,test-support` の lib の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib backend_vulkan` | `55 passed; 0 failed; 2 ignored` |
| 4 | device の取得の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_device` | `0 passed; 0 failed; 7 ignored`（`graphics` が無いと 6） |
| 5 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 6 | 依存の検査と `deps-approved.toml` の `[[approval]]` の件数 | `make deps-check`・`make deny`・`grep -c '^\[\[approval\]\]' deps-approved.toml` | どちらも終了コード 0・件数 6 |
| 7 | 公開 API の SDK の型の検査 | `make public-api-sdk-check` | `sdk_type_refs_total=0` |
| 8 | wasm32 の背後実装の検査 | `make wasm-backend-check` | `ok: all 3 configurations match` |
| 9 | CI（1/3 の PR・2/3 の PR） | `gh pr checks 8519`・`gh pr checks 8520` | 抜き出した 3 行がどちらも `pass` |

device の要る試験は、lib の 8 本（`native-blocking-wait` が無いと 2 本）と `backend_vulkan_device.rs` の 7 本が `ignored` と数えられる。

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
2
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --lib backend_vulkan 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
8
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_device 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
7
$ gh pr checks 8519 | grep -F -e 'make verify (fmt + clippy + test)' -e 'make verify + build-profiles (macos-latest)' -e 'make deny (cargo-deny)' | cut -f1,2
make deny (cargo-deny)	pass
make verify (fmt + clippy + test)	pass
make verify + build-profiles (macos-latest)	pass
$ gh pr checks 8520 | grep -F -e 'make verify (fmt + clippy + test)' -e 'make verify + build-profiles (macos-latest)' -e 'make deny (cargo-deny)' | cut -f1,2
make deny (cargo-deny)	pass
make verify (fmt + clippy + test)	pass
make verify + build-profiles (macos-latest)	pass
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 確保の上限を捕捉し、確保・転送・解放と再利用の一覧とゼロ化を実装する | #4369 |
| 2/3 | 確保・ゼロ化・再利用の device の要る試験を ignore 付きで足す | #4370 |
| 3/3 | 完了の条件の確かめ | #4371 |

## 今の値の補い（base fc164b7）

上の節の値のうち、TASK-618 の 1/3 で変わったもの。上の節の表の行は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-copy-clear](vulkan-copy-clear.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「確保の上限・確保・ゼロ化・再利用の一覧（1/3）」の `free` | コピー・クリアで最後に使った投入が終わっていなければ、表から外してゼロ化も再利用の一覧への回しもせずに保留する。保留したバッファは `submit`・`submit_many`・`poll`・`wait_blocking`・`allocate` の中で、その投入が終わった後に全バイトを 0 にして一覧へ回す | `grep -n 'fn free\|fn release_finished\|fn retire' crates/contract/src/backend_vulkan.rs` |
| 同じ節の `allocate` | 最初に解放の保留を回収する | `grep -n 'fn allocate' crates/contract/src/backend_vulkan.rs` |
| 同じ節の device の破棄 | queue の仕事の完了を確かめられずに投入の資源を手放す経路では、表と保留の列のバッファも破棄せずに手放し、再利用の一覧のバッファだけを破棄する | `grep -n 'impl Drop for VulkanDevice' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 420345fa）

上の節の値のうち、TASK-393 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-offscreen-target](vulkan-offscreen-target.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「確保の上限・確保・ゼロ化・再利用の一覧（1/3）」の `plan_allocation_count` の使用中の数 | `Buffers::in_use_allocations` の値。表のバッファ・解放を保留したバッファに加え、feature `graphics` のビルドでは描画先を含む。判定と再利用の一覧の解放は `admit_native_allocation` が行い、`allocate` と描画先の作成が使う | `grep -n 'fn in_use_allocations\|fn admit_native_allocation' crates/contract/src/backend_vulkan.rs` |
| 前の補い（base fc164b7）の `free` の行の、保留したバッファを回す所 | feature `graphics` のビルドでは、描画先の作成の 2 つの中でも回す | `grep -n 'release_finished()' crates/contract/src/backend_vulkan/graphics.rs` |

## 今の値の補い（メモリ型の選び）

上の節の値のうち、メモリ型の選びをヒープの大きさと除く性質に照らす形にして変わったもの。上の節の表の行は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 所在の表の部品の行の `select_memory_type` | `MemoryTable::select`。`memory_type_for` の名前と所在は同じ | `grep -n 'fn select(\|fn memory_type_for' crates/contract/src/backend_vulkan.rs` |
| 「確保の部品」の `select_memory_type` の行 | `MemoryTable::select`。要るメモリ型のビットが許す型のうち、必須の性質（バッファは `HOST_VISIBLE` と `HOST_COHERENT`）を全部持ち、`PROTECTED`・`LAZILY_ALLOCATED`・`DEVICE_COHERENT_AMD`・`DEVICE_UNCACHED_AMD` を 1 つも持たず、ヒープの大きさが要る大きさ以上の最初のもの。条件に合わない型は飛ばして次の型を見る。描画先の確保も使う | `grep -n 'struct MemoryTable' crates/contract/src/backend_vulkan.rs` |
| 同じ表の `memory_type_for` の行 | 要る大きさが 1 回の確保の上限を超えるときに加え、性質の合う型はあるがどのヒープにも入らないときも `AllocationFailed { requested_bytes: byte_len }`。性質の合う型が無いときは `BackendFailure { op: "allocate", .. }` のまま。どちらも `vkAllocateMemory` を呼ばない。ヒープの大きさちょうどは通る | `grep -n 'fn memory_type_for' crates/contract/src/backend_vulkan.rs` |
| 試験の表 | `select_memory_type_skips_excluded_types_and_heaps_that_are_too_small` が加わる。小さいヒープの型・除く性質の型が先にあるときの後ろの型の選び、ヒープの大きさのちょうどと 1 つの超過、使える型が無い 2 つの理由を確かめる | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::select_memory_type` |

## 今の値の補い（束縛の番号の上限）

上の節の値のうち、束縛の番号の上限を同じ呼び出しで読む形にして変わったもの。上の節の表の行は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。番号の照らしは [vulkan-create-pipeline](vulkan-create-pipeline.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「確保の上限」の、版が 1.3 以上のときに読む値 | `maxPerSetDescriptors` も読む。呼び出しの数は変わらない。1.3 未満では読まず 0 | `grep -n 'max_per_set_descriptors' crates/contract/src/backend_vulkan.rs` |
| `buffer_limits_take_the_minimum_of_the_three_values_from_1_3`・`buffer_limits_stay_zero_below_1_3_without_reading`・`max_buffer_bytes_of_an_opened_device_follows_an_independent_query` の行 | 束縛の番号の上限も照らす。1.3 未満ではどの値も 0 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib buffer_limits` |
