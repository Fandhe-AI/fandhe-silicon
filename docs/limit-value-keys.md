# 値を返す鍵と段階を返す鍵（TASK-2543）の所在と一覧

TASK-2543 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2543。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

- ファイル: `crates/core/src/limit_value.rs`
- 公開のパス: `fandhe_silicon_core::limit_value`（feature の条件なし）
- 値の鍵は `ValueKey`、段階の鍵は `FeatureId`。鍵があることは、その能力を使えることを意味しない

## 一覧（2/8）

| 名前 | 型 | 長さ | 中身 |
| ---- | -- | ---- | ---- |
| `XLIMIT_VALUE_KEYS` | `&[ValueKey]` | 48 | `xlimit:` で始まる値の鍵 |
| `SHADER_MODEL_KEYS` | `&[FeatureId]` | 3 | `downlevel:` で始まる段階の鍵 |
| `LIMIT_CAPABILITY_KEYS` | `&[FeatureId]` | 2 | `cap:` で始まる段階の鍵 |

既存の `LIMIT_VALUE_KEYS`・`LIMIT_QUERY_KEYS`・`DOWNLEVEL_QUERY_KEYS`・`FEATURE_QUERY_KEYS`・`CAPABILITY_EXTENSION_KEYS` とは重ならない（module の中の試験が確かめる）。

## 上限の値の型（3/8）

`LimitValue` は上限の値を表す enum で、形は `Integer(u64)`・`Extent { width: u32, height: u32 }`・`Float(f32)`・`Unlimited` の 4 つ。`Unlimited` は数の値を持たない。

- `#[non_exhaustive]` なので、外の crate の `match` にはワイルドカードの腕が要る
- 派生は `Debug`・`Clone`・`Copy`・`PartialEq` まで（`Float` を持つので `Eq` は無い）

## 段階と値の組の型（4/8）

`LimitValueQuery` は段階・非対応の理由・根拠・値の組で、欄は非公開。派生は `Debug`・`Clone`・`Copy`・`PartialEq` まで。

| 口 | 戻り | できる組 |
| -- | ---- | -------- |
| `with_value(level, evidence, value)` | `Result<Self, ContractError>` | 値を持つ組（理由は `None`） |
| `unsupported(reason, evidence)` | `Self` | 段階 `Unsupported`・理由あり・値なし |
| `capture_failed()` | `Self` | 段階 `S0`・ほかの 3 つは `None` |

`with_value` は次の順で最初に外れた 1 件を `InvalidArgument` で返す。

1. 段階が `S0`・`Unsupported`
2. 段階が `S3`〜`S6` で根拠が無い
3. 値が有限でない `Float`

根拠なしの `S1`・`S2`、`Integer(0)`・`Integer(u64::MAX)`、幅と高さが 0 の `Extent`、負の `Float` は通る。

読み出しは `level`・`unsupported_reason`・`evidence`・`value` の 4 つと、3 つの部分を `CapabilityQuery` で返す `query`。
`UNLISTED_LIMIT_VALUE_QUERY` の `query()` は `UNLISTED_FEATURE_QUERY` と等しい。

## 値の鍵の一覧と表の枠の試験（5/8）

`crates/core/tests/limit_value_keys.rs` は、外の crate から公開のパスだけで `XLIMIT_VALUE_KEYS` を固定する。feature `test-support` が要る。

| 試験 | 確かめること |
| ---- | ------------ |
| `xlimit_value_keys_match_literals` | 長さ 48 で、リテラルの配列と順も含めて一致 |
| `xlimit_value_keys_pass_the_key_list_check` | `FeatureId` に写した一覧が `check_key_list` を通り、全部の行の表が `check_table_keys` を通る |
| `missing_or_extra_value_key_is_detected` | 鍵を抜く・一覧に無い行を足す・行を重ねる・一覧を重ねるで、それぞれ違反 1 件だけを返す |
| `xlimit_value_keys_are_disjoint_from_limit_value_keys` | `LIMIT_VALUE_KEYS`（57 件）と重ならず、どれも `xlimit:` で始まる |
| `stage_storage_limit_names_have_no_value_key` | ステージ別のストレージ上限の名前 4 つが一覧に無い |

