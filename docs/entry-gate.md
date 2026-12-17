# 問合せの値への写しと操作の入口の有無の照らし（TASK-2740）の所在と本リポの現状

TASK-2740 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2740。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 問合せの値への写しと入口の有無の照らし（2/8）

### 所在

- ファイル: `crates/core/src/entry_gate.rs`
- 公開のパス: `fandhe_silicon_core::entry_gate`（feature の条件なし）

### 型と関数

| 名前 | 内容 |
| ---- | ---- |
| `ProbeOutcome` | 有無の確かめの結果 4 種（`Available`・`NoApi`・`NotSupported`・`Failed`）。`#[non_exhaustive]` |
| `ProbeOutcome::to_query` | 結果を `CapabilityQuery` へ写す |
| `OperationEntry` | 操作の名前 `op`・入口の鍵 `feature`・呼び手が渡す最低の段階 `required` の組 |
| `check_entry_present` | 入口の鍵の問合せが `Unsupported` のときだけ `ContractError::Unsupported { op, backend }` を返す |

### 写しの表

| 結果 | 段階 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| `Available` | `S2` | なし | `RuntimeApi` |
| `NoApi` | `Unsupported` | `NoApi` | なし |
| `NotSupported` | `Unsupported` | `NotSupported` | なし |
| `Failed` | `S0` | なし | なし |

- `Available`・`NoApi`・`NotSupported` の値は、`capability` モジュールの `NATIVE_PORT_AVAILABLE`・`NATIVE_PORT_NO_API`・`NATIVE_PORT_NOT_BUILT` と等しい
- `Failed` の段階は `S0` で、`Unsupported` ではない

### 返す値

- `check_entry_present` は `caps.query(entry.feature)` を 1 回だけ呼ぶ（`query_ex` は呼ばない）
- 問合せが `Unsupported` なら `Err(ContractError::Unsupported { op: entry.op, backend })`
- `S0` を含むほかの値は `Ok(())`。`Ok` は使えることを意味しない
- `entry.required` は見ない。引数は `entry: &OperationEntry`

### 試験

`crates/core/src/entry_gate.rs` の単体の試験（9 件）と doctest。

- `to_query_maps_each_outcome`・`failed_is_distinct_from_unsupported`・`to_query_equals_native_port_values`
- `unsupported_carries_op_and_backend`・`every_other_level_is_ok`・`query_is_called_once_with_the_entry_key`
- `required_does_not_change_the_result`・`unlisted_key_is_unsupported`・`works_through_a_trait_object`

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib entry_gate
cargo test -p fandhe-silicon-core --doc -- entry_gate
```
