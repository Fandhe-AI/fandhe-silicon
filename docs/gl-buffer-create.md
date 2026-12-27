# GL の背後実装のバッファの確保（TASK-2646）

対応は TASK-2646（private spec 側の記録に従う。ポインタのみ）。

## 確保の呼び方の選び

`crates/contract/src/backend_gl/buffer.rs` にある。`#![forbid(unsafe_code)]` で、公開の項目を持たず、GL を呼ばない。

| 項目 | 事実 | 試験（`backend_gl::buffer::tests`） |
| ---- | ---- | ---- |
| target | 用途に `INDEX` があれば `GL_ELEMENT_ARRAY_BUFFER`、無ければ `GL_ARRAY_BUFFER` | `only_an_index_usage_selects_the_element_array_target` |
| 拡張 | `GL_ARB_buffer_storage` か `GL_EXT_buffer_storage` があれば `glBufferStorage`、どちらも無いか一覧を読めなければ `glBufferData` | `either_extension_offers_the_storage_function` |
| `glBufferStorage` の旗 | `MAP_READ` は read、`MAP_WRITE` は write。どちらかがあれば persistent、さらに coherent を求められれば coherent。`QUERY_RESOLVE` は dynamic-storage | `storage_flags_follow_the_usage`・`storage_flags_are_always_accepted_by_the_function` |
| `glBufferData` の使い方の値 | `MAP_READ` があれば `GL_STREAM_READ`、無ければ `GL_DYNAMIC_DRAW` | `without_the_extension_the_usage_value_depends_on_map_read` |
| `glBufferStorage` なしの coherent | 選ばずに `None` を返す | `coherent_is_refused_without_the_extension` |
| 対応付けの旗 | `MAP_READ` は read、`MAP_WRITE` は write。persistent と coherent は `glBufferStorage` を使うときだけ、上の行と同じ条件で足す。`MAP_WRITE` があって coherent でなければ flush-explicit を足す。flush-explicit は `glBufferStorage` が受けない旗なので、確保には渡さない | `map_flags_follow_the_usage` |
| 大きさ | `i32` に収まらなければ `None` | `a_size_must_fit_in_i32` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::buffer`。

## 確保と写しの GL の呼び出し

`crates/contract/src/backend_gl/gl.rs` の `Current` にある。どれも safe な関数で、失敗は `glGetError` にだけ出る。

| 関数 | 事実 | 試験（`backend_gl::gl::tests`） |
| ---- | ---- | ---- |
| `bind_buffer` | target へ束縛する。`None` は名前 0 で束縛を解く | `driver_buffers_are_allocated_without_contents_and_copied` |
| `allocate_buffer` | 中身のポインタに null を渡し、大きさだけを確保する。確保の方式は上の節の値による | 同上 |
| `copy_to_buffer` | `GL_COPY_READ_BUFFER` に束縛したバッファの先頭から、target に束縛したバッファへ写す | 同上 |
| `has_buffer_storage` | `glBufferStorage` の関数を持つか。持たないのに `glBufferStorage` の方式で確保すると、`allocate_buffer` は GL を呼ばずに `Err` を返す | `a_missing_storage_function_is_an_error_and_calls_no_gl_function` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::gl`。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-device](gl-device.md)
