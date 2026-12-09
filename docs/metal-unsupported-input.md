# Metal の対応しない入力の拒否の確かめ（TASK-244）

Metal の背後実装が、他の言語の中身の整った入力を `create_pipeline` で拒む動きを、公開の口だけから照らす試験の所在と、本リポの現状の事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-244。ポインタのみ）。private spec 側の記録に従う（ポインタのみ）。

## 中身の整った入力の拒否（1/2）

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入力の分類 | `crates/contract/src/backend_metal.rs` の `classify_pipeline_input` | `git grep -n "fn classify_pipeline_input" -- crates/contract/src/backend_metal.rs` |
| 生成の失敗の写し | 同じファイルの `compile_function` | `git grep -n "fn compile_function" -- crates/contract/src/backend_metal.rs` |
| 試験 | `crates/contract/tests/backend_metal_unsupported_input.rs`。公開の口だけを呼ぶ | 下の「確かめ方」 |
| 最小の入力の試験 | `crates/contract/tests/backend_metal_error_mapping.rs` の `unsupported_languages_are_rejected_by_every_pipeline_entry_through_the_public_device` | [metal-error-mapping.md](metal-error-mapping.md) |

入力はどれも入口名 `k`、引数を持たないカーネルで、layout は空。

| variant | 中身 |
| ------- | ---- |
| `SpirV` | 34 語の GLCompute の module・入口 `k` |
| `CudaC` | 引数の無い `extern "C" __global__` の関数 `k` |
| `Ptx` | `.version 7.0`・`.target sm_52`・`.address_size 64`・`.visible .entry k()` |
| `Dxil` | 32 バイトの DXBC の container の見出し（先頭 `DXBC`・digest 0・版 1・長さの欄 32・部の数 0） |

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `well_formed_inputs_of_other_languages_are_rejected_as_unsupported_input` | 4 入力で `create_pipeline` | `ArtifactRejected { kind: "unsupported-input" }`。`reason` は空でなく、受けた variant の名前と `Msl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions` を語の境界で含む。拒否の後に有効な MSL の `create_pipeline` が成功する |
| `a_failed_generation_is_told_apart_from_an_unsupported_input_by_kind` | 無い入口名の MSL と 4 入力で `create_pipeline` | 無い入口名は `ArtifactRejected` で `kind` が `msl`（`msl`・`render-pipeline`・`metallib`・`binary-archive`・`compute-pipeline` の一覧に入る）。4 入力の `kind` は `unsupported-input` で、その一覧のどれとも、無い入口名の `kind` とも異なる |

`create_pipeline` が中で呼ぶライブラリ・compute pipeline の生成の回数を数える公開の口は無いので、試験では数えていない。

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_unsupported_input.rs` |
| `required-features` | `backend-metal`・`graphics` |
| cfg | `target_os = "macos"` |
| ignore の理由 | `touches the Metal device; run only in a dedicated device session` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_unsupported_input
```

macOS 以外では 0 件。macOS で device の無い環境では 2 件が `ignored` と数えられ、device のある環境では `-- --ignored` を付けて流す。

## 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/2 | `#13797` | 中身の整った入力の拒否を生成の失敗と並べて照らす device の要る試験 |
