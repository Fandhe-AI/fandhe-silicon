# 束縛の配置の上限と動的なオフセットの照らし（TASK-2002）の所在と本リポの現状

配置の宣言を上限に照らす関数と、動的なオフセットを照らす関数の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
対応づけは TASK-2002 のポインタだけにする。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2002。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 公開に足した名前

どれも `fandhe_silicon_core::binding`（feature の条件なし）。

| 名前 | ファイル（`crates/core/src/` の下） | 内容 |
| ---- | ---- | ---- |
| `BindingType::Buffer` の欄 `has_dynamic_offset` | `binding.rs` | 束縛の組を設定するときに動的なオフセットを受けるか。`BindingType::buffer` は `false` を作る |
| `BindingType::buffer_with_dynamic_offset` | `binding.rs` | 欄が `true` の種類を作る。検査はしない |
| `BindingType::Buffer` の欄 `min_binding_size` と `BindingType::buffer_with_min_binding_size` | `binding.rs` | 束縛の大きさの下限。照らしは [bind-group-buffer-check.md](bind-group-buffer-check.md)（TASK-2001） |
| `BindingLayoutLimits` | `binding/layout_limits_check.rs` | 照らす device の値の 6 欄 |
| `validate_bind_group_layout_limits` | 同上 | 1 つの配置の宣言の数・番号・動的なオフセットの数・配列の要素の数を上限に照らす |
| `validate_pipeline_layout_limits` | 同上 | 並べる配置の全部を照らす。動的なオフセットの数と配列の要素の数は、全部のグループの和で比べる |
| `validate_dynamic_offsets` | `binding/dynamic_offset_check.rs` | 動的なオフセットを、数・整列・バッファの長さに照らし、足した後の範囲を返す |

- 拒否の条件は、それぞれの rustdoc の `# Errors` 節にある。
- 上限の値とバッファの長さは呼び手が渡し、能力は問い合わせない。
- 宣言の番号の重なりを照らすのは `validate_dynamic_offsets` だけで、上限の 2 つの関数は照らさない。
- 背後実装・`Device` の操作からは呼ばれていない。
- 配置の宣言だけで番号の重なりを照らす関数は [binding-pipeline-layout-check](binding-pipeline-layout-check.md)。

## 外の crate からの試験

公開のパスだけを使う。

### `crates/core/tests/binding_layout_limits.rs`

| 試験 | 確かめること |
| ---- | ------------ |
| `only_the_dynamic_constructor_sets_the_flag` | 2 つの作る関数の `has_dynamic_offset` の値 |
| `the_number_of_bindings_in_a_group_is_limited` | 宣言の数がちょうどの配置は通り、1 つ多い配置は拒む |
| `a_binding_number_must_be_below_the_limit` | 上限と等しい番号は拒み、1 つ小さい番号は通る |
| `the_number_of_groups_counts_the_gaps` | 空きのグループも数える |
| `dynamic_buffers_are_counted_by_kind` | uniform と storage を別に数え、動的でない宣言は数えない |
| `dynamic_buffers_are_summed_over_the_groups` | 全部のグループの和で比べる |
| `an_array_cannot_have_a_dynamic_offset` | 要素の数が 1 の配列も拒む |
| `array_elements_are_summed_for_each_stage` | 段ごとの和。サンプラーは別に数える |
| `every_stage_has_its_own_sum` | 9 つの段のそれぞれの上限 |
| `array_elements_are_summed_over_the_groups_without_wrapping` | グループをまたぐ和と、32 ビットを超える和 |

### `crates/core/tests/binding_dynamic_offset.rs`

| 試験 | 確かめること |
| ---- | ------------ |
| `offsets_follow_the_binding_numbers_and_not_the_declaration_order` | 値を番号の昇順に当て、範囲の順は変えない。長さは動的な宣言の分だけ聞く |
| `the_number_of_offsets_must_match` | 数が 0・不足・余分 |
| `no_offsets_are_needed_without_a_dynamic_declaration` | 動的な宣言が無い配置 |
| `an_offset_must_be_aligned_for_its_kind` | 種類ごとの整列 |
| `an_unknown_alignment_only_accepts_zero` | 整列が 0 のとき |
| `the_moved_range_must_end_within_the_buffer` | 終わりがちょうど・1 バイト超過・64 ビットを超える和 |
| `a_range_to_the_end_of_the_buffer_only_accepts_zero` | 大きさを省いた束縛は 0 だけが通る |
| `small_values_match_an_independent_calculation` | 小さい長さ・開始位置・大きさ・値の全部の組 |
| `an_inconsistent_layout_or_range_list_is_refused` | 範囲の欠落・重なり、宣言の重なり、配列 |
| `the_error_of_the_length_is_returned_as_is` | 長さの関数の `Err` はそのまま返る |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --test binding_layout_limits --test binding_dynamic_offset
cargo test -p fandhe-silicon-core --doc binding::
make public-api-check
```

## 確かめ（3/3）

対象は 1/3 の squash `cba0266bbaa6a3e5352ca1607fed0dc3a24be456` と、2/3 の squash `b922bf616f64346f22201985b20232f0d74c1c19`。

### 試験の件数

| コマンド | 終了コード | passed | failed | ignored |
| -------- | ---------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test binding_layout_limits --test binding_dynamic_offset`（`binding_layout_limits`） | 0 | 10 | 0 | 0 |
| 同じコマンド（`binding_dynamic_offset`） | 0 | 10 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc binding::layout_limits_check` | 0 | 2 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc binding::dynamic_offset_check` | 0 | 1 | 0 | 0 |

「外の crate からの試験」の 2 つの表の 20 の名前は、すべて 1 つ目のコマンドの出力にあり、`ok`。

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### 依存と unsafe の差

1/3・2/3 の squash そのものの差（`c^..c`）で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 1/3 | `cba0266b` | 0 行 | 0 | 0 |
| 2/3 | `b922bf61` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 2/3 の squash を祖先に持つ main の push の run | `51731616851` |
| run の head | `a0fb08957a1153123fd30f2c71a6892ec9ee49a0` |
| 結論 | success |
