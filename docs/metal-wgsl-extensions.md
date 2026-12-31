# Metal の device の `enable`・`requires` の受理と拒否（TASK-1639）

WGSL の `enable`・`requires` を公開の `Device` から compute のパイプラインの生成へ渡したときの受理と拒否を、同じ device の問合せと照らす試験の所在を置く頁。
表と検証の段は [wgsl-extensions](wgsl-extensions.md)、Metal の WGSL の入力の道は [metal-wgsl-input](metal-wgsl-input.md) を参照。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| ファイル | 内容 |
| -------- | ---- |
| `crates/contract/tests/backend_metal_wgsl_extensions.rs` | device の要る試験（macOS だけ・全部 `#[ignore]`・feature `backend-metal`） |
| `crates/contract/tests/wgsl_extension_sources/mod.rs` | 共有の WGSL の一覧と、拒否の文言の組み立て |
| `crates/contract/tests/wgsl_extension_acceptance.rs` | device に触らない検証の試験（feature `wgsl`） |

## 期待の作り方

- 機能ごとの受理と拒否は決め打ちせず、同じ device の `query_ex` の値から作る
- ソースの `enable` を上から順に見る。名前の機能（`enable_features`）のどれも `S2`〜`S6` でなければ、その名前の拒否
- 指示が全部通る `binding_array` の変数は、種類が要る機能を順に照らし、足りない最初の 1 つの拒否
- 能力の拒否は `ArtifactRejected { kind: "wgsl" }` で、`reason` の全文を照らす
- 能力の拒否が無いとき、宣言だけのソースは `Ok`、機能を使うソースは `Ok` か `kind` が `"wgsl-translate"`
- 入口点から届く `binding_array` の変数は受けない束縛なので、指示の順は見ず、要素の種類が要る機能の足りない最初の 1 つがあれば能力の拒否、無ければ `Unsupported { op: "create_pipeline" }`

## 試験の一覧

| 試験 | 照らすこと |
| ---- | ---------- |
| `enable_declarations_follow_the_device_query` | 14 の名前の宣言だけのソース |
| `enable_usages_follow_the_device_query` | 14 の名前の機能を使うソースと、`binding_array` の変数の 5 つのソース |
| `reached_binding_arrays_follow_the_device_query` | 入口点から届く `binding_array` の変数の 4 つのソース（加速構造は持たない） |
| `requires_names_are_accepted_or_refused` | 受理 3 つと拒否 2 つの `requires` の名前 |
| `the_language_features_match_create_pipeline` | `Device::wgsl_language_features` の答えと、上の 5 つの名前の `requires` の受理と拒否の一致 |
| `the_same_input_returns_the_same_result` | 同じ入力を 2 回渡した結果と、2 回の問合せ |
| `a_refusal_leaves_the_device_usable` | 拒否の後の、指示の無いソースの生成 |

どの試験もパイプラインを作るだけで、投入しない。

## 出力の行

宣言・使用の試験は 1 件ごとに `name=<名前> query=<機能>=<段階>[(<理由>)][, …] result=<ok か kind と reason>` を出す（使用の試験は `element=<変数の種類>` が加わる）。`requires` と言語機能の試験は `name` と `result` だけ。届く `binding_array` の試験は `element=<変数の種類> query=… result=…` で、`name` は無い。

## 流すコマンド

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --test backend_metal_wgsl_extensions -- --ignored --nocapture
```

- `--nocapture` が無いと、通った試験の行は出ない
- この頁は Metal の device で流した結果を持たない
- Linux などでは 0 件になる。型と lint は `make darwin-clippy` が見る
