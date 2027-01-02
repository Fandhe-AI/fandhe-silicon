# 上の層の util の所在（TASK-2401）

値の切り上げの口（`align_to`・`AlignTo`）、格納形式の型、SPIR-V の語の列を作る操作の所在を置く。コードと公開テストが示す振る舞いだけを書く。

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2401。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 格納形式の型と写し | `crates/core/src/storage_format.rs` の `StorageFormat`・`From<StorageFormat> for TextureFormat`、`crates/core/src/texture_format.rs` の `TextureFormat::to_storage_format`（どれも feature の条件なし） |
| 上の層の口 | `crates/upper/src/util.rs`（`fandhe_silicon_upper::util`）の `AlignTo`・`align_to` と、`StorageFormat`・`TextureFormat` の再公開 |
| SPIR-V の語の列 | `crates/core/src/spirv.rs` の `SpirvModule`・`spirv_words_from_bytes` と crate の根のマクロ `spirv_words_const!`。`crates/upper/src/util.rs` が 3 つを再公開する |
| 試験 | `crates/core/tests/storage_format.rs`・`crates/upper/tests/upper_align_to.rs`・`crates/upper/tests/upper_spirv_words.rs`・`crates/core/src/wgsl/type_rules.rs` の単体試験 `storage_format_table_matches_to_storage_format`（device に触らない） |
| doctest | `to_storage_format` と `align_to` の通る例、`AlignTo` を外の型に実装できないことの `compile_fail`、上の層の道だけで `spirv_words_const!` を使う通る例 |

## 格納形式の写し

| 口 | 動き |
| -- | ---- |
| `TextureFormat::from(storage)` | 同じ名前の形式を返す |
| `TextureFormat::to_storage_format` | 41 の形式は同じ名前の `StorageFormat`、ほかの形式（ASTC を含む）は `None` |

`Some` でも、その device で格納に使えるとは限らない。使えるかは形式の問合せで見る。

## 値の切り上げ

`align_to(value, alignment)` と `AlignTo::align_to` は同じ値を返す。実装する型は `u32`・`u64`・`usize` だけ。

| 入力 | 戻り値 |
| ---- | ------ |
| `alignment` が 1 以上で、結果が型の上限以下 | `value` 以上で最も小さい `alignment` の倍数（`alignment` は 2 の冪でなくてよい） |
| 結果が型の上限を超える | `None` |
| `alignment` が 0（`value` が 0 でも） | `None` |

どの入力でも panic せず、値は回り込まない。

## SPIR-V の語の列

`fandhe_silicon_upper::util` の `SpirvModule`・`spirv_words_from_bytes`・`spirv_words_const!` は core のものそのもので、受け付ける入力・返す値・失敗は変わらない。マクロは core の crate の名前を書かずに展開できる。

| 入力 | `spirv_words_from_bytes`・`SpirvModule::from_bytes` |
| ---- | ---- |
| 先頭の語が magic number で、長さが 4 の倍数 | 語の列を返す |
| 先頭の語が逆の語順の magic number で、長さが 4 の倍数 | 全語のバイトを入れ替えた語の列を返す |
| 空、先頭の語が違う、長さが 4 の倍数でない | `ContractError::ArtifactRejected`（`kind` は `"spir-v"`） |

`spirv_words_const!` は、受け付ける入力では同じ語の列を作り、拒む入力ではコンパイルが失敗する。`SpirvModule::pipeline_input` が返すのは core の `PipelineInput` で、上の層の `ComputePipeline::create_checked` の `input` にそのまま渡せる型。

## 上の層の依存

`util` は `fandhe-silicon-core` の型と標準ライブラリだけを使う。上の層の直接依存の検査は [upper-layer-check](upper-layer-check.md) の `make upper-layer-check`。

この変更の上で `make upper-layer-check` を流した結果の行（終了コード 0。`commit` はコミット前の作業木）:

```text
record: commit=26bf6143dac92d8574b2729fa986df4aebcc6c7f-dirty rs_files=41 direct_deps=3 forbid=yes unsafe_total=0 chip_deps=0 chip_paths=0 other_deps=0 measure_pkgs=12 measure_contract_pkgs=4 measure_forbidden=0
```

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --all-features --test storage_format
cargo test -p fandhe-silicon-core --all-features --lib storage_format_table
cargo test -p fandhe-silicon-upper --all-features --test upper_align_to
cargo test -p fandhe-silicon-upper --all-features --test upper_spirv_words
cargo test -p fandhe-silicon-upper --all-features --doc
make upper-layer-check
```
