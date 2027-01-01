# Vulkan の背後実装の device の取得・診断（TASK-159）の所在と本リポの現状

TASK-159 の作業のうち、Vulkan の背後実装の `DeviceProvider::request` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-159。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` | `crates/contract/src/backend_vulkan.rs` |
| 公開の型 | `VulkanDeviceProvider` | `grep -n 'pub ' crates/contract/src/backend_vulkan.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 試験 | `crates/contract/tests/backend_vulkan_request.rs`。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_request` |

## request の検査（1/5）

`request` が要求を照らす順（device を作る前。最初に当たったものを返す）:

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | 背後実装が Vulkan でない | `InvalidCombination` |
| 2 | `CpuOnly`、feature `graphics` の無いビルドの `Graphics` | `InvalidCombination` |
| 3 | `Imported` | `Unsupported { backend: Vulkan, .. }` |

- 背後実装の拒否は、プロファイル・所有形態の拒否より先に見る
- 所有形態は [vulkan-device-ownership](vulkan-device-ownership.md)

## device の取得と診断（2/5）

依存 `ash`（`deps-approved.toml`・approval_ref #422）は wasm32 以外の依存で、`backend-vulkan` が有効にする。
ローダは `Entry::load()` だけで読み込み、探す場所の指定も環境変数の読み取りも受け付けない。

検査を通った要求に対する呼び出しの順と、失敗が返す値（どれも `DeviceUnavailable`。文字列は「呼び出し: エラー」）:

| 順 | 呼び出し | 失敗の文字列の頭 |
| -- | -------- | ---------------- |
| 1 | `Entry::load` | `Entry::load: ` |
| 2 | `create_instance`（API 版 1.0・層なし・拡張なし） | `create_instance: ` |
| 3 | `enumerate_physical_devices` | `enumerate_physical_devices: ` |
| 4 | 先頭の物理 device を選ぶ（空なら失敗） | `enumerate_physical_devices: no physical device` |
| 5 | `get_physical_device_properties`（名前が NUL 終端でなければ失敗） | `get_physical_device_properties: ` |
| 6 | `get_physical_device_queue_family_properties` と家族の選択 | `get_physical_device_queue_family_properties: ` |
| 7 | `get_physical_device_features` | なし |
| 8 | `create_device`（queue 1 本・優先度 1.0・拡張なし） | `create_device: ` |
| 9 | `create_command_pool`（flags なし） | `create_command_pool: ` |

- queue family は `queue_count > 0` の最初の家族で、`ComputeOnly` は `COMPUTE`、`Graphics` は `COMPUTE | GRAPHICS` を含むもの。無ければ失敗
- 作成で有効にする機能は、物理 device が対応するものだけ。`enabled_features` の `robustBufferAccess`・`drawIndirectFirstInstance`・`textureCompressionBC`・`textureCompressionETC2`・`textureCompressionASTC_LDR` と、`pNext` につなぐ ASTC の HDR・64 ビット整数の image atomic・ycbcr 変換・`dynamicRendering`（描画の device）・画像の範囲外のアクセスの守りの構造体（feature `fault-injection` では timeline semaphore、`vulkan-shader-arith` では shader の演算の構造体も）
- 表の 8 の行の「拡張なし」は作成時の値。いまは `device_extension_names` が選ぶ拡張だけを渡し、1 つも無ければ渡さない（feature `vulkan-shader-arith` の float の atomic・ASTC の HDR・64 ビット整数の image atomic・画像の範囲外のアクセスの守り）
- 表の行で呼ぶ Vulkan の関数は 1.0 core のものだけ。ほかに、版の問合せと、実効の版が 1.1 以上のときの性質・機能・形式の問合せ（`get_physical_device_*2`）を呼ぶ。queue のハンドルは command pool の後に取る

device の値:

| 口 | 返す値 |
| -- | ------ |
| `backend()` | `BackendKind::Vulkan` |
| `ownership()` | 要求と同じ |
| `generation()` | 背後実装の中で 1 から単調に増える値 |
| `diagnostics()` | `backend_name` は `"vulkan"`、`adapter_name` は `<名前> (vulkan api=<major>.<minor>.<patch> driver_version=0x<8 桁の 16 進>)` |
| `query` / `query_ex` | 全部 `Unsupported` / `UNLISTED_FEATURE_QUERY` |
| `limits()` | `max_buffer_bytes` と `max_texture_size` は 0、`max_dispatch_dims` は物理 device の `maxComputeWorkGroupCount` |
| `memory()` | `allocate`・`upload`・`download_blocking` は `Unsupported`、`download_async` は callback を `Unsupported` で 1 回呼ぶ、`free` は何もしない |
| `queue()` | `create_encoder` は識別子を払い出すだけ。`submit`・`submit_many`・`wait_blocking`・`dispatch_ex` は `Unsupported`、`poll` は `Lost`、`on_complete` は callback を `Lost` で 1 回呼ぶ、`max_buffer_bytes` は `limits()` と同じ値 |

解放は持ち主の型の `Drop` が command pool → device → instance の順で行い、最後にローダが落ちる。
`request` の途中で失敗したときも、作り終えた分は同じ `Drop` が同じ順で解放する。

単体試験（`cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan`。device に触らない）:

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `adapter_name_has_the_documented_shape` | `adapter_name` の形 |
| `first_physical_device_*` | 空は `DeviceUnavailable`、あれば先頭 |
| `select_queue_family_*` | プロファイルごとの選択、`queue_count == 0` の飛ばし、見つからないときの `DeviceUnavailable` |
| `enabled_features_follow_the_physical_support` | 有効にする機能が物理 device の対応に従い、ほかの欄は立たない |
| `vk_failure_puts_the_call_first` | 失敗の文字列が呼び出し名で始まる |
| `release_in_order_releases_children_first` | 解放の順 |
| `absent_loader_is_device_unavailable` | ローダが読めなければ `Entry::load: ` で始まる `DeviceUnavailable`（読めれば `not-run` を出して戻る） |

## 初期化の失敗の差し込み（3/5）

feature `fault-injection` を有効にした `backend-vulkan` のビルド（wasm32 以外。Apple の target では `backend-vulkan-portability` も要る。[vulkan-apple-build](vulkan-apple-build.md)）には、初期化の失敗を差し込む 7 個の
公開の provider がある。どれも `request` で要求の検査（上の表と同じ順）を通した後に、固定の失敗を返す。
device は作らず、ローダにも物理 device にも触れない。返すのは `DeviceUnavailable` で、
`failure_class()` は `FailureClass::Initialization`、文字列の末尾は `(injected)`。

| 型 | 返す値の文字列の頭 |
| -- | ------------------ |
| `VulkanLoaderMissingProvider` | `Entry::load: ` |
| `VulkanCreateInstanceFailsProvider` | `create_instance: ` |
| `VulkanEnumeratePhysicalDevicesFailsProvider` | `enumerate_physical_devices: ` |
| `VulkanNoPhysicalDeviceProvider` | `enumerate_physical_devices: no physical device` |
| `VulkanNoQueueFamilyProvider` | `get_physical_device_queue_family_properties: ` |
| `VulkanCreateDeviceFailsProvider` | `create_device: ` |
| `VulkanCreateCommandPoolFailsProvider` | `create_command_pool: ` |

試験（`cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_fault`。device に触らない）:

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `injected_initialization_failures_are_device_unavailable` | 7 個とも `DeviceUnavailable` で、文字列に `injected` を含み、`Initialization` |
| `an_injected_failure_is_distinct_from_the_other_kinds` | 差し込みの値が `Timeout`・`CapabilityInsufficient` と値も種類も違い、`RuntimeError`・`Lost` の完了状態の種類とも違う |
| `injected_providers_check_the_request_first` | Vulkan でない背後実装と `CpuOnly` は 7 個とも `InvalidCombination`（差し込みより先に検査が走る） |

## device の要る試験（4/5）

置き場は `crates/contract/tests/backend_vulkan_device.rs`。feature `backend-vulkan` のビルド（wasm32 以外。Apple の target では `backend-vulkan-portability` も要る。[vulkan-apple-build](vulkan-apple-build.md)）にあり、
どの試験も `#[ignore = "requires a Vulkan device"]` を付けていて、`--ignored` を付けたときだけ走る。

