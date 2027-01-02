# 上の層のバッファの操作の所在（TASK-2391）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2391。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 型 | `Buffer`（`crates/upper/src/buffer.rs`）。持つのは契約の `BufferHandle` だけ |
| `Buffer` の関数 | `destroy`・`read_async`・`read_blocking`・`map_write_async`・`mapped_range_mut`・`unmap`（`buffer.rs`） |
| device と queue の関数 | `UpperDevice::create_buffer`・`Queue::write_buffer`・`Queue::write_buffer_with`（`crates/upper/src/device.rs`） |
| 公開のパス | `fandhe_silicon_upper::Buffer`・`fandhe_silicon_upper::UpperDevice`・`fandhe_silicon_upper::Queue` |
| doctest | `Buffer` の型の rustdoc の例、`destroy`・`read_async`・`map_write_async`・`mapped_range_mut`・`unmap`、`Queue::write_buffer_with` の rustdoc の例 |
| 統合テスト | `crates/upper/tests/` の `upper_buffer.rs`・`upper_buffer_read.rs`・`upper_buffer_read_blocking.rs`・`upper_buffer_write.rs`・`upper_buffer_write_submit.rs`。補助は `buffer_read/mod.rs` |

包みの関数（`from_handle`・`handle`・`handle_mut`・`into_handle`）は [upper-compute-path](upper-compute-path.md) の「バッファの包み（3/5）」にある。

## 関数ごとの動き

| 関数 | 呼ぶ契約の操作 | 動き |
| ---- | -------------- | ---- |
| `UpperDevice::create_buffer(byte_len, usage)` | `allocate` | 1 回呼び、返ったハンドルを `Buffer` に包む。失敗は値のまま返す |
| `Buffer::destroy(self, device)` | `destroy` | 自身を消費して 1 回呼ぶ。戻り値はない。`free` は呼ばない |
| `Buffer::read_async(&self, device, offset, len, callback)` | `download_async` | 範囲とコールバックをそのまま渡して 1 回呼ぶ。結果は契約の値のまま |
| `Buffer::read_blocking(&self, device, offset, len)` | `download_blocking` | 1 回呼び、結果を値のまま返す |
| `Buffer::map_write_async(&self, device, offset, len, callback)` | `map_async`（`MapMode::Write`） | 範囲とコールバックをそのまま渡して 1 回呼ぶ。結果は契約の値のまま |
| `Buffer::mapped_range_mut(&mut self, device, offset, len)` | `mapped_range_mut` | 1 回呼び、返った `MappedRangeMut` か失敗をそのまま返す。ビューはバッファと device の両方を借りる |
| `Buffer::unmap(&mut self, device)` | `unmap` | 1 回呼び、結果を値のまま返す |
| `Queue::write_buffer(&self, buffer, offset, data)` | `upload` | 1 回呼び、結果を値のまま返す。別の領域の確保も投入もしない |
| `Queue::write_buffer_with(&self, buffer, offset, size)` | `write_buffer_with` | 1 回呼び、返った `StagingWrite` か失敗をそのまま返す。宛先へ書くのは `finish` だけ（[buffer-staging-write](buffer-staging-write.md)） |

