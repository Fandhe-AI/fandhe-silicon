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

## 完了の条件の確かめ（8/8）

TASK-2740 の 2/8〜7/8 が足した型・関数・試験を、base `f2b91e754ee5d601f902d5cbad595e2a31cac96b` で 1 つずつ引いた出力と、流したコマンドの結果を置く。記録の正は private spec 側の記録に従う（ポインタのみ）。

### 型・関数・試験の所在

宣言は `git grep -nE '^ *(pub )?(fn|struct|enum) <名前>\b' <base> -- <ファイル>` で引いた。名前は各段の squash が足した行から取った。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。試験の補助の型・関数（`MockOp`・`entry`・`need_s2` など）は載せていない。
#### 2/8（`5d7c3963`）

```text
crates/core/src/entry_gate.rs:27:pub enum ProbeOutcome {
crates/core/src/entry_gate.rs:48:    pub fn to_query(self) -> CapabilityQuery {
crates/core/src/entry_gate.rs:88:pub struct OperationEntry {
crates/core/src/entry_gate.rs:119:pub fn check_entry_present<C: Capabilities + ?Sized>(
crates/core/src/entry_gate.rs:291:    fn to_query_maps_each_outcome() {
crates/core/src/entry_gate.rs:327:    fn failed_is_distinct_from_unsupported() {
crates/core/src/entry_gate.rs:336:    fn to_query_equals_native_port_values() {
crates/core/src/entry_gate.rs:343:    fn unsupported_carries_op_and_backend() {
crates/core/src/entry_gate.rs:357:    fn every_other_level_is_ok() {
crates/core/src/entry_gate.rs:368:    fn query_is_called_once_with_the_entry_key() {
crates/core/src/entry_gate.rs:377:    fn required_does_not_change_the_result() {
crates/core/src/entry_gate.rs:397:    fn unlisted_key_is_unsupported() {
crates/core/src/entry_gate.rs:419:    fn works_through_a_trait_object() {
```
#### 3/8（`94d0801a`）

```text
crates/core/src/shape_check.rs:25:pub fn validate_inner_dimension(left_columns: u64, right_rows: u64) -> Result<(), ContractError> {
crates/core/src/shape_check.rs:49:pub fn validate_extents_match(expected: &[u64], actual: &[u64]) -> Result<(), ContractError> {
crates/core/src/shape_check.rs:86:pub struct StridedRegion {
crates/core/src/shape_check.rs:129:    pub fn end_bytes(self) -> Result<u64, ContractError> {
crates/core/src/shape_check.rs:178:pub fn validate_strided_region(
crates/core/src/shape_check.rs:219:    fn inner_dimension() {
crates/core/src/shape_check.rs:225:    fn extents() {
crates/core/src/shape_check.rs:235:    fn end_bytes_value() {
crates/core/src/shape_check.rs:242:    fn buffer_boundary() {
crates/core/src/shape_check.rs:249:    fn complex_element_size() {
crates/core/src/shape_check.rs:257:    fn product_overflow() {
crates/core/src/shape_check.rs:264:    fn sum_overflow() {
crates/core/src/shape_check.rs:273:    fn overflow_boundary() {
crates/core/src/shape_check.rs:281:    fn zero_extent_returns_offset() {
crates/core/src/shape_check.rs:303:    fn zero_extent_against_buffer() {
crates/core/src/shape_check.rs:310:    fn zero_element_bytes_rejected() {
crates/core/src/shape_check.rs:320:    fn stride_below_columns_is_not_checked() {
```
#### 4/8（`df0da957`）

```text
crates/core/src/entry_gate.rs:194:pub fn admit_entry<C, F>(
crates/core/src/entry_gate.rs:485:    fn admit_lost_comes_first() {
crates/core/src/entry_gate.rs:499:    fn admit_unsupported_skips_arguments() {
crates/core/src/entry_gate.rs:520:    fn admit_argument_error_precedes_level() {
crates/core/src/entry_gate.rs:535:    fn admit_s0_is_insufficient() {
crates/core/src/entry_gate.rs:550:    fn admit_level_follows_satisfies() {
crates/core/src/entry_gate.rs:581:    fn admit_requirement_shortage_names_the_requirement() {
crates/core/src/entry_gate.rs:598:    fn admit_passes_and_queries_in_order() {
crates/core/src/entry_gate.rs:620:    fn admit_order_by_removing_one_cause_at_a_time() {
crates/core/src/entry_gate.rs:668:    fn admit_works_through_a_trait_object() {
```
#### 5/8（`d0a14668`）