| 試験 | 確かめること |
| ---- | ------------ |
| `compute_only_request_returns_a_vulkan_device` | `ComputeOnly` の `request` が `Ok`。`backend()` が `Vulkan`、`ownership()` が `ProductIndependent`、`diagnostics().backend_name` が `vulkan`、`adapter_name` が ` (vulkan api=`（前が空でない）と ` driver_version=0x` を含む（値は固定しない）。`adapter_name=<値>` の 1 行を標準出力に出す |
| `two_requests_take_increasing_generations` | 2 回の `request` が `Ok` で、2 つ目の `generation()` が 1 つ目より大きい |
| `query_ex_has_no_rows` | `FEATURE_SHADER_F16` の `query_ex` が `UNLISTED_FEATURE_QUERY`、`query` が `Unsupported` |
| `memory_and_queue_operations_are_unsupported` | `memory().allocate` と `queue().submit` が `Unsupported`（背後実装は `Vulkan`）。`create_encoder` は panic しない。`queue().max_buffer_bytes()` が `limits().max_buffer_bytes` と等しい |
| `graphics_request_returns_a_device_with_feature_graphics` | feature `graphics` のビルドにだけある。`Graphics` の `request` が `Ok` で、`backend()` が `Vulkan`、`graphics()` が `None` |
| `dropping_a_device_does_not_panic` | `request` → `drop` を 2 回繰り返して panic しない |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_device` の `test result:` の行は
`0 passed; 0 failed; 5 ignored`、`--features backend-vulkan,graphics` では `6 ignored`。

「所在」の表の試験の行は 1/5 の時点の値で、今は `crates/contract/tests/backend_vulkan_device.rs` も加わっている。

## 完了の条件の確かめ（5/5）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-159。ポインタのみ）。

時点のコミット: `33018d16`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 検査で弾く入力 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_request` | 5 passed、終了コード 0 |
| 2 | 単体 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan` | 11 passed、終了コード 0。`-- --nocapture` では `absent_loader_is_device_unavailable` が `not-run: Vulkan loader is present` を出力 |
| 3 | 差し込み | `cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_fault` | 3 passed、終了コード 0 |
| 4 | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_device` | 0 passed; 0 failed; 6 ignored、終了コード 0 |
| 5 | 個数テスト | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` | 1 passed、終了コード 0 |
| 6 | 依存 | `make deps-check`、`make deny`、`grep -c '^\[\[approval\]\]' deps-approved.toml` | `make deps-check` と `make deny` は終了コード 0。`[[approval]]` は 6 件 |
| 7 | 公開 API | `make public-api-sdk-check` | `sdk_type_refs_total=0`、終了コード 0 |
| 8 | wasm32 | `make wasm-backend-check` | `name=ash wasm32_n=0 native_n=1 result=match`（`backend-vulkan`）、`ok: all 3 configurations match`、終了コード 0 |
| 9 | CI | `gh pr checks 8277`・`8280`・`8282`・`8283` | 4 つの PR とも `make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `pass` |

