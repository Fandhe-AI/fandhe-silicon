# GL の背後実装のバッファからテクスチャへのコピー（TASK-2681）

GL の背後実装が、バッファの中身をテクスチャへ写す命令を記録して実行する部品の所在と、模擬で確かめた動きを置く。
対応は TASK-2681（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 記録と実行 | `crates/contract/src/backend_gl/device/texture_copies.rs` の `record_buffer_to_texture`・`run_buffer_to_texture`。`#![forbid(unsafe_code)]`。公開の項目は無く、呼ぶのは試験だけ | 同ファイル |
| GL へ書く呼び出し口 | `crates/contract/src/backend_gl/gl.rs` の `write_texture_pixels`・`write_compressed_texture`。元は `Unpack`（CPU 側のメモリか GL のバッファ） | 同ファイル |
| 読み込む関数 | `glTexSubImage2D`・`glTexSubImage3D`・`glCompressedTexSubImage2D`・`glCompressedTexSubImage3D`。必ず要る関数として読む | `crates/contract/src/backend_gl/gl/load.rs` |
| 命令 | `crates/contract/src/backend_gl/encoder.rs` の `Command::CopyBufferToTexture` | 同ファイル |

## 記録の動き

| 操作 | 動き | 試験（`device::texture_copies`） |
| ---- | ---- | ---- |
| 照らす順 | ロスト、記録先、ほかの device、表に在るか、共通の検査（`validate_buffer_to_texture_copy`）、この context で書けるか | `a_rejected_copy_leaves_the_record_as_it_was`・`a_texture_that_cannot_take_the_copy_is_rejected_at_the_record`・`a_lost_device_refuses_the_record` |
| 拒む記録 | 記録を変えない。大きさが 0 のコピーは、全部の照らしを通した後に何も足さない | `a_rejected_copy_leaves_the_record_as_it_was` |
| 書けない指定（`Unsupported`） | 深度とステンシルを持つ形式のステンシル、GL 4.4 より前と GLES の context の `Stencil8`、GLES の context の `Bgra8*` | `a_context_that_cannot_write_a_format_refuses_the_record` |
| 記録の後の破棄 | 投入の前に破棄した物を使う投入は `InvalidArgument`。投入の後の破棄は、完了を確かめるまで GL の物を残す | `an_object_destroyed_before_the_submission_rejects_it`・`a_buffer_freed_before_the_submission_rejects_it`・`a_destroyed_texture_in_use_is_still_found_at_the_execution`・`a_buffer_freed_after_the_submission_is_kept_until_the_completion` |

## 実行の動き

| 操作 | 動き | 試験（`device::texture_copies`） |
| ---- | ---- | ---- |
| 元が CPU 側のメモリ | 投入の時点の中身を、記録の順に読む。`GL_PIXEL_UNPACK_BUFFER` の束縛は 0 | `a_copy_from_a_cpu_buffer_writes_its_bytes_at_the_submission`・`a_copy_sees_the_memory_in_the_order_of_the_records` |
| 元が GL のバッファ | `GL_PIXEL_UNPACK_BUFFER` に束縛し、位置を渡して、解く | `a_copy_from_a_gl_buffer_binds_it_for_unpacking_and_passes_the_offset` |
| 非圧縮の配列・cube の配列・3 次元 | 1 回の `glTexSubImage3D`。行と枚の間は `UNPACK_ROW_LENGTH`・`UNPACK_IMAGE_HEIGHT` で飛ばす | `layered_targets_are_written_in_one_call_without_the_padding`・`a_cube_array_is_written_at_its_layer_in_one_call`・`a_three_dimensional_texture_is_written_at_a_smaller_mip_level` |
| 深度・ステンシルだけの形式 | それぞれの並びと型で書く | `depth_and_stencil_pixels_are_written_with_their_own_order` |
| 1 次元のテクスチャ | 高さ 1 の 2 次元の target へ書く | `a_one_dimensional_texture_is_written_as_a_row` |
| cube（配列でない） | 面ごとに、元の位置を枚の間隔ずつ進める | `a_cube_is_written_face_by_face_with_an_advancing_offset`・`a_compressed_cube_is_written_face_by_face` |
| 圧縮で詰め物が無い | 1 回 | `packed_blocks_are_written_in_one_call` |
| 圧縮で詰め物がある | 枚の間だけなら枚ごと、行の間にあればブロックの行ごと。`imageSize` は渡す中身の長さ | `padding_between_block_rows_or_layers_is_never_passed`・`blocks_in_a_gl_buffer_are_read_from_each_row_offset` |
| 圧縮でブロックの行が 1 つ | `bytes_per_row` が中身より大きくても、中身の長さだけを渡す | `a_single_block_row_is_passed_without_the_rest_of_its_pitch` |
| 端の mip | 照らしはブロックの倍数へ切り上げた大きさ、GL に渡す幅と高さは mip の段の大きさまで | `the_size_passed_to_gl_stops_at_the_edge_of_the_mip_level` |
| 層を持たない target の層の位置 | 値を返さず、実行は失敗する | `only_layered_targets_have_a_layer_offset` |
| 実行で範囲が合わない | 書かずに、その投入の待ちが `BackendFailure` | `an_execution_that_does_not_fit_fails_the_submission_without_a_write` |
| 途中で失敗したコピー | それまでに GL へ渡した分は戻さず、その投入の待ちが `BackendFailure` | `a_failure_in_the_middle_leaves_the_rows_already_sent` |

