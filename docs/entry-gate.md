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

## 次元と範囲の形の検査（3/8）

### 所在

- ファイル: `crates/core/src/shape_check.rs`
- 公開のパス: `fandhe_silicon_core::shape_check`（feature の条件なし）

### 型と関数

| 名前 | 内容 |
| ---- | ---- |
| `validate_inner_dimension` | 左の列数と右の行数が違えば拒む |
| `validate_extents_match` | 先に rank、次に各次元を比べ、違えば拒む。空どうしは通る |
| `StridedRegion` | offset（バイト）・行数・列数・行の間隔・バッチの件数・バッチの間隔・1 要素のバイト数を持つ範囲の記述 |
| `StridedRegion::end_bytes` | 範囲の終端のバイト位置を全部 `checked_*` で求める |
| `validate_strided_region` | `end_bytes` を求め、`validate_buffer_range` に当てる |

### 返す値

- 違反はどれも `ContractError::InvalidArgument`。確保はしない（エラーの文字列を除く）
- `end_bytes` は `offset_bytes + ((batch_count - 1) * batch_stride + (rows - 1) * row_stride + columns) * element_bytes`。あふれは拒む
- `element_bytes` が 0 なら拒む
- `rows`・`columns`・`batch_count` のどれかが 0 なら、間隔を計算せずに `offset_bytes` を返す
- `validate_strided_region` は、終端が確保長ちょうどなら通る。件数などが 0 でも、offset が確保長を超えれば拒む
- 行の間隔の下限・整列・重なりは見ない。0 の可否は呼び手が決める

### 試験

`crates/core/src/shape_check.rs` の単体の試験（12 件）と doctest。

- `inner_dimension`・`extents`・`end_bytes_value`・`buffer_boundary`・`complex_element_size`
- `product_overflow`・`sum_overflow`・`overflow_boundary`
- `zero_extent_returns_offset`・`zero_extent_against_buffer`・`zero_element_bytes_rejected`・`stride_below_columns_is_not_checked`

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib shape_check
cargo test -p fandhe-silicon-core --doc -- shape_check
```

## 検査の順を 1 つにした入口の関数（4/8）

### 所在

- ファイル: `crates/core/src/entry_gate.rs`
- 公開のパス: `fandhe_silicon_core::entry_gate::admit_entry`（feature の条件なし）

### 関数

`admit_entry(lost, caps, backend, entry, check_arguments)`。`check_arguments` は `FnOnce() -> Result<Vec<Requirement>, ContractError>` で、通れば引数から引いた要求を返す。

| 段 | 条件 | 返す値 | 呼ばないもの |
| -- | ---- | ------ | ------------ |
| 1 | `lost` が `Some(generation)` | `DeviceLost { generation }` | 問合せ・`check_arguments` |
| 2 | 入口の鍵の問合せが `Unsupported` | `Unsupported { op, backend }` | `check_arguments` |
| 3 | `check_arguments` が `Err` | その値のまま | 段階の比較・要求の問合せ |
| 4 | 2 で引いた値が `entry.required` を `satisfies` で満たさない（`S0` を含む） | `CapabilityInsufficient { feature: entry.feature, required: entry.required, actual }` | 要求の問合せ |
| 5 | `check_requirements` が不足を見つけた | 最初の不足の `CapabilityInsufficient` | 後の要求の問合せ |
| 6 | すべて通る | `Ok(())` | - |

- 入口の鍵の問合せは 1 回で、段 2 と段 4 が同じ値を使う（`query_ex` は呼ばない）
- `check_arguments` は多くて 1 回呼ばれる
- `entry.required` が `S0`・`Unsupported` の入口は、使える device でも拒む
- 下位の API の呼び出し・資源の作成・記録は、`Ok(())` の後に呼び手が行う

### 試験

`crates/core/src/entry_gate.rs` の単体の試験（この段で足した 9 件。全体で 18 件）と doctest。

- `admit_lost_comes_first`・`admit_unsupported_skips_arguments`・`admit_argument_error_precedes_level`
- `admit_s0_is_insufficient`・`admit_level_follows_satisfies`・`admit_requirement_shortage_names_the_requirement`
- `admit_passes_and_queries_in_order`・`admit_order_by_removing_one_cause_at_a_time`・`admit_works_through_a_trait_object`

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib entry_gate
cargo test -p fandhe-silicon-core --doc -- entry_gate
```

## 非対応の入口の試験（5/8）

`crates/core/tests/entry_gate_unsupported.rs`（feature `test-support` が要る）。

