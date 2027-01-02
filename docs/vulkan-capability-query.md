# Vulkan の背後実装の能力の問合せ（TASK-174）の所在と本リポの現状

TASK-174 の作業のうち、Vulkan の背後実装の `Capabilities::query`・`query_ex` が答える能力の表と問合せの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-174。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | `crates/contract/src/backend_vulkan.rs` |
| 部品 | `instance_api_version`・`CapabilitySnapshot`・`VulkanRule`・`VULKAN_FEATURE_TABLE`・`vulkan_capability_of` | `grep -n 'instance_api_version\|CapabilitySnapshot\|VULKAN_FEATURE_TABLE\|vulkan_capability_of' crates/contract/src/backend_vulkan.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module。device に触るのは `#[ignore = "requires a Vulkan device"]` 付きの 1 本だけで、通常の `cargo test` では流れない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan` |

## 能力の表と問合せ（1/3）

device を作る時点（`request`）で、判定の材料を 1 回だけ捕捉する。
`query`・`query_ex` は捕捉した値と能力の表だけから答え、下位の API を呼ばない。`query` は `query_ex` の level と同じ値を返す。

捕捉の手順:

| 順 | 呼び出し | 捕捉する値 |
| -- | -------- | ---------- |
| 1 | `try_enumerate_instance_version` | instance に指定する版。`Ok(Some(v))` は `v` と 1.3 の小さいほう、`Ok(None)` は 1.0。variant が 0 以外の版は 1.0 として扱ってから丸める。問合せの失敗は `VkResult` を写して `request` を失敗させる |
| 2 | `get_physical_device_properties` | 物理 device の `apiVersion`。版は instance に指定した版と物理 device の `apiVersion` の小さいほう（variant が 0 以外の版は 1.0 として扱ってから小さいほうを取る） |
| 3 | `get_physical_device_properties2`（`pNext` に `VkPhysicalDeviceSubgroupProperties`） | `supportedOperations`・`supportedStages`。版が 1.1 以上のときだけ呼ぶ（variant が 0 以外の版は 1.0 になるので呼ばない） |

表は次の 3 行:

| 鍵 | 規則 | `source` |
| -- | ---- | -------- |
| `FEATURE_SUBGROUP` | 版が 1.1 以上で、`supportedOperations` が `BASIC`・`VOTE`・`ARITHMETIC`・`BALLOT`・`SHUFFLE`・`SHUFFLE_RELATIVE`・`QUAD` をすべて含み、`supportedStages` が `COMPUTE` を含む | Vulkan: VkPhysicalDeviceSubgroupProperties |
| `FEATURE_SUBGROUP_BARRIER` | `FEATURE_SUBGROUP` と同じ | Vulkan: VkPhysicalDeviceSubgroupProperties |
| `FEATURE_MAPPABLE_PRIMARY_BUFFERS` | 捕捉がある場合は API バージョンと subgroup の性質によらず `S1`（根拠なし）。捕捉が無い場合は下の表のとおり `S0` | Vulkan: vkMapMemory (HOST_VISIBLE \| HOST_COHERENT memory type) |

返す値:

| 入力 | level | 理由 | 根拠 |
| ---- | ----- | ---- | ---- |
| 捕捉が無い（表の 3 行。公開 API からは届かず、表の関数に `None` を渡したときの値。`request` が返す device は、版が 1.1 未満でも捕捉を持つ） | `S0` | なし | なし |
| `FEATURE_MAPPABLE_PRIMARY_BUFFERS` で、捕捉がある | `S1` | なし | なし |
| subgroup の 2 行で、版が 1.1 以上で、7 つの操作と `COMPUTE` を含む | `S1` | なし | `RuntimeApi` |
| subgroup の 2 行で、上の条件のどれかが成り立たない | `Unsupported` | `NotSupported` | `RuntimeApi` |
| 表に行の無い鍵（捕捉の成否によらない） | `Unsupported` | `UnknownFeature` | なし（core の `UNLISTED_FEATURE_QUERY`） |

`S2` 以上を返す分岐は無い。