- `Buffer` の値を落としただけでは、確保した物は返らない。`destroy` を呼ぶと返る（`destroy_releases_the_buffer_and_drop_does_not`。`StubDevice` の数えで照らす）。
- コンパイルで拒否される形は、2 回の `destroy`（E0382）、束縛の組が生きている間の `destroy`（E0505）と `unmap`・`mapped_range_mut`（E0502）、wasm32 以外で `Send` でない値を捕まえたコールバック（E0277）。
- 書き込み用のビューが生きている間は、同じバッファの `destroy` と device の破棄（E0505）、`unmap` と 2 つ目のビュー（E0499）がコンパイルできない。
- `write_buffer_with` の値が生きている間は、宛先の `destroy` と device の破棄（E0505）がコンパイルできない。
- 確保した device と違う device を `destroy` に渡しても、どちらの device の数えも変わらない（`destroy_with_another_device_changes_no_count`）。
- `read_async`・`map_write_async` はコールバックを `FnOnce` で受ける。wasm32 の版の署名は `Send` を求めない（`make wasm-verify` の型検査だけで、実行はしない）。
- `map_write_async`・`write_buffer` の範囲の超過（終端が `u64` であふれる場合を含む）は、契約の `InvalidArgument` がそのまま届く。読み戻しの 2 つは、終端が大きさを超える範囲で同じことを試験する。
- 別の device のバッファの `unmap` は、契約の `DeviceMismatch` がそのまま届く。
- 終わっていない投入が使うバッファへの `write_buffer` は、失敗を返すことがある。上の層は下の層の失敗をそのまま返すので、その投入の完了を待ってから呼び直す。

## feature

| feature | 既定 | 転送先 | 無効のビルド | doctest |
| ------- | ---- | ------ | ------------ | ------- |
| `native-blocking-wait` | 無効 | `fandhe-silicon-core`・`fandhe-silicon-exec` の同名の feature | `read_blocking` が無い（E0599） | `Buffer` の rustdoc の `cfg_attr` の例 |

## 試験

どれも `StubDevice` で流れる。呼び出しの記録（trace）を見る試験は、記録の行の名前で操作を見分ける。

### `crates/upper/tests/upper_buffer.rs`

| 試験 | 確かめる事 |
| ---- | ---------- |
| `create_buffer_wraps_the_allocated_handle` | ハンドルの大きさと用途が引数のとおりで、数えは作成 1・返却 0 |
| `create_buffer_returns_the_contract_error_as_is` | 失敗が `allocate` を直に呼んだ値と等しく、作成の数えは 0 |
| `destroy_releases_the_buffer_and_drop_does_not` | `destroy` した分は返り、落としただけの分は返らない |
| `destroy_calls_the_contract_destroy_and_not_free` | 記録に `memory.destroy` が 1 行あり、`memory.free` は無い |
| `destroy_with_another_device_changes_no_count` | 別の device を渡した `destroy` は、どちらの device の作成と返却の数えも変えない |

### `crates/upper/tests/upper_buffer_read.rs`

| 試験 | 確かめる事 |
| ---- | ---------- |
| `read_async_passes_the_range_and_contents` | 渡した範囲の内容がコールバックに届き、記録に `memory.download_async` が 1 行あり、`memory.download_blocking` は無い |
| `read_async_returns_the_contract_error_as_is` | 範囲の超過の `InvalidArgument` が、直に呼んだ値と等しい |

### `crates/upper/tests/upper_buffer_read_blocking.rs`

`required-features = ["native-blocking-wait"]` なので、feature なしでは組まれない。

| 試験 | 確かめる事 |
| ---- | ---------- |
| `read_blocking_passes_the_range_and_contents` | 渡した範囲の内容が返り、記録に `memory.download_blocking` が 1 行あり、`memory.download_async` は無い |
| `read_blocking_returns_the_contract_error_as_is` | 範囲の超過の `InvalidArgument` が、直に呼んだ値と等しい |

### `crates/upper/tests/upper_buffer_write.rs`

