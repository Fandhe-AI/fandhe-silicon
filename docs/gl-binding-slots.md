# GL の背後実装の束縛の配置と slot の割り当て（TASK-2654）

GL の背後実装が、束縛の組の配置とパイプラインの配置を作り、束縛の番号に GL の slot を割り当てる関数の所在と、返す値を置く。
対応は TASK-2654（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 作る関数 | `crates/contract/src/backend_gl/binding.rs` の `create_bind_group_layout`・`create_pipeline_layout`。子モジュールは非公開で、`#![forbid(unsafe_code)]` | 同ファイル |
| 割り当てる関数 | 同じファイルの `assign_slots`。束縛の組の番号ごとの表 `GroupSlots` を返す | 同ファイル |
| GL の呼び出し | 無い。`Current`（[gl-backend-skeleton](gl-backend-skeleton.md)）を受け取らず、配置は GL の物を持たない | 同ファイルの `use` と署名 |
| 呼ぶ所 | 配置を作る 2 つは試験だけ。`assign_slots` は `create_pipeline_layout`、束縛の組の設定、公開のパイプラインの配置の作成（[gl-bind-group](gl-bind-group.md)） | `grep -rnE 'create_(bind_group\|pipeline)_layout\|assign_slots' crates/contract/src/backend_gl` |
| 照らさないもの | 宣言の数・束縛の番号・グループの数の上限と、`immediate_size`（[binding-layout-limits-check](binding-layout-limits-check.md)） | 同ファイル |
| 試験 | `backend_gl::binding::tests` | 下のコマンド |

## 配置を作る

| 入力 | 返す値 | 試験 |
| ---- | ------ | ---- |
| GL が持つ種類の束縛だけで、番号の重なりが無い | 宣言・旗・`immediate_size`・device の番号を写した配置 | `layouts_keep_what_they_were_given` |
| 加速構造の束縛がある | `FEATURE_EXPERIMENTAL_RAY_QUERY` を載せた `CapabilityInsufficient` | `kinds_gl_does_not_have_are_refused_by_every_layout` |
| 外部テクスチャの束縛がある | `FEATURE_EXTERNAL_TEXTURE` を載せた `CapabilityInsufficient` | 同上 |
| 1 つの束縛の組に同じ番号が 2 回ある | `InvalidArgument` | `a_repeated_binding_is_rejected` |
| パイプラインの配置に、ほかの device の束縛の組の配置がある | `DeviceMismatch` | `a_layout_of_another_device_is_rejected` |
| パイプラインの配置で、1 つの種類の slot が 255 個を超える | `InvalidArgument` | `a_kind_has_at_most_255_slots` |

- 2 つの `CapabilityInsufficient` は、要る段階が `S2`、実際の段階が `Unsupported`。その機能を持たない device について、要る段階に `S2` を渡した `check_acceleration_structure_capability` と `check_external_texture_capability` が返す値と同じ
- `assign_slots` は、`DeviceMismatch` のほかを自分でも照らし、同じ値を返す

## slot を割り当てる

slot は、sampler・texture・storage texture・uniform buffer・storage buffer の 5 つの種類で別々に数える。

| 場合 | slot | 試験 |
| ---- | ---- | ---- |
| 種類の最初の束縛 | 0。束縛の組が替わっても数え直さない | `each_kind_counts_from_zero_across_the_groups` |
| 同じ束縛の組の中の順 | 宣言の並びの順。束縛の番号の順ではない | 同上 |
| 配列の束縛 | 先頭の slot を表に入れ、次の束縛は要素の数だけ先になる | `an_array_takes_one_slot_for_each_element` |
| 宣言に無い束縛の番号 | `UNUSED`（`u8` の最大の 255）。割り当てる slot は 254 以下で、これと重ならない | `an_undeclared_binding_is_unused`・`a_kind_has_at_most_255_slots` |
| 配置が `None` の束縛の組の番号 | 表が無い（`None`）。宣言が 0 個の配置は、空の表を持つ | `each_kind_counts_from_zero_across_the_groups`・`an_undeclared_binding_is_unused` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::binding`。

## storage のバッファの番号

`binding.rs` の `storage_numbers`（TASK-2659 のポインタ）は、`@binding` の並びを受け取り、（`@binding`, 番号）の組を返す。
呼ぶのは計算のパイプラインを作る内側の関数（[gl-pipeline-input](gl-pipeline-input.md)）と試験。この番号は、`assign_slots` の slot（宣言の並びの順）とは別に数える。番号の上限は照らさない。

| 場合 | 返す値 | 試験 |
| ---- | ------ | ---- |
| 並びが空 | 空 | `storage_numbers_follow_the_slots_in_ascending_order` |
| 並びの順がどれでも | `@binding` の昇順の組。番号は 0 からの通し | 同上 |
| 同じ `@binding` が 2 回以上ある | 重なりを除いて 1 組 | `a_repeated_slot_takes_one_storage_number` |

## 完了の条件の確かめ（TASK-2654 の 2/2）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `4db32194310b636e86a2789188f911dedf76979e`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/2 の squash と PR | `git merge-base --is-ancestor 38aca116 <時点のコミット>` | `38aca116`（#23175）。終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 193 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | 2 つの表の試験（手元） | 「slot を割り当てる」の節の下のコマンドと、その出力にある試験の名前との照らし | 終了コード 0。8 passed、0 failed。表の試験の名前 8 個がすべて出力にあり、ok |
| 4 | main の push の CI | `gh run view 51919333457` と `git merge-base --is-ancestor 38aca116 d92e817d9d274703bd11e9553322cdf2f1daebc5` | run `51919333457`（headSha `d92e817d9d274703bd11e9553322cdf2f1daebc5`）は completed / success。祖先の確かめは終了コード 0 |

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-bind-group](gl-bind-group.md)
- [gl-texture-create](gl-texture-create.md)
- [binding-type-check](binding-type-check.md)
- [binding-layout-limits-check](binding-layout-limits-check.md)