試験（device に触らない）:

| 試験 | 確かめること |
| ---- | ------------ |
| `instance_api_version_caps_and_propagates_failures` | 1.4.329 が 1.3 に、1.2.198 がそのまま、`Ok(None)` が 1.0、variant が 0 以外の版が 1.0、失敗がそのまま `Err` で返る |
| `capture_reads_subgroup_only_from_1_1` | 実効の版が 1.0 の側・variant が 0 以外の版では subgroup の取得が呼ばれず、1.1 以上（1.1・1.3）のときだけ取得して捕捉に入る |
| `effective_version_is_the_smaller_side_and_ignores_foreign_variants` | 実効の版が 1.0・1.1・1.3 の両側の組み合わせで小さいほう、patch 違いでも小さいほう、variant のビットが立った版は 1.0 になる |
| `subgroup_gate_opens_from_1_1_and_closes_for_foreign_variants` | 1.1 以上の門が、1.0（patch 違いを含む）で閉じ、1.1・1.3.250・2.0 で開き、variant のビットが立った版と 0 で閉じる |
| `clamp_uses_major_minor_and_ignores_foreign_variants` | 上限 1.3 の丸めが、1.3.250 と 2.0 を 1.3.0 に、1.2.198 をそのまま、variant のビットが立った版を 1.0 にする |
| `subgroup_rows_follow_the_version_operations_and_stages` | subgroup の 2 行が版 1.1・1.3 と 7 つの操作と `COMPUTE` で `S1`、版 1.0・性質なし・`COMPUTE` なし・操作のどれか 1 つの欠けで `Unsupported` |
| `mappable_is_s1_whenever_the_capture_holds` | `FEATURE_MAPPABLE_PRIMARY_BUFFERS` が版 1.0 で性質なしでも、版 1.3 で操作が `BASIC` だけでも `S1`・理由なし・根拠なし |
| `missing_capture_gives_s0_on_the_rows` | 捕捉が無いとき、表の 3 行が `S0`・理由なし・根拠なし、行の無い鍵が `UNLISTED_FEATURE_QUERY` |
| `no_key_returns_s3_or_above` | 鍵の一覧のすべての鍵 × 捕捉が無い場合と版 1.0・1.1・1.3 × 性質 3 通りで、level が `S0`・`S1`・`Unsupported` のどれか |
| `keys_without_a_row_are_unlisted` | 表に行の無い鍵が、どの捕捉の値でも `UNLISTED_FEATURE_QUERY` と等しく、その数が鍵の一覧の数から 3 を引いた数 |
| `ids_outside_the_key_list_are_unlisted` | 鍵の一覧の外の 5 つの ID が、どの捕捉の値でも `UNLISTED_FEATURE_QUERY` と等しい |
| `table_passes_the_common_checks` | 表の鍵が一覧にあり重ならない（`check_table_keys`）。一覧のすべての鍵の値が共通の規則を通る（`check_table_queries`）。feature `test-support` を付けたときだけある |

device の要る試験（`#[ignore]`）:

| 試験 | 確かめること |
| ---- | ------------ |
| `subgroup_rows_of_an_opened_device_follow_an_independent_query` | `open_device` が選んで保持した物理 device のハンドルから独立に取得した版と subgroup の性質を、device が保持した捕捉値と直に比べる。instance の作成で渡した版も device が記録し、ローダの版と上限 1.3 から試験の中で直に出した期待値と突き合わせる。さらにその値を使い、subgroup の 2 行の `query`・`query_ex` も一致する |
| `crates/contract/tests/backend_vulkan_device.rs` の各試験（`captured_capability_reaches_query_and_query_ex` など） | request で作った device の `query`・`query_ex` が捕捉した値に従う |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan`（`test-support` を足すと `table_passes_the_common_checks` も走る）。device の要る試験は `#[ignore = "requires a Vulkan device"]` 付きで、CI では流れない。

unsafe の block の数は、期待値を管理する試験 `crates/contract/tests/backend_vulkan_unsafe_count.rs` が確かめる（`cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count`）。

## device の要る試験（2/3）

