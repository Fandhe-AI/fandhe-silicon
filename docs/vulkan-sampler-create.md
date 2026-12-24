# Vulkan の背後実装のサンプラーの作成（TASK-404）の所在と本リポの現状

Vulkan の背後実装の device は、`TextureOps::create_sampler` でサンプラーを作る。作成の鍵 `API_DEVICE_CREATE_SAMPLER` にも値を返す。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-404。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 作成の本体 | `crates/contract/src/backend_vulkan/sampler.rs` の `VulkanDevice::create_sampler_impl`。`texture.rs` の `create_sampler` が呼ぶ。子モジュールは非公開 | 同ファイル |
| 照らし | 同じファイルの `validate_sampler_descriptor`・`check_sampler_capabilities`・`sampler_create_info`。通った値が `CheckedSampler` で、非公開の module `checked` の `new` だけが作り、下位の作成はこの値だけを受ける | 同ファイル |
| 数の上限 | 同じファイルの `create_and_register`。上限は `open_device` が `maxSamplerAllocationCount` から 1 回捕捉して `VulkanDevice` の欄に持つ | 同ファイル |
| サンプラーの表 | 同じファイルの `SamplerTable`。`VulkanDevice` の専用の錠 `samplers` に置き、バッファの表の錠と同時に持たない | `grep -n 'samplers' crates/contract/src/backend_vulkan.rs` |
| 下位の呼び出し | 同じファイルの `SamplerCalls` と、その実物の `VulkanSamplerCalls`。`unsafe` はこの実物の中だけにある | 同ファイル |
| 破棄 | 同じファイルの `release_on_drop`。device の `Drop` が呼ぶ。破棄の操作は公開しない | 同ファイル |
| 作成の鍵 | `crates/contract/src/backend_vulkan.rs` の `vulkan_capability_of` の先頭と、`texture::create_texture_query` | 同ファイル |
| 試験 | `backend_vulkan::sampler::tests`。device に触らない | 下の「確かめ方」 |
| unsafe の個数 | `crates/contract/tests/backend_vulkan_unsafe_count.rs` の `src/backend_vulkan/sampler.rs` の行 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` |

## 作成で照らす順と返す値

| 順 | 照らすこと | 返す値 |
| -- | ---------- | ------ |
| 1 | ロストの後 | `DeviceLost`（呼んだ時点の世代）。下位を呼ばない |
| 2 | 記述子の値（下の一覧） | `InvalidArgument`（欄の名前と規則を英語で載せる） |
| 3 | 能力の 4 行（下の一覧） | `CapabilityInsufficient` |
| 4 | device が開いていない | `DeviceUnavailable` |
| 5 | 表にある数が `maxSamplerAllocationCount` 以上 | `CapacityExceeded`（`op` は `create_sampler`、`capacity` は上限）。下位を呼ばない |
| 6 | 識別子が尽きた | `AllocationFailed`（`requested_bytes` は 0） |
| 7 | 下位の失敗 | メモリ不足は `AllocationFailed`、`VK_ERROR_DEVICE_LOST` は device をロストへ移して `DeviceLost`、ほかは `BackendFailure` |

拒否と失敗の後は、表も識別子の払い出しも変えない。識別子は 1 から払い出し、再利用しない。

### 記述子の値の拒否（順）

1. `lod_min_clamp` が有限でない
2. `lod_max_clamp` が有限でない
3. `lod_min_clamp` が 0 未満
4. `lod_max_clamp` が `lod_min_clamp` 未満（等しいのは通る）
5. `anisotropy_clamp` が 0
6. `anisotropy_clamp` が 16 超
7. `anisotropy_clamp` が 1 でなく、拡大・縮小・mip のフィルタのどれかが `Linear` でない

### 能力の 4 行（順）

どれも要る段階は `S1`。device 自身の問合せに当てる。Vulkan の能力の表にこれらの機能の行が無いので、該当する記述子は全部ここで拒まれる。

| 順 | 当たる記述子 | 機能 |
| -- | ------------ | ---- |
| a | どれかの軸が `ClampToBorder` で、境界色が `Zero` でない（無いを含む） | `FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER` |
| b | 境界色が `Zero` | `FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO` |
| c | `anisotropy_clamp` が 2 以上 | `DOWNLEVEL_ANISOTROPIC_FILTERING` |
| d | 比較関数がある | `DOWNLEVEL_COMPARISON_SAMPLERS` |

c は、device の作成で異方性の機能を有効にしていないので、問合せが満たしても `CapabilityInsufficient`（`required` と `actual` は問合せの値のまま）で拒む。

## 作るサンプラーの値

アドレスモード・フィルタ・mip のモード・比較関数・境界色は `match` で `vk::*` の値へ写す。LOD の下限・上限は記述子の値、LOD の偏りは 0、座標は正規化、異方性は無効（最大 1.0）。境界色が無い記述子と `Zero` は `FLOAT_TRANSPARENT_BLACK` を明示で渡す。`pNext` と旗は無い。

## 破棄

表に残るサンプラーは、device の `Drop` が `vkDestroySampler` で破棄する。投入の資源を漏らす側（`Native` の `leak`）では破棄しない。

## device の要る試験（2/3）

`crates/contract/tests/backend_vulkan_sampler.rs`（`required-features` は `backend-vulkan` と `fault-injection`）。公開の口（`VulkanDeviceProvider::request` から `Device::textures()`）だけを呼ぶ。どれも `#[ignore = "requires a Vulkan device"]` で、`--ignored` を付けたときだけ走る。