(2) の出力（`test result:` の行）。

```text
running 11 tests
not-run: Vulkan loader is present
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 13 filtered out; finished in 0.01s
```

(4) の出力。

```text
running 6 tests
test result: ok. 0 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(8) の出力。

```text
deps: feature=backend-metal name=ash wasm32_n=0 native_n=0 result=match
deps: feature=backend-vulkan name=ash wasm32_n=0 native_n=1 result=match
deps: feature=backend-cuda name=ash wasm32_n=0 native_n=0 result=match
ok: all 3 configurations match
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/5 | request の検査と provider の入口 | #3710 |
| 2/5 | ash を足して device の取得と診断を実装する | #3711 |
| 3/5 | 初期化の失敗の差し込みと失敗の種類の試験 | #3712 |
| 4/5 | device の要る試験を ignore 付きで足す | #3713 |
| 5/5 | 完了の条件の確かめ | #3714 |

## 今の値の補い（base 048a922c）

上の節の値のうち、TASK-174 の 1/3 で変わったもの。上の節の表の行は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-capability-query](vulkan-capability-query.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の呼び出しの表の 2 の行（API 版 1.0）と 5 の行の後の取得手順 | 現行の手順は次のとおり。(a) `create_instance` の前に `try_enumerate_instance_version` を呼び、instance の版はその値と 1.3 の小さいほう（1.0 のローダ〔`Ok(None)`〕では 1.0。問合せの失敗は `enumerate_instance_version: ` で `request` を失敗させる。variant が 0 以外の版は 1.0 として扱ってから丸める）。(b) `get_physical_device_properties` の後、instance の版と物理 device の `apiVersion` の小さいほう（variant が 0 以外の版は 1.0 として扱ってから比べる）が 1.1 以上のときだけ `get_physical_device_properties2` で subgroup の性質を読む（1.0 では読まない）。(c) その値は device を作るときに 1 回だけ捕捉し、`query`・`query_ex` は読み直さない | `grep -n 'try_enumerate_instance_version\|MAX_INSTANCE_API_VERSION\|get_physical_device_properties2' crates/contract/src/backend_vulkan.rs` |
| 同じ節の「呼ぶ Vulkan の関数は 1.0 core のものだけ」 | 上の行の (b) のとおり、版が 1.1 以上のときに `get_physical_device_properties2` も呼ぶ | `grep -n 'get_physical_device_properties2' crates/contract/src/backend_vulkan.rs` |
| 同じ節の device の値の表の `query` / `query_ex` の行（全部 `Unsupported` / `UNLISTED_FEATURE_QUERY`） | `FEATURE_SUBGROUP`・`FEATURE_SUBGROUP_BARRIER`・`FEATURE_MAPPABLE_PRIMARY_BUFFERS` の 3 行は能力の表の規則の値。ほかの鍵は今も `UNLISTED_FEATURE_QUERY` | `grep -n 'static VULKAN_FEATURE_TABLE' crates/contract/src/backend_vulkan.rs` |
| 「完了の条件の確かめ（5/5）」の表の 2 の行（11 passed） | 同じコマンドの今の値は、`--features backend-vulkan` で 22 passed・1 ignored、`--features backend-vulkan,test-support` で 42 passed・1 ignored。名前の絞り `backend_vulkan` は `backend_vulkan::tests` のほか、feature `test-support` の裏の子モジュール `backend_vulkan::spirv_operands` の試験も拾う（その分が 2 つ目の値の差）。`backend_vulkan::tests` の `#[test]` は作成時の 11 本から、足した分を含めて 23 本（`test-support` の裏の 1 本を除く。うち `#[ignore]` の device の要る試験 1 本）。足した本数の内訳は、通常の試験 11 本・`#[ignore]` 1 本・`test-support` の裏の 1 本（`table_passes_the_common_checks`）の計 13 本で、足した試験の一覧は [vulkan-capability-query](vulkan-capability-query.md) の 1/3 の節 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan` |

## 今の値の補い（base 6c0ebb63）

上の節の値のうち、TASK-327 の 1/3 で変わったもの。上の節の表の行と「今の値の補い（base 048a922c）」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-buffer-pool](vulkan-buffer-pool.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の device の値の表の `limits()` の行（`max_buffer_bytes` は 0） | 実効の版が 1.3 以上なら `maxStorageBufferRange`・`maxBufferSize`・`maxMemoryAllocationSize` の最小、1.3 未満なら 0。`get_physical_device_properties2`（`pNext` に maintenance3・maintenance4 の性質）は版が 1.3 以上のときだけ呼ぶ。物理 device のメモリ型も `get_physical_device_memory_properties` で 1 回だけ読む | `grep -n 'fn capture_buffer_limits\|get_physical_device_memory_properties' crates/contract/src/backend_vulkan.rs` |
| 同じ表の `memory()` の行（`allocate`・`upload`・`download_blocking` は `Unsupported`、`free` は何もしない） | `allocate`・`upload`・`download_blocking`・`free` は [vulkan-buffer-pool](vulkan-buffer-pool.md) の 1/3 の節のとおり。`download_async` は callback を `Unsupported` で 1 回呼ぶ（変わらない） | `grep -n 'fn allocate\|fn upload\|fn download_blocking\|fn download_async\|fn free' crates/contract/src/backend_vulkan.rs` |
| 「device の要る試験（4/5）」の表の `memory_and_queue_operations_are_unsupported` の行 | 試験の名前は `allocate_follows_the_limit_and_queue_operations_are_unsupported`。上限が 4 以上なら 4 バイトの `allocate` が通って `free` し、0 なら `InvalidArgument`。`queue().submit` が `Unsupported`、`queue().max_buffer_bytes()` が `limits().max_buffer_bytes` と等しいことは変わらない | `grep -n 'fn allocate_follows_the_limit' crates/contract/tests/backend_vulkan_device.rs` |
| 「完了の条件の確かめ（5/5）」の表の 2 の行と「今の値の補い（base 048a922c）」の同じ行の試験の本数 | `backend_vulkan::tests` の試験は TASK-327 で増えた。足した試験の一覧は [vulkan-buffer-pool](vulkan-buffer-pool.md) の各節 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan` |

## 今の値の補い（base b57d039）

上の節の値のうち、TASK-598 の 1/5 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-command-submit](vulkan-command-submit.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の device の値の表の `queue()` の行 | `create_encoder` は識別子を払い出して device の開いている集合に入れる。`submit` は何も記録しない command buffer を投入して印を返す。`submit_many`・`wait_blocking`・`dispatch_ex` は `Unsupported`、`poll` は `Lost`、`on_complete` は callback を `Lost` で 1 回呼ぶ、`max_buffer_bytes` は `limits()` と同じ値 | `grep -n 'fn submit\|fn create_encoder' crates/contract/src/backend_vulkan.rs` |
| 「device の要る試験（4/5）」の表の `memory_and_queue_operations_are_unsupported` の行と「今の値の補い（base 6c0ebb63）」の同じ行の `queue().submit` | `Unsupported` の照らしは `queue().dispatch_ex` に置き換わった。`queue().max_buffer_bytes()` が `limits().max_buffer_bytes` と等しいことは変わらない | `grep -n 'dispatch_ex' crates/contract/tests/backend_vulkan_device.rs` |

## 今の値の補い（base 9f0e958）

上の節の値のうち、TASK-598 の 2/5 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-command-submit](vulkan-command-submit.md) の「投入の完了の問い合わせ（2/5）」。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の device の値の表の `queue()` の行と「今の値の補い（base b57d039）」の同じ行の `poll` | 待たずに印の持ち主を照らし、投入済みの表を回収してから `Pending`・`Complete`・`Lost` のどれかを返す。値の表は [vulkan-command-submit](vulkan-command-submit.md) の「投入の完了の問い合わせ（2/5）」。`on_complete` は callback を `Lost` で 1 回呼ぶまま | `grep -n 'fn poll\|fn state_of\|fn check_token_owner' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 652158d）

上の節の値のうち、TASK-598 の 3/5 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-command-submit](vulkan-command-submit.md) の「複数の記録先の一括投入（3/5）」。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の device の値の表の `queue()` の行と「今の値の補い（base b57d039）」の同じ行の `submit_many` | 複数の記録先を 1 回の投入に積み、印を 1 つ返す。照らす順は [vulkan-command-submit](vulkan-command-submit.md) の「複数の記録先の一括投入（3/5）」。`wait_blocking`・`dispatch_ex` は `Unsupported`、`on_complete` は callback を `Lost` で 1 回呼ぶまま | `grep -n 'fn submit_many\|fn precheck_submit_many' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 3fa3b4d）

