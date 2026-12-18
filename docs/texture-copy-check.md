# テクスチャのコピーの検査（TASK-1947）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。TASK-1947。

## 形式の面ごとのブロックのバイト数（2/6）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture_format.rs` |
| 公開のパス | `fandhe_silicon_core::texture_format::TextureFormat::block_copy_size` |
| feature | 条件なし |

### 署名

```rust
pub fn block_copy_size(&self, aspect: TextureAspect) -> Option<u32>
```

- 選んだ面のブロック 1 つのバイト数を返す。形式の値と aspect だけで決まり、`Result` を返さず、panic しない。
- 形式が持たない面は `None`。
- 深度とステンシルを併せ持つ形式の `All` は `None`。`Depth24Plus` はどの aspect でも `None`。`Depth24PlusStencil8` の `DepthOnly` も `None`。
- 平面の形式（`NV12`・`P010`）は `Plane0`・`Plane1` だけが値を返し、`All`・`Plane2` は `None`。
- 近い形式の値には倒さない。
- `None` の例は関数の doctest が照らす。

## 配置の型と検査の関数（3/6）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture/copy_check.rs`・`crates/core/src/texture/copy_spec.rs` |
| 公開のパス | `fandhe_silicon_core::texture::…` |
| feature | 条件なし |

### 公開するもの

```rust
pub const COPY_BYTES_PER_ROW_ALIGNMENT: u32 = 256;
pub struct TextureDataLayout { pub offset: u64, pub bytes_per_row: Option<u32>, pub rows_per_image: Option<u32> }
pub fn validate_buffer_to_texture_copy(buffer_size: u64, buffer_usage: BufferUsage, layout: TextureDataLayout, dst: TextureCopySpec<&TextureDescriptor<'_>>, size: TextureExtent) -> Result<(), ContractError>
pub fn validate_texture_to_texture_copy(src: TextureCopySpec<&TextureDescriptor<'_>>, dst: TextureCopySpec<&TextureDescriptor<'_>>, same_texture: bool, size: TextureExtent) -> Result<(), ContractError>
```

- `TextureCopySpec` は公開の欄 `aspect` を持つ。`whole`・`new` は `All` で作り、欄を書き換えて変える。
- 2 つの関数は値だけを見る純粋関数で、確保はエラーの文字列だけ。
- バッファの大きさと用途、テクスチャの記述子、同じテクスチャかの別は、背後実装が作成時に記録した値を渡す（handle の値は読まない）。
- 用途・範囲・多平面・面・形式（texture 間は次元も）・サンプル数・ブロックの順に照らす（texture 間はさらに重なり）。バッファからの向きはさらに配置・offset・行ピッチ・バッファの大きさを照らす。
- 最初に外れた段で `ContractError::InvalidArgument` を返し、文字列に段の名前を載せる。
- バイト数の計算は `checked_*` で行い、あふれたときも `InvalidArgument`。
- 各関数の通る例と拒否する例は doctest が照らす。

## 面ごとのブロックのバイト数の試験（4/6）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験 | `crates/core/tests/texture_block_copy_size.rs` |
| feature | 条件なし |

### 確かめること

- `TextureFormat::all()` の全 118 形式（ASTC の 42 件を含む）と 6 つの `TextureAspect` のすべての組（708 組）で、`block_copy_size` の返り値を期待値と照らす。代表値だけにはしない。
- 期待値は試験の中の定数。1 形式 1 行で、ASTC も 1 件ずつ書く。
- 組の数（708）、値を返す組の数（123）、`None` の組の数（585）を試験で数えて固定する。

### 試験の関数

| 関数 | 照らすこと |
| ---- | ---------- |
| `block_copy_size_table_has_one_row_per_format` | 表の行数が `all()` の件数（118）と等しく、形式に重なりが無く、各形式がちょうど 1 行であること |
| `block_copy_size_matches_every_format_and_aspect` | 全 708 組の返り値が期待値と一致し、組の数と `Some`・`None` の数が固定の値であること |
| `block_copy_size_astc_rows_cover_all_blocks_and_channels` | 表の ASTC の行が `AstcBlock::all()` × `AstcChannel::all()` の 42 通りを重なり無く覆うこと |

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --test texture_block_copy_size
```

## コピーの検査の試験（5/6）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験 | `crates/core/tests/texture_copy_check.rs` |
| feature | 条件なし |

### 確かめること

- 基準の通る組から入力を 1 つだけ外すと、段ごとに `InvalidArgument` になる。バッファからの向きとテクスチャ間の向きの両方を照らす。
- 全部の条件を満たす組は通る。
- `whole`・`new` が作る aspect は、ハンドルの指定でも記述子の指定でも `All`。
- 検査を通った形式と aspect の組では、`block_copy_size` が `Some` を返す。
- 同じ入力で 2 回呼ぶと、結果が等しい。あふれる入力も panic せず拒む。
- offset は 4 とブロックのバイト数の両方の倍数に限る。この段で検査の関数をこの形に直した。

### 試験の関数

| 関数 | 照らすこと |
| ---- | ---------- |
| `buffer_to_texture_*` | バッファからの向きの各段（用途・範囲・多平面・面・形式・サンプル数・ブロック・配置・offset・行ピッチ・バッファの範囲・あふれ） |
| `texture_to_texture_*` | テクスチャ間の向きの通る組と、各段の拒否 |
| `whole_and_new_use_aspect_all` | 組み立ての口の aspect が `All` であること |
| `accepted_pairs_have_a_block_copy_size` | 通った組がブロックのバイト数を持つこと |
| `same_input_gives_same_result` | 同じ入力で同じ結果になること |

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --test texture_copy_check
```