## 段階の鍵の一覧と行の無い鍵の試験（6/8）

同じ `crates/core/tests/limit_value_keys.rs` に、`SHADER_MODEL_KEYS`（3 件）と `LIMIT_CAPABILITY_KEYS`（2 件）の試験を足す。

| 試験 | 確かめること |
| ---- | ------------ |
| `shader_model_and_capability_keys_match_literals` | 長さ 3 と 2 で、リテラルの配列と順も含めて一致 |
| `shader_model_keys_are_outside_the_downlevel_list` | `downlevel:` で始まり `DOWNLEVEL_QUERY_KEYS` に無い。その一覧で作った表に 3 件の行を足すと、一覧の順に `RowKeyNotInList` が 3 件返る |
| `rowless_stage_keys_are_unknown_not_no_api` | 行の無い表と、5 種類の backend と 3 つの profile の 15 個の `StubDevice` で、5 件が `check_rowless_capability_keys` を通る（`UNLISTED_FEATURE_QUERY` を返し、`NoApi` を返さない） |
| `rowless_stage_check_reports_every_mismatch` | 既定を理由 `NoApi` の値にした表では 5 件が渡した順に全部返り、1 件だけ外した表ではその 1 件だけが返る |

## 段階と値の組の規則の試験（7/8）

`crates/core/tests/limit_value_query.rs` は、外の crate から公開のパスだけで `LimitValueQuery` の規則を固定する。feature は要らない。

| 試験 | 確かめること |
| ---- | ------------ |
| `with_value_level_and_evidence_rules` | 段階 8 値と根拠の有無の 16 組で、`S0`・`Unsupported` は拒み、`S1`・`S2` は通り、`S3`〜`S6` は根拠なしを拒む |
| `with_value_rejects_non_finite_float` | 有限でない `Float` を拒み、`-1.0`・`0.0`・`14.0` は通る |
| `with_value_keeps_every_form` | 4 つの形と境界の値が通り、`value()` が渡した値。`Unlimited` は数の値と等しくない |
| `unsupported_and_capture_failed_carry_no_value` | `unsupported` は段階・理由・根拠が渡した値で値なし。`capture_failed` は `S0` で 3 つとも `None` |
| `query_matches_the_three_parts` | `query()` の 3 欄が読み出しの 3 つと等しく、`UNLISTED_LIMIT_VALUE_QUERY.query()` は `UNLISTED_FEATURE_QUERY` と等しい |
| `first_violation_wins` | `S3`・根拠なし・`Float(NaN)` の組は、段階と根拠の規則の文言で拒まれる |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --lib limit_value
cargo test -p fandhe-silicon-core --doc limit_value
cargo test -p fandhe-silicon-core --features test-support --test limit_value_keys
cargo test -p fandhe-silicon-core --test limit_value_query
```

## 完了の条件の確かめ（8/8）

基準は `bb14752d`（main）。`git grep` は `crates/core`（試験の名前は `limit_value.rs`・`limit_value_keys.rs`・`limit_value_query.rs` の 3 ファイル）で、宣言の行の件数を数えた。足した名前は各段の squash の差の `+` 行から取った。

### 名前の所在

| 段 | squash | 名前 | 宣言の件数 |
| -- | ------ | ---- | ---------- |
| 2/8 | `056dbe1e` | 定数 52（`xlimit:` の値の鍵 47・`downlevel:` の段階の鍵 3・`cap:` の段階の鍵 2。各 1 件） | 52 |
| 2/8 | `056dbe1e` | `XLIMIT_VALUE_KEYS`・`SHADER_MODEL_KEYS`・`LIMIT_CAPABILITY_KEYS` | 各 1 |
| 2/8 | `056dbe1e` | `key_lists_are_distinct_and_disjoint`・`key_names_follow_the_naming_rules` | 各 1 |
| 3/8 | `7c8c730d` | `LimitValue`・`limit_value_is_partial_eq_only` | 各 1 |
| 4/8 | `22fd163c` | `LimitValueQuery`・`UNLISTED_LIMIT_VALUE_QUERY` | 各 1 |
| 4/8 | `22fd163c` | `with_value`・`unsupported`・`capture_failed`・`level`・`unsupported_reason`・`evidence`・`value`・`query` | 各 1 |
| 4/8 | `22fd163c` | 試験 7 本（`capture_failed_is_s0_without_parts`・`unlisted_limit_value_query_matches_unlisted_feature_query`・`with_value_rejects_levels_that_cannot_carry_a_value`・`with_value_requires_evidence_from_s3_to_s6`・`with_value_accepts_s1_s2_without_evidence`・`with_value_rejects_non_finite_floats`・`with_value_reports_the_first_failed_check`） | 各 1 |
| 5/8 | `2566dd43` | `xlimit_value_keys_match_literals`・`xlimit_value_keys_pass_the_key_list_check`・`missing_or_extra_value_key_is_detected`・`xlimit_value_keys_are_disjoint_from_limit_value_keys`・`stage_storage_limit_names_have_no_value_key` | 各 1 |
| 6/8 | `7222b915` | `shader_model_and_capability_keys_match_literals`・`shader_model_keys_are_outside_the_downlevel_list`・`rowless_stage_keys_are_unknown_not_no_api`・`rowless_stage_check_reports_every_mismatch` | 各 1 |
| 7/8 | `ea4f5b1f` | `with_value_level_and_evidence_rules`・`with_value_rejects_non_finite_float`・`with_value_keeps_every_form`・`unsupported_and_capture_failed_carry_no_value`・`query_matches_the_three_parts`・`first_violation_wins` | 各 1 |

`limit_value.rs` の `#[test]` は 10 本、`limit_value_keys.rs` は 9 本、`limit_value_query.rs` は 6 本。

