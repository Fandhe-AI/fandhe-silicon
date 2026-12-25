# CUDA Tile の成果物の入口の有無の問合せ（TASK-1717）の所在と本リポの現状

CUDA Tile の成果物を受け付ける入口の有無と、入口が対象にする compute capability を返す問合せの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1717。ポインタのみ）。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 型 | `crates/core/src/cuda_tile.rs` の `TileEntryKind`・`TileEntry`。どちらも `#[non_exhaustive]`。公開のパスは `fandhe_silicon_core::cuda_tile`（feature の条件なし） |
| 問合せの口 | `Capabilities::tile_entries`。`Vec<TileEntry>` を返し、失敗しない |
| 既定の本体 | `TileEntryKind::ALL` の順に、種類ごとに `TileEntry::without_entry` の行を返す |
| 背後実装 | `crates/contract/src/backend_*` に `tile_entries` の上書きは無い（`git grep -n 'fn tile_entries' -- 'crates/contract/src/backend_*'` の出力が空） |

## 値

パイプラインの入力の種類（[pipeline-input-kinds](pipeline-input-kinds.md)）に CUDA Tile の成果物は無い。既定の本体は次の 4 行を返す。

| 種類 | 段階 | 理由 | 根拠 | 対象の compute capability |
| ---- | ---- | ---- | ---- | ------------------------- |
| `TileIr` | `Unsupported` | `NoApi` | 無し | 空 |
| `TileirasOutput` | `Unsupported` | `NoApi` | 無し | 空 |
| `CuTilePython` | `Unsupported` | `NoApi` | 無し | 空 |
| `NvrtcTileCpp` | `Unsupported` | `NoApi` | 無し | 空 |

`ScopedDevice`・`ValidationLayer`・`StrictFeatureGate` と同梱の adapter は、内側の行をそのまま返す。故障の差し込みの `FaultInjecting` も内側の行を返し、`CapabilityQueryFails` のときだけ、内側を呼ばずに 4 行とも `S0`（理由・根拠・対象なし）を返す。

## 試験

| 試験 | 照らす値 |
| ---- | -------- |
| `crates/core/tests/cuda_tile_entries.rs` | 既定の本体の 4 行、`StrictFeatureGate` と `FaultInjecting` の素通しと差し替え |
| `crates/core/src/cuda_tile.rs` の `tests` | パイプラインの入力の種類の名前に `tile` が無い |
| `crates/core/tests/scoped_device_forward.rs`・`crates/core/tests/validation_layer_forward.rs` | `ScopedDevice` と `ValidationLayer` が内側の `tile_entries` を呼ぶ |
| `crates/contract/src/instance/tests.rs` の `adapter_forwards_every_query_once` | 同梱の adapter が部品の行をそのまま返す |
| `crates/contract/src/dispatch_call_probe.rs` の `the_probe_forwards_every_method_of_the_traits` | 試験用の包み `CallProbe` が内側の `tile_entries` を呼ぶ |
| `crates/contract/tests/backend_cuda_capability.rs` の `tile_entries_answer_no_entry_over_the_device` | device の要る試験（`#[ignore = "requires a CUDA device"]`）。CUDA の device が上の 4 行を返す |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features fault-injection --test cuda_tile_entries
cargo test -p fandhe-silicon-core --lib cuda_tile
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability tile_entries
```

件数は順に 3 件・1 件が通り、3 行目は 1 件が `ignored` と数えられる。
