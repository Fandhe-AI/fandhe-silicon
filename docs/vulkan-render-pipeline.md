# Vulkan の描画パイプラインの生成の照らし（TASK-871）

Vulkan の背後実装の `create_render_pipeline`・`create_render_pipeline_with_depth` の照らしと、作る物を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/contract/src/backend_vulkan/render_pipeline.rs`。照らしと計画の関数、生成の門 `gate_admits` と門の表 `ADMITTED_RENDER_PIPELINES`、作成と破棄、`VulkanDevice` の `make_render_pipeline`
- `crates/contract/src/backend_vulkan/compute.rs`。compute のパイプラインと共有する下位の呼び出し・`PipelineTable`・門の値 `PIPELINE_CREATION_ENABLED`（`cfg!(test)`。真になるのは契約の crate の単体試験のビルドだけ）
- `crates/contract/src/backend_vulkan/format_query.rs`。`supports_depth_stencil_attachment`。device の作成で捕捉した形式特性を読む
- `crates/contract/src/backend_vulkan/graphics.rs`。`GraphicsOps` の 2 つの口は `make_render_pipeline` を呼ぶ

## 照らす順と返す値

上の行から順に照らし、当たった行の値を返す。`op` は呼んだ操作の名前。12 行目まではパイプラインの作成の下位の API を呼ばない。
1 行目のロストの確認は、未回収の投入の fence の状態を下位の API で取得し、ロストを観測すれば device をロストへ移すことがある。

| 順 | 照らすもの | 返す値 |
| -- | ---------- | ------ |
| 1 | device のロストの後 | `DeviceLost { generation }` |
| 2 | 頂点の入力の種類 | `Wgsl`・`WgslWithOptions` は `Unsupported { op, backend: Vulkan }`、`SpirV`・`Wgsl`・`WgslWithOptions` のほかの 9 種は `ArtifactRejected { kind: "unsupported-input" }` |
| 3 | フラグメントの入力の種類 | 同上 |
| 4 | `slots` の重複 | `InvalidArgument` |
| 5 | `slots` の数が上限を超える | `InvalidArgument` |
| 6 | `slots` の番号が 30 を超えるか、device の `maxPerSetDescriptors` 以上 | `InvalidArgument` |
| 7 | `slots` に番号 0 が無い（空を含む） | `InvalidArgument("binding layout must contain slot 0 for the vertex buffer")` |
| 8 | 頂点の入口名が NUL を含む | `InvalidArgument` |
| 9 | フラグメントの入口名が NUL を含む | `InvalidArgument` |
| 10 | 実効の Vulkan の版が 1.3 より古い | `Unsupported { op, backend: Vulkan }` |
| 11 | `Profile::Graphics` でない device（crate の中から直接呼んだとき。公開の口では `graphics()` が `None` を返す） | `Unsupported { op, backend: Vulkan }` |
| 12 | 深度つきの口で、device が `D32_SFLOAT` を深度の描画先に使えない | `Unsupported { op, backend: Vulkan }` |
| 13 | 上の全部を通り、門の表の行と 2 つの段の語の列・入口名が完全に一致し、`slots` に番号 0 がある入力（契約の crate の単体試験のビルド） | パイプラインを作り `Ok(PipelineHandle)`。下位の失敗は「下位の失敗」の節の値 |
| 13 | 上の全部を通ったほかの入力と、ほかのビルドの全部の入力 | `Unsupported { op, backend: Vulkan }` |

2・3・8・9 の行の `ArtifactRejected` の理由と `InvalidArgument` の文は、頭に `vertex stage: `・`fragment stage: ` が付く。
`slots` の誤り（4〜7）には段の名前が付かない。両方の段の入力が悪いときは頂点の段の値を返す。

`_with_requirements` の 2 つの口は契約の既定の本体で、宣言が空なら上の 2 つの口と同じ値を返す。

## 門の表の語の列

門の表は 2 行で、どちらも次の GLSL から作った SPIR-V の語の列と入口名 `main` の組。フラグメントの段は 2 行で同じ。

1 行目の頂点の段とフラグメントの段:

```glsl
#version 450
layout(std430, set = 0, binding = 0) readonly buffer Vertices { vec4 positions[]; };
layout(push_constant) uniform Transform { mat4 matrix; };
void main() { gl_Position = matrix * positions[gl_VertexIndex]; }
```

```glsl
#version 450
layout(location = 0) out vec4 color;
void main() { color = vec4(1.0, 0.5, 0.25, 1.0); }
```

2 行目の頂点の段（定数を使わない）:

```glsl
#version 450
layout(std430, set = 0, binding = 0) readonly buffer Vertices { vec4 positions[]; };
void main() { gl_Position = positions[gl_VertexIndex]; }
```

作るコマンドは `glslangValidator -V --target-env vulkan1.3 -o <出力> <入力>`。

| 定数 | 段 | 語の数 | リトルエンディアンのバイト列の SHA-256 |
| ---- | -- | ------ | -------------------------------------- |
| `ADMITTED_VERTEX_WORDS` | 頂点 | 312 | `d5d82ae70199079c63b51f692255a95d2443b6bedd28ec0bb21c2733f567805f` |
| `ADMITTED_PLAIN_VERTEX_WORDS` | 頂点 | 248 | `7dc44accb09ff08cacaae2dfc8f5d40504490a7f834bae00611be015f60a5d3f` |
| `ADMITTED_FRAGMENT_WORDS` | フラグメント | 91 | `9a082890a515859ad427ae6c53b99051932ff070b6ee24a0b97b517d8e0e2688` |

| 行 | 頂点の段が使う資源 | 1 頂点について読むバイト数 |
| -- | ------------------ | -------------------------- |
| 1 | set 0・番号 0 の読むだけの storage buffer 1 個と push constant 64 バイト | 16 |
| 2 | set 0・番号 0 の読むだけの storage buffer 1 個 | 16 |

フラグメントの段は資源を使わない。

SHA-256 の計算（リポジトリの直下で流す）:

```sh
python3 - <<'PY'
import hashlib, re, struct
source = open("crates/contract/src/backend_vulkan/render_pipeline.rs", encoding="utf-8").read()
for name in ("ADMITTED_VERTEX_WORDS", "ADMITTED_PLAIN_VERTEX_WORDS", "ADMITTED_FRAGMENT_WORDS"):
    body = re.search(rf"const {name}: \[u32; \d+\] = \[(.*?)\];", source, re.S).group(1)
    words = [int(word, 16) for word in re.findall(r"0x[0-9a-f_]+", body)]
    print(name, len(words), hashlib.sha256(struct.pack(f"<{len(words)}I", *words)).hexdigest())