### 一覧の長さ

`XLIMIT_VALUE_KEYS` は 47、`SHADER_MODEL_KEYS` は 3、`LIMIT_CAPABILITY_KEYS` は 2。`xlimit_value_keys_match_literals` と `shader_model_and_capability_keys_match_literals` が通る。

### 試験の件数

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --features test-support --test limit_value_keys` | 9 passed・0 failed・0 ignored |
| `cargo test -p fandhe-silicon-core --test limit_value_query` | 6 passed・0 failed・0 ignored |
| `cargo test -p fandhe-silicon-core --lib limit_value` | 13 passed・0 failed・0 ignored（名前に `limit_value` を含む別の module の試験を含む） |
| `cargo test -p fandhe-silicon-core --doc limit_value` | 4 passed・0 failed・0 ignored |

### 公開面の検査

- `make public-api-check`: 成功（10 件の文書を検査し、外の crate の型の参照は 0）
- `make public-api-webgpu-check`: 成功（2 件の文書を検査し、問題は 0）

### `#[ignore]`・依存・unsafe の差

3 つの試験の対象ファイルの行頭の `#[ignore` は基準で 0 件。各段の squash そのものの差で測った。

| 段 | 行頭 `#[ignore` の増減 | `Cargo.lock`・`deps-approved.toml`・ルートの `Cargo.toml` の差 | unsafe を含む差の行 |
| -- | ---------------------- | ----------------------------------------------------------- | ------------------- |
| 2/8 | 0 | なし | 0 |
| 3/8 | 0 | なし | 0 |
| 4/8 | 0 | なし | 0 |
| 5/8 | 0 | なし | 0 |
| 6/8 | 0 | なし | 0 |
| 7/8 | 0 | なし | 0 |

5/8 の `crates/core/Cargo.toml` の差は `[[test]]` 1 項目（`limit_value_keys`・`required-features = ["test-support"]`）で、`[dependencies]` に差は無い。

### CI の run

7/8 の squash `ea4f5b1f` を祖先に持つ main の push の run `50275504939`（head `439b57a0`）は success。

## 値の鍵の追加（9/13）

`XLIMIT_VALUE_KEYS` に値の鍵を 1 つ足した。

