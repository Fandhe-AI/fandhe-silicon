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
| `XLIMIT_VALUE_KEYS` | `&[ValueKey]` | 47 | `xlimit:` で始まる値の鍵 |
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
| `xlimit_value_keys_match_literals` | 長さ 47 で、リテラルの配列と順も含めて一致 |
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
| `rowless_stage_keys_are_unknown_not_no_api` | 行の無い表と、4 種類の backend と 3 つの profile の 12 個の `StubDevice` で、5 件が `check_rowless_capability_keys` を通る（`UNLISTED_FEATURE_QUERY` を返し、`NoApi` を返さない） |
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
