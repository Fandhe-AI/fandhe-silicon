# パイプライン生成の入力の種類と受け付けの表（TASK-1706）

入力の種類の型・種類の集合・背後実装ごとの表・表に基づく関門の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/pipeline_input_kind.rs`。公開のパスは `fandhe_silicon_core::pipeline_input_kind`（feature の条件なし）
- `Device`・`ComputeOps` はこの module の型を参照しない

## 公開の名前

| 名前 | 内容 |
| ---- | ---- |
| `PipelineInputKind` | `#[non_exhaustive]` の enum。`PipelineInput` の 10 variant と同じ名前・同じ宣言の順 |
| `PipelineInput::kind(&self)` | 入力の種類を返す `const fn`。ソース・語の列・入口名は読まない |
| `PipelineInputKinds` | 種類の集合（欄は非公開）。`new`（空）・`with`・`contains`・`is_empty` は `const fn`、`iter` は宣言の順。`Default` は空 |
| `accepted_pipeline_inputs(backend) -> PipelineInputKinds` | 背後実装ごとの表。`const fn` で、失敗しない |
| `__backend_check_pipeline_input(backend, &input)` | `#[doc(hidden)]`。表に基づく関門 |

## 表

| `BackendKind` | 含む種類 |
| ------------- | -------- |
| `Metal` | `Msl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions` |
| `Cuda` | `CudaC`・`Ptx`・`CudaCWithOptions` |
| `Vulkan` | 空 |
| `Dx12Compute` | 空 |

## 関門の返し

| 入力の種類 | 返し |
| ---------- | ---- |
| 表が含む | `Ok(())` |
| 含まない `Wgsl` | `Err(ContractError::Unsupported { op: "create_pipeline", backend })`（`backend` は引数の値） |
| 含まないその他 | `Err(ContractError::ArtifactRejected { kind: "unsupported-input", reason })` |

`reason` は `pipeline input <種類> is not accepted by the <背後実装> backend; accepted inputs are <含む種類を宣言の順に ", " でつないだ名前>`。
集合が空のときは `;` の後が `it accepts no inputs`。ソースと入口名は `reason` に載らない。

## 試験の入力と期待

所在は `crates/core/tests/pipeline_input_kind.rs`。期待はリテラルで書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 種類は 1 対 1 | 10 入力 → `kind()` が同じ名前の種類。10 個が互いに異なる |
| 集合の基本 | `new()` と `default()` は等しく空。`with` した種類だけ `contains` が真。同じ種類を 2 回足しても 1 件 |
| 列挙の順 | 宣言と逆の順に足す → 宣言の順の 10 件 |
| 表の値 | 4 つの `BackendKind` → 上の表の列と順まで等しい |
| `const` で引ける | `const` の文脈で `accepted_pipeline_inputs` を呼べる |
| 関門と表の一致 | 4 × 10 の 40 組 → 返しの表のとおり。`reason` は全体を比べる |
| 中身を読まない | 目印の語を入れたソース・入口名が `reason` に出ない。空のソース・空の語の列でも、含む種類は `Ok(())` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test pipeline_input_kind
cargo test -p fandhe-silicon-core --doc pipeline_input_kind
make public-api-webgpu-check
```