| 項目 | 内容 |
| ---- | ---- |
| 定数 | `XLIMIT_MAX_LAYOUT_DYNAMIC_BUFFERS_TOTAL`（鍵の字句は `xlimit:max_layout_dynamic_buffers_total`） |
| 一覧の中の位置 | `XLIMIT_SUB_TEXEL_PRECISION_BITS` の次 |
| `XLIMIT_VALUE_KEYS` の長さ | 48 |
| 固定する試験 | `xlimit_value_keys_match_literals` |

## 値の問合せの操作と包む型（10/13）

`Capabilities` に操作 `query_value` を 1 つ足した。既定の実装を持つ口で、既存の口は変えていない。

| 項目 | 内容 |
| ---- | ---- |
| 操作の名前 | `query_value` |
| 引数の型 | `ValueKey` |
| 戻りの型 | `LimitValueQuery` |
| 既定の実装が返す値 | `UNLISTED_LIMIT_VALUE_QUERY`（`query_ex` からは作らない） |

包む型 4 つの `query_value` の返しは次のとおり。

| 包む型 | 返し |
| ------ | ---- |
| 範囲つきの device の包み | 内側の `query_value(key)` |
| `StrictFeatureGate` | 内側の `query_value(key)`。旗なしで包んだとき内側の値をそのまま返し、内側へ 1 回届く |
| `FaultInjecting` | 次の表 |
| 試験用の呼び出しの記録の包み（`CallProbe`） | 内側の `query_value(key)` |

`FaultInjecting` は、台本の機能 ID と値の鍵が同じ綴りのときに台本を当てる。上から照らす。

| 台本 | 返す値 | 内側を呼ぶか |
| ---- | ------ | ------------ |
| `CapabilityQueryFails` | `LimitValueQuery::capture_failed()` | 呼ばない |
| 同じ綴りの `CapabilityInsufficient` | `LimitValueQuery::unsupported(UnsupportedReason::NotSupported, None)` | 呼ばない |
| 同じ綴りの `CapabilityOverride`（段階が `Unsupported` で理由あり） | 上書きの理由と根拠の非対応の組 | 呼ばない |
| 同じ綴りの `CapabilityOverride`（上の行以外） | `LimitValueQuery::capture_failed()` | 呼ばない |
| 上のどれでもない台本・綴りの違う鍵 | 内側の `query_value(key)` | 1 回 |

固定する試験は、`strict_gate` と `fault::decorator` の module の試験、`scoped_device_forward`、`CallProbe` の `the_probe_forwards_every_method_of_the_traits`。

## 値の問合せの試験（11/13・12/13）

`crates/core/tests/capability_query_value.rs` は、`query_value` を外の crate から公開のパスだけで確かめる。feature `test-support` と `fault-injection` が要る。前半の 4 本は既定の実装と包む型越しの動きを、後半の 4 本は表の行の一致を確かめる。

| 試験 | 確かめること |
| ---- | ------------ |
| `default_query_value_is_unlisted` | 上書きしない型は、`LIMIT_VALUE_KEYS`（57 件）・`XLIMIT_VALUE_KEYS`（48 件）・一覧に無い鍵のどれにも `UNLISTED_LIMIT_VALUE_QUERY` を返す。`dyn Capabilities` 越しでも同じ |
| `overridden_query_value_is_visible_through_dyn` | 値を持つ 4 つの形で、`dyn Capabilities` 越しに上書きの値が返り、呼び出しは 1 回 |
| `wrappers_forward_query_value` | `StrictFeatureGate`（旗なし）と台本が `PassThrough` の `FaultInjecting` が、内側の値をそのまま返し、内側へ 1 回届く |
| `fault_injecting_query_value_follows_script` | `FaultInjecting` の台本ごとに、取得失敗・非対応・上書きの理由と根拠・内側への転送のどれを返すか。内側が呼ばれる回数も確かめる |

後半の 4 本の比べ方は、非公開の関数 `disagreements` が `LIMIT_VALUE_KEYS` の各鍵について、`query_value(k).query()` と同じ綴りの `query_ex` を比べて食い違う鍵を返すというもの。

