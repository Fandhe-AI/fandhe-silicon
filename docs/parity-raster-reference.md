# 点・線・三角形の塗る画素の CPU の参照の描画（TASK-2222）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2222。

## 所在

- 実装: `crates/core/src/parity/raster_reference.rs`
- 公開のパス: `fandhe_silicon_core::parity::raster_reference::…`（feature `test-support` と `graphics` の両方があるときだけ）
- 試験: `crates/core/tests/parity_raster_reference.rs`
- 使う型: ラスタライズの状態は [primitive-state-types](primitive-state-types.md)、画像を比べる関数は [pixel-parity-tool](pixel-parity-tool.md)

## 公開の名前

| 名前 | 内容 |
| ---- | ---- |
| `RasterInputs` | 描画先の幅と高さ・`PrimitiveState`・頂点の座標・インデックスの列・塗る色・消去の色 |
| `RasterIndices` | インデックスの列。`Uint16`・`Uint32` |
| `reference_raster(&RasterInputs)` | 描いた画像を、行優先の RGBA の `Vec<u8>` で返す |
| `RasterReferenceError` | 入力を拒む理由。8 値 |
| `MAX_RASTER_REFERENCE_SIZE` | 幅と高さの上限。4096 |

## 動き

- 頂点は描画先の画素の座標で受ける。左上が原点で、x は右向き、y は下向き、画素の中心は 0.5 の所
- 塗った画素は `color`、ほかは `clear`。重なった図形は見分けられない
- 図形の組み立て: `TriangleStrip` の `k` 番目は、`k` が偶数なら頂点 `k`・`k+1`・`k+2`、奇数なら `k+1`・`k`・`k+2`。余りの頂点は描かない
- リスタート: strip のトポロジーで、インデックスが形式の最大の値（`0xFFFF`・`0xFFFFFFFF`）のとき、そこで列を区切る
- 面の向き: `FrontFace::Ccw` は、画面で見て反時計回りの三角形が表。カリングは三角形だけに当てる
- 三角形は、中心が内側にある画素を塗る。線は始まりの画素を塗り、終わりの画素を塗らない。点は 1 画素を塗る

## 受ける入力

塗る画素が 1 つに決まる入力だけを受け、ほかは `Err` を返す。

| 対象 | 受ける形 | 外れたときの値 |
| ---- | -------- | -------------- |
| 描画先 | 幅と高さが 1 以上 4096 以下 | `SizeOutOfRange` |
| 状態 | `check_primitive_state` を通り、`Fill` で、`unclipped_depth` と `conservative` が `false` | `UnsupportedState` |
| strip のインデックスの形式 | `strip_index_format` が列の形式と一致する | `IndexFormatMismatch` |
| 頂点 | 有限で、描画先の中か縁の上（図形に使わない頂点も照らす） | `VertexOutOfRange` |
| インデックス | 頂点の数より小さい。strip でないトポロジーでは、最大の値も同じに扱う | `IndexOutOfRange` |
| 三角形 | 面積が 0 でなく、どの画素の中心も辺から 1/16 画素以上離れている（捨てる三角形も照らす） | `UndecidedTriangle` |
| 線 | 水平で左から右: 両端の x の小数の部分が 0.25・y の小数の部分が 0.5（両端で同じ y）。垂直で上から下: 両端の y の小数の部分が 0.25・x の小数の部分が 0.5（両端で同じ x） | `UndecidedLine` |
| 点 | 画素の中心 | `UndecidedPoint` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,graphics --test parity_raster_reference
cargo test -p fandhe-silicon-core --features test-support,graphics --doc parity::raster_reference
```

## 確かめ（2/2）

対象は 1/2 の squash `76fa426c888b2c5890615c5bd0f1d54cbe22fbc7`。

### 試験の件数

| コマンド | 終了コード | passed | failed | ignored |
| -------- | ---------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --test parity_raster_reference` | 0 | 15 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --doc parity::raster_reference` | 0 | 1 | 0 | 0 |

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### 依存と unsafe の差

1/2 の squash そのものの差（`c^..c`）で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 1/2 | `76fa426c` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 1/2 の squash を祖先に持つ main の push の run | `51727594094` |
| run の head | `e0c2a0a86ba6c6a8f07caafd74edda0912fb358c` |
| 結論 | success |
