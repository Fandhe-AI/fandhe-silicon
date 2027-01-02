# Metal の背後実装のテクスチャの view（TASK-386）

Metal の背後実装の `create_view` が引数を照らす順と返す値を置く。
対応は TASK-386（private spec 側の記録に従う。ポインタのみ）。

## 所在

以下は `crates/contract/src/backend_metal.rs`。

| 項目 | 事実 |
| ---- | ---- |
| 操作 | `MetalDevice` の `TextureOps::create_view`・`destroy_view` |
| 照らし | `check_texture_view_request`。device に触らない |
| 表の項目 | `TextureEntry`。テクスチャと、作ったときの世代と記述子の値（`CreatedTexture`。`view_formats` を含み、名前は持たない）。`create_texture` と `texture_from_native` が `TextureEntry::new` で組む |
| 能力の口 | `TextureViewCapabilities`。view の形式の描画先と storage の用途を、テクスチャの作成と同じ表（`texture_format_accepts`）で答え、`query`・`query_ex`・`limits` は device に渡す。`create_view` の検査の中だけで使う |
| 計画 | `texture_view_plan`。view の種類と mip・層の範囲 |

## 動き

`create_view` は、次の順に照らし、最初に当たった 1 件を返す。

| 順 | 照らし | 返す値 |
| -- | ------ | ------ |
| 1 | ロスト | `DeviceLost` |
| 2 | handle の device の識別子 | `DeviceMismatch` |
| 3 | handle の識別子が表に在り、世代が合う | `InvalidArgument`（文は `create_view:` で始まる） |
| 4 | 共通の検査 `resolve_texture_view`（[texture-view-descriptor](texture-view-descriptor.md)） | 検査のエラーのまま（`InvalidArgument`・`CapabilityInsufficient`） |
| 5 | BC の形式の性質と、`texture_view_plan` | `Unsupported { op: "create_view", backend: Metal }`、または `usize` に収まらない範囲の `InvalidArgument` |

- 判定に使うのは表の値で、handle の大きさ・mip の段数・形式・用途は使わない。
- 全部を通った引数にも `Unsupported { op: "create_view", backend: Metal }` を返す。view を作る Metal の呼び出しは無い。
- `destroy_view` は何もしない。

## 試験

`backend_metal::texture_view_request_tests` は device に触らない。

| 事実 | 試験 |
| ---- | ---- |
| 照らす順。ロストと別の device では表を引かない | `the_first_failing_check_decides_the_error` |
| 表に無い識別子と、世代だけ違う handle は `InvalidArgument` | `unknown_identifier_and_other_generation_are_not_in_the_table` |
| handle の値ではなく表の値で判定する | `the_recorded_values_decide_not_the_handle_values` |
| 表に記録した `view_formats` の形式だけが通る | `only_the_recorded_view_formats_are_accepted` |
| 取り込みの経路で入れた項目は、作成と同じ値を返す（feature `native-handles`） | `an_imported_entry_records_the_same_values` |
| 能力の口は 2 つの用途を作成の表で答え、`query`・`query_ex`・`limits` を渡す | `the_wrapper_answers_two_usages_and_passes_queries_and_limits_through` |
| device の試験と同じ 8 つの記述子の、省略だけの view | `whole_views_of_the_device_test_descriptors_pass_the_argument_checks` |
| BC の形式の view は、捕捉した BC の性質が要る | `a_bc_view_needs_the_captured_property` |

`texture_view_plan` の写しの試験は `backend_metal::texture_view_plan_tests`。

コマンドは `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_view`。

Metal の device の要る試験の結果は、この頁に無い。

## 関連

- [metal-texture-create](metal-texture-create.md)
- [texture-view-descriptor](texture-view-descriptor.md)