PY
```

## 作る物と状態

頂点・フラグメントの shader module → descriptor set layout → pipeline layout → パイプライン → 2 つの shader module の破棄 → descriptor pool の順に作る。途中で失敗したら、作り終えた物を 1 回ずつ破棄してから返す。表も次の識別子も変えない。
識別子は compute のパイプラインと 1 つの源から払い出し、表は別。尽きていたら下位の API を呼ばずに `BackendFailure { detail: "pipeline id space is exhausted" }` を返す。device を落とすと、残っている物を破棄する。

| 項目 | 値 |
| ---- | -- |
| 描画先の形式 | 色は `R8G8B8A8_UNORM` の 1 つ。深度は、深度なしの口が `UNDEFINED`、深度つきの口が `D32_SFLOAT` |
| 記録で決める状態 | viewport・scissor（1 個ずつ）・深度テストの有効・深度の書き込みの有効・深度の比較関数 |
| 固定の状態 | 三角形のリスト・頂点の入力なし・塗りつぶし・カリングなし・前面は反時計回り・線の幅 1.0・1 サンプル・ブレンドなし・RGBA の 4 成分を書く |
| descriptor set layout | `slots` の番号ごとに storage buffer を 1 個、頂点の段に置く |
| push constant | 頂点の段の offset 0 から 64 バイト |
| descriptor pool | 32 セット。storage buffer は 32 × `slots` の数 |

## 下位の失敗

| 結果コード | 返す値 |
| ---------- | ------ |
| `ERROR_DEVICE_LOST`（どの呼び出しでも） | `DeviceLost { generation }`。device はロストへ移る |
| メモリ不足の 2 つ（どの呼び出しでも） | `BackendFailure` |
| ほか。shader module の作成 | `ArtifactRejected { kind: "spir-v" }`。理由の頭に段の名前が付く |
| ほか。パイプラインの作成 | `ArtifactRejected { kind: "render-pipeline" }` |
| ほか。残りの呼び出し | `BackendFailure` |

## 試験

device に触らない試験は `render_pipeline.rs` の `mod tests`。版の照らし（10 行目）とロストの確認の順は、次の 3 本で確かめる。

| 試験 | 確かめること |
| ---- | ------------ |
| `the_loss_check_comes_first` | ロストの確認の値が、受ける形・受けない入力・重複した `slots`・古い版のどれより先に返る |
| `the_version_is_checked_after_the_plan` | 古い版でも入力の誤りはその値を返し、受ける形だけが `Unsupported` |
| `a_passing_request_returns_the_plan_after_one_loss_check` | 全部を通ると計画が返り、ロストの確認は 1 回 |

次の試験は、門・作成・破棄を確かめる。

| 試験 | 確かめること |
| ---- | ------------ |
| `devices_without_graphics_or_the_depth_format_are_unsupported` | 11・12 行目 |
| `gate_returns_the_fixed_row_only_when_open_and_slot_zero_is_present`・`gate_rejects_any_difference_from_the_fixed_words_and_names` | 門は開いたビルドで固定の組だけに表の行を返し、1 語の違い・段の入れ替え・入口名の違い・番号 0 の無い計画を断る |
| `gate_returns_the_constant_free_row_for_its_words` | 2 行目の語の列が 2 行目を返し、1 語の違いを断る |
| `row_facts_match_the_vertex_words` | 門の表の行の 1 頂点のバイト数と定数の有無が、頂点の段の語の列の配列の刻みと push constant の変数に合う |
| `admitted_resources_fit_the_layout` | 門の表の行が使う資源が、作る layout に収まる |
| `rendering_formats_and_dynamic_states_are_fixed`・`fixed_states_hold_the_listed_values` | 「作る物と状態」の表の値 |
| `creation_runs_in_order_with_the_render_values` | 作る順と、下位へ渡す段・範囲・深度の形式・セットの数 |
| `each_failed_creation_destroys_what_was_made` | 6 つの作成のそれぞれの失敗の値・破棄の順・表が変わらないこと |
| `exhausted_ids_call_nothing`・`compute_and_render_pipelines_share_one_id_sequence` | 識別子の払い出しと、compute の表に描画の識別子が無いこと |
| `release_destroys_each_render_object_once_unless_leaking` | device を落とすときの破棄 |

同じ `mod tests` のほかの試験は、入力の種類・`slots`・入口名の拒否の値と順、下位の失敗の写しを確かめる。

device に触らない試験 `crates/contract/tests/backend_vulkan_render_pipeline_gate.rs` は、ソースの行を照らす。

| 試験 | 確かめること |
| ---- | ------------ |
| `render_pipeline_gate_stays_closed_outside_unit_tests` | 門の分岐が作成より前にあること、`gate_admits` と `admitted_render_pipeline` の本体の行、下位の呼び出しを作る所が 1 か所 |
| `render_creation_loss_is_settled_after_the_table_lock` | 作成で観測したロストの印を表の錠の中で立て、錠を放した後でロストへ移すこと |

device の要る試験は `crates/contract/tests/backend_vulkan_render_pipeline.rs`（どれも `--ignored` のときだけ走る）。

| 試験 | 確かめること |
| ---- | ------------ |
| `accepted_shapes_are_unsupported_through_both_entry_points` | `slots` が `[0]`・`[0, 1]` の `SpirV` の組が呼んだ操作の名前の `Unsupported` で、その後も描画先を作れる |
| `other_inputs_are_rejected_with_the_stage` | ほかの 9 種は段の名前を持つ拒否、`Wgsl` は `Unsupported`、両方悪いときは頂点の段の値 |
| `layouts_without_slot_zero_are_invalid` | `[]`・`[1]`・`[0, 0]` が `InvalidArgument` |
| `empty_requirements_reach_the_same_checks` | 宣言が空の `_with_requirements` の 2 つが同じ値を返す |
| `creation_after_the_loss_returns_device_lost` | 模擬のロストの後は `DeviceLost` |
| `draws_are_unsupported_outside_unit_tests` | 単体試験のほかのビルドでは `draw`・`draw_ex` が `Unsupported`（TASK-873） |
| `submission_is_unsupported_outside_unit_tests` | 単体試験のほかのビルドでは `submit_render` が `Unsupported`、模擬のロストの後は `DeviceLost`（TASK-874） |
| `target_copies_are_unsupported_outside_unit_tests` | 単体試験のほかのビルドでは `copy_target_to_buffer` が `Unsupported`、別の device の描画先は `DeviceMismatch`、模擬のロストの後は `DeviceLost`（TASK-603） |
| `a_draw_after_the_loss_returns_device_lost` | 模擬のロストの後は `draw`・`draw_ex` が `DeviceLost`（TASK-873。feature `fault-injection`） |

パイプラインを作る device の要る試験は `render_pipeline.rs` の `mod render_pipeline_device_tests`（どれも `--ignored` のときだけ走る）。下位の作成へ渡すのは、門の表の語の列と入口名だけ。

| 試験 | 確かめること |
| ---- | ------------ |
| `both_entry_points_return_handles` | 2 つの口と `slots` の `[0]`・`[0, 1]` が `Ok` で、識別子と表の項目の値が合う |
| `the_constant_free_pair_creates_a_pipeline` | 2 行目の組でパイプラインを作れて、表の項目が 2 行目を指す |
| `render_and_compute_pipelines_share_one_id_sequence` | compute と描画の識別子が 1 つの並びで、描画の識別子は compute の表に無い |
| `render_pipelines_are_released_with_the_device` | 32 個作った device を落とし、開き直した device で作れる |
| `creation_after_the_loss_leaves_the_tables_unchanged`（feature `fault-injection`） | 模擬のロストの後は 2 つの口が `DeviceLost` で、表の件数と次の識別子が変わらない |

## コマンド

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_pipeline
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --test backend_vulkan_render_pipeline
cargo test -p fandhe-silicon-contract --test backend_vulkan_render_pipeline_gate
```

