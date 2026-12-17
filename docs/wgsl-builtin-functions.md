# WGSL の受理表の共有の型（TASK-1624）

組み込み関数の受理表が共有する型と、ソースの `enable` の名前の集合の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/wgsl/acceptance.rs`。公開のパスは `fandhe_silicon_core::wgsl`（feature `wgsl`）

## 共有の型

| 型 | 内容 |
| ---- | ---------- |
| `WgslScalar` | 数値型 10 種（`Bool`・`I32`・`U32`・`F32`・`F16`・`F64`・`I16`・`U16`・`I64`・`U64`）。`name()` は WGSL の綴り、`from_name(&str)` は大文字と小文字を区別する完全一致で、表に無い名前は `None` |
| `AccessMode` | `Read`・`Write`・`ReadWrite` |
| `AddressSpace` | 9 種。`Storage(AccessMode)` を含む。`name()` は WGSL の綴りで、`Storage` はアクセスに依らず `storage` |

- どれも `#[non_exhaustive]`。状態を持たず、能力の問合せも受理の判定もしない。`unsafe`・依存・I/O は無い

## `enable` の名前の集合

- `EnabledExtensions::from_unit(&TranslationUnit, source)` は `enable` の名前を集める。`requires` は集めない
- `contains(name)` は完全一致。表に無い名前は偽
- 名前は `enable_features` の表と同じ 14 件。表に無い名前と綴りを引けない名前は集合に入れず、panic しない
- 集めるだけで能力には照らさない。照らすのは `check_language_extensions`

## 試験の入力と期待

