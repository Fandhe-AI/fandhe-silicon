# WebGPU の口に当たる能力の問合せの行の所在と現状の事実（TASK-155）

本リポのコードと公開テストから観測できる事実だけを記録する。記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-155。ポインタのみ）。

## 所在

| 物 | 場所 | 内容 |
| -- | ---- | ---- |
| 鍵 2 件 | `crates/core/src/capability.rs` の `WEBGPU_DEVICE_PORT`・`WEBGPU_HANDLE_PORT` | `FeatureId`。文字列は定数の定義を正とする |
| 返す値 | 同 `WEBGPU_PORT_UNSUPPORTED` | 段階 `Unsupported`・理由 `NoApi`・根拠なし |
| 共通の検査 | `crates/core/src/capability_rule.rs` の `check_webgpu_ports`（feature `test-support`） | 2 件の鍵で `query` と `query_ex` が上の値かを確かめ、違反を全部返す |

上の 3 件は定数で、関数ではない。

## 対応するテスト

`crates/core/tests/capability_webgpu_ports.rs`（`cargo test -p fandhe-silicon-core --features test-support --test capability_webgpu_ports`）。行ごとのテストが、鍵と値、共通の規則（`check_query`）の通過、行の欠落（`S0`）・理由違い・根拠付き・`query` と `query_ex` の食い違い（違反の中身を含む）・`query` だけ `Unsupported` を返す実装の拒否を確かめる。

## 現状

- 2 件の鍵に上の値を求める規則を `check_webgpu_ports` が確かめる。core の試験は表を持つスタブ（`CapabilityTable`）などの実装に当てる。試験用の device（`StubDevice`）も 2 つの鍵に同じ値を返し、この検査を通す
- 公開の名前の検査 `scripts/public-api-webgpu-check.sh` の範囲は [public-api-webgpu-check](public-api-webgpu-check.md) に従う

## Metal の背後実装の返し（1/5）

| 物 | 場所 | 内容 |
| -- | ---- | ---- |
| 分岐 | `crates/contract/src/backend_metal.rs` の `metal_capability_of` の最初の文 | 2 件の鍵のとき、表と捕捉の値を読まずに `WEBGPU_PORT_UNSUPPORTED` を返す |
| 経路 | 同 `MetalDevice` の `query`・`query_ex` | どちらも上の関数を通る（probe の結果は `Unsupported` を変えない） |

2 件の鍵は鍵の一覧（機能・downlevel・上限・形式）の外にあり、機能の表・形式の鍵の表・表示先の表・probe の登録の表のどれにも行を持たない。

device に触れない試験（どの OS でも流れる）。

| 試験（`backend_metal::webgpu_port_tests::`） | 内容 |
| -------------------------------------------- | ---- |
| `webgpu_ports_return_the_unsupported_value_for_every_capture` | 捕捉の値のすべて（捕捉の失敗・family なし・世代 1〜9、それぞれ BC 圧縮の有無）と probe の 3 通り（なし・全通過・全不通過）で、2 件の鍵が `WEBGPU_PORT_UNSUPPORTED` と等しい |
| `webgpu_ports_are_outside_every_key_list_and_table` | 2 件の鍵が 4 つの鍵の一覧と 3 つの表と probe の登録の表のどこにも無い |
| `webgpu_ports_pass_the_common_check` | feature `test-support` のとき、上の捕捉の値と probe の組すべてで `check_webgpu_ports` が `Ok` |

device の要る試験は `crates/contract/tests/backend_metal_capability.rs` の `webgpu_ports_return_the_unsupported_value_over_the_device`。macOS でだけビルドされ、`#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付くので既定では流れない。

確かめ方。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::webgpu_port_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib backend_metal::webgpu_port_tests
```

## Vulkan の背後実装の返し（2/5）

| 物 | 場所 | 内容 |
| -- | ---- | ---- |
| 分岐 | `crates/contract/src/backend_vulkan.rs` の `vulkan_capability_of` の最初の文 | 2 件の鍵のとき、表と捕捉の値を読まずに `WEBGPU_PORT_UNSUPPORTED` を返す |
| 経路 | 同 `VulkanDevice` の `query`・`query_ex` | どちらも上の関数を通る |

2 件の鍵は鍵の一覧（機能・downlevel・上限・形式）の外にあり、機能の表・表示先の表・形式の鍵の表のどれにも行を持たない。

device に触れない試験（どの OS でも流れる）。捕捉の値は、捕捉なし・版 1.0／1.1／1.3 と subgroup の 3 通りの組、およびそれぞれの形式の捕捉 2 通り。

| 試験（`backend_vulkan::tests::`） | 内容 |
| --------------------------------- | ---- |
| `webgpu_ports_return_the_unsupported_value_for_every_capture` | 捕捉の値のすべてで、2 件の鍵が `WEBGPU_PORT_UNSUPPORTED` と等しい |
| `webgpu_ports_are_outside_every_key_list_and_table` | 2 件の鍵が 4 つの鍵の一覧と 3 つの表のどこにも無く、形式の問合せも `None` を返す |
| `webgpu_ports_pass_the_common_check` | feature `test-support` のとき、上の捕捉の値のすべてで `check_webgpu_ports` が `Ok` |

device の要る試験は `crates/contract/tests/backend_vulkan_capability.rs` の `webgpu_ports_return_the_unsupported_value_over_the_device`。`#[ignore = "requires a Vulkan device"]` が付くので既定では流れない。

確かめ方。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::webgpu_ports
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib backend_vulkan::tests::webgpu_ports
```

## CUDA の背後実装の返し（3/5）

| 物 | 場所 | 内容 |
| -- | ---- | ---- |
| 分岐 | `crates/contract/src/backend_cuda.rs` の `cuda_capability_of` の最初の文 | 2 件の鍵のとき、表と捕捉の値と probe を読まずに `WEBGPU_PORT_UNSUPPORTED` を返す |
| 経路 | 同 `CudaDevice` の `query`・`query_ex` | どちらも上の関数を通る |

2 件の鍵は鍵の一覧（機能・downlevel・上限・形式）の外にあり、`CUDA_FEATURE_TABLE` にも probe の登録の表にも行を持たない。

device に触れない試験（どの OS でも流れる）。捕捉の値は、compute capability 6 値とホストメモリのマップの属性 3 値の組、および probe の 3 通り（捕捉なし・全通過・全不通過）。

| 試験（`backend_cuda::capability_list_tests::`） | 内容 |
| ---------------------------------------------- | ---- |
| `webgpu_ports_return_the_unsupported_value_for_every_capture` | 捕捉の値のすべてで、2 件の鍵が `WEBGPU_PORT_UNSUPPORTED` と等しい |
| `webgpu_ports_are_outside_every_key_list_and_table` | 2 件の鍵が 4 つの鍵の一覧と、機能の表・probe の表のどこにも無い |
| `webgpu_ports_pass_the_common_check` | feature `test-support` のとき、上の捕捉の値のすべてで `check_webgpu_ports` が `Ok` |

device の要る試験は `crates/contract/tests/backend_cuda_capability.rs` の `webgpu_ports_return_the_unsupported_value_over_the_device`。`#[ignore = "requires a CUDA device"]` が付くので既定では流れない。

確かめ方。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::capability_list_tests::webgpu_ports
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::capability_list_tests::webgpu_ports
```
