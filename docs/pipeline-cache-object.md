# パイプラインのキャッシュのバイト列の封筒の所在（TASK-506）

パイプラインのキャッシュのバイト列に付ける封筒と、合わないバイト列を断る理由の型の所在と動きを置く。成果物キャッシュの照合は [artifact-cache-check](artifact-cache-check.md)、保存先の名前は [pipeline-cache-name](pipeline-cache-name.md)、キャッシュキーは [pipeline-cache-key](pipeline-cache-key.md)。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/pipeline_cache.rs`（feature の条件なし・`unsafe` なし） |
| 断る理由の型 | `fandhe_silicon_core::pipeline_cache::PipelineCacheRejectReason`（6 値・`#[non_exhaustive]`） |
| エラーの値 | `ContractError::PipelineCacheRejected { reason }`。`failure_class` は `Initialization`、`ErrorFilter::of` は `Some(Validation)` |
| 背後実装の側の関数 | `__backend_seal`（付ける）・`__backend_open`（照らして中のデータを返す）。どちらも `#[doc(hidden)]` |

## 封筒の並び

頭部は 88 バイトで、直後にデータが続く。整数は符号なしのリトルエンディアンで、詰め物は無い。

| 位置 | 長さ | 項目 | 合わないときの理由 |
| ---- | ---- | ---- | ------------------ |
| 0 | 8 | 目印 `FSPCACHE` | `NotAnEnvelope` |
| 8 | 4 | 封筒の版（`1`） | `UnknownVersion` |
| 12 | 4 | 背後実装の種類（Metal は `1`、Vulkan は `2`） | `OtherBackend` |
| 16 | 32 | device の識別 | `OtherDevice` |
| 48 | 8 | データのバイト数 | `LengthMismatch` |
| 56 | 32 | データの SHA-256 | `HashMismatch` |

- 照らす順は表の上から。頭部の長さは、種類が合った後、識別より前に見て、足りなければ `LengthMismatch` になる。最初に合わなかった理由だけを返す
- 目印より短い列は `NotAnEnvelope`。目印が合い、版か種類の欄が途中で切れている列は `LengthMismatch`
- 封筒に書かれた長さは、残りのバイト数とちょうど同じでなければ断る。0 も断る。その長さで確保はしない
- `__backend_seal` は、番号の無い背後実装と空のデータに `None` を返す
- 理由の値とエラーの文字列は、封筒から読んだ中身を持たない
- 封筒は壊れと取り違えを見つけるためのもので、作り手が本物かは確かめない

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/pipeline_cache_envelope.rs` | 並びと位置・欄ごとの 1 バイトの変化と理由・すべての切り方・合わない欄が 2 つ以上あるときの順・0 と大きすぎる長さ・番号の無い背後実装 |
| `crates/core/src/pipeline_cache.rs`・`error.rs`（doctest） | `match` に `_` が要ること・エラーの文字列と失敗の種類 |

```sh
cargo test -p fandhe-silicon-core --test pipeline_cache_envelope
cargo test -p fandhe-silicon-core --doc pipeline_cache
```