所在は `crates/core/src/wgsl/acceptance.rs` の `tests` と、各 doctest。期待はリテラルで書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 数値型 | 10 個 → 綴り。`from_name` の往復。`""`・`F32`・`f8` → `None` |
| アドレス空間 | 9 種 → 綴り。`Storage` は 3 つのアクセスのどれでも `storage` |
| 表 | 14 の名前が重ならず、全部 `enable_features` で `Some` |
| 1 つずつ | 1 つの名前を宣言 → その名前だけ真 |
| 分けた指示 | `enable f16; enable subgroups;` → `enable f16, subgroups;` と等しい |
| 重なり・未知 | 同じ名前の重なり → 1 回と等しい。未知の名前は偽で、ほかの名前に影響しない |
| 空・別のソース | 空のソース → 既定の集合。解析に使っていないソース → panic せず偽 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::acceptance
cargo test -p fandhe-silicon-core --features wgsl --doc wgsl
```

## 組み込み関数の入口

- 所在は `crates/core/src/wgsl/builtin_function.rs`。公開の名前は `check_builtin_function`・`BuiltinCall`・`BuiltinOperand`・`BuiltinAcceptance`（TASK-1624）
- 入力は語・届くステージの和・引数の種別・定数式の文脈・位置の組。引数の型の組・個数・オーバーロード・`requires` は見ない。通ったことは型が正しいことを意味しない
- 返しは `Ok(Accepted)`、`Ok(RequiresUniformControlFlow)`、拒否の `ArtifactRejected`（`kind` は `"wgsl"`）。受け付けたことを示すのは `Accepted` だけで、`RequiresUniformControlFlow` は呼び手が制御流を確かめるまで受け付けたと扱わない
- ステージは含む段の全部が許されるときだけ通る。空の集合ではステージの規則を当てない

### 照らす順と文言

表に無い名前、どの組でも拒む語、定数式の文脈、ステージ、引数の種別と数値型、アドレス空間の順で、最初の 1 件だけを返す。文言は位置があれば `<行>:<列>: ` が前に付く。

| 場合 | 文言 |
| ---- | ---- |
| 規則の違反 | `language rule not satisfied: <語>: <規則>`（規則は `const expression`・`stage`・`operand`・`address space`） |
| どの組でも拒む語 | `language item not accepted: <語>` |
| 表に無い名前 | `language item not recognized: <名前>`。ASCII の英数字と `_` で 64 バイト以下でない名前は `<n> bytes` |

## 組み込み関数の入口の試験

所在は `builtin_function.rs` の `tests` と doctest。期待はリテラルで書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 表 | 群ごとの語の数と、全体で語が重ならないこと |
| 定数式 | 数学と一部の整数の語は通り、ほかは `const expression` で拒む |
| ステージ | 1 段ずつ、和、空の集合 → 許す段だけ通る |
| 引数 | 無い・違う種別・違う数値型・違うアドレス空間 → `operand`・`address space` |
| 順 | 2 つ以上の違反 → 先の規則の文言 |
| 名前 | 64・65 バイト、非 ASCII、空文字、大文字小文字 |
| 位置 | `at` あり → 前置きあり、なし → 前置きなし |

```sh
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::builtin_function
cargo test -p fandhe-silicon-core --features wgsl --doc wgsl
```

## 能力と宣言を要る語の入口

- 所在は `builtin_function.rs`。`check_builtin_function` は `check_builtin_function(call, enabled, caps)` の形で、`enabled` は `EnabledExtensions`、`caps` は `Capabilities`（TASK-1624）
- 型の綴りを照らす入口は `check_atomic_type`・`check_ray_struct_type`・`check_cooperative_matrix_type`（形は `CooperativeMatrixSize`）。どれも位置を `Option<DiagnosticLocation>` で受ける。`check_atomic_type` は段を受けないので、段の規則も書き込みの鍵も当てない
- 能力は `S2` 以上で満たし、1 つの機能につき 1 回だけ問い合わせる。拒否は最初の 1 件だけ
- 一様な制御流を要る語は、能力と宣言がそろっても `Accepted` を返さない
- 協調行列の形は呼び手が一覧で渡し、組が無ければ（空のときも）`matrix shape` で拒む

### 照らす順と文言

表に無い名前、どの組でも拒む語、定数式の文脈、`enable` の宣言、ステージ、引数の種別・数値型・形式、アドレス空間、`Workgroup` の atomic のステージ、アクセス、能力の順。能力より前の拒否では問い合わせない。

| 場合 | 文言 |
| ---- | ---- |
| 能力の不足 | `language item not supported by device: <語>: <機能>=<段階>`。どれか 1 つでよい組は `, ` でつなぐ。接頭辞 `feature:` だけを外し、`downlevel:` は残す |
| 宣言が無い | `language rule not satisfied: <語>: enable <名前>`。どれか 1 つでよいときは ` or ` でつなぐ |
| 規則の違反 | 規則に `access mode`・`matrix shape` が加わる |

`Storage(ReadWrite)` の atomic・テクスチャの atomic・`textureStore` は、届く段が頂点を含めば頂点の書き込みの鍵、fragment を含めば fragment の書き込みの鍵をこの順に要る。`Workgroup` の atomic は compute 系の段だけで通り、鍵は引かない。

## 能力と宣言を要る語の試験

所在は `builtin_function.rs` の `tests` と doctest。能力は試験の中の小さな `Capabilities` の実装が返し、引いた鍵も記録する。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 表 | 語の総数 165、集合の鍵 7 つの文字列 |
| 文言 | 能力の不足・どれか 1 つ・`downlevel:`・宣言が無い（` or ` を含む）→ `reason` の全文 |
| 書き込みの鍵 | 各段・和・空の集合 → 引いた鍵の並び |
| atomic | 数値型・空間・アクセス・64 ビットの緩い組と厳しい組・`Workgroup` のステージ |
| 全機能が非対応 | 能力を要る全語 → 能力の不足で拒む |
| 順 | 宣言・ステージ・引数が先に外れる → 先の規則の文言、問い合わせ 0 回 |
| 型の関数 | 通る例・拒む例 |

```sh
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::builtin_function
cargo test -p fandhe-silicon-core --features wgsl --doc wgsl
```

## 公開のパスの試験: 能力を要さない語

所在は `crates/core/tests/wgsl_builtin_functions.rs`（feature `wgsl`・`test-support`）。公開のパスだけを使い、語はリテラルで書き、受理でも拒否でも能力の問合せの記録が空であることを確かめる。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 数学・整数とビット・pack と unpack | 全語 × 9 段 → `Accepted` |
| 定数式 | 通る語は `Accepted`、拒む語は規則 `const expression`、`arrayLength` は `language item not accepted` |
| テクスチャ | 暗黙の導関数の 3 語は fragment だけ、ほかの 11 語は全段で `Accepted` |
| 微分 | 9 語 × 9 段 → fragment だけ。`F16`・`I32` は `operand` |
| 同期 | compute 系だけ `RequiresUniformControlFlow`、`workgroupUniformLoad` は `Workgroup` 以外を `address space` で拒む |
| `arrayLength` | 9 段・引数の有無に依らず拒む |
| 段の和・空の集合 | 和は全体が許す語だけ通る。空の集合は段の規則を当てない |
| 引数の種別 | 無い・違う・要らない語に付けたとき `operand` |
| 記録の対照 | 能力を要る語では問合せが記録に残る |

```sh
cargo test -p fandhe-silicon-core --features wgsl,test-support --test wgsl_builtin_functions
```

## 公開のパスの試験: atomic と subgroup

所在は同じ `crates/core/tests/wgsl_builtin_functions.rs`。能力を要る語なので、結果に加えて引いた鍵の並びと拒否の `reason` の全文を照らす。期待はリテラルで書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 32 ビットの atomic | 全空間 → `Storage(ReadWrite)` と `Workgroup` だけ通り、問合せは 0 回 |
| 書き込みの鍵 | 全段 × 鍵の有無 → 頂点と fragment だけが各自の鍵を引く。語の機能、頂点、fragment の順で、最初の不足で止まる |
| `textureStore` | アクセス → `WriteOnly` と `ReadWrite` だけ通り、ほかは `access mode` |
| `Workgroup` の atomic | 全段 → compute 系だけ通り、ほかは `stage`。空の集合は通る |
| 64 ビット・`f32`・ほかの数値型 | 空間・戻り値の使用・機能の有無 → どちらか 1 つで通る組、必須の組、`operand` |
| テクスチャの atomic | 形式 × アクセス → 形式が先。形式ごとの機能だけを引く |
| `atomic<T>` の型 | 数値型 × 空間 × 機能の有無 → 段を受けず、書き込みの鍵を引かない |
| subgroup・quad | 全段 × 鍵を 1 つずつ欠く → 欠けた鍵の名前で拒み、引いた鍵はその鍵まで |
| 集合の行が無い・頂点・fragment | 行が無い鍵は `Unsupported(UnknownFeature)`、頂点を含むと頂点の鍵を足し、fragment は `stage` |

```sh
cargo test -p fandhe-silicon-core --features wgsl,test-support --test wgsl_builtin_functions
```

## 公開のパスの試験: 協調行列とレイと順

所在は同じ `crates/core/tests/wgsl_builtin_functions.rs`。宣言の集合は `enable` を書いたソースから作り、期待の文言と引いた鍵の並びはリテラルで書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 協調行列の型 | 大きさ 2 × 数値型 10 × 形の一覧 → 宣言、数値型、一覧、能力の順に拒み、引く鍵は能力に届いたときの 1 つ |
| `coopMultiplyAdd` | 全段 → compute だけ一様な制御流の確かめを要り、ほかは `stage`。空の集合は確かめを要る |
| `coopLoadT`・`coopStoreT` | 全宣言・全機能 → 全段で受け付けない。`coopLoad`・`coopStore` は表に無い |
| レイの 10 語 | 宣言の有無 × 機能の有無 × 全段 → 要る宣言と鍵の順に照らし、鍵を 1 つずつ欠くとその鍵まで引いて拒む |
| レイの型 | 宣言と機能のどちらも 1 つで足りる。両方欠けると両方の名前を並べて拒む |
| 理由の名前 | 理由 `ProvidedBySameGpu` の拒否 → 理由の名前が載り、受け持つ側の名前は載らない |
| 段階の境 | `atomicAdd`（`f32`）× 段階 → `S2` 以上だけ通り、`reason` は全文で一致 |
| 順 | 宣言が足りない呼び出し → ステージや機能が足りなくても宣言の拒否で、鍵は引かない |
| 表に無い名前 | 65 バイト以上・非 ASCII → 長さだけを出し、元の綴りは出ない。空文字は空のまま拒む |
| 位置 | 位置あり → `<行>:<列>: ` が前に付く。なしは付かず、受理は変わらない |
| 同じ結果 | 同じ入力を 2 回 → 結果が等しく、記録は 2 回分 |

```sh
cargo test -p fandhe-silicon-core --features wgsl,test-support --test wgsl_builtin_functions
```

## 完了の条件の確かめ（8/8）

引く対象は `fff0d6dc078a287073b26d83e16c8813ffbbe97e`（7/8 の squash）。下の件数は、このコミットに対する `git grep` の出力の行数と、`cargo test` の出力の件数。

### 型・関数・試験の所在

`git grep -nE '^ *pub (const )?(fn|struct|enum) <名前>\b' <コミット> -- <ファイル>` を名前ごとに引いた。`name` だけ 2 件（`AccessMode` と `AddressSpace` のメソッド）で、ほかは各 1 件。

| 種別 | ファイル | 名前 | 件数 |
| ---- | -------- | ---- | ---- |
| 型 4 | `crates/core/src/wgsl/acceptance.rs` | `WgslScalar`・`AccessMode`・`AddressSpace`・`EnabledExtensions` | 各 1 |
| メソッド 4 | 同上 | `name`・`from_name`・`from_unit`・`contains` | 2・1・1・1 |
| 型 4 | `crates/core/src/wgsl/builtin_function.rs` | `BuiltinOperand`・`BuiltinCall`・`BuiltinAcceptance`・`CooperativeMatrixSize` | 各 1 |
| メソッド 4 | 同上 | `new`・`with_operand`・`in_const_expression`・`at` | 各 1 |
| 関数 4 | 同上 | `check_builtin_function`・`check_atomic_type`・`check_ray_struct_type`・`check_cooperative_matrix_type` | 各 1 |

試験は `#[test]` の直後の `fn` の名前を引いた。名前の重なりは各ファイルで 0。