| 試験 | 確かめること |
| ---- | ------------ |
| `both_profiles_have_textures_and_answer_s2_for_both_create_keys` | 2 つのプロファイルで `textures()` が `Some`、テクスチャとサンプラーの作成の鍵がどちらも S2（理由・根拠なし） |
| `default_descriptor_creates_a_sampler_on_the_same_device` | 既定の記述子で作れ、識別子は 1、device の識別子と世代がバッファと等しい |
| `creation_after_a_simulated_loss_is_device_lost` | 模擬のロストの後の作成が `DeviceLost`（世代は device の値） |
| `rejected_descriptors_return_their_errors_without_skipping_an_identifier` | 記述子の値の拒否 7 種が `InvalidArgument`（欄の名前入り）、能力の 4 行が `CapabilityInsufficient`（`required` は S1、`actual` は device の問合せの値）、拒否の後の作成の識別子が飛ばない |
| `creation_stops_at_exactly_the_sampler_allocation_limit` | 作れた数がちょうど `CapacityExceeded` の `capacity`、上限の後も同じ値を返す |

前提: 実効の版が 1.3 以上の device（1.3 未満では、`Profile::ComputeOnly` の `textures()` が `None`、`Profile::Graphics` の request が `DeviceUnavailable` で、試験は落ちる）。`Profile::Graphics` を使う試験は feature `graphics` を足して流す（無いと request が `InvalidCombination`）。サンプラーの破棄の操作は公開しないので、試験は handle を解放しない。

件数だけを確かめるコマンド（`5 ignored` で通る）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_sampler
```

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::sampler
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
make check && make verify
```

試験は、記述子の値の拒否と順、能力の行の拒否と順、拒否が下位の作成を呼ばないこと、写しの全値、数の上限と拒否の後の表、識別子の払い出し、失敗の写し、`Drop` での破棄、作成の鍵の値を確かめる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-404。ポインタのみ）。

### device に触らない試験

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::sampler
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::sampler
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

通るときの出力で見るところ:

- 先の 2 本は `test result: ok.` の行で `failed` が 0、`passed` が 9（`backend_vulkan::sampler::tests` の `#[test]` の数）。フィルタは部分一致なので、試験の名前がすべて `backend_vulkan::sampler::tests::` で始まることも見る
- 後の 1 本は `test result: ok. 1 passed; 0 failed`（この試験は `required-features` を持たない）

### device の要る試験の件数

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_sampler
```

通るときの出力は `0 passed; 0 failed; 5 ignored`。

### device の要る 5 本

どれも `#[ignore = "requires a Vulkan device"]` で、`--ignored` を付けたときだけ走る。先頭の 1 本は `Profile::Graphics` を request するので、feature `graphics` を足す。実効の版が 1.3 未満の device では、`Profile::ComputeOnly` の device の `textures()` が `None`、`Profile::Graphics` の `request` が `DeviceUnavailable` になる（描画の device の要件は [vulkan-graphics-device](vulkan-graphics-device.md)）。試験は `textures()` の `None` で落ちる（先頭の 1 本も `Profile::ComputeOnly` を先に照らす）。

5 本をまとめて流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_sampler -- --ignored
```

通るときの出力は `5 passed; 0 failed`。

1 本ずつ流す。通るときの出力は `1 passed`。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_sampler -- --ignored --exact both_profiles_have_textures_and_answer_s2_for_both_create_keys
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_sampler -- --ignored --exact creation_after_a_simulated_loss_is_device_lost
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_sampler -- --ignored --exact creation_stops_at_exactly_the_sampler_allocation_limit
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_sampler -- --ignored --exact default_descriptor_creates_a_sampler_on_the_same_device
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_sampler -- --ignored --exact rejected_descriptors_return_their_errors_without_skipping_an_identifier
```

## 今の値の補い（base 0970f0ec）

記録時点の表と既存の節は書き換えない。以下は base `0970f0ec` の今の値（TASK-1196。[vulkan-address-mode-query](vulkan-address-mode-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の 4 行（順）」の「能力の表にこれらの機能の行が無いので、該当する記述子は全部ここで拒まれる」 | 4 つとも行が無い → `FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER`・`FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO` の 2 つは能力の表に行があり、捕捉が成功した device では `S2` を返し、要る段階 `S1` を満たすので、この照らしでは拒まれない。異方性フィルタと比較のサンプラーの 2 つは前のまま | `grep -n 'static VULKAN_FEATURE_TABLE' crates/contract/src/backend_vulkan.rs` |
| 「device の要る試験（2/3）」の `rejected_descriptors_return_their_errors_without_skipping_an_identifier` の「能力の 4 行が `CapabilityInsufficient`」 | 4 行 → 2 行（`DOWNLEVEL_ANISOTROPIC_FILTERING`・`DOWNLEVEL_COMPARISON_SAMPLERS`）。2 つのアドレスモードは同じファイルの `address_mode_creation_agrees_with_the_device_query` が、問合せと作成の結果が合うことを照らす | `grep -n 'let insufficient' -A 13 crates/contract/tests/backend_vulkan_sampler.rs` |
| 件数だけを確かめるコマンドの出力 | `5 ignored` → `6 ignored` | `cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_sampler` |