```text
crates/core/tests/entry_gate_unsupported.rs:119:fn unsupported_entry_is_rejected_for_every_area_backend_and_reason() {
crates/core/tests/entry_gate_unsupported.rs:147:fn key_without_a_row_is_rejected() {
crates/core/tests/entry_gate_unsupported.rs:170:fn unsupported_requirement_is_insufficient_and_names_the_requirement() {
crates/core/tests/entry_gate_unsupported.rs:191:fn unsupported_entry_wins_over_an_unsupported_requirement() {
crates/core/tests/entry_gate_unsupported.rs:211:fn available_entry_runs_the_lower_call_once() {
crates/core/tests/entry_gate_unsupported.rs:232:fn entry_below_the_required_level_is_insufficient() {
```
#### 6/8（`a852d685`）

```text
crates/core/tests/entry_gate_query_failure.rs:129:fn query_failure_gives_s0_and_blocks_every_area() {
crates/core/tests/entry_gate_query_failure.rs:169:fn query_failure_differs_from_unsupported_and_from_a_level_shortage() {
crates/core/tests/entry_gate_query_failure.rs:212:fn overridden_requirement_s0_names_the_requirement() {
crates/core/tests/entry_gate_query_failure.rs:268:fn enumerate_or_acquire_failure_blocks_the_operation() {
crates/core/tests/entry_gate_query_failure.rs:320:fn probe_outcomes_map_to_values_that_follow_the_query_rules() {
```
#### 7/8（`b7d2a480`）

```text
crates/core/tests/entry_gate_shape.rs:145:fn inner_dimension_mismatch_is_rejected() {
crates/core/tests/entry_gate_shape.rs:165:fn output_one_byte_short_is_rejected() {
crates/core/tests/entry_gate_shape.rs:254:fn extents_mismatch_is_rejected() {
crates/core/tests/entry_gate_shape.rs:282:fn overflow_and_zero_element_size_are_rejected() {
crates/core/tests/entry_gate_shape.rs:354:fn zero_count_region_ends_at_its_offset() {
crates/core/tests/entry_gate_shape.rs:413:fn errors_follow_the_fixed_order() {
```
### 試験の件数

base の作業木で流した結果。対象の 5 ファイルは base と差が無い。`--lib` の 2 行は名前の部分一致で、出力の試験名がどちらも対象の module のものであることを見た。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --lib entry_gate` | 18 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --lib shape_check` | 12 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc -- entry_gate` | 4 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc -- shape_check` | 5 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support --test entry_gate_unsupported` | 6 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support,fault-injection --test entry_gate_query_failure` | 5 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support --test entry_gate_shape` | 6 | 0 | 0 |

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/entry_gate.rs` | 0 |
| `crates/core/src/shape_check.rs` | 0 |
| `crates/core/tests/entry_gate_unsupported.rs` | 0 |
| `crates/core/tests/entry_gate_query_failure.rs` | 0 |
| `crates/core/tests/entry_gate_shape.rs` | 0 |

### 依存と unsafe の差

各段の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 2/8 | `5d7c3963` | 0 | 0 | 0 | 0 |
| 3/8 | `94d0801a` | 0 | 0 | 0 | 0 |
| 4/8 | `df0da957` | 0 | 0 | 0 | 0 |
| 5/8 | `d0a14668` | 0 | 12 | 0 | 0 |
| 6/8 | `a852d685` | 0 | 12 | 0 | 0 |
| 7/8 | `b7d2a480` | 0 | 12 | 0 | 0 |

5/8〜7/8 の `crates/core/Cargo.toml` の差は `[[test]]` の項目（`name` と `required-features`）だけで、依存の行は無い。

### CI の run

7/8 のマージ `b7d2a4802c589884ed006cf381af826c03267cfc` を祖先に持つ main の push の run は `50016385957`（workflow は CI、head は `f2b91e754ee5d601f902d5cbad595e2a31cac96b`）で、結論は success。

## 口の群と、提供しない背後実装の問合せの値（TASK-2741 の 2/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2741。ポインタのみ）。

### 所在

- ファイル: `crates/core/src/entry_group.rs`
- 公開のパス: `fandhe_silicon_core::entry_group`（feature の条件なし）

### 型と関数

| 名前 | 内容 |
| ---- | ---- |
| `EntryGroup` | 操作の口の群（11 値）。`#[non_exhaustive]` |
| `ENTRY_GROUPS` | `EntryGroup` の全部の値の一覧 |
| `EntryGroup::provider` | 群を提供する背後実装の種類を返す |
| `query_entry_group` | 群の問合せの値を返す |

### 返す値

- `backend` が `group.provider()` と違えば、`provided` を呼ばずに `ProbeOutcome::NoApi` の値（段階 `Unsupported`・理由 `NoApi`・根拠なし）
- 同じなら `provided` を 1 回だけ呼び、返った値をそのまま返す
- 判定の材料は背後実装の種類と群だけで、ビルドの feature では変わらない
- 能力の取得に失敗した device の `S0` は、この関数を呼ぶ前に呼び手が返す
- 口の側の関数は足していない。口は `admit_entry` を通す

### 試験

`crates/core/src/entry_group.rs` の単体の試験（4 件）と doctest。

