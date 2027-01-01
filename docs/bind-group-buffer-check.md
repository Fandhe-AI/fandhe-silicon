# 束縛の組のバッファの照らし（TASK-2001）の所在と本リポの現状

束縛の組の項目を照らす関数の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
対応づけは TASK-2001 のポインタだけにする。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2001。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 公開に足した名前

すべて `crates/core/src/binding/bind_group_check.rs`（`fandhe_silicon_core::binding`。feature の条件なし）。

| 名前 | 内容 |
| ---- | ---- |
| `validate_bind_group_buffers` | 束縛の組の項目を、配置・バッファの長さ・上限に照らし、項目の順に、解決した範囲を返す |
| `validate_bind_group_entries` | 上限を受けない版。`offset` の整列と大きさの上限を照らさず、ほかは上の関数と同じ（TASK-152） |
| `BufferBindingLimits` | 照らす device の値の 4 欄（uniform・storage の `offset` の整列と、大きさの上限） |
| `ResolvedBufferBinding` | 通った項目の束縛の番号・開始位置・大きさ |
| `STORAGE_BINDING_SIZE_ALIGNMENT` | storage バッファの束縛の大きさの整列（4） |

- 拒否の条件は、関数の rustdoc の `# Errors` 節にある。
- バッファの長さは、呼び手の渡す関数が返す。`BufferHandle::size` は使わない。
- バッファの用途・device の識別子・可視性・シェーダーが要る大きさは照らさない。上限の値は呼び手が渡し、能力は問い合わせない。
- 背後実装では、GL の `crates/contract/src/backend_gl/device/bind_groups.rs` が `validate_bind_group_buffers` を呼び、`crates/contract/src/binding_ops.rs` の `create_bind_group` が、上限を受けない `validate_bind_group_entries` を呼ぶ。
- GL の公開の口 `BindingOps` の `create_bind_group` は `binding_ops.rs` を通るので、上限を受けない版で照らす。`validate_bind_group_buffers` を呼ぶのは、`GlDevice` の固有の `create_bind_group`。

## 外の crate からの試験

`crates/core/tests/binding_group_check.rs` に置く。公開のパスだけを使う。