| ファイル | `#[test]` の数 |
| -------- | -------------- |
| `crates/core/src/wgsl/acceptance.rs` | 12 |
| `crates/core/src/wgsl/builtin_function.rs` | 27 |
| `crates/core/tests/wgsl_builtin_functions.rs` | 42（名前は上の 3 つの「公開のパスの試験」の表） |

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features wgsl,test-support --test wgsl_builtin_functions` | 42 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::` | 133 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --doc wgsl` | 25 と 5（結果の行が 2 本） | 0 | 0 |

feature を付けない `cargo test -p fandhe-silicon-core` は成功し、出力に `wgsl_builtin_functions` は 0 回。この試験のファイルは `required-features = ["wgsl", "test-support"]` で、流れない。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、上の 3 つのファイルのどれも 0。

### 依存と unsafe の差

各段の squash そのもの（`<c>^..<c>`）の差で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/8 | `32195127` | 0 行 | 0 | 0 |
| 3/8 | `24a78326` | 0 行 | 0 | 0 |
| 4/8 | `489676e8` | 0 行 | 0 | 0 |
| 5/8 | `2782d7bb` | 0 行 | 0 | 0 |
| 6/8 | `6ba215f2` | 0 行 | 0 | 0 |
| 7/8 | `fff0d6dc` | 0 行 | 0 | 0 |

`crates/core/Cargo.toml` の差は 5/8 だけにあり、`[[test]]` の 1 項目（4 行）。

### CI の run

| 項目 | 値 |
| ---- | -- |
| 7/8 の squash | `fff0d6dc078a287073b26d83e16c8813ffbbe97e` |
| 7/8 の squash の push の run | `50153458973`（cancelled） |
| 7/8 を祖先に持つ main の push の run | `50154631157` |
| run の head | `3f069e5634899a43f87080f2bb9fbb3441044d06` |
| 結論 | success |
