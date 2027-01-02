# Metal の描画パイプラインの生成の失敗の返りの確かめ（TASK-850）

Metal の背後実装の描画パイプラインの作成が、他の言語の中身の整った入力を拒む動きと、生成の失敗の返りを、公開の口だけから照らす試験の所在と、本リポの現状の事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-850。ポインタのみ）。private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入力の判定 | `crates/contract/src/backend_metal.rs` の `check_render_inputs` | `git grep -n "fn check_render_inputs" -- crates/contract/src/backend_metal.rs` |
| 段の名前を付ける写し | 同じファイルの `RenderStage::map_error` | `git grep -n "fn map_error" -- crates/contract/src/backend_metal.rs` |
| 作成の手順 | 同じファイルの `new_render_pipeline`・`new_render_pipeline_requiring` | `git grep -n "fn new_render_pipeline" -- crates/contract/src/backend_metal.rs` |
| 試験 | `crates/contract/tests/backend_metal_render_unsupported_input.rs`。公開の口だけを呼ぶ | 下の「確かめ方」 |

## 中身の整った入力の拒否（1/2）

描画の 4 つの口は `create_render_pipeline`・`create_render_pipeline_with_depth`・`create_render_pipeline_with_requirements`・`create_render_pipeline_with_depth_and_requirements`。後ろ 2 つには空の宣言を渡す。深度つきの口は `Depth32Float`、配置は `[0, 1]`。

6 つの variant を 4 つの口へ頂点・フラグメントのどちらに渡しても、返りは `ArtifactRejected { kind: "unsupported-input", reason }` で、`Unsupported` は返さない。`reason` の頭は `<vertex|fragment> stage: pipeline input <variant> `。もう片方の段には受け付ける MSL を渡す。

| variant | 4 つの口 | 照らす試験 |
| ------- | -------- | ---------- |
| `SpirV` | 拒否 | 最小の入力は `backend_metal_error_mapping.rs` の既存の試験（口は 2 つ）。中身の整った入力は下の 3 本 |
| `CudaC` | 拒否 | 同上 |
| `CudaCWithOptions` | 拒否 | 同上 |
| `Ptx` | 拒否 | 同上 |
| `Dxil` | 拒否 | 同上 |
| `Metallib` | 拒否 | 下の 3 本 |

入力の入口名はどれも `k`。`Dxil` だけは実際に生成した DXIL ではなく、container の形を持つ最小の入力（下の表）。

| variant | 中身 |
| ------- | ---- |
| `SpirV`（頂点） | 28 語・実行モデル Vertex |
| `SpirV`（フラグメント） | 31 語・実行モデル Fragment・`OriginUpperLeft` |
| `CudaC` | 引数の無い `extern "C" __global__` の関数 `k` |
| `CudaCWithOptions` | `CudaC` と同じ関数 `k`・置き場所 `include`・`fmad` 無効・seed 7 |
| `Ptx` | `.version 7.0`・`.target sm_52`・`.address_size 64`・`.visible .entry k()` |
| `Dxil` | 部 `DXIL` を 1 つ持つ 76 バイトの DXBC の container。bitcode は印と文字 `k` だけの 8 バイトで、関数定義や入口のメタデータを持つ実際に生成した DXIL ではない。Metal の背後実装は variant だけで拒み中身を読まないので、container の形の入力で拒否の判定を照らす |
| `Metallib` | 先頭の 4 文字 `MTLB` だけ。variant だけで拒み、中身は読まない |

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `well_formed_inputs_of_other_languages_are_rejected_by_every_render_entry` | 4 口 × 2 段 × 6 入力の 48 回 | `kind` が `unsupported-input`、`reason` が上の頭で始まり、variant の名前と `Msl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions` を語の境界で含む。拒否の後に受ける MSL の `create_render_pipeline` が成功し、その番号は拒否を起こしていない別の device の最初の描画パイプラインの番号と等しい |
| `every_render_entry_returns_the_same_value_for_each_input` | 6 入力 × 2 段のそれぞれで 4 口 | 4 口の `(kind, reason)` が等しい |
| `the_unsupported_input_kind_is_told_apart_from_the_generation_failure_kinds` | 無い入口名の頂点・`[[stage_in]]` の頂点・6 入力 | 無い入口名は `msl`、`[[stage_in]]` は `render-pipeline` で `reason` が `pipeline state creation failed: ` で始まる、6 入力は `unsupported-input`。3 つの `kind` は互いに異なり、`unsupported-input` は `msl`・`render-pipeline`・`metallib`・`binary-archive`・`compute-pipeline` の一覧に入らない |

受け付ける入力は `Msl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions` の 4 つで、頂点・フラグメントの 16 組を通す試験は `backend_metal.rs` の `every_pair_of_msl_inputs_is_accepted`（device に触らない）と `every_pair_of_msl_inputs_makes_a_pipeline`（device の要る）。`MslWithOptions` は受け付けるので拒否の表に無い。`Wgsl` は今は `Unsupported` を返すので拒否の表に入れていない。