上の節の値のうち、TASK-332 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-fault-gate](vulkan-fault-gate.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の呼び出しの表の 7 の行（`get_physical_device_features`） | feature `fault-injection` のビルドで実効の版が 1.2 以上なら、続けて `get_physical_device_features2`（`pNext` に `VkPhysicalDeviceTimelineSemaphoreFeatures`）を呼ぶ | `grep -n 'get_physical_device_features2' crates/contract/src/backend_vulkan.rs` |
| 同じ表の 8 の行（`create_device`） | feature `fault-injection` のビルドで機能がある device は、`pNext` に同じ型で `timeline_semaphore` を有効にして作る。拡張は無いまま | `grep -n 'fn open_device' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base a39582f）

上の節の値のうち、TASK-180 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-capability-list](vulkan-capability-list.md) の「表示先の鍵の行とテクスチャの大きさの上限（1/3）」。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の `limits()` の行と「今の値の補い（base 6c0ebb63）」の同じ行 | `max_texture_size` は物理 device の `maxImageDimension2D`、`max_dispatch_dims` は `maxComputeWorkGroupCount`、`max_buffer_bytes` は変わらない | `grep -n 'fn limits_table' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 370c0e4）

上の節の値のうち、TASK-600 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-wait-blocking](vulkan-wait-blocking.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の device の値の表の `queue()` の行と「今の値の補い（base b57d039）」「今の値の補い（base 652158d）」の同じ行の `wait_blocking` | feature `native-blocking-wait` のビルドで、印の投入の fence を `vkWaitForFences` で待つ。照らす順と返す値は [vulkan-wait-blocking](vulkan-wait-blocking.md) の「待つ前の照らしと待ちの部品（1/3）」 | `grep -n 'fn wait_blocking' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base fc164b7）

上の節の値のうち、TASK-618 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-copy-clear](vulkan-copy-clear.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の device の値の表の `memory()` の行と「今の値の補い」の同じ行 | `copy_buffer_to_buffer`・`clear_buffer` は記録の時点に照らして記録先に積む（`Unsupported` を返さない）。照らす順と返す値は [vulkan-copy-clear](vulkan-copy-clear.md) の「記録と投入と解放の保留（1/3）」 | `grep -n 'fn copy_buffer_to_buffer\|fn clear_buffer' crates/contract/src/backend_vulkan.rs` |
| 同じ表の `queue()` の行と「今の値の補い」の同じ行の `submit`・`submit_many` | 記録先ごとの command buffer に、積んだコピー・クリアを記録して投入する | `grep -n 'fn issue_recorded' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 420345fa）

上の節の値のうち、TASK-393 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-offscreen-target](vulkan-offscreen-target.md) の「描画先の作成と破棄（1/3）」。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の要る試験（4/5）」の `graphics_request_returns_a_device_with_feature_graphics` の行の `graphics()` | `None` → `Some`。feature `graphics` のビルドの `Profile::Graphics` の device だけで、`ComputeOnly` の device は `None` のまま | `grep -n 'fn graphics' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 5ac58233）

上の節の値のうち、TASK-601 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-on-complete](vulkan-on-complete.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の device の値の表の `queue()` の行と「今の値の補い」の同じ行の `on_complete` | 終端なら呼び出しの中で 1 回呼ぶ。終わっていなければ登録して戻り、後の駆動の呼び出しの中で終端と分かった時に呼ぶ。別の device の印・世代違いの印・払い出していない番号・ロストした device は、登録せずにその場で `Lost` | `grep -n 'fn on_complete' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 7c26bfae）

