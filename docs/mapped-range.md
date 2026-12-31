# 書き込み用のビューの型

TASK-312 の 1/4〜4/4。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 物 | 場所 |
| -- | ---- |
| 型と長さ・空の判定 | `crates/core/src/memory/mapped_range.rs` |
| 公開のパス | `fandhe_silicon_core::memory::MappedRangeMut` |
| feature | 条件なし |

## 書き込み用のビューの型と長さ・空の判定（1/4）

作る口は背後実装が使う `#[doc(hidden)]` の口で、借りたバイト列をそのまま包む（検査も変換もしない）。

| 口 | 入力 | 返し |
| -- | ---- | ---- |
| `len` | なし | ビューのバイト数（`u64`）。失敗しない |
| `is_empty` | なし | 長さが 0 のとき真 |
| `Debug` | なし | `MappedRangeMut { len: N }`（長さだけ） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib memory::mapped_range
cargo test -p fandhe-silicon-core --doc memory::mapped_range
```

## 範囲の絞り（2/4）

`slice(offset, len)` はビューの先頭からの相対で範囲を絞り、元のビューを排他で借りる。
検査は親の長さに対して `validate_buffer_range`（TASK-309）で行い、`Err` はその値のまま返す。

| 入力（16 バイトのビュー） | 返し |
| ------------------------ | ---- |
| `slice(0, 16)` | `Ok`（長さ 16） |
| `slice(16, 0)` | `Ok`（空） |
| `slice(8, 9)`・`slice(17, 0)` | `Err(ContractError::InvalidArgument)` |
| `slice(u64::MAX, 1)` | `Err(ContractError::InvalidArgument)` |
| 絞ったビューをさらに絞る | 絞ったビューの先頭からの相対で、その長さに照らす |

| doctest | 結果 |
| ------- | ---- |
| 絞ったビューが生きている間に同じビューから次を絞る | `compile_fail,E0499` |
| 使い切ってから次を絞る | 通る |

```sh
cargo test -p fandhe-silicon-core --lib memory::mapped_range
RUSTC_BOOTSTRAP=1 cargo test -p fandhe-silicon-core --doc memory::mapped_range
make doctest-error-code-check
```

## 境界の入力と絞りの試験（3/4）

`crates/core/tests/memory_mapped_range.rs`（feature の条件なし）が、公開のパスだけで境界の入力を確かめる。
拒否の文言は比べず、`InvalidArgument` と `validate_buffer_range`（TASK-309）との `==` で比べる。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `empty_view_len_and_is_empty` | 長さ 0 の配列と空の `Vec` | `len() == 0`・`is_empty()`。`slice(0, 0)` は `Ok`、`slice(0, 1)`・`slice(1, 0)` は `InvalidArgument` |
| `len_and_is_empty_follow_backing_length` | 長さ 1・3・4・8・255・4096 | `len()` が長さ、`is_empty()` が偽 |
| `slice_up_to_exact_length_is_accepted` | 長さ n で `slice(0, n)`・`slice(k, n - k)`・`slice(n, 0)` | 長さが n・n−k・0 |
| `slice_beyond_length_is_rejected` | `slice(0, n + 1)`・`slice(n, 1)`・`slice(n + 1, 0)`・`slice(1, n)` | `InvalidArgument` |
| `slice_overflow_is_rejected` | `u64::MAX` を含む offset・len | `InvalidArgument` |
| `slice_matches_validate_buffer_range` | 長さ 0・1・7・16 と offset・len の格子 | `validate_buffer_range` と同じ結果 |
| `nested_slice_is_checked_against_parent` | 絞ったビューの絞り、4 段の入れ子 | 各段が直前の段の長さに照らされる |
| `parent_len_is_unchanged_after_slice` | 絞った後・拒否された後 | 親の `len()`・`is_empty()` が変わらない |
| `rejection_is_repeatable` | 同じ引数を 2 回 | 拒否は同じ `Err`、受理は同じ長さ |
| `rejection_is_invalid_argument_only` | 拒否の入力の全部 | `InvalidArgument` だけ |

```sh
cargo test -p fandhe-silicon-core --test memory_mapped_range
```

## 完了の条件の確かめ（4/4）

本リポで観測できる事実だけを記録する（ポインタ: `docs/spec/05-tasks.md` の TASK-312）。GPU の機材なしの Linux で実行し、件数は実測。コードと試験は変えていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 型が共通の crate に公開されている | `grep -n 'mod mapped_range\|pub use mapped_range' crates/core/src/memory.rs`、`cargo check -p fandhe-silicon-core`（feature なし） | 14 行目 `mod mapped_range;`、22 行目 `pub use mapped_range::MappedRangeMut;`。check の終了コード 0 |
| (2) | 長さ | `cargo test -p fandhe-silicon-core --lib memory::mapped_range`、`cargo test -p fandhe-silicon-core --test memory_mapped_range` | `zero_length_array_is_empty`・`zero_length_vec_is_empty`・`len_follows_backing_length`・`len_and_is_empty_follow_backing_length`・`empty_view_len_and_is_empty` が `ok` |
| (3) | 空の判定 | (2) と同じ試験 | (2) の 5 件が `ok` |
| (4) | 長さ 0 のビュー・長さちょうど・長さ超過・`u64` のあふれ | 同上 | `slice_boundaries`・`slice_of_empty_view`・`slice_up_to_exact_length_is_accepted`・`slice_beyond_length_is_rejected`・`slice_overflow_is_rejected`・`empty_view_len_and_is_empty` が `ok` |
| (5) | 絞った範囲が元のビューの範囲に収まる | 同上 | `slice_stays_inside_parent`・`nested_slice_is_checked_against_parent` が `ok` |
| (6) | 範囲の外で panic せず `InvalidArgument` | 同上 | `rejection_is_invalid_argument_only`・`slice_matches_validate_buffer_range`（`validate_buffer_range` は TASK-309）が `ok` |
| (7) | 元のビューを排他で借りる | `RUSTC_BOOTSTRAP=1 cargo test -p fandhe-silicon-core --doc memory::mapped_range`、`make doctest-error-code-check` | 通る doctest 4 件 `ok`、`compile_fail,E0499` の 1 件 `ok`。`make doctest-error-code-check` の終了コード 0 |
| (8) | 背後実装を呼ばない | `grep -n '^use ' crates/core/src/memory/mapped_range.rs`、3 つのコミット（`460a18e`・`377a723`・`41c21b1`）それぞれで `git show --stat --format= <sha> -- crates/contract crates/core/src/stub_device.rs crates/core/src/memory/ops.rs crates/core/src/memory/buffer.rs` | `use` は `core::fmt`・`core::mem`・`super::`・`crate::error` の 4 行。3 コミットとも差分 0 行 |
| (9) | 依存 0・unsafe 0 | 同じ 3 コミットで `git show --stat --format= <sha> -- Cargo.lock deps-approved.toml crates/core/Cargo.toml`、`grep -c unsafe crates/core/src/memory/mapped_range.rs`、`grep -n forbid crates/core/src/lib.rs` | 3 コミットとも差分 0 行。`unsafe` は 0 件。39 行目 `#![forbid(unsafe_code)]` |
| (10) | CI で流れる場所と件数 | `make verify`、`make wasm-verify`、`make doctest-error-code-check` | `make verify` の終了コード 0（`--lib memory::mapped_range` 6 passed、`--test memory_mapped_range` 10 passed を含む）。`make wasm-verify` の終了コード 0。`make doctest-error-code-check` の終了コード 0 |

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-312）。確かめた base は `41c21b146cab8e0f36e2230ad2c9329affc364f2`。