- 模擬の操作は `admit_entry` を通った後だけ下位の呼び出しを数えて出力を書く。拒まれる試験では、出力が前のバイト列のままで下位の呼び出しが 0 回であることを見る
- 試験 6 件と、それぞれが返す値
    - `unsupported_entry_is_rejected_for_every_area_backend_and_reason`: `Unsupported { op, backend }`
    - `key_without_a_row_is_rejected`: `Unsupported { op, backend }`
    - `unsupported_requirement_is_insufficient_and_names_the_requirement`: 要求の鍵の `CapabilityInsufficient`
    - `unsupported_entry_wins_over_an_unsupported_requirement`: `Unsupported { op, backend }`（要求は問い合わせない）
    - `available_entry_runs_the_lower_call_once`: `Ok(())`（下位の呼び出しは 1 回）
    - `entry_below_the_required_level_is_insufficient`: 入口の鍵の `CapabilityInsufficient`

```sh
cargo test -p fandhe-silicon-core --features test-support --test entry_gate_unsupported
```

## 取得の失敗の試験（6/8）

`crates/core/tests/entry_gate_query_failure.rs`（feature `test-support` と `fault-injection` が要る）。

- 内側の表は全部の鍵が `S2`。`FaultInjecting` で包んで取得の失敗や 1 つの鍵の差し替えを差し込み、各試験に差し込まなければ通る対照を置く
- 拒まれる試験では、出力が前のバイト列のままで下位の呼び出しが 0 回であることを見る
- 試験 5 件と、それぞれが返す値
    - `query_failure_gives_s0_and_blocks_every_area`: 問合せは `S0`（理由・根拠なし）。操作は入口の鍵の `CapabilityInsufficient { actual: S0 }`（内側の表は読まれない）
    - `query_failure_differs_from_unsupported_and_from_a_level_shortage`: 確かめた非対応は `Unsupported { op, backend }`、取得の失敗は `actual: S0`、段階の不足は `actual: S1` で、互いに等しくない
    - `overridden_requirement_s0_names_the_requirement`: 要求の鍵だけが `S0` のとき、要求の鍵の `CapabilityInsufficient { actual: S0 }`
    - `enumerate_or_acquire_failure_blocks_the_operation`: 列挙の失敗も取得の失敗も `S0` で、機能は読まれず、操作は `actual: S0` で拒まれる
    - `probe_outcomes_map_to_values_that_follow_the_query_rules`: `ProbeOutcome` の 4 値の写しが、問合せの値の規則を通る（`Failed` は `Unsupported` ではない）

```sh
cargo test -p fandhe-silicon-core --features test-support,fault-injection --test entry_gate_query_failure
```

## 形の不一致の試験（7/8）

`crates/core/tests/entry_gate_shape.rs`（feature `test-support` が要る）。

- 模擬の操作は `admit_entry` を通った後だけ下位の呼び出しを数えて出力を書く。拒まれる試験では、出力が前のバイト列のままで下位の呼び出しが 0 回であることを見る
- 形の違反は `InvalidArgument`（variant だけを見る）。どの試験にも、その原因だけを直すと通る対照を置く
- 試験 6 件と、それぞれが返す値
    - `inner_dimension_mismatch_is_rejected`: 内側の次元が違えば `InvalidArgument`、等しければ `Ok(())`
    - `output_one_byte_short_is_rejected`: 必要なバイト数より 1 バイト短い出力は `InvalidArgument`、ちょうどなら `Ok(())`（offset・行の間隔・バッチありの組と複素数の要素の大きさの組を含む）
    - `extents_mismatch_is_rejected`: 1 つの次元の違い・rank の違いは `InvalidArgument`、同じなら `Ok(())`
    - `overflow_and_zero_element_size_are_rejected`: 積・和・offset の `u64` のあふれと要素の大きさ 0 は `InvalidArgument`。終端がちょうど `u64::MAX` の範囲と要素の大きさ 1 の範囲は `Ok(())`
    - `zero_count_region_ends_at_its_offset`: 行数・列数・バッチの件数のどれかが 0 なら終端は offset。確保長が offset ちょうどなら `Ok(())`、1 小さければ `InvalidArgument`
    - `errors_follow_the_fixed_order`: `DeviceLost`、`Unsupported`、`InvalidArgument`、`CapabilityInsufficient { actual: S0 }`、`Ok(())` の順に原因を 1 つずつ外し、読まれた鍵も照らす。別の device のハンドルは `DeviceMismatch`、ハンドルだけを直すと `CapabilityInsufficient`

```sh
cargo test -p fandhe-silicon-core --features test-support --test entry_gate_shape
```
