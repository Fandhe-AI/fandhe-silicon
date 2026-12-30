# 束縛の能力の鍵と配列の配置の型・検査（TASK-2004）

TASK-2004 のポインタと、コードと公開テストが示す事実を置く（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 束縛の能力の鍵（TASK-2004）

置き場は `crates/core/src/binding/capability_key.rs`。公開のパスは `binding::` で、feature の条件なしで使える。

| 名前 | 鍵の文字列 |
| ---- | ---------- |
| `BUFFER_ADDRESS` | `cap:BUFFER_ADDRESS` |
| `ARRAY_LAYOUT_BINDING` | `cap:ARRAY_LAYOUT_BINDING` |
| `BUFFER_LAYOUT_SCALAR` | `cap:BUFFER_LAYOUT_SCALAR` |
| `BUFFER_LAYOUT_UNIFORM_STANDARD` | `cap:BUFFER_LAYOUT_UNIFORM_STANDARD` |
| `UNALIGNED_VECTOR_ACCESS` | `cap:UNALIGNED_VECTOR_ACCESS` |
| `BINDING_CAPABILITY_KEYS` | 上の 5 つをこの順に並べた一覧 |

- 文字列は互いに違い、どれも `cap:` で始まり、`CAPABILITY_EXTENSION_KEYS` の文字列と重ならない。
- 行の無い表を `query_from_table` で引くと、どの鍵も `UNLISTED_FEATURE_QUERY` を返す。
- 鍵があることは、その機能を使えることを意味しない。値は問合せの結果で決まる。

確かめ方は `cargo test -p fandhe-silicon-core --doc binding::` と `cargo test -p fandhe-silicon-core --lib binding::`。

## 配列の配置の型と検査（TASK-2004）

置き場は `crates/core/src/binding/array_layout.rs`。公開のパスは `binding::` で、feature の条件なしで使える。

| 名前 | 種類 | 内容 |
| ---- | ---- | ---- |
| `ArrayLayoutDeclaration` | 構造体（欄は非公開） | 宣言。要素の型と rank。`new` で作る |
| `ArrayLayout` | 構造体（欄は非公開） | 形の情報。要素の型・extents・strides（要素の数）・offset（バイト）。`new` で作る |
| `check_array_layout_matches` | 関数 | 要素の型と rank の両方を比べ、違う欄の名前をすべて 1 つの文言に含める |
| `check_array_layout_range` | 関数 | 占めるバイトの区間 `offset..終わり` を返す。終わりが `buffer_len` と等しいときは通る |

- 要素のバイト数は、`NumericType` のうち 1 要素が 8・16・32・64 ビットの 15 個にだけある。
- 宣言の rank 0 は `InvalidArgument` で拒む。
- 区間の計算の桁あふれは `array layout size overflows`、長さの超過は `array layout exceeds the buffer` で始まる `InvalidArgument` になる。

確かめ方は `cargo test -p fandhe-silicon-core --doc binding::` と `cargo test -p fandhe-silicon-core --lib binding::`。

## 束縛の能力の鍵の試験（TASK-2004）

置き場は `crates/core/tests/binding_capability_keys.rs`。feature `test-support` が要る。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `binding_capability_keys_are_fixed` | 一覧の文字列が 5 つのリテラルとこの順で一致し、重複がなく、どれも `cap:` で始まる |
| `binding_capability_keys_are_apart_from_extension_keys` | 5 つのどれも `CAPABILITY_EXTENSION_KEYS` に無く、`BINDING_EXTENDED_*` の 7 つは有る |
| `unlisted_keys_return_unknown_feature` | 行の無い表で、12 の鍵が `Unsupported`・`UnknownFeature`・根拠なしで検査を通る |
| `unsupported_rows_carry_a_reason` | `NoApi`・`NotSupported` の `Unsupported` の行が検査を通り、値がそのまま返る |
| `rule_violations_are_reported_for_the_keys` | 理由なしの `Unsupported`・理由つきの `S2`・根拠なしの `S3` が、その鍵の違反として返る |

確かめ方は `cargo test -p fandhe-silicon-core --features test-support --test binding_capability_keys`。

## 配列の配置の試験（TASK-2004）

