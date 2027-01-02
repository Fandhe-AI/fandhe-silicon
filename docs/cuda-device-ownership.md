# CUDA の背後実装の device の所有形態

CUDA の背後実装の `DeviceProvider::request` が `DeviceOwnership` を扱う動きの所在と、本リポで観測できる事実を置く。
private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-172。device の取得の全体は [cuda-device-request](cuda-device-request.md) にある。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 実装 | `crates/contract/src/backend_cuda.rs` の `check_request`・`adopt_payload`・`request_device`・`open_device_with` と `impl Drop for CudaDevice`。`Shared` の表と、分け合う device の値は `crates/contract/src/shared_device.rs` |
| cfg | feature `backend-cuda` かつ `not(target_arch = "wasm32")` |
| 契約の文 | `CudaDeviceProvider` の rustdoc |

## `Shared`

| 項目 | 事実 |
| ---- | ---- |
| 表 | `request` を呼んだスレッドごとに `SHARED_DEVICES` を持つ。`profile` ごとの場所に device への弱い参照を 1 つ持ち、device を生かし続けない |
| 使い回す device | 同じスレッド・同じ `profile` で、生きていてロストしていないもの |
| 新しく作るとき | 場所が空、全部を手放した後、ロストの後。作成に失敗したら場所は変わらない |
| 分け合わない相手 | 別のスレッドの `Shared`・`ProductIndependent`・`Imported`。これらは表に入らない |
| 返す値 | `ownership()` は `Shared`。どの口も同じ device に委ねるので、バッファも `errors()` も同じものになる |
| `destroy` と `Drop` | 最後の 1 つで device を片づける。それより前は参照を手放すだけ |
| 差し込みの入口 | `CudaNvrtcMissingProvider`・`CudaNvrtcVersionFailsProvider` は表を使わず、毎回新しい device を作る |

## `Imported`

| 項目 | 事実 |
| ---- | ---- |
| 受ける中身 | `NativeDeviceHandle::new` に包んだ `Arc<cudarc::driver::CudaContext>`。版の違う cudarc の型は別の型なので受けない |
| 拒む中身 | 型の違うものと、`CudaContext::is_event_tracking` が偽の context。device を作る前に `InvalidCombination` を返す |
| 照らす順 | 背後実装、プロファイル、所有形態の中身、driver の版。先に当たったものが返る |
| 組み立て | context は作り直さず、渡されたものの上に stream を新しく作る。渡した側の stream は取り込まない |
| 共有 | しない。同じ context を渡しても `request` のたびに別の device になり、互いのバッファは `DeviceMismatch` |
| 落とすとき | 積んだ仕事の終わりを確かめてから device が作った物を片づけ、context への参照を手放す |

### 値を返せない所で起きた失敗

値を返せない所（`Drop` など）で起きた失敗は 1 件ずつ覚え、後の呼び出しが 1 回だけ返す。記録は 2 つある（TASK-2974）。

| 記録 | 入る失敗 |
| ---- | -------- |
| device の記録（`crates/contract/src/backend_cuda/context.rs`） | 背後実装のコードが残す失敗。渡された context の記録には入れない |
| `cudarc` の context の記録（`CudaContext::record_err`・`check_err`） | `cudarc` の型の中で起きた失敗（stream・確保・モジュールの破棄、ホストの確保の順序の印など）と、`Imported` で渡した側の失敗。どちらのものかは区別しない |

device の呼び出しは、失敗を 1 件ずつ返す。device の記録にあればそれを返して `cudarc` の記録には触らず、次の呼び出しが `cudarc` の記録の失敗を返す。呼び出し元へ返らない道のうち主なものは下に挙げる。

`cudarc` の中で context の記録を先に見る呼び出し（確保・転送・0 埋め・同期・印の記録・モジュールの読み込み・関数の属性など）の前には、device の側で 2 つの記録を見て、残っていれば呼ばずに返す。次の所はこの確かめを通さず、device の記録は後の呼び出しが返すまで残る。