| 試験 | 確かめること |
| ---- | ------------ |
| `limit_rows_agree_on_a_table_device` | 9 種類の行を鍵の位置で割り当てた型で、食い違いが 0 件。`dyn Capabilities` 越しでも 0 件で、9 種類の行がすべて使われる |
| `limit_rows_agree_on_the_stub_device` | `BackendKind` の 5 つ × `Profile` の 3 つの `StubDevice` で、食い違いが 0 件、`query_value` が `UNLISTED_LIMIT_VALUE_QUERY` |
| `limit_rows_agree_through_wrappers` | `StrictFeatureGate` に空の旗と `STRICT_WEBGPU_COMPLIANCE` を渡した 2 通りと、`FaultInjecting` の 4 つの台本で、食い違いが 0 件 |
| `a_disagreeing_device_is_detected` | `query_value` を上書きしない型では、`disagreements` が `LIMIT_VALUE_KEYS` の 57 件すべてを返す |

## 完了の条件の確かめ（13/13）

基準は `664f5da5`（main）。`git grep` は `crates/` で、宣言の行の件数を数えた。足した名前は各段の squash の差の `+` 行から取った。

### 名前の所在（13/13）

| 段 | squash | 名前 | 宣言の件数 |
| -- | ------ | ---- | ---------- |
| 9/13 | `81ef50a6` | `XLIMIT_MAX_LAYOUT_DYNAMIC_BUFFERS_TOTAL` | 1 |
| 10/13 | `73c2309e` | `query_value`（`git grep -n 'fn query_value(' -- crates`。`capability.rs` の trait の宣言 1・`scoped_device.rs` 1・`strict_gate.rs` 2・`fault/decorator.rs` 2・`dispatch_call_probe.rs` 1・`tests/scoped_device/mod.rs` 1・`tests/capability_query_value.rs` 2。包む型の転送と試験の型の上書きを含む。計 7 ファイル 10 件） | 10 |
| 10/13 | `73c2309e` | 試験 3 本（`query_value_follows_script`・`query_value_override_levels`・`query_value_is_forwarded_to_inner`） | 各 1 |
| 11/13 | `e329c0f6` | 試験 4 本（`default_query_value_is_unlisted`・`overridden_query_value_is_visible_through_dyn`・`wrappers_forward_query_value`・`fault_injecting_query_value_follows_script`） | 各 1 |
| 12/13 | `664f5da5` | 試験 4 本（`limit_rows_agree_on_a_table_device`・`limit_rows_agree_on_the_stub_device`・`limit_rows_agree_through_wrappers`・`a_disagreeing_device_is_detected`）と `disagreements` | 各 1 |

### 一覧の長さ（13/13）

`XLIMIT_VALUE_KEYS` は 48。`xlimit_value_keys_match_literals` が通る。

### 試験の件数（13/13）

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --features test-support,fault-injection --test capability_query_value` | 8 passed・0 failed・0 ignored |
| `cargo test -p fandhe-silicon-core --features test-support --test limit_value_keys` | 9 passed・0 failed・0 ignored |
| `cargo test -p fandhe-silicon-core --features test-support,fault-injection --test scoped_device_forward` | 10 passed・0 failed・0 ignored |

### 公開面の検査（13/13）

- `make public-api-check`: 成功（10 件の文書を検査し、外の crate の型の参照は 0）
- `make public-api-webgpu-check`: 成功（2 件の文書を検査し、問題は 0）

### `#[ignore]`・依存・unsafe の差（13/13）

`capability_query_value.rs` と `limit_value_keys.rs` の行頭の `#[ignore` は基準で 0 件。各段の squash そのものの差で測った。

| 段 | 行頭 `#[ignore` の増減 | `Cargo.lock`・`deps-approved.toml`・ルートの `Cargo.toml` の差 | unsafe を含む差の行 |
| -- | ---------------------- | ----------------------------------------------------------- | ------------------- |
| 9/13 | 0 | なし | 0 |
| 10/13 | 0 | なし | 0 |
| 11/13 | 0 | なし | 0 |
| 12/13 | 0 | なし | 0 |

11/13 の `crates/core/Cargo.toml` の差は `[[test]]` 1 項目（`capability_query_value`・`required-features = ["test-support", "fault-injection"]`）で、`[dependencies]` に差は無い。

### CI の run（13/13）