`crates/contract/tests/backend_vulkan_capability.rs` に置く。`required-features` は `backend-vulkan` と `test-support`。
どの試験も `#[ignore = "requires a Vulkan device"]` 付きで、既定では流れない。

| 試験 | 確かめること |
| ---- | ------------ |
| `selected_features_return_the_expected_values` | `ComputeOnly` の device で、`FEATURE_SUBGROUP`・`FEATURE_SUBGROUP_BARRIER` が `S1`・理由なし・`RuntimeApi`。`FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX`・`FEATURE_SHADER_F16`・`FEATURE_SHADER_FLOAT32_ATOMIC`・`FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`・`FEATURE_VULKAN_EXTERNAL_MEMORY_FD`・`FEATURE_EXPERIMENTAL_MESH_SHADER`・`FEATURE_MULTI_DRAW_INDIRECT_COUNT`・`FEATURE_TEXTURE_COMPRESSION_ASTC_HDR` が `UNLISTED_FEATURE_QUERY`。`FEATURE_MAPPABLE_PRIMARY_BUFFERS` の値は、`crates/contract/tests/backend_vulkan_device.rs` の `captured_capability_reaches_query_and_query_ex` が確かめる |
| `every_key_passes_the_common_rules_without_s0` | 鍵の一覧のすべての鍵が共通の規則（`check_query_ex`）を通り、`query` が `query_ex` の level と等しく、level が `S0` でない。鍵ごとに `query: feature=<鍵> level=<値> reason=<値> evidence=<値>` の 1 行を標準出力に出す |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_capability` の `test result:` の行は `0 passed; 0 failed; 2 ignored`。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-174。ポインタのみ）。

時点のコミット: `814d74b5`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | `backend-vulkan` の lib の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan` | `22 passed; 0 failed; 1 ignored` |
| 2 | `backend-vulkan,test-support` の lib の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib backend_vulkan` | `42 passed; 0 failed; 1 ignored` |
| 3 | 能力の問合せの device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_capability` | `0 passed; 0 failed; 2 ignored` |
| 4 | device の取得の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_device` | `0 passed; 0 failed; 7 ignored`（`graphics` が無いと 6） |
| 5 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 6 | 依存の検査と承認の記録の件数 | `make deps-check`・`make deny`・`grep -c '^\[\[approval\]\]' deps-approved.toml` | どちらも終了コード 0・件数 6 |
| 7 | 公開 API の SDK の型の検査 | `make public-api-sdk-check` | `sdk_type_refs_total=0` |
| 8 | wasm32 の背後実装の検査 | `make wasm-backend-check` | `ok: all 3 configurations match` |
| 9 | CI（1/3 の PR・2/3 の PR） | `gh pr checks 8500`・`gh pr checks 8507` | 抜き出した 3 行がどちらも `pass` |

device の要る試験は、lib の 1 本・`backend_vulkan_device.rs` の 7 本・`backend_vulkan_capability.rs` の 2 本が `ignored` と数えられる。

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
1
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_device 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
7
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_capability 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
2
$ gh pr checks 8500 | grep -F -e 'make verify (fmt + clippy + test)' -e 'make verify + build-profiles (macos-latest)' -e 'make deny (cargo-deny)' | cut -f1,2
make deny (cargo-deny)	pass
make verify (fmt + clippy + test)	pass
make verify + build-profiles (macos-latest)	pass
$ gh pr checks 8507 | grep -F -e 'make verify (fmt + clippy + test)' -e 'make verify + build-profiles (macos-latest)' -e 'make deny (cargo-deny)' | cut -f1,2
make deny (cargo-deny)	pass
make verify (fmt + clippy + test)	pass
make verify + build-profiles (macos-latest)	pass
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 能力の判定の材料を request で捕捉し、能力の問合せの表を実装する | #3754 |
| 2/3 | 能力の問合せの device の要る試験を ignore 付きで足す | #3755 |
| 3/3 | 完了の条件の確かめ | #3756 |

## 今の値の補い（base a39582f）

上の節の値のうち、TASK-180 の 1/3 で変わったもの。上の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-capability-list](vulkan-capability-list.md) の「表示先の鍵の行とテクスチャの大きさの上限（1/3）」。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 能力の表 | 表示先の鍵は 3 行の表と別の 1 行の表にある。3 行の表の行と値は変わらない | `grep -n 'static VULKAN_SURFACE_TABLE' crates/contract/src/backend_vulkan.rs` |
| `query_ex(FEATURE_SURFACE)` | 捕捉のある device で `Unsupported`・`NotSupported`・根拠なし。捕捉が無いときは `S0` | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib backend_vulkan::tests::surface_key` |

