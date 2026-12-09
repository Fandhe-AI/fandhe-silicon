# 引数の宣言の検査の判定を wasm32 の glue から返す export の所在（TASK-427）

引数の宣言・束縛・定数を語の列で受け、core の 3 つの検査関数の判定を ID で返す export の所在と動きをまとめる。

## 記録の所在

記録の正は private spec 側（`docs/spec/05-tasks.md` の TASK-427。ポインタのみ）。本文は転記しない
（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 項目 | 値 |
| ---- | -- |
| crate | `wasm/crates/glue`（package `wasm-glue`） |
| feature | `operand-check`（既定で無効。core の path 依存だけを有効にし、core の `test-support` は有効にしない） |
| ファイル | `wasm/crates/glue/src/operand_check.rs` |
| export | `operand_check_words(words: &[u32], out: &mut [u32]) -> u32` |

feature を外したビルドの依存の木・export は変わらない。判定は core の `validate_declared_operands`・
`validate_dispatch_operands`・`validate_operands` が行い、glue は復号と判定の ID の写しだけを持つ。

## 符号化

`words` は u32 の語の列。u64 は下位・上位の 2 語、i64 は 2 の補数の u64 と同じ並び。

| 順 | 内容 |
| --- | ---- |
| 1 | `max_buffer_bytes`（u64） |
| 2 | 配置の slot の件数、続けて slot（1 語ずつ） |
| 3 | 宣言の件数、続けて各宣言: slot・dtype の番号（`F32`=0・`F16`=1・`U32`=2・`I32`=3・`Bool`=4）・shape の次元数と各次元（u64）・stride の次元数と各次元（i64）・alignment |
| 4 | 束縛の件数、続けて各束縛: slot・offset（u64）・容量の有無（0 か 1）・容量（u64。有無が 0 でも 2 語置く） |
| 5 | 定数の件数、続けて各定数: slot・バイト数（4096 以下。中身は 0 のバイト列） |

復号に失敗する入力: 語が足りない、末尾に語が余る、dtype の番号が 5 以上、容量の有無が 0・1 以外、
定数のバイト数が 4096 を超える、件数が残りの語数で足りない。
shape と stride の次元数が違う入力は復号で拒否せず、core の検査（C3）に任せる。

## 判定の ID

| ID | 意味 |
| -- | ---- |
| 0 | 通過 |
| 1・3〜8 | `InvalidArgument` の文言の先頭が `C1:`・`C3:`〜`C8:` |
| 99 | 上記の前置に当たらない違反（ほかの前置、`InvalidArgument` 以外を含む） |

文言の全体は見ず、先頭の前置だけで写す。

## export の振る舞い

- `out[0]` は宣言の検査、`out[1]` は投入の検査、`out[2]` は続けて呼ぶ検査の判定の ID。戻り値は 0
- `out` の長さが 3 でない、または復号に失敗したときは `out` を変えずに 1 を返す
- 容量の有無が 0 の束縛は、容量が分からない扱いで C4 を判定しない
- 定数の中身は共有の 0 の列の借用で、入力の語数に比例した確保は作らない

## 試験

`wasm/crates/glue/src/operand_check.rs` の単体試験（host で実行）。

| 試験 | 照らす値 |
| ---- | -------- |
| `valid_input_passes_all_three` | 戻り 0・`[0, 0, 0]` |
| `truncated_words_are_rejected` | 正しい列を 1 語ずつ削った全長で戻り 1・`out` 不変 |
| `trailing_word_is_rejected`・`unknown_dtype_is_rejected`・`invalid_capacity_flag_is_rejected` | 戻り 1・`out` 不変 |
| `const_size_limit` | 4096 は通り、4097 は戻り 1 |
| `oversized_counts_are_rejected` | 6 種の件数で戻り 1 |
| `out_length_must_be_three` | 長さ 0・2・4 で戻り 1・`out` 不変 |
| `c1_layout_count_mismatch` | `[1, 0, 1]` |
| `c3_rank_mismatch_is_decoded` | 戻り 0、`out[0]`・`out[2]` が 3 |
| `dispatch_violations_c4_to_c8` | `[0, n, n]`（n は 4〜8） |
| `upper_word_and_boundary_of_max_buffer_bytes` | 上位語が効き、上限ちょうどは通り 1 バイト不足で C8 |
| `negative_stride_and_absent_capacity` | 負の stride を読め、容量の有無 0 では C4 を判定しない |
| `judgment_id_mapping` | `Ok` → 0、前置ごとの ID、表に無い前置と他の variant → 99 |

## 確かめ方

```bash
cargo test --manifest-path wasm/Cargo.toml -p wasm-glue --features operand-check,stub-flow --locked operand_check
```