| 試験 | 確かめる事 |
| ---- | ---------- |
| `map_write_async_maps_in_the_write_direction_and_unmap_releases` | 書き込みの方向と範囲で対応付ける。対応付けの間の `write_buffer` は `InvalidArgument`、`unmap` の後は通る |
| `map_write_async_returns_the_contract_error_as_is` | 範囲の超過の `InvalidArgument` が、直に呼んだ値と等しい |
| `unmap_returns_the_contract_error_as_is` | 別の device のバッファの `DeviceMismatch` が、直に呼んだ値と等しい |
| `write_buffer_passes_the_offset_and_bytes_through` | 開始位置とバイト列がそのまま届き、確保は作成の 1 回だけで、投入は無い |
| `write_buffer_returns_the_contract_error_as_is` | 範囲の超過の `InvalidArgument` が直に呼んだ値と等しく、内容は変わらない |
| `mapped_range_mut_returns_a_writable_view_of_the_given_range` | 長さが `len` のビューへ書ける。記録の `memory.mapped_range_mut` は 1 行で、位置と長さは渡した値 |
| `mapped_range_mut_returns_the_contract_error_as_is` | 対応付けていない・対応付けた範囲の外・終端が `u64` であふれる範囲の失敗が、直に呼んだ値と等しい |
| `mapped_range_mut_on_another_device_returns_the_contract_error_as_is` | 別の device の `DeviceMismatch` が、直に呼んだ値と等しい |
| `unmap_is_rejected_after_a_view_is_forgotten` | ビューを `mem::forget` した後の `unmap` は、直に呼んだ値と同じ失敗になる |
| `write_buffer_with_writes_only_through_finish` | `finish` の後の内容が合う。記録の device の操作は、確保・`write_buffer_with`・`finish_buffer_write` の 1 回ずつ |
| `write_buffer_with_dropped_without_finish_changes_nothing` | `finish` を呼ばずに落とすと、内容は変わらない |
| `write_buffer_with_returns_the_contract_error_as_is` | 範囲の外・`u64` のあふれ・4 の倍数でない位置と大きさ・用途が無いときの失敗が、直に呼んだ値と等しい |
| `write_buffer_with_on_another_device_returns_the_contract_error_as_is` | 別の device の `DeviceMismatch` が、直に呼んだ値と等しい |
| `finish_returns_the_contract_error_when_the_buffer_is_mapped_in_between` | 値を作った後に対応付けると、`finish` の失敗が直に得た値の失敗と等しく、内容は変わらない |

### `crates/upper/tests/upper_buffer_write_submit.rs`

`StubDevice` を包み、記録したコピーを `submit` の中で実行する device で流す。

| 試験 | 確かめる事 |
| ---- | ---------- |
| `a_copy_submitted_after_write_buffer_reads_the_written_bytes` | `write_buffer` の後に投入したコピーは書いた内容を読み、書く前に投入したコピーの結果は前の内容のまま |
| `a_copy_submitted_after_finish_reads_the_written_bytes` | `write_buffer_with` の値の `finish` についても同じ |

## 確かめ方

```text
cargo test -p fandhe-silicon-upper --locked --test upper_buffer
cargo test -p fandhe-silicon-upper --locked --test upper_buffer_read
cargo test -p fandhe-silicon-upper --locked --features native-blocking-wait --test upper_buffer_read_blocking
cargo test -p fandhe-silicon-upper --locked --test upper_buffer_write
cargo test -p fandhe-silicon-upper --locked --test upper_buffer_write_submit
RUSTC_BOOTSTRAP=1 cargo test -p fandhe-silicon-upper --locked --doc
RUSTC_BOOTSTRAP=1 cargo test -p fandhe-silicon-upper --locked --features native-blocking-wait --doc
cargo clippy -p fandhe-silicon-upper --locked --all-targets -- -D warnings
cargo clippy -p fandhe-silicon-upper --locked --all-targets --features native-blocking-wait -- -D warnings
make doctest-error-code-check
make upper-source-check
make upper-layer-check
```

## 完了の条件の確かめ

測った commit は `6b5df2ad2fd623789e93d70f20e14836b9b8193c`。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/8 | #23590 | `e117cd479c5b19f537c78e5593483979c175f3ee` |
| 3/8 | #23609 | `c0bb67231dde7f526f40412c1a7cf352d3589c04` |
| 4/8 | #23616 | `b1e24acb5efb1a4741a6c0d1c0687c8bd3f903f0` |
| 6/8 | #23619 | `70612028941c763ac3f3bef5b926e7a0fb2c0698` |
| 7/8 | #23620 | `6b5df2ad2fd623789e93d70f20e14836b9b8193c` |