作成の口が中で呼ぶライブラリ・描画パイプラインの状態の生成の回数を数える公開の口は無いので、試験では数えていない。

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_render_unsupported_input.rs` |
| `required-features` | `backend-metal`・`graphics` |
| cfg | `target_os = "macos"` |
| ignore の理由 | `touches the Metal device; run only in a dedicated device session` |

## 描画パイプラインの状態の生成の失敗の返り（1/2）

MSL のコンパイルは通り、状態の生成だけが失敗するときの値は `ArtifactRejected { kind: "render-pipeline", reason }`。`reason` は `pipeline state creation failed: ` に Metal の `localizedDescription` が続き、段の名前は付かない。次の既存の試験が照らしている。この節の試験は今回の変更で足したものではない。

| 試験 | 照らす内容 |
| ---- | ---------- |
| `backend_metal_artifact_errors.rs` の `a_vertex_function_that_needs_a_vertex_descriptor_is_rejected_with_the_render_pipeline_kind` | `[[stage_in]]` の頂点が `render-pipeline` で拒まれ、拒否の後の番号が変わらない |
| `backend_metal.rs` の `render_pipeline_device_tests` の `vertex_function_with_stage_in_and_no_vertex_descriptor_is_rejected` | 同じ頂点が拒まれる |
| 同じ module の `fragment_function_with_an_integer_output_is_handled_without_abort` | 作られるか `render-pipeline` で拒まれるかのどちらかを許す |
| 同じ module の `fragment_function_writing_color_1_is_handled_without_abort` | 同上 |

MSL の失敗（`msl`）は同じ module の `rejected_sources_name_the_stage_and_leave_the_tables_unchanged` が照らす。compute 側の同じ区別は [metal-artifact-failure-check.md](metal-artifact-failure-check.md)。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_render_unsupported_input
```

macOS 以外では 0 件。macOS で device の無い環境では 3 件が `ignored` と数えられ、device のある環境では `-- --ignored` を付けて流す。

## 完了の条件の確かめ（TASK-850 の 2/2）

記録の正は private spec 側にある（TASK-850。ポインタのみ）。以下は時点のコミットに ref を付けて流したコマンドと出力。

### 時点のコミット

`cf0c10735a0528f0ef6d1218412a003c988ee16c`（PR `#22059` のマージのコミット）

### 試験の名前

```sh
git grep -n "fn <名前>" cf0c1073 -- crates/contract/tests/backend_metal_render_unsupported_input.rs
```

```text
cf0c1073:crates/contract/tests/backend_metal_render_unsupported_input.rs:317:fn well_formed_inputs_of_other_languages_are_rejected_by_every_render_entry() {
cf0c1073:crates/contract/tests/backend_metal_render_unsupported_input.rs:365:fn every_render_entry_returns_the_same_value_for_each_input() {
cf0c1073:crates/contract/tests/backend_metal_render_unsupported_input.rs:387:fn the_unsupported_input_kind_is_told_apart_from_the_generation_failure_kinds() {
```

### ignore と test の数

```sh
git grep -c '#\[ignore' cf0c1073 -- crates/contract/tests/backend_metal_render_unsupported_input.rs
git grep -c '#\[test\]' cf0c1073 -- crates/contract/tests/backend_metal_render_unsupported_input.rs
```

```text
cf0c1073:crates/contract/tests/backend_metal_render_unsupported_input.rs:3
cf0c1073:crates/contract/tests/backend_metal_render_unsupported_input.rs:3
```

device の無い macOS の CI（main の push の run `48536159007` の `make verify + build-profiles (macos-latest)`）の `make verify` のログでは、この試験のバイナリが `running 3 tests` に続く次の行で数えられた。

```text
test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

### 依存の記録の差と unsafe の追加行

```sh
git diff --stat cf0c1073^ cf0c1073 -- Cargo.lock deps-approved.toml
git diff --stat cf0c1073^ cf0c1073 -- crates/contract/src
git diff -U0 cf0c1073^ cf0c1073 -- crates | grep '^+' | grep -v '^+++' | grep -c unsafe
```

1 つ目と 2 つ目の出力は空、3 つ目の出力は `0`。`crates/contract/Cargo.toml` の差は `[[test]]` の 1 節（追加 4 行）だけ。変更ファイルは次のとおり。

```sh
git diff --name-only cf0c1073^ cf0c1073
```

```text
CLAUDE.md
README.md
crates/contract/Cargo.toml
crates/contract/tests/backend_metal_render_unsupported_input.rs
docs/metal-render-input-check.md
```

### CI の run

```sh
gh run view 48536159007 --json conclusion,headSha
git merge-base --is-ancestor cf0c1073 cf0c1073
```

```text
{"conclusion":"success","headSha":"cf0c10735a0528f0ef6d1218412a003c988ee16c"}
```

2 つ目のコマンドは終了コード 0（run の `headSha` は時点のコミットそのもの）。

## 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/2 | `#17695` | 中身の整った入力を描画の 4 つの口に渡す拒否の device の要る試験と返りの頁 |
| 2/2 | `#17696` | 完了の条件の確かめ |