- `group_list_has_each_group_once`・`provider_matches_the_table`
- `other_backends_get_no_api_without_calling_provided`・`provider_backend_gets_the_provided_value_unchanged`

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib entry_group
cargo test -p fandhe-silicon-core --doc -- entry_group
```

## 口の群ごとの拒否の試験（TASK-2741 の 4/6）

`crates/core/tests/entry_group_unsupported.rs`（feature `test-support` と `fault-injection` が要る）。

- 模擬の device は背後実装の種類と静的な能力の表を持ち、`query_ex` を `query_from_table` と `query_entry_group` で作る
- 模擬の口（17 行）は `admit_entry` を通った後だけ下位の呼び出しを数えて出力を書く。拒まれる試験では、出力が前のバイト列のままで下位の呼び出しが 0 回であることを見る
- 試験 7 件と、それぞれが返す値
    - `port_table_covers_every_group`: 口の表に全部の群がある
    - `other_backends_reject_every_port`: 問合せは `Unsupported`（理由 `NoApi`）、口は `Unsupported { op, backend }`。引数の検査は 0 回で、2 回呼んでも同じ
    - `group_entry_port_returns_an_error_and_hides_the_inner_port`: 群の値を返す模擬の口が `Unsupported` を返し、群の中の口へ届かない。提供する種類では届く
    - `missing_row_changes_the_reason_but_not_the_port_error`: 行があれば理由は `NoApi`、行が無ければ `UnknownFeature`。口はどちらも `Unsupported`
    - `provider_backend_runs_or_reports_its_own_reason`: 提供する種類では、使えれば下位を 1 回呼び、非対応なら理由は `NotSupported` のまま
    - `query_failure_is_s0_on_every_backend`: `FaultInjecting` で取得の失敗を差し込むと、どの種類でも問合せは `S0`、口は `CapabilityInsufficient { required: S2, actual: S0 }`
    - `lost_comes_before_the_entry_and_the_entry_before_arguments`: `DeviceLost`、`Unsupported` の順。提供する種類では引数の誤りが返る

```sh
cargo test -p fandhe-silicon-core --features test-support,fault-injection --test entry_group_unsupported
```

## 口の群の完了の条件の確かめ（TASK-2741 の 6/6）

2/6 と 4/6 が足した型・関数・試験の所在と、流したコマンドの結果を置く。

### 型・関数・試験の所在

出力は `パス:行:宣言` の形。試験の補助の型・関数は載せていない。

```text
crates/core/src/entry_group.rs:14:pub enum EntryGroup {
crates/core/src/entry_group.rs:40:pub const ENTRY_GROUPS: &[EntryGroup] = &[
crates/core/src/entry_group.rs:57:    pub const fn provider(self) -> BackendKind {
crates/core/src/entry_group.rs:98:pub fn query_entry_group(
crates/core/src/entry_group.rs:157:    fn group_list_has_each_group_once() {
crates/core/src/entry_group.rs:166:    fn provider_matches_the_table() {
crates/core/src/entry_group.rs:173:    fn other_backends_get_no_api_without_calling_provided() {
crates/core/src/entry_group.rs:193:    fn provider_backend_gets_the_provided_value_unchanged() {
crates/core/tests/entry_group_unsupported.rs:221:fn port_table_covers_every_group() {
crates/core/tests/entry_group_unsupported.rs:228:fn other_backends_reject_every_port() {
crates/core/tests/entry_group_unsupported.rs:248:fn group_entry_port_returns_an_error_and_hides_the_inner_port() {
crates/core/tests/entry_group_unsupported.rs:268:fn missing_row_changes_the_reason_but_not_the_port_error() {
crates/core/tests/entry_group_unsupported.rs:293:fn provider_backend_runs_or_reports_its_own_reason() {
crates/core/tests/entry_group_unsupported.rs:314:fn query_failure_is_s0_on_every_backend() {
crates/core/tests/entry_group_unsupported.rs:346:fn lost_comes_before_the_entry_and_the_entry_before_arguments() {
```

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --lib entry_group` | 4 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc -- entry_group` | 1 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support,fault-injection --test entry_group_unsupported` | 7 | 0 | 0 |

2 つのソースのファイルに `#[ignore]` の属性の行は無い。

### 検査の結果

2/6 と 4/6 の変更を含む作業木で流し、どれも終了コード 0 だった。

- `make check`
- `make verify`
- `make deny`
- `make build-profiles`
- `make darwin-clippy`
- `make wasm-verify`
- `make doctest-error-code-check`
- `make public-name-check`

### 依存と unsafe の差

`Cargo.lock`・`deps-approved.toml`・ルートの `Cargo.toml` に差は無い。`crates/core/Cargo.toml` の差は `[[test]]` の 1 項目（`name` と `required-features`）だけ。`unsafe` を含む行は増えていない。