置き場は `crates/core/tests/binding_array_layout.rs`。feature は要らない。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `declaration_accepts_byte_sized_elements` | バイト数のある 15 型は rank 1・4 で通り、無い 8 型と rank 0 は `InvalidArgument` で拒まれる |
| `layout_rejects_malformed_shapes` | 空の extents・長さの違う extents と strides・0 の extent・0 の stride・バイト数の無い型が拒まれ、外れが 2 つあれば調べる順の先の文言が出る |
| `layout_keeps_its_values` | 通った値の要素の型・rank・extents・strides・offset が渡した値と同じで、同じ入力の 2 つは等しく `HashSet` で 1 つになる |
| `declaration_and_layout_must_match` | 要素の型と rank が同じなら通り、違う欄の名前だけが文言に入る |
| `range_is_the_occupied_bytes` | 1・2・4・8 バイトの型と rank 1〜3 で、返る区間が独立の計算と一致し、終わりが長さと等しければ通り、1 足りなければ拒まれる |
| `range_overflow_is_rejected` | 添字の和・バイトへの掛け算・offset の足し算の各段の桁あふれが `array layout size overflows` で始まる `InvalidArgument` になる |

確かめ方は `cargo test -p fandhe-silicon-core --test binding_array_layout`。

## 完了の条件の確かめ（TASK-2004）

引く対象は `61adc5c98fe0f3be4ff0b42cce1e58ab8107c6fe`（5/6 の squash）。作業木の 4 つのファイル（`capability_key.rs`・`array_layout.rs`・`binding_capability_keys.rs`・`binding_array_layout.rs`）は、この squash との差が 0。

### 名前の所在

`git grep -nE '^ *pub const <名前>\b' <コミット> -- <ファイル>`（鍵）と `git grep -nE '^ *(pub(\([a-z]+\))? )?(const )?(fn|struct|enum) <名前>\b' <コミット> -- <ファイル>`（そのほか）を名前ごとに引いた。

| 段 | ファイル | 名前 | 件数 |
| -- | -------- | ---- | ---- |
| 2/6 | `binding/capability_key.rs` | `BUFFER_ADDRESS`・`ARRAY_LAYOUT_BINDING`・`BUFFER_LAYOUT_SCALAR`・`BUFFER_LAYOUT_UNIFORM_STANDARD`・`UNALIGNED_VECTOR_ACCESS`・`BINDING_CAPABILITY_KEYS`・試験 `keys_have_prefix_and_do_not_overlap_extension_keys` | 各 1 |
| 3/6 | `binding/array_layout.rs` | `ArrayLayoutDeclaration`・`ArrayLayout`・`check_array_layout_matches`・`check_array_layout_range`・`extents`・`strides`・`offset` | 各 1 |
| 3/6 | 同上 | `new`・`element`・`rank`（2 つの impl にある） | 各 2 |
| 3/6 | 同上の module の試験 6 | `element_bytes_are_defined_only_for_byte_sized_types`・`max_extent_and_stride_overflow_is_rejected`・`layout_new_rejects_each_invalid_input`・`layout_new_checks_in_documented_order`・`matches_reports_only_the_differing_fields`・`range_rejects_offset_addition_overflow` | 各 1 |
| 4/6 | `tests/binding_capability_keys.rs` の試験 5 | 上の「束縛の能力の鍵の試験」の表の 5 つ | 各 1 |
| 5/6 | `tests/binding_array_layout.rs` の試験 6 | 上の「配列の配置の試験」の表の 6 つ | 各 1 |

### 試験の件数

このブランチの作業木で流した。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features test-support --test binding_capability_keys` | 5 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test binding_array_layout` | 6 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --lib binding::` | 15 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc binding::` | 20 | 0 | 0 |

feature なしの `cargo test -p fandhe-silicon-core` は failed 0 で、出力に `binding_capability_keys` を含む行は 0。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、4 つのファイルのどれも 0。

### 依存と unsafe の差

各段の squash そのものの差で測った。依存はルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`。4/6 は `crates/core/Cargo.toml` に `[[test]]`・`name`・`required-features`・空行の 4 行を足していて、依存の行は無い。

| 段 | squash | 依存の差 | 変更行の `unsafe` | 変更行の `#[ignore` |
| -- | ------ | -------- | ----------------- | ------------------- |
| 2/6 | `c4a03cd1` | 0 行 | 0 | 0 |
| 3/6 | `a3b5d82a` | 0 行 | 0 | 0 |
| 4/6 | `fcba8fd8` | 0 行 | 0 | 0 |
| 5/6 | `61adc5c9` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 5/6 を祖先に持つ main の push の run | `50277849326`（head `c6ce57f461236c794fbbb716c54cd1c5df3f3eeb`） |
| 結論 | success |

5/6 の squash 自身の push の run（`50277000511`）の結論は cancelled。