- device を開く間（device の記録はまだ空）
- 完了の問い合わせ（`cudarc` の問合せも記録を見ない）
- 終わりの確かめと解放（転送の終わりの確かめ・テクスチャの破棄・ホストの確保の破棄・device を落とす道）。`cudarc` の記録だけを取り出してから確かめる（device を落とすときは両方を取り出して捨てる）
- 解放を待つ印（`release_unpooled_block`）。`mark_for_release` が `cudarc` の記録だけを先に取り出し、失敗があれば積まずに返して、その場の同期に移る
- 解放したバッファの 0 埋め（`enqueue_zeroing`）。記録を先に取り出さずに積む。`cudarc` の記録に失敗があれば `cudarc` の呼び出しがそれを返して積まず、そのバッファを再利用しない
- ホストの確保の順序の印の待ち（`backend_cuda/host_memory.rs`）と、`cudarc` の型の中の待ち。失敗は記録に残り、次の呼び出しが返す

次の道では、失敗は呼び出し元へ返らない。

| 道 | 返らない失敗 |
| -- | ------------ |
| `upload`・読み戻しの待ち直し、stream の順に積めない解放の同期、解決の転送の待ち直し、device とバッファを手放すときの同期 | 先に取り出す `cudarc` の記録の失敗と、同期の失敗。sticky error は device をロストへ移す（device を落とす道は移さず、device の記録も一緒に捨てる） |
| 解放を待つ印、解放したバッファの 0 埋め | 印の側が先に取り出す `cudarc` の記録の失敗と、印の記録・0 埋め・問い合わせの失敗。sticky error は device をロストへ移す |
| テクスチャの破棄（`destroy_texture`） | context の結び付けで取り出した失敗と、配列の破棄の失敗。sticky error は device をロストへ移す |
| 完了を待った投入の時刻の読み取り（`record_wait_timing`。feature `native-blocking-wait`） | 読み取りの前の確かめで取り出した失敗と、読み取りの失敗。時刻は残らない。sticky error は device をロストへ移す |
| 解決の値の書き込み（`write_resolves`） | 取り出した失敗と書き込みの失敗は、その投入の印の状態（失敗）にだけ出る。sticky error は device をロストへ移す |
| パイプラインの作成で、動的な共有メモリの宣言が無いときの、静的な量の読み取り | 読み取りの前の確かめで取り出した失敗と、読み取りの失敗。上限は読めなかった扱いになる。sticky error は device をロストへ移して `DeviceLost` を返す |
| 能力の確かめの試しの呼び出し | 呼ぶ前の確かめで取り出した失敗と、試しの呼び出しの失敗。能力が使えないという答えになる |

| 渡した側の失敗が残っているとき | 動き |
| ------------------------------ | ---- |
| `request` | `DeviceUnavailable`。失敗は取り出されるので、次の `request` は通る |
| device の操作 | その失敗を自分の失敗として返すことがある。取り出された失敗は、渡した側にはもう返らない |
| device を落とすとき | 失敗を先に取り出してから stream を同期するので、device が作った物は残らない |

## 試験

device に触らないもの:

| 試験 | 確かめること |
| ---- | ------------ |
| `an_imported_payload_of_another_type_is_an_invalid_combination`（`crates/contract/tests/backend_cuda_request.rs`） | `u8`・`Arc<u8>`・`Option<Arc<CudaContext>>`・`Weak<CudaContext>` が `InvalidCombination` で、文言が受ける型を名指す |
| `the_request_checks_come_before_an_injected_failure`（`crates/contract/tests/backend_cuda_fault.rs`、feature `fault-injection`） | 型の違う中身は、差し込みの入口でも本物と同じ値 |
| `a_failure_in_a_drop_is_returned_by_the_next_call`（`backend_cuda/context.rs`。下の 3 つも同じ） | device の記録の失敗は、次の取り出しが 1 回だけ返す |
| `two_failures_are_returned_one_by_one_the_own_first` | 両方にあるときは device の記録を先に返し、渡された側は次の呼び出しが返す |
| `taking_all_holds_both_records` | 控える口は両方の記録を取り出す |
| `a_newer_failure_replaces_the_recorded_one_and_success_keeps_it` | 記録は新しい失敗が置き換え、成功では変わらない |
| `a_payload_of_the_asked_type_is_adopted_as_given`（`backend_cuda.rs` の `imported_payload_tests`。下の 3 つも同じ） | 合う中身は、渡された参照がそのまま使われる |
| `a_payload_of_another_type_is_refused_without_asking_it` | 型が違えば、event の記録の有無を聞かずに拒む |
| `a_payload_that_stopped_event_tracking_is_refused` | 記録を止めたものは拒み、参照を残さない |
| `a_refused_payload_does_not_reach_the_driver` | 拒む中身は driver の確かめに届かない。合わないプロファイルは中身より先に拒む |
| `a_shared_request_passes_the_checks_and_reaches_the_injected_failure`（`backend_cuda_fault.rs`） | `Shared` は検査を通り、device の作成へ進む |
| `the_same_value_is_given_until_every_holder_is_gone`（`shared_device.rs` の `tests`。下の 7 つも同じ） | 生きている間は同じ値を返し、全部落ちた後は作り直す |
| `each_profile_has_its_own_value` | `profile` が違えば別の値 |
| `a_profile_without_a_place_is_made_every_time` | 分け合わない `profile` は毎回作る |
| `a_lost_value_is_replaced` | ロストした値は使い回さない |
| `a_failed_creation_leaves_the_place_as_it_was` | 作成の失敗はそのまま返り、場所は変わらない |
| `the_table_is_not_borrowed_while_a_value_is_made` | 作成の中から同じ表を使える |
| `only_the_last_destroy_reaches_the_shared_device` | `destroy` は最後の 1 つだけが中の device に届く |
| `the_shared_device_is_dropped_with_the_last_holder` | 最後の 1 つを落とせば中の device が 1 回だけ落ちる |
| `every_declared_method_reaches_the_shared_device`（`crates/contract/tests/shared_device_forward.rs`） | `Capabilities` と `Device` の全部の口が中の device に委ねられている |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_request
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_fault
cargo test -p fandhe-silicon-contract --features backend-cuda --lib imported_payload_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib shared_device
cargo test -p fandhe-silicon-contract --test shared_device_forward
```

device の要るものは `crates/contract/tests/backend_cuda_imported.rs` と `backend_cuda_shared.rs`（feature `backend-cuda`）に置く。どれも `#[ignore = "requires a CUDA device"]` を付けていて、`--ignored` を付けたときだけ走る。

| 試験 | 確かめること |
| ---- | ------------ |
| `an_imported_device_adopts_the_given_context_and_round_trips_bytes` | `ownership()` が `Imported`、`adapter_name` が渡した context の名前で始まり、書いた値を読み戻せる |
| `dropping_an_imported_device_releases_what_it_made_and_keeps_the_given_context` | 投入を待たずに落とした後、context への参照の数が渡す前に戻り、渡した側の stream とバッファが使える |
| `destroying_an_imported_device_releases_what_it_made_and_keeps_the_given_context` | `destroy` でも同じ |
| `a_failure_of_the_given_side_does_not_keep_what_the_device_made` | 渡した側の失敗が残っていても同じ |
| `devices_on_one_given_context_do_not_share` | 同じ context の 2 つの `Imported` と `ProductIndependent` は世代が違い、互いのバッファが `DeviceMismatch` |
| `a_failure_left_before_the_request_fails_it_once` | 残った失敗で `request` が 1 回だけ `DeviceUnavailable` になる |
| `a_failure_of_the_given_side_is_returned_by_the_next_operation` | 残った失敗を次の `upload` が返し、その次は通る |
| `two_shared_requests_share_one_device_and_its_buffers`（ここから `backend_cuda_shared.rs`） | 同じスレッドの 2 回の `Shared` は世代と `errors()` が同じで、互いのバッファを読める |
| `the_rest_stay_usable_until_the_last_one_is_gone` | 片方を落としても `destroy` しても残りが使え、全部を手放した後は新しい device になる |
| `a_live_shared_device_does_not_answer_a_mismatched_request` | 分け合う device が生きていても、背後実装の合わない要求は `InvalidCombination` |
| `shared_devices_stay_apart_from_the_other_ownerships` | `ProductIndependent`・`Imported` とは世代が違い、互いのバッファが `DeviceMismatch` |
| `another_thread_shares_its_own_device` | 別のスレッドの `Shared` は別の device |
| `a_lost_shared_device_is_not_given_again`（feature `fault-injection`） | ロストはもう片方にも見え、次の要求は新しい device になる |