device の要る試験を流すときは `-- --ignored` を足す。

## 完了の条件の確かめ（5/6）

この節の本数は、下の表の squash の時点の値で、後に足した試験を含まない。

### 段と squash

| 段 | squash | 足したもの |
| -- | ------ | ---------- |
| 1/6 | `9f20d15c`（#22925） | 照らしと計画の関数・下位の失敗の写し・単体試験 |
| 2/6 | `a066e0f9`（#22932） | 2 つの口からの呼び出し・ロストと版の照らし・device の要る試験 5 本・本頁 |
| 3/6 | `e1ba0130`（#22950） | 門の表・パイプラインの作成と破棄・単体試験 |
| 4/6 | `4d413d53`（#22978） | device の要る試験 4 本・ソースの行の試験 2 本 |

### 試験の名前と本数

`-- --list` の出力の `: test` の行から数えた値。

| `cargo test -p fandhe-silicon-contract` に続ける引数 | 当たる試験 |
| --------------------------------------------------- | ---------- |
| `--features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_pipeline -- --list` | 30 本（`mod tests` 26 本・`mod render_pipeline_device_tests` 4 本） |
| `--features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_pipeline -- --list --ignored` | 4 本（`mod render_pipeline_device_tests`） |
| `--features backend-vulkan,graphics,fault-injection --lib creation_passes_the_compute_stage_range_and_set_count -- --list` | 1 本（`compute.rs`） |
| `--features backend-vulkan,graphics,fault-injection --lib depth_attachment_support_follows_the_captured_bit -- --list` | 1 本（`format_query.rs`） |
| `--features backend-vulkan,graphics,fault-injection --test backend_vulkan_render_pipeline -- --list` | 5 本（`--ignored` を足しても 5 本） |
| `--test backend_vulkan_render_pipeline_gate -- --list` | 2 本 |