## 今の値の補い（base 23664f95）

上の節の値のうち、TASK-1196 の 1/2 で変わったもの。上の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-address-mode-query](vulkan-address-mode-query.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 能力の表の行数 | 5 行。末尾の 2 行がアドレスモードの 2 つの鍵 | `grep -n 'static VULKAN_FEATURE_TABLE' crates/contract/src/backend_vulkan.rs` |
| `S2` 以上を返す分岐 | 2 つの鍵は捕捉のあるとき `S2`・理由なし・根拠 `RuntimeApi`。ほかの鍵は変わらない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::address_mode` |
| `keys_without_a_row_are_unlisted` | 鍵の数から差し引く行の数が 5 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib backend_vulkan::tests::keys_without_a_row` |
| `no_key_returns_s3_or_above` | 2 つの鍵だけ `S2` も許し、`S3` 以上はどの鍵でも許さない | 同左の `no_key_returns` |
| `backend_vulkan_capability.rs` の `#[ignore]` | 3 本 | `grep -c '^#\[ignore' crates/contract/tests/backend_vulkan_capability.rs` |

## 今の値の補い（base 6e79e76f）

`VulkanDevice` が答える値の鍵の追加分（TASK-1260）。`open_device` が物理 device の上限から写した値を `VulkanDevice` が持ち、問合せはその値を返す。

| 値の鍵 | 前の `query_value` の答え | 今の答えの値（`VkPhysicalDeviceLimits` の欄） |
| --- | --- | --- |
| `limit:max_compute_invocations_per_workgroup` | `UNLISTED_LIMIT_VALUE_QUERY` | `maxComputeWorkGroupInvocations` |
| `limit:max_compute_workgroup_size_x` | 同上 | `maxComputeWorkGroupSize[0]` |
| `limit:max_compute_workgroup_size_y` | 同上 | `maxComputeWorkGroupSize[1]` |
| `limit:max_compute_workgroup_size_z` | 同上 | `maxComputeWorkGroupSize[2]` |

- 4 つの答えは段階 `S2`・根拠 `RuntimeApi`。ほかの値の鍵は `UNLISTED_LIMIT_VALUE_QUERY`。
- 4 つのどれかが 0 の上限には、`workgroup_limits` が該当の欄の名前を含む `DeviceUnavailable` を返し、`open_device` はそのエラーをそのまま返す。

| 確かめること | 試験 |
| --- | --- |
| 4 つの鍵の値と根拠、残りの 53 件が `None` | `four_keys_answer_and_the_rest_do_not` |
| 0 の値を含む上限が `DeviceUnavailable` になる | `a_zero_is_device_unavailable` |
| 開いた device の 4 つの答えが独立に読んだ上限と一致し、`query_ex` とも等しい（device が要る） | `limits_of_an_opened_device_follow_an_independent_query` |

device の要らない 2 本を流すコマンド。

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-vulkan --lib workgroup_limit_tests
```

device の要る 1 本を流すコマンド。

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-vulkan --lib limits_of_an_opened_device_follow_an_independent_query -- --ignored
```

## 今の値の補い（TASK-2061）

compute の拡張の鍵は、能力の表・表示先の表とは別の表 `VULKAN_COMPUTE_EXTENSION_TABLE` で答える（TASK-2061。[vulkan-compute-extension-capability](vulkan-compute-extension-capability.md)）。`FEATURE_QUERY_KEYS` の鍵の値は変わらない。
