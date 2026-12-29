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

## 実行の動き

| 操作 | 動き | 試験（`device::texture_copies`） |
| ---- | ---- | ---- |
| 元が CPU 側のメモリ | 投入の時点の中身を、記録の順に読む。`GL_PIXEL_UNPACK_BUFFER` の束縛は 0 | `a_copy_from_a_cpu_buffer_writes_its_bytes_at_the_submission` |
| 元が GL のバッファ | `GL_PIXEL_UNPACK_BUFFER` に束縛し、位置を渡して、解く | `a_copy_from_a_gl_buffer_binds_it_for_unpacking_and_passes_the_offset` |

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

## 関連

- [gl-buffer-transfer](gl-buffer-transfer.md)
- [gl-command-encoder](gl-command-encoder.md)
- [gl-texture-create](gl-texture-create.md)
- [gl-submit](gl-submit.md)