## GL へ渡す口の守り

| 項目 | 事実 | 試験（`backend_gl::gl`） |
| ---- | ---- | ---- |
| 読まれる長さ | `UNPACK_*` と大きさから数え（`unpacked_len`）、元が足りなければ GL を呼ばない | `the_read_length_follows_the_size_and_the_strides`・`a_source_shorter_than_the_read_length_calls_no_gl_function` |
| 束縛 | メモリの元は束縛を 0 にする。バッファの元は、束縛できたと GL が答えたときだけ位置を渡す | `a_driver_write_from_memory_unbinds_the_unpack_buffer_and_restores_the_strides`・`a_driver_write_from_a_buffer_passes_the_offset_only_while_it_is_bound` |
| `UNPACK_*` | 書くたびに設定し、行の長さと枚の高さは 0 へ戻す | `a_driver_write_from_memory_unbinds_the_unpack_buffer_and_restores_the_strides` |
| 模擬の記録 | 詰め物を除いた、GL が読むバイトを残す | `a_simulated_write_logs_the_bytes_without_the_padding` |

## 含まないもの

- 公開の操作。呼ぶのは試験だけ。
- この命令の前後の `glMemoryBarrier`。

試験は模擬の口だけを使う。本物の GL の context での結果は、この頁に無い。

## 完了の条件の確かめ（TASK-2681 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `a9890ff1917b182d758dbc97384aeb34acf6534d`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/6 | #23447 | `416ec07f` |
| 3/6〜5/6 | #23454 | `6bbefa93` |

1/6 の PR は無い。3/6〜5/6 は 1 本の PR にした。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の表の試験（時点のコミットの版の頁に限って数え、この節は入らない） | 表の試験の名前を、出力 (2) の 1 つ目の出力と照らす | 31 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 2 つの squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | unsafe | 2 つの squash の親との差の `unsafe` を含む行と、個数の表の `gl.rs` の値（出力 (4)） | `unsafe` を含む行が増減するのは 2/6 だけ |
| (6) | 呼ぶ所と、利用者のビルドから届かないこと | 出力 (5) と、出力 (2) の `build_backends::tests::gl_is_never_enabled` | 記録の関数を呼ぶのは試験だけ。試験は ok |
| (7) | CI | 時点のコミットの main の push の run（出力 (6)） | success |

完了の条件に当たる動きと、それを照らす試験（出力 (2) の 1 つ目の組）は次のとおり。

