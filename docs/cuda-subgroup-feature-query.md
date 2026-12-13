# CUDA の背後実装の subgroup の 3 機能の問合せの値（TASK-1135）の所在と本リポの現状

TASK-1135 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` が subgroup の 3 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1135。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_cuda.rs` の `CUDA_FEATURE_TABLE` の `FEATURE_SUBGROUP`・`FEATURE_SUBGROUP_BARRIER`・`FEATURE_SUBGROUP_VERTEX` の 3 行 | `grep -n 'FEATURE_SUBGROUP' crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `runtime_decided`、下限の `MIN_COMPUTE_CAPABILITY` | 同左 |
| 規則の当て方 | 同じファイルの `evaluate`（`cuda_capability_of` から呼ばれる） | 同左 |
| probe の登録の表 | 同じファイルの `CUDA_PROBE_TABLE`・`cuda_probe_apply`・`CUDA_PROBE_PASSED_QUERY`・`cuda_capability_with_probe`（`CudaDevice` の `query`・`query_ex` が通る） | `grep -n 'CUDA_PROBE' crates/contract/src/backend_cuda.rs` |
| device に触らない試験 | `backend_cuda.rs` の `subgroup_vertex_feature_tests` module の 4 本 | 下の「確かめ方」 |

## 3 機能の行（1/6〜2/6）

3 行の規則は `CudaRule::MinComputeCapability` で、属性（ホストメモリのマップの可否）は 3 行のどれでも読まない。

| 鍵 | 規則 | `source` |
| -- | ---- | -------- |
| `FEATURE_SUBGROUP` | 5.0 以上 | `CUDA C++ Programming Guide: Warp Shuffle Functions` |
| `FEATURE_SUBGROUP_BARRIER` | 7.0 以上 | `CUDA C++ Programming Guide: Independent Thread Scheduling` |
| `FEATURE_SUBGROUP_VERTEX` | 5.0 以上 | `CUDA C++ Programming Guide: Warp Shuffle Functions` |

`evaluate` は、compute capability が `MIN_COMPUTE_CAPABILITY`（7.5）より低ければ規則によらず `runtime_decided(false)` を返す。7.5 以上では 3 行の下限（5.0・7.0・5.0）がどれも 7.5 以下なので、`runtime_decided(true)` を返す。

| 鍵 | 7.5 以上（probe なし・通らない） | 7.5 以上で probe が通った | 7.5 より低い |
| -- | -------------------------------- | ------------------------- | ------------ |
| `FEATURE_SUBGROUP` | `S2`・理由なし・`RuntimeApi` | `S3`・理由なし・`ProbeCompile` | `Unsupported`・`NotSupported`・`RuntimeApi` |
| `FEATURE_SUBGROUP_BARRIER` | `S2`・理由なし・`RuntimeApi` | `S3`・理由なし・`ProbeCompile` | `Unsupported`・`NotSupported`・`RuntimeApi` |
| `FEATURE_SUBGROUP_VERTEX` | `S2`・理由なし・`RuntimeApi` | `S2`・理由なし・`RuntimeApi`（変わらない） | `Unsupported`・`NotSupported`・`RuntimeApi` |

`CUDA_PROBE_TABLE` は 3 行で、鍵は `FEATURE_SHADER_FLOAT32_ATOMIC`・`FEATURE_SUBGROUP`・`FEATURE_SUBGROUP_BARRIER`。`cuda_probe_apply` は、表の値が `S2` でその鍵の probe が通ったときだけ `CUDA_PROBE_PASSED_QUERY` を返す。`FEATURE_SUBGROUP_VERTEX` は登録の表に無いので、probe が全部通っても `S2` のまま返る。

## device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `subgroup_vertex_feature_tests::the_subgroup_vertex_key_has_one_row_equal_to_the_subgroup_row` | `FEATURE_SUBGROUP_VERTEX` の行が 1 つで、規則と `source` が `FEATURE_SUBGROUP` の行と等しい |
| `subgroup_vertex_feature_tests::the_subgroup_vertex_value_follows_the_compute_capability` | 属性（不明・偽・真）ごとに、compute capability 1.0・5.3・7.0・7.4 は `runtime_decided(false)`、7.5・9.0・99.9 は `runtime_decided(true)` |
| `subgroup_vertex_feature_tests::the_subgroup_vertex_value_equals_the_subgroup_value_for_every_snapshot` | 上のすべての組で、`cuda_capability_of` の値が `FEATURE_SUBGROUP` の値と等しい |
| `subgroup_vertex_feature_tests::the_subgroup_vertex_key_is_not_registered_in_the_probe_table` | 7.5 で probe が全部通った値を当てると、`FEATURE_SUBGROUP_VERTEX` は `runtime_decided(true)`、`FEATURE_SUBGROUP` は `CUDA_PROBE_PASSED_QUERY` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::subgroup_vertex_feature_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::raster_blend_feature_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::probe_rule_tests
```