表の 1 行目の 30 本は、feature `fault-injection` を外すと 29 本で、無くなるのは `creation_after_the_loss_leaves_the_tables_unchanged` の 1 本。
device の要る 4 本と 5 本、ソースの行の 2 本の名前は「試験」の節にある。

`mod tests` のうち「試験」の節に名前の無い 12 本は次のとおり。

- `accepted_inputs_become_a_plan_in_the_given_order`
- `binding_numbers_are_bounded`
- `depth_formats_are_mapped_to_attachment_formats`
- `descriptor_pool_size_holds_every_set_and_rejects_overflow`
- `duplicate_slots_and_too_many_slots_are_rejected`
- `entry_points_with_nul_are_rejected_with_the_stage_name`
- `every_other_input_is_rejected_with_the_stage_name`
- `layouts_without_slot_zero_are_rejected`
- `lower_level_failures_are_mapped_for_every_call`
- `push_constants_belong_to_the_vertex_stage`
- `the_earlier_of_two_errors_is_returned`
- `the_vertex_stage_error_wins_when_both_stages_are_bad`

`compute.rs` の 1 本は `creation_passes_the_compute_stage_range_and_set_count`、`format_query.rs` の 1 本は `depth_attachment_support_follows_the_captured_bit`。

### 依存の増減

依存の増減は 0。4 つの squash のどれも、次のコマンドの出力が空。

```bash
git diff --name-only <squash>^ <squash> -- '*.lock' deps-approved.toml deny.toml
```

`Cargo.toml` の差は 2/6 の `crates/contract/Cargo.toml` だけで、`[[test]]` の `backend_vulkan_render_pipeline` の項目（`name`・`required-features`）を足したもの。依存と feature の追加は無い。

### CI

`4d413d53` を head にした main の push の `ci.yml` の run `51507817895` の結論は `success`。