上の節の値のうち、TASK-870 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-graphics-device](vulkan-graphics-device.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「初期化の失敗の差し込み（3/5）」の provider の数と、試験の表の「7 個」 | 8 個。加わったのは `VulkanNoDynamicRenderingProvider`（文字列の頭は `get_physical_device_features2: `） | `grep -n 'VulkanNoDynamicRenderingProvider' crates/contract/src/backend_vulkan.rs` |
| 「device の取得と診断（2/5）」の呼び出しの順の表と、作成で有効にする機能の箇条 | `Graphics` は家族の選択の後に実効の版 1.3 以上と `dynamicRendering` を照らし、欠けば `DeviceUnavailable`、満たせば `dynamicRendering` も有効にする。`ComputeOnly` は照らさず有効にしない | `grep -n 'required_dynamic_rendering(' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base fd09a0cd）

上の節の値のうち、TASK-791 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-dispatch-record](vulkan-dispatch-record.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「device の取得と診断（2/5）」の device の値の表の `queue()` の行と「今の値の補い（base b57d039）」「今の値の補い（base 652158d）」の同じ行の `dispatch_ex` | 契約の crate の単体試験のビルドでは、照らしを通った dispatch を記録先に積んで `Ok(())` を返し、`submit`・`submit_many` が command buffer に記録する。ほかのビルドは `Unsupported` | `grep -n 'fn dispatch_ex' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 07f7f2f9）

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| `memory()` の `download_async`（2/5、base 6c0ebb63） | [vulkan-download-async](vulkan-download-async.md)（TASK-331） | `grep -n 'fn download_async' crates/contract/src/backend_vulkan.rs` |