12/13 の squash `664f5da5` を head とする main の push の run `50350523482` は success。

## 配列の配置の制約の鍵と値の形（TASK-2914）

### 足した鍵（TASK-2914）

`XLIMIT_VALUE_KEYS` の `XLIMIT_MAX_DESCRIPTOR_HEAP_ENTRIES` の後に、次の 17 個の定数を一覧の順に足した。鍵の字句は `xlimit:array_layout_` に小文字の型の名前を続けたもの。

- `XLIMIT_ARRAY_LAYOUT_INT2`
- `XLIMIT_ARRAY_LAYOUT_UINT2`
- `XLIMIT_ARRAY_LAYOUT_FLOAT4_E2M1`
- `XLIMIT_ARRAY_LAYOUT_INT4`
- `XLIMIT_ARRAY_LAYOUT_UINT4`
- `XLIMIT_ARRAY_LAYOUT_FLOAT8_E5M2`
- `XLIMIT_ARRAY_LAYOUT_FLOAT8_E4M3`
- `XLIMIT_ARRAY_LAYOUT_INT8`
- `XLIMIT_ARRAY_LAYOUT_UINT8`
- `XLIMIT_ARRAY_LAYOUT_FLOAT16`
- `XLIMIT_ARRAY_LAYOUT_BFLOAT16`
- `XLIMIT_ARRAY_LAYOUT_INT16`
- `XLIMIT_ARRAY_LAYOUT_UINT16`
- `XLIMIT_ARRAY_LAYOUT_FLOAT32`
- `XLIMIT_ARRAY_LAYOUT_INT32`
- `XLIMIT_ARRAY_LAYOUT_UINT32`
- `XLIMIT_ARRAY_LAYOUT_FLOAT8_UE8M0`

`XLIMIT_VALUE_KEYS` の長さは、この節の時点で 65。前の節の 47・48 も、それぞれの節の時点の値である。今の値は「対応付けの offset の整列の鍵（TASK-1811）」の節。

### 値の形（TASK-2914）

`LimitValue` の 5 つ目の形として `ArrayLayout(ArrayLayoutConstraint)` を足した。前の節の「4 つの形」は 5 つになった。

`ArrayLayoutConstraint` は欄が非公開で、公開の作る口は無い。派生は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`。読み出しは次の 6 つ。

| 読み出し | 戻りの型 | 返すもの |
| -------- | -------- | -------- |
| `min_rank` | `u32` | rank の下限 |
| `max_rank` | `u32` | rank の上限 |
| `extent_multiple` | `NonZeroU64` | extent の倍数 |
| `stride_multiple` | `NonZeroU64` | stride の倍数 |
| `offset_multiple` | `NonZeroU64` | offset の倍数 |
| `allows_block_scaling` | `bool` | block scaling を持てるか |

背後実装向けの非表示の表は `__BACKEND_ARRAY_LAYOUT_CONSTRAINTS`。中身は `array_layout_constraints_match_literals` が固定する。

### 申告に当てたとき（TASK-2914）

adapter の値がこの形のとき、`DeviceDescriptor::check_requirements` は、申告が整数でも幅と高さの組でも `InvalidArgument` を返す（[device-descriptor](device-descriptor.md)）。

### 固定する試験（TASK-2914）

| 試験の場所 | 試験 | 確かめること |
| ---------- | ---- | ------------ |
| `limit_value_keys.rs` | `xlimit_value_keys_match_literals` | 一覧の全部の鍵の字句と順 |
| `limit_value_keys.rs` | `missing_or_extra_value_key_is_detected` | 鍵の欠けと余りが検出される |
| `limit_value_keys.rs` | `array_layout_constraints_match_literals` | 非表示の表の中身 |
| `limit_value_keys.rs` | `array_layout_keys_are_unlisted_on_every_stub_device` | 17 の鍵が 15 個の `StubDevice` で `UNLISTED_LIMIT_VALUE_QUERY` |
| `limit_value_query.rs` | `with_value_keeps_every_form` | 新しい形も `value()` が渡した値を返す |
| `capability_query_value.rs` | `default_query_value_is_unlisted` | `LIMIT_VALUE_KEYS`（57 件）と `XLIMIT_VALUE_KEYS`（全部） |
| `capability_query_value.rs` | `overridden_query_value_is_visible_through_dyn` | 値を持つ 5 つの形 |
| `device_descriptor_requirements.rs` | `shapes_must_match_unless_the_limit_is_unlimited` | 値の形の 10 組 |
| `limit_value.rs` の doctest | `ArrayLayoutConstraint` の `compile_fail,E0451` | 欄が非公開であること |

### 完了の条件の確かめ（TASK-2914）

基準は `c0bb6723`（main）。

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --features test-support --test limit_value_keys` | 11 passed・0 failed・0 ignored |
| `cargo test -p fandhe-silicon-core --test limit_value_query` | 6 passed・0 failed・0 ignored |
| `cargo test -p fandhe-silicon-core --features test-support,fault-injection --test capability_query_value` | 8 passed・0 failed・0 ignored |
| `cargo test -p fandhe-silicon-core --test device_descriptor_requirements` | 12 passed・0 failed・0 ignored |
| `cargo test -p fandhe-silicon-core --lib limit_value` | 13 passed・0 failed・0 ignored |
| `cargo test -p fandhe-silicon-core --doc limit_value` | 7 passed（うち `compile_fail` 3）・0 failed・0 ignored |
| `make public-api-check` | 成功 |
| `make public-api-webgpu-check` | 成功 |
| `make public-name-check` | 成功 |