| 確かめる動き | 試験 | 結果 |
| ------------ | ---- | ---- |
| 非圧縮のコピーで、元の行と枚の間隔を `UNPACK_ROW_LENGTH`・`UNPACK_IMAGE_HEIGHT` に直して渡す | `a_copy_from_a_gl_buffer_binds_it_for_unpacking_and_passes_the_offset`・`layered_targets_are_written_in_one_call_without_the_padding` | ok |
| 元が GL のバッファなら束縛して位置を渡し、CPU 側のメモリなら該当のバイトを渡す | `a_copy_from_a_gl_buffer_binds_it_for_unpacking_and_passes_the_offset`・`a_copy_from_a_cpu_buffer_writes_its_bytes_at_the_submission`・`a_driver_write_from_memory_unbinds_the_unpack_buffer_and_restores_the_strides`・`a_driver_write_from_a_buffer_passes_the_offset_only_while_it_is_bound` | ok |
| 配列・cube の配列・3 次元は 3 次元の命令、ほかは 2 次元の命令で書く | `layered_targets_are_written_in_one_call_without_the_padding`・`a_cube_array_is_written_at_its_layer_in_one_call`・`a_copy_from_a_cpu_buffer_writes_its_bytes_at_the_submission`・`a_cube_is_written_face_by_face_with_an_advancing_offset`・`a_one_dimensional_texture_is_written_as_a_row` | ok |
| GL に渡す大きさを、mip の段の大きさまでに切り詰める（切り詰めが起きる圧縮の形式で照らす） | `the_size_passed_to_gl_stops_at_the_edge_of_the_mip_level` | ok |
| 圧縮の形式は、圧縮の 2 次元・3 次元の命令で書く | `blocks_in_a_gl_buffer_are_read_from_each_row_offset`・`packed_blocks_are_written_in_one_call`・`a_compressed_cube_is_written_face_by_face` | ok |
| z の位置は、配列・cube の配列では層の番号、3 次元では原点の z | `layered_targets_are_written_in_one_call_without_the_padding`・`a_cube_array_is_written_at_its_layer_in_one_call`・`a_three_dimensional_texture_is_written_at_a_smaller_mip_level` | ok |
| 層を持たない target には z の位置を返さず、停止しない | `only_layered_targets_have_a_layer_offset` | ok |
| CPU 側のメモリに書いた中身が、コピーの先のテクスチャへ書く呼び出しに渡る | `a_copy_from_a_cpu_buffer_writes_its_bytes_at_the_submission`・`a_copy_sees_the_memory_in_the_order_of_the_records` | ok |

出力 (1):

```text
$ for c in 416ec07f 6bbefa93; do git merge-base --is-ancestor $c a9890ff1; echo "$c exit=$?"; done
416ec07f exit=0
6bbefa93 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 726 tests
test result: ok. 726 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 824 tests
test result: ok. 824 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 729 tests
test result: ok. 729 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in 416ec07f 6bbefa93; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== 416ec07f
== 6bbefa93
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in 416ec07f 6bbefa93; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
416ec07f +8 -0
6bbefa93 +0 -0
```

```text
$ git show 416ec07f^:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 65,
            func: 59,
$ git show 416ec07f:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 69,
            func: 63,
```

出力 (5)（2 つ目は、`texture_copies.rs` の試験より前の行で呼ぶ所の数）:

```text
$ git grep -nE '\.record_buffer_to_texture\(' a9890ff1 -- crates/contract/src/backend_gl ':!crates/contract/src/backend_gl/device/texture_copies.rs'; echo "exit=$?"
exit=1
$ git show a9890ff1:crates/contract/src/backend_gl/device/texture_copies.rs | awk '/^#\[cfg\(test\)\]/{exit} {print}' | grep -cE '\.record_buffer_to_texture\('
0
```

出力 (6):

```text
$ gh run view 52491363735 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
a9890ff1917b182d758dbc97384aeb34acf6534d
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
```

試験は模擬の関数だけを使う。本物の GL の context では流していない。

## 関連

- [gl-buffer-transfer](gl-buffer-transfer.md)
- [gl-command-encoder](gl-command-encoder.md)
- [gl-texture-create](gl-texture-create.md)
- [gl-submit](gl-submit.md)