1 本目は `4 passed; 0 failed; 0 ignored`。2 本目は `6 passed; 0 failed; 4 ignored`。3 本目は `3 passed; 0 failed; 0 ignored`。4 本目は `10 passed; 0 failed; 0 ignored`。

## warp 組み込み関数のカーネルを実行する device の要る試験（4/6）

`crates/contract/src/cuda_subgroup_device_tests.rs` の `device` module に置く。契約の crate の単体試験のビルドにだけ入り、cfg は `lib.rs` の宣言に従う。どちらも 1 block・32 スレッドで `dispatch_ex` を呼び、出力を CPU の参照と `u32` のビットで比べる。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `cuda_subgroup_device_tests::device::subgroup_operations_match_the_cpu_reference` | 入口 `subgroup_ops`（`CudaC`）・出力 96 語のバッファを slot 0 に束縛 | `cpu_ops_reference()` と一致 |
| `cuda_subgroup_device_tests::device::a_syncwarp_exchange_matches_the_cpu_reference` | 入口 `subgroup_barrier_exchange`（`CudaC`）・出力 32 語のバッファを slot 0 に束縛 | `cpu_barrier_reference()` と一致 |

2 本とも `#[ignore]` 付きで、理由の文は `requires a CUDA device with compute capability 7.5 or later`。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_subgroup_device_tests
```

device の無い環境では `4 passed; 0 failed; 2 ignored`（`pure_tests` の 4 本が passed、`device` の 2 本が ignored）。

## 3 機能の問合せの値を device で読む試験（5/6）

`crates/contract/src/cuda_subgroup_device_tests.rs` の `device` module に置く。device は ComputeOnly・ProductIndependent の request で開き、compute capability は診断の `adapter_name` の末尾から読む。

| 試験 | 鍵 | 7.5 以上 | 7.5 より低い |
| ---- | -- | -------- | ------------ |
| `cuda_subgroup_device_tests::device::the_subgroup_vertex_value_is_s2_by_runtime_api_over_the_device` | `FEATURE_SUBGROUP_VERTEX` | `S2`・理由なし・根拠 `RuntimeApi` | `Unsupported`・`NotSupported`・`RuntimeApi` |
| `cuda_subgroup_device_tests::device::the_subgroup_and_barrier_values_are_s2_or_the_probed_s3_over_the_device` | `FEATURE_SUBGROUP`・`FEATURE_SUBGROUP_BARRIER` | `S2`・`RuntimeApi`、または `S3`・`ProbeCompile` | `Unsupported`・`NotSupported`・`RuntimeApi` |

どちらも `query` の段階が `query_ex` の段階と等しいことも確かめる。値は 1 行で標準出力に出す。

```text
query: feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>
```

2 本とも `#[ignore]` 付きで、理由の文は `requires a CUDA device`。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_subgroup_device_tests
```

device の無い環境では `4 passed; 0 failed; 4 ignored`（TASK-1135 の 4/6 の 2 本と 5/6 の 2 本が ignored）。
