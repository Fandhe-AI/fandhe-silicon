# 配置の番号の重なり・immediate の大きさ・束縛の組の互換の照らし（TASK-2003）の所在と本リポの現状

束縛の番号の重なり、immediate データの大きさ、束縛の組の配置の互換を照らす関数の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
対応づけは TASK-2003 のポインタだけにする。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2003。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 公開に足した名前

どれも `fandhe_silicon_core::binding`（feature の条件なし）。置き場は `crates/core/src/binding/pipeline_layout_check.rs`。

| 名前 | 内容 |
| ---- | ---- |
| `validate_bind_group_layout_bindings` | 1 つのグループの宣言に、同じ束縛の番号が 2 つ以上ないことを照らす |
| `validate_immediate_size` | immediate データの大きさを、4 の倍数であることと、呼び手が渡す上限に照らす |
| `validate_bind_group_compatibility` | パイプラインの配置が使う全部のグループで、設定した束縛の組の配置が等しいことを照らす |

- 拒否の条件は、それぞれの rustdoc の `# Errors` 節にある。
- 3 つとも状態を持たず、能力を問い合わせない。上限の値は呼び手が渡す。上限の鍵は `value_key::LIMIT_MAX_IMMEDIATE_SIZE`。
- 互換の比べは `BindGroupLayout` の `==`。`immediate_size` は比べない。
- 背後実装・`Device` の操作からは呼ばれていない。
- 束縛の数・番号の上限と動的なオフセットの照らしは [binding-layout-limits-check](binding-layout-limits-check.md)、束縛の組の項目の照らしは [bind-group-buffer-check](bind-group-buffer-check.md)。

## 外の crate からの試験

公開のパスだけを使う。

### `crates/core/tests/binding_pipeline_layout_check.rs`

| 試験 | 確かめること |
| ---- | ------------ |
| `distinct_binding_numbers_are_accepted` | 重ならない番号の並びは通る。空の並びと、昇順でない並びを含む |
| `a_repeated_binding_number_is_refused` | 番号が重なると、可視性・種類・配列の数が違っていても拒む |
| `the_same_number_in_different_groups_is_accepted` | 別のグループの同じ番号は、グループごとに照らすと通る |
| `immediate_sizes_up_to_the_limit_are_accepted` | 上限以下とちょうどの 4 の倍数は通る |
| `an_immediate_size_over_the_limit_is_refused` | 上限を超える大きさ |
| `an_immediate_size_that_is_not_a_multiple_of_four_is_refused` | 上限より小さい、4 の倍数でない大きさ |
| `a_zero_limit_accepts_only_zero` | 上限が 0 のとき |
| `equal_layouts_are_compatible` | 中身が同じ別の値の組は互換 |
| `unused_groups_and_extra_bound_groups_are_ignored` | 配置の空きのグループと、設定の余りは見ない |
| `immediate_size_is_not_part_of_compatibility` | 配置の `immediate_size` が違っても互換 |
| `a_missing_bind_group_is_refused` | 設定の並びが短いとき・`None` のとき |
| `a_difference_in_one_declaration_field_is_refused` | 宣言の 1 欄の違いと、宣言の数の違い |
| `a_difference_only_in_flags_is_refused` | 旗だけが違う |
| `a_difference_only_in_declaration_order_is_refused` | 宣言の並びの順だけが違う |
| `a_difference_only_in_the_device_is_refused` | 組の配置の device の識別子だけが違う |
| `every_mismatched_group_is_reported` | 外れたグループの番号が、全部エラーの文言に入る |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --test binding_pipeline_layout_check
cargo test -p fandhe-silicon-core --lib binding::pipeline_layout_check
cargo test -p fandhe-silicon-core --doc binding::pipeline_layout_check
make public-api-check
```

## 確かめ（4/4）

対象は 2/4 の squash `c1174ee8ff374a100cc4b78a2713c4a1ca62c1cb` と、3/4 の squash `1dab1b4a068f51a249b74a49969d59adef1558de`。試験と `make public-api-check` は、3/4 の squash の版で流した。

### 試験の件数

| コマンド | 終了コード | passed | failed | ignored |
| -------- | ---------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test binding_pipeline_layout_check` | 0 | 16 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --lib binding::pipeline_layout_check` | 0 | 9 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc binding::pipeline_layout_check` | 0 | 3 | 0 | 0 |

「外の crate からの試験」の表の 16 の名前は、すべて 1 つ目のコマンドの出力にあり、`ok`。

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### 依存と unsafe の差

2/4・3/4 の squash そのものの差（`c^..c`）で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/4 | `c1174ee8` | 0 行 | 0 | 0 |
| 3/4 | `1dab1b4a` | 0 行 | 0 | 0 |

### 品質の検査

3/4 の squash の版に、本書と索引の変更を足した状態で流した。

| コマンド | 終了コード |
| -------- | ---------- |
| `make check` | 0 |
| `make verify` | 0 |
| `make deny` | 0 |
| `make build-profiles` | 0 |