| 試験 | 確かめること |
| ---- | ------------ |
| `entries_resolve_in_their_own_order` | 宣言と違う順の項目が、項目の順の範囲になる。長さの関数を項目ごとに 1 回呼ぶ |
| `binding_numbers_must_match_one_to_one` | 番号の欠落・余分・重なり（項目と配置の両方） |
| `a_buffer_fits_only_a_single_buffer_declaration` | バッファの宣言 3 種は通り、ほかの 5 種と配列は拒む |
| `ranges_must_end_within_the_buffer` | 終わりがちょうどの範囲、超える範囲、始まりが長さを超える範囲 |
| `a_range_of_zero_bytes_is_refused` | 大きさを省いて 0 になる範囲 |
| `storage_sizes_are_multiples_of_four` | storage は 4 の倍数だけ通り、uniform には当てない |
| `offsets_and_sizes_follow_the_limits_of_the_kind` | 種類ごとの整列と上限、整列が 0 のとき |
| `small_values_match_an_independent_calculation` | 長さ 0〜24・`offset` 0〜26・大きさ 0〜26 の全部の組 |
| `the_length_comes_from_the_caller` | ハンドルの `size` でなく渡した長さを使う。長さの関数の `Err` はそのまま返る |
| `an_item_with_two_faults_is_refused_with_the_first_one` | 整列か上限と、4 の倍数の両方に外れる項目が返す文 |
| `offset_alignment_and_size_limits_are_not_checked_without_limits` | 整列・上限だけに外れる項目は、上限を受けない版では通る |
| `the_other_faults_are_refused_with_the_same_text_without_limits` | 上限を受けない版は、ほかの外れを同じ文で拒む |
| `small_values_match_an_independent_calculation_without_limits` | 上限を受けない版の、小さい値の全部の組 |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --test binding_group_check
cargo test -p fandhe-silicon-core --doc binding::bind_group_check
make public-api-check
```

## 束縛の大きさの下限

`BindingType::Buffer` の欄 `min_binding_size`（`crates/core/src/binding.rs`）が下限を持つ。作る関数 `BindingType::buffer_with_min_binding_size` で宣言する。`BindingType::buffer` と `BindingType::buffer_with_dynamic_offset` は下限を宣言しない。

- `validate_bind_group_buffers`・`validate_bind_group_entries`・`validate_bind_group_resources` は、解決した大きさが下限より小さい項目を `InvalidArgument` で拒む。大きさを省いた束縛では、開始位置から末尾までの大きさを比べる。
- 上限を受けないときも下限は照らす。動的なオフセットを持つ宣言でも、束縛の組を作るときの大きさを比べる。
- `validate_bind_group_entries` を通る共通の `create_bind_group` は、下限に届かない組を作らない。
- 下限だけが違う 2 つの配置は等しくない。

| 試験の所在 | 確かめること |
| ---------- | ------------ |
| `crates/core/tests/binding_group_check.rs` | 下限より小さい・等しい・大きい、大きさを省いた束縛、配列の宣言 |
| `crates/core/tests/binding_resource_check.rs` の `a_buffer_below_the_declared_minimum_is_refused` | `limits` と動的なオフセットの有無によらない同じ結果 |
| `crates/core/tests/binding_types.rs` の `the_minimum_binding_size_is_part_of_the_declaration` | 作る関数が持たせる値と、宣言の等しさ |
| `crates/contract/src/binding_ops.rs` の `a_range_below_the_declared_minimum_is_refused` | 共通の `create_bind_group` |

## 資源の種類ごとの照らし

`crates/core/src/binding/resource_check.rs`（`fandhe_silicon_core::binding`。feature の条件なし）。

| 名前 | 内容 |
| ---- | ---- |
| `validate_bind_group_resources` | 単体のバッファ・サンプラー・view の項目を、配置の宣言と呼ぶ側の記録の値に照らし、バッファの項目の範囲を、項目の順に返す |
| `BindGroupFacts` | 記録の値を読む口（バッファの長さ・view の値・サンプラーの値）。呼ぶ側が実装する |
| `BoundTextureView` | view の記録の値（検査を通った view・元のテクスチャのサンプル数・形式の値） |

- 拒否の条件と、照らさないものは、関数の rustdoc にある。`limits` が `None` なら整列と上限を照らさない。
- 上の節の 2 つの関数は、バッファでない資源の項目を `InvalidArgument` で拒む。
- 背後実装の `create_bind_group` は、サンプラーと view の項目を `Unsupported` で断る。

| 試験の所在 | 確かめること |
| ---------- | ------------ |
| `crates/core/tests/binding_resource_check.rs` | 通る組、種類の違い、配列の宣言、番号の突き合わせ、記録の値による判定、記録を読む口の `Err`、`limits` の有無 |
| `crates/core/tests/binding_group_check.rs` の `views_and_samplers_are_refused_by_the_buffer_checks` | 2 つの関数がサンプラーと view を拒み、長さの関数を呼ばない |
| `crates/contract/src/binding_ops.rs` の `views_and_samplers_are_unsupported_before_the_table_is_read` | 共通の本体が、表を引く前に `Unsupported` を返す |
| `backend_gl::device::bind_groups::tests::the_port_does_not_take_a_view_or_a_sampler` | GL の公開の口が `Unsupported` を返し、GL を呼ばない |

```text
cargo test -p fandhe-silicon-core --test binding_resource_check --test binding_group_check
cargo test -p fandhe-silicon-core --doc binding
```

## 確かめ（2/2）

対象は 1/2 の squash `7cfc9ba15dd8f26c08cb50372be6ea4f40ec263d`。

### 試験の件数

| コマンド | 終了コード | passed | failed | ignored |
| -------- | ---------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test binding_group_check` | 0 | 9 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc binding::bind_group_check` | 0 | 1 | 0 | 0 |

「外の crate からの試験」の表の 9 つの名前は、すべて 1 行目の出力にあり、`ok`。

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### 依存と unsafe の差

1/2 の squash そのものの差（`c^..c`）で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 1/2 | `7cfc9ba1` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 1/2 の squash の main の push の run | `51594480512` |
| run の head | `7cfc9ba15dd8f26c08cb50372be6ea4f40ec263d` |
| 結論 | success |