`make wasm-verify` が同じ feature つきの host の試験を流す。

## 入力の表（2/4）

`wasm/crates/glue/src/operand_check_cases.rs`（`#[cfg(all(test, feature = "operand-check", feature = "stub-flow"))]` の下の host の単体試験）。
名前つきの入力 43 行を、export を通した結果・型の値のまま 3 つの検査関数を直接呼んだ結果・手で書いた期待の 3 語（`out[0]`〜`out[2]`）と突き合わせる。TASK-427 のポインタ。

| 群 | 件数 | 内容 |
| -- | ---- | ---- |
| DISPATCH_INPUTS 由来 | 11 | core の `DISPATCH_INPUTS` の名前と語ごとに一致（dims の 2 件は除く） |
| `pos_` | 6 | 通過する 6 通り |
| `order_` | 12 | 違反が複数ある入力と、C1・C3 が C4 より先に止める入力 |
| `dup_` | 14 | 同じ slot の宣言が複数ある入力 |

- 名前は ASCII の小文字・数字・`_` だけで一意
- 容量は行ごとに 1 つで、束縛すべてに同じ値を渡す（`None` は容量の有無 0）
- `order_`・`dup_` の行の配置は宣言の slot をその順に並べ、stride は 1 次元の shape に `[1]`（ただし `order_c1_c4` は C1 を起こすため配置 `[0, 1]` に対して宣言が slot 0 の 1 件だけ、`order_c3_c4` は C3 を起こすため 1 次元の shape に対して stride が `[1, 1]` で、この 2 行は意図した例外）
- 符号化と判定の ID の写しは export の実装とは別に試験の側で持つ

| 試験 | 照らす値 |
| ---- | -------- |
| `operand_check_table_names_and_groups` | 名前の一意と文字種・長さ、群の件数、期待に現れる ID、`out[0]` と `out[1]`・`out[2]` の関係 |
| `operand_check_table_dispatch_inputs_rows_match_words` | 表の 11 行の語が `DISPATCH_INPUTS` の欄から作った語と一致 |
| `operand_check_table_dispatch_inputs_expected_follow_expected_check` | 11 行の期待が `ExpectedCheck` と合い、C1・C3 の行の `out[1]` が直接呼びと一致 |
| `operand_check_table_rows_through_export` | 全行で戻り 0・`out` が期待の 3 語 |
| `operand_check_table_rows_direct_calls` | 全行で直接呼びの ID が期待の 3 語 |
| `operand_check_dispatch_inputs_words_match_direct` | 11 入力を語にして流した結果が直接呼びと一致 |

```bash
cargo test --manifest-path wasm/Cargo.toml -p wasm-glue --features operand-check,stub-flow --locked operand_check_cases
```

## Node での比べ（3/4）

TASK-427 のポインタ。入力の表の全行を、wasm32 にビルドした glue で Node から流し、3 語を `cases.json` の期待と突き合わせる。

| 所在 | 内容 |
| ---- | ---- |
| `wasm/node/cases.json` | export `operand_check_words` の固定の行 47 件 |
| `wasm/node/run-glue.cjs` | 許可表の `operand_check_words`（入力を `Uint32Array`、番兵で埋めた `Uint32Array(3)` を渡し、3 語を 8 桁の 16 進で返す。戻りが 0 でなければ呼び出しの失敗） |
| `scripts/wasm-node-check.sh` | 固定の行の export の一覧と、cargo でビルドする経路の feature（`stub-flow,operand-check`） |
| `operand_check_cases.rs` の `operand_check_table_rows_match_node_cases` | 表と `cases.json` の行が 1 件ずつ対応し、`input`・`reference` が一致 |

- scalar の行は表の 43 行。id は `operand-check-` の後に名前の `_` を `-` に替えたもの
- simd128 の行は 4 件で、id の末尾に `-simd128`。`pos_gemm`・`c1_layout_count`・`c4_capacity`・`order_c8_c7` が、同じ名前の scalar の行と同じ `input`・`reference` を持つ
- feature なしの `.wasm` を `--wasm`・`--wasm-simd128` で渡すと、この行は呼び出しの失敗として mismatch になる。`make wasm-size`・`make wasm-web-load-check`・`make wasm-bundler-load-check` は feature なしでビルドする

```bash
cargo test --manifest-path wasm/Cargo.toml -p wasm-glue --features operand-check,stub-flow --locked operand_check_table_rows_match_node_cases
make test-wasm-node-check   # 項目 151 と、項目 23・47・140 の追随
make wasm-node-check        # Node と wasm-bindgen の CLI が要る。CI の wasm-arm64 ジョブが流す
```