足した段の squash `5381936e` の差では、行頭の `#[ignore` の増減は 0、`Cargo.lock`・`deps-approved.toml`・各 `Cargo.toml` の差は無く、unsafe を含む差の行は 0。

## 対応付けの offset の整列の鍵（TASK-1811）

`XLIMIT_VALUE_KEYS` の最後に、`XLIMIT_MIN_MAP_OFFSET_ALIGNMENT`（`xlimit:min_map_offset_alignment`）を足した。一覧の長さは 66。

| 項目 | 事実 |
| ---- | ---- |
| 値 | 対応付けの offset の整列の下限。整数で、単位はバイト |
| 向き | 小さいほど能力が高い。device を作るときの申告は、申告の値が adapter の値以上なら満たす（[device-descriptor](device-descriptor.md)） |
| `map_async`・`mapped_range` の検査 | この値を使わず、offset に 8 の倍数を求める（[mapped-range](mapped-range.md)） |

CUDA の device が返す値:

| 場合 | 段階・理由・根拠 | 値 |
| ---- | ---------------- | -- |
| 対応付けを使える device | `S2`・理由なし・`RuntimeApi` | 1 |
| 対応付けを使えない device | `Unsupported`・`NotSupported`・`RuntimeApi` | なし |
| 対応付けの可否を読めなかった device | `S0`・理由なし・根拠なし | なし |

- 段階・理由・根拠は、同じ device の `FEATURE_MAPPABLE_PRIMARY_BUFFERS` の問合せと等しい。
- `Capabilities` の `query`・`query_ex` に、この鍵の字句の `FeatureId` を渡しても、同じ段階・理由・根拠を返す。

### 固定する試験（TASK-1811）

| 試験の場所 | 試験 | 確かめること |
| ---------- | ---- | ------------ |
| `crates/core/tests/limit_value_keys.rs` | `xlimit_value_keys_match_literals` | 一覧の 66 件の字句と順 |
| `crates/core/tests/device_descriptor_requirements.rs` | `every_listed_limit_is_compared_in_its_own_direction` | 小さいほど能力が高い鍵の 6 件にこの鍵が在ること |
| `crates/contract/src/backend_cuda.rs` | `the_map_offset_alignment_has_a_value_only_where_mapping_is_available` | CUDA の 3 つの場合の値・段階・理由・根拠と、機能の問合せの値と等しいこと（device は開かない） |
| `crates/contract/src/backend_cuda/buffer_map_device_tests.rs` | `the_offset_alignment_follows_the_mapping_support_and_does_not_relax_the_check` | 直に読み直した属性に値が合い、`map_async` が offset 1・4 を断って 8 を受けること（CUDA の device が要る。`#[ignore]`） |