## 整列の値と対応付けの向き（TASK-1797 の 2/8）

置き場は `crates/core/src/memory/alignment.rs`。公開のパスは `fandhe_silicon_core::memory::…`で、feature は条件なし。すべて safe で、確保も背後実装の呼び出しもしない。

| 口 | 内容 |
| -- | ---- |
| `COPY_BUFFER_ALIGNMENT` | `4`（バイト） |
| `MAP_ALIGNMENT` | `8`（バイト） |
| `MapMode` | `Read`（読み出しの向き）・`Write`（書き込みの向き）の 2 値 |
| `validate_copy_alignment(offset, len)` | `offset` と `len` が 4 の倍数でなければ `InvalidArgument` |
| `validate_map_alignment(offset, len)` | `offset` が 8 の倍数、`len` が 4 の倍数でなければ `InvalidArgument` |

- 検査は剰余だけで判定し、切り上げない。長さ 0 は通る。
- CUDA の背後実装（[cuda-upload-download.md](./cuda-upload-download.md)）と試験用の device（[stub-device.md](./stub-device.md)）の `upload`・`download_blocking`・`download_async` は、範囲の検査の次に `validate_copy_alignment` で照らす。
- 確かめ方: `cargo test -p fandhe-silicon-core --doc alignment`

## 書き込み用のビューの書く口（TASK-1797 の 3/8）

