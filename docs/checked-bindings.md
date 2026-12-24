# 照らしを通った組の型 `CheckedBindings`

引数の宣言の照らしを通ったパイプライン・束縛・定数の組を、借用のまま持つ型の所在・動き・試験・確かめ方。
対応は TASK-428（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 値 |
| ---- | -- |
| 定義 | `crates/core/src/execution/checked_bindings.rs` の `CheckedBindings<'a>` |
| 公開のパス | `fandhe_silicon_core::execution::CheckedBindings` |
| feature の条件 | なし |
| 照らし | `crates/core/src/execution/dispatch_check.rs` の `validate_dispatch_operands`（[dispatch-operand-check](dispatch-operand-check.md)） |

## 公開の口

| 口 | 返すもの |
| -- | -------- |
| `pipeline()` | 作るときに渡した `&'a PipelineHandle` |
| `bindings()` | 作るときに渡した `&'a [Binding<'a>]`。並びも同じ |
| `constants()` | 作るときに渡した `&'a [ConstantBinding<'a>]`。並びも同じ |

- 返す借用の寿命は `'a` で、`CheckedBindings` の値より長く使える
- 欄は非公開で、構造体式では作れない。`Clone` を持たない
- 作る口と、作った時点の値を読む口は、`__backend_` で始まる背後実装向けの口（`#[doc(hidden)]`）だけ

## 借用の間に拒まれること

`CheckedBindings` を後で使う間は、次がコンパイルに通らない。使い終えた後は通る。

| すること | エラー |
| -------- | ------ |
| 束縛したバッファを `MemoryOps::free` に渡す | `E0505` |
| 束縛のスライスを書き換える | `E0506` |
| 定数のスライスを書き換える | `E0506` |
| 定数が指すバイト列を書き換える | `E0506` |

## 作る口の動き

`__backend_check(pipeline, bindings, consts, declared, binding_capacity, max_buffer_bytes)` は `validate_dispatch_operands` を 1 回呼び、通れば値を返す。

- `binding_capacity` は束縛 1 件を受け、バッファの容量か `Err` を返す関数
- C8・C7 の違反では `binding_capacity` を呼ばない
- C4 の段で、束縛の並びの順に 1 件 1 回ずつ `binding_capacity` を呼ぶ。C4 の違反か `Err` で止まる
- `binding_capacity` の `Err` は値のまま返す。前の束縛の C4 より後、同じ束縛の C4 と、C5・C6 より先
- `Err` が無い入力の結果は、同じ容量と上限を渡した `validate_dispatch_operands` と値まで同じ

値は、作った時点の 3 つを持つ。

| 読み出しの口 | 値 |
| ------------ | -- |
| `__backend_device_id()` | `pipeline` の device の識別子 |
| `__backend_max_buffer_bytes()` | 渡した上限（バイト） |
| `__backend_capacity(index)` | `bindings()` の `index` 番目の容量（バイト）。範囲外は `None` |

作る口は、束縛のバッファの device と `pipeline` の device を比べない。

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `checked_bindings.rs` の rustdoc | 借用の間に拒まれること 4 通り・構造体式（`E0451`）・複製（`E0277`）と、使い終えた後に解放と書き換えが通る例 |
| `crates/core/tests/checked_bindings.rs` | 渡した組と作った時点の値の読み出し、読み出した借用の寿命、device の識別子の出どころ、容量の関数を呼ぶ順と回数、`Err` の優先の順、`validate_dispatch_operands` との結果の一致 |

エラーコードの一致は `make doctest-error-code-check` が確かめる（[doctest-error-code-check](doctest-error-code-check.md)）。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test checked_bindings
cargo test -p fandhe-silicon-core --doc checked_bindings
make doctest-error-code-check
```

## 完了の条件の確かめ（TASK-428 の 2/2）

| 項目 | 値 |
| ---- | -- |
| 1/2 の squash | `65f4749118c1781f2720d428e5c5d49cd859f53a`（PR #22963） |
| 時点のコミット | `4b18e4f6ef1679132eb3b40bc3cbc9260b7aa315` |

時点のコミットの上で流したコマンドの結果。

| コマンド | 終了コード | 件数 |
| -------- | ---------- | ---- |
| `cargo test -p fandhe-silicon-core --test checked_bindings` | 0 | 9 本が通過 |
| `cargo test -p fandhe-silicon-core --doc checked_bindings` | 0 | 通る例 1 本と `compile fail` 6 本が通過 |
| `make doctest-error-code-check` | 0 | - |

main の push の CI（`ci.yml`）の run。

| 項目 | 値 |
| ---- | -- |
| run | `51488463387` |
| headSha | `4b18e4f6ef1679132eb3b40bc3cbc9260b7aa315` |
| 結論 | `success` |
| 1/2 の squash が headSha の祖先か（`git merge-base --is-ancestor`） | 祖先（終了コード 0） |