作成と破棄の試験（`upper_buffer.rs`）は #23590 に入っている。

### コマンドと結果

| コマンド | 終了コード | 結果 |
| -------- | ---------- | ---- |
| `cargo test … --test upper_buffer` | 0 | 4 passed; 0 failed; 0 ignored |
| `cargo test … --test upper_buffer_read` | 0 | 2 passed; 0 failed; 0 ignored |
| `cargo test … --features native-blocking-wait --test upper_buffer_read_blocking` | 0 | 2 passed; 0 failed; 0 ignored |
| `cargo test … --test upper_buffer_write` | 0 | 5 passed; 0 failed; 0 ignored |
| `RUSTC_BOOTSTRAP=1 cargo test … --doc` | 0 | 14 passed; 0 failed; 0 ignored と 23 passed; 0 failed; 0 ignored |
| `RUSTC_BOOTSTRAP=1 cargo test … --features native-blocking-wait --doc` | 0 | 17 passed; 0 failed; 0 ignored と 20 passed; 0 failed; 0 ignored |
| `cargo clippy … -- -D warnings` | 0 | 警告なし |
| `cargo clippy … --features native-blocking-wait -- -D warnings` | 0 | 警告なし |
| `make doctest-error-code-check` | 0 | 失敗なし |

表の `…` は「確かめ方」のコマンドの `-p fandhe-silicon-upper --locked`（clippy は `--all-targets` も）。

### 依存・`unsafe`・`#[ignore]` の差（各 squash そのものの差）

| squash | `Cargo.toml`・`Cargo.lock`・`deps-approved.toml` の差の行数 | `crates/upper/Cargo.toml` の差 | 依存の 2 節の差 | `unsafe` の行 | `#[ignore` の行 |
| ------ | ---- | ---- | ---- | ---- | ---- |
| `e117cd47` | 0 | なし | なし | 0 | 0 |
| `c0bb6723` | 0 | `[features]` のコメントの 1 行 | なし | 0 | 0 |
| `b1e24acb` | 0 | なし | なし | 0 | 0 |
| `70612028` | 0 | `[[test]]` の行 | なし | 0 | 0 |
| `6b5df2ad` | 0 | なし | なし | 0 | 0 |

`<squash>` に表の値を入れて数えた。依存の 2 節は `[dependencies]` と `[dev-dependencies]`。`unsafe` の数は `//!` の行を除いたもの。`crates/upper` の行頭の `#[ignore` の属性は 0。

```text
$ git diff --stat <squash>^..<squash> -- Cargo.toml Cargo.lock deps-approved.toml | wc -l
$ git diff <squash>^..<squash> -- crates/upper/Cargo.toml
$ git diff -U0 <squash>^..<squash> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -v '^[-+]//!' | grep -c unsafe
$ git diff -U0 <squash>^..<squash> | grep -c '^[-+] *#\[ignore'
$ git grep -h '^ *#\[ignore' -- crates/upper | wc -l
```

### `make upper-source-check`・`make upper-layer-check`

```text
$ make upper-source-check
record: commit=6b5df2ad2fd6 rs_files=9 build_rs=no global_state=0 env_fs=0 table_fns=7 contract_ops=25 contract_calls=3 contract_call_mismatch=0 dispatch_ex=0 failure_constructs=0
ok: upper source scan passed
$ make upper-layer-check
record: commit=6b5df2ad2fd623789e93d70f20e14836b9b8193c rs_files=29 direct_deps=3 forbid=yes unsafe_total=0 chip_deps=0 chip_paths=0 other_deps=0 measure_pkgs=8 measure_contract_pkgs=3 measure_forbidden=0
ok: 29 .rs file(s) and 3 direct dependenc(ies) checked, forbid(unsafe_code) declared, unsafe=0 chip_deps=0 chip_paths=0 other_deps=0 measure_contract_dependents=3 forbidden_features=0
```

## 関連

- [upper-compute-path](upper-compute-path.md)
- [upper-instance](upper-instance.md)