置き場は `crates/core/src/memory/mapped_range.rs`。公開のパスは `fandhe_silicon_core::memory::…`で、feature は条件なし。すべて safe で、背後実装の呼び出しはしない。

| 口 | 内容 |
| -- | ---- |
| `MappedRangeMut::copy_from_slice(src)` | 長さがビューと異なれば `InvalidArgument`（何も書かない）。整列は求めない |
| `MappedRangeMut::write_at(index, value)` | `index` が長さ以上なら `InvalidArgument`。添字の演算で panic しない |
| `MappedRangeMut::iter_mut()` | `MappedRangeMutIter` を返す。`ExactSizeIterator` で残りの数が分かる |
| `MappedByteMut::write(value)` | 1 バイトへ書く。これ以外の口は無い |

`MappedRangeMutIter`・`MappedByteMut` は、バッファへ書く値の `iter_mut` も返す（[buffer-staging-write](buffer-staging-write.md)）。

- ビューと列と要素のどれも、中身を返す口（`Deref`・`Index`・`AsRef` など）を持たない。`view[0]`・`&view[..]`・`*view`・`view.as_ref()`・`&[u8]` への代入・列の要素の `*b` は、型の段階で落ちる `compile_fail` の doctest で確かめる。
- `Debug` は長さ（列は残りの数）だけを出し、バイトの中身を出さない。
- 確かめ方: `cargo test -p fandhe-silicon-core --doc mapped_range`

## 読み出し用のビューと貸し出しの戻し先（TASK-1797 の 4/8）

置き場は `crates/core/src/memory/mapped_range.rs`。公開のパスは `fandhe_silicon_core::memory::…`で、feature は条件なし。すべて safe で、背後実装の呼び出しはしない。

| 口 | 内容 |
| -- | ---- |
| `MappedRange` | バイト列を共有で借りる。`Deref<Target = [u8]>` だけで読む。`Debug` は長さだけ |
| `MappedRange::__backend_new` / `__backend_new_lent` | 戻し先なし / ありで作る（隠しの口） |
| `MappedRangeMut::__backend_new_lent` | 戻し先ありで作る。`__backend_new` は戻し先なしのまま |
| `__BackendMapLender` | `release(loan)` を持つ隠しの trait。`Send + Sync` |

- 両方のビューは、落とすと戻し先を外して `release` を渡した番号で 1 回だけ呼ぶ。戻し先なしのビューは何も呼ばない。
- `MappedRangeMut::slice` の子は戻し先を持たず、落としても呼ばない。親を落としたときに 1 回呼ぶ。
- `mem::forget` したビューは戻さない。
- 両方のビューは、借りた参照を `Box` に入れて持つ。ビューを値で受けた関数が、その中でビューを落としてから領域を解放させても、Rust の参照の規則に反しない。ビューを作るときと `slice` で絞るときに、参照 1 つ分の確保が起きる。
- 借りた領域より長く生きられないことは、`compile_fail` の doctest で確かめる。
- 確かめ方: `cargo test -p fandhe-silicon-core --doc mapped_range` と `cargo test -p fandhe-silicon-core --lib memory::mapped_range`

## 整列の値と検査の試験（TASK-1797 の 5/8）

置き場は `crates/core/tests/memory_alignment.rs`で、feature なしで流れる。

| 確かめる中身 | 内容 |
| ------------ | ---- |
| 定数の値 | `COPY_BUFFER_ALIGNMENT` は 4、`MAP_ALIGNMENT` は 8 |
| 倍数の入力 | 倍数の offset と長さは `Ok(())` で通る |
| 倍数でない入力 | 倍数でない offset・長さは `InvalidArgument`。どちらの引数が悪いかを分けて確かめる |
| 長さ 0 | 長さ 0 は通る |
| `u64` の上端 | `u64::MAX` の近くでもあふれず、倍数でない `u64::MAX` は `InvalidArgument` |
| `MapMode` | `Read` と `Write` は異なる値で、2 値で閉じている |

- 拒否の文言の字句は固定せず、`==` と `matches!` だけで比べる。
- 確かめ方: `cargo test -p fandhe-silicon-core --test memory_alignment`

## 書き込み用のビューの書く口の試験（TASK-1797 の 6/8）

置き場は `crates/core/tests/memory_mapped_range_write.rs`で、feature なしで流れる。

| 確かめる中身 | 内容 |
| ------------ | ---- |
| 長さの違い | `copy_from_slice` は長さが違えば `InvalidArgument`。同じ長さは `Ok(())` |
| 範囲の外の添字 | `write_at` は `len` 以上（`u64::MAX` を含む）で `InvalidArgument`。`slice` の子は子の長さで区切られる |
| 列の長さと残りの数 | `iter_mut` の長さは `len` と等しく、1 つ書くたびに残りが 1 ずつ減って 0 になる |
| `Debug` | ビュー・列・1 バイトの書き口の出力に、書いた値が出ない |

- 拒否の文言の字句は固定せず、`==` と `matches!` だけで比べる。
- 確かめ方: `cargo test -p fandhe-silicon-core --test memory_mapped_range_write`

## 戻し先と別スレッドの試験（TASK-1797 の 7/8）

置き場は `crates/core/tests/memory_mapped_range_lender.rs`で、feature なしで流れる。

| 確かめる中身 | 内容 |
| ------------ | ---- |
| 落としたとき | 戻し先つきで作った書き込み用・読み出し用のビューは、落とす前は戻し先が呼ばれず、落とすと番号つきで 1 回だけ呼ばれる。戻し先への参照も手放される |
| `slice` の子 | 子を落としても戻し先は呼ばれず、親を落としたときに 1 回呼ばれる |
| 別スレッドへ移して落としたとき | 書き込み用のビューを別スレッドへ移すと、移した先で `write_at` が書け、範囲の外の添字は `InvalidArgument`。移した先で落とすと 1 回だけ呼ばれる |
| 戻し先なしで作ったビュー | 落としても戻し先は呼ばれない（`slice` の子も同じ） |
| `mem::forget` したビュー | 戻し先は呼ばれず、参照も手放されない |
| `Send` / `Sync` | 書き込み用のビュー・列・1 バイトの書き口の 3 つの型はどちらも満たす |

- 試験の中だけの戻し先が受けた番号を積み、その並びで回数を比べる。
- 確かめ方: `cargo test -p fandhe-silicon-core --test memory_mapped_range_lender`

## 完了の条件の確かめ（TASK-1797 の 8/8）

確かめた base: `333fce8c2a455ee2199ebda73bea775dac3a8510`（Linux）。

### 名前ごとの件数

`git grep -n -w '<name>' HEAD -- <6 ファイル>` の行数。6 ファイルは `crates/core/src/memory.rs`・`memory/alignment.rs`・`memory/mapped_range.rs` と、`crates/core/tests/` の `memory_alignment.rs`・`memory_mapped_range_write.rs`・`memory_mapped_range_lender.rs`。

`COPY_BUFFER_ALIGNMENT` 12・`MAP_ALIGNMENT` 7・`MapMode` 7・`validate_copy_alignment` 15・`validate_map_alignment` 17・`copy_from_slice` 17・`write_at` 18・`iter_mut` 13・`MappedRangeMutIter` 14・`MappedByteMut` 12・`MappedRange` 19・`__BackendMapLender` 8・`__backend_new_lent` 13

### 試験

| ファイル | `#[test]` の数 | 試験の関数ごとの件数 | `cargo test -p fandhe-silicon-core --test <名前>` |
| -------- | -------------- | -------------------- | ------------------------------------------------ |
| `memory_alignment.rs` | 13 | どれも 1 件 | 13 passed; 0 failed |
| `memory_mapped_range_write.rs` | 7 | どれも 1 件 | 7 passed; 0 failed |
| `memory_mapped_range_lender.rs` | 7 | どれも 1 件 | 7 passed; 0 failed |

### doctest・ignore・依存・unsafe

- `make doctest-error-code-check`: 終了コード 0。最後の行は `doctest error codes ok`
- `compile_fail` の doctest: `mapped_range.rs` に 9、`alignment.rs` に 0。2/8〜7/8 の差が足した行は 8（`631f39ed` に 6・`733c0b9a` に 2）
- 新しい 3 ファイルの行頭の `#[ignore`: 0。6 つの差の増減もどれも 0
- 依存の差（`Cargo.toml`・`Cargo.lock`・`deps-approved.toml`・`crates/*/Cargo.toml`）と `crates/` の unsafe の差: 6 つの差でどちらも 0。`crates/core/src/lib.rs` の 59 行目は `#![forbid(unsafe_code)]`

前の段の squash: 2/8 `42936833`（#22465）・3/8 `631f39ed`（#22472）・4/8 `733c0b9a`（#22476）・5/8 `3c75f837`（#22478）・6/8 `e489cfd2`（#22483）・7/8 `76bae7de`（#22487）。

### CI

7/8 の squash を祖先に持つ main の push の ci.yml の success の run: 50231073066（headSha `b4e9d71a5f10cefed9c7223586a8b4255bfe365f`）。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。TASK-1797）。
