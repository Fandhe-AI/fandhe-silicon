# 描画パスの記述子の型（TASK-2251）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。TASK-2251。

## 所在

- 実装: `crates/core/src/graphics/render_pass_desc.rs`
- 検査の実装: `crates/core/src/graphics/render_pass_check.rs`
- 中身の台帳の実装: `crates/core/src/graphics/attachment_contents.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{LoadOp, StoreOp, Operations, Color, AttachmentSource, ColorAttachment, DepthAttachment, StencilAttachment, RenderPassTimestampWrites, RenderPassDescriptor}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## 型

値は検査せずに保持する。

| 型 | 中身 |
| -- | ---- |
| `LoadOp<V>` | `Clear(V)`・`Load`・`DontCare`。`#[non_exhaustive]`。既定は `Clear(V::default())` |
| `StoreOp` | `Store`・`Discard`。`#[non_exhaustive]`。既定は `Store` |
| `Operations<V>` | `load`・`store` の公開の欄。既定は両方の既定 |
| `Color` | `r`・`g`・`b`・`a` の `f64` の公開の欄。既定は全部 0 |
| `AttachmentSource<'a>` | `RenderTarget(&RenderTargetHandle)`・`TextureView(&TextureView)`。`#[non_exhaustive]` |
| `ColorAttachment<'a>` | `source`・`depth_slice`・`resolve_target`・`ops`。`new(source)` は `depth_slice` と `resolve_target` が `None`、`ops` が既定 |
| `DepthAttachment<'a>` | `source`・`depth_ops`。`new(source)` は `depth_ops` が `Some` の既定 |
| `StencilAttachment<'a>` | `source`・`stencil_ops`。`new(source)` は `stencil_ops` が `Some` の既定 |
| `RenderPassTimestampWrites<'a>` | `query_set`・`beginning_index`・`end_index`。`new(query_set)` は添字が両方 `None` |
| `RenderPassDescriptor<'a>` | `color_attachments`・`depth_attachment`・`stencil_attachment`・`occlusion_query_set`・`timestamp_writes`・`view_mask`。`new(color_attachments)` は残りが `None` |

- `ColorAttachment` から `RenderPassDescriptor` までの 5 型は `#[non_exhaustive]` で、外の crate は `new` で作る。
- `LoadOp`・`StoreOp`・`Operations`・`Color` は `Debug`・`Clone`・`Copy`・`PartialEq`。handle を借りる型は `Debug`・`Clone`・`Copy`。

## 検査

`check_render_pass_descriptor(desc, limits, facts)` は、記述子の値を照らし、通れば `CheckedRenderPass` を返す。GPU にも device にも触れない。

- 公開のパス: `fandhe_silicon_core::graphics::{check_render_pass_descriptor, AttachmentResource, AttachmentRole, AttachmentFacts, RenderPassLimits, DepthStencilPlacement, CheckedRenderPass}`
- `facts` は呼ぶ側が渡す関数で、添付の欄の役割と対象を受け、`AttachmentFacts`（画像の鍵・形式・次元・用途・大きさ・mip・層・サンプル数・解決の可否）を返す。
- 呼ぶ順は、色（枠の順）、深度、ステンシル、解決先（枠の順）で、置いた添付ごとに 1 回。`None` の枠は呼ばない。`Err` はそのまま返し、以後は呼ばない。
- 上限は `RenderPassLimits`（色の添付の並びの長さと、色の添付の 1 サンプルあたりのバイト数の合計）。
- ロスト・別の device・表に無い handle と、`view_mask` の能力と上限は、呼ぶ側が先に照らす。

### 拒む場合

拒否は `InvalidArgument` で、当たる場合が複数あるときは下の表の上の行の 1 件だけを返す。文言は次の字句で始まる。

| 条件 | メッセージの先頭 |
| -------- | -------- |
| 色の添付の並び（空きの枠を含む）が上限より長い。`facts` は呼ばない | `too many color attachments` |
| 色と解決先の形式に色の面が無い。深度の欄の形式に深度の面が無い。ステンシルの欄の形式にステンシルの面が無い | `attachment format does not have the required aspect` |
| 描画先の用途を申告していない | `attachment does not declare the render attachment usage` |
| mip の数が 1 でない | `attachment view must have exactly one mip level` |
| `view_mask` が 0（`check_view_mask` の拒否） | `view mask must not be zero` |
| `view_mask` が無いのに層の数が 1 でない。`view_mask` があるのに 2 次元でない、層の数が最上位の view の位置 + 1 より小さい、最初の層と層の数の和が `u32` を超える | `attachment layer count does not match the render pass` |
| 3 次元の色の添付に `depth_slice` が無いか奥行き以上。3 次元でない添付に `depth_slice` がある。深度・ステンシル・解決先が 3 次元 | `depth_slice does not match the attachment` |
| 色も深度もステンシルも置いていない | `render pass has no attachment` |
| 色・深度・ステンシルの幅・高さ・サンプル数がそろわないか、0 がある | `attachments must have the same size and sample count` |
| 同じ画像の同じ mip で層（3 次元は `depth_slice`）が重なる。解決先も比べる。深度の欄とステンシルの欄の組は比べない | `attachments overlap` |
| 色の添付の形式の 1 画素のバイト数の合計が上限を超える | `color attachment bytes per sample exceed the limit` |
| 解決元が 1 サンプルか解決できない形式。解決先が 1 サンプルでない、形式か大きさが違う、解決元と同じ画像 | `resolve target does not match the color attachment` |
| 深度の `Clear` の値が 0 以上 1 以下でない（NaN を含む） | `depth clear value must be within 0..=1` |
| 遮蔽の問合せの組の種類が `Occlusion` でない | `occlusion query set must have the occlusion type` |
| タイムスタンプの組の種類が `Timestamp` でない、添字が両方無い、2 つの添字が同じ、添字が個数以上 | `timestamp writes are not valid` |

### 結果の値

| 読む口 | 値 |
| ------ | -- |
| `width()`・`height()`・`sample_count()` | 置いた色・深度・ステンシルに共通する、`AttachmentFacts` の同名の欄の値 |
| `stores_and_resolves()` | 解決先があり `store` が `Store` の色の添付があれば `true` |
| `depth_stencil_placement()` | 深度の欄とステンシルの欄の関係を 4 値で返す（次の箇条書き） |
| `content_uses()` | 添付の面への操作の並び（節「中身の台帳」） |

`DepthStencilPlacement` の値は次のとおり。

- `NotPaired`: `depth_attachment` と `stencil_attachment` がそろって置かれてはいない。
- `Shared`: 2 つの `resource`・`base_mip_level`・`base_array_layer`・`array_layer_count` が一致し、`depth_ops` と `stencil_ops` がどちらも `Some` か、どちらも `None`。
- `SharedMixed`: 同じ 4 つの欄が一致し、`depth_ops` と `stencil_ops` の片方だけが `Some`。
- `Separate`: 4 つの欄のどれかが一致しない。

`stores_and_resolves` と `depth_stencil_placement` に能力が要るかは、この関数は照らさない。

## 中身の台帳

`AttachmentContents` は、添付の面ごとに中身があるかを覚え、投入の前に 0 で埋める面を答える。GPU にも device にも触れず、埋める処理は呼ぶ側が行う。

- 公開のパス: `fandhe_silicon_core::graphics::{AttachmentAspect, AttachmentSubresource, AttachmentContentUse, AttachmentShape, ContentFill, AttachmentContents, PlannedContents}`
- 面の鍵 `AttachmentSubresource` は、画像の鍵・面の種類（`Color`・`Depth`・`Stencil`）・mip の番号・層の番号（3 次元では奥行きの中の位置）の組。`new` で作る。順はこの欄の順で比べる。
- `register(resource, shape)` は、全部の面の中身が無い状態で画像を登録する。`shape` は `AttachmentShape::new(形式, 次元, 大きさ, mip の数)` で、値は照らさない。登録がある鍵をもう一度渡すと `InvalidArgument` で、状態は変わらない。
- `release(resource)` は画像の登録と面の状態を消す。登録の無い鍵では何もしない。

### 操作と計画

| 操作 | 中身が無い面 | 中身がある面 | 後の `is_defined` |
| ---- | ------------ | ------------ | ----------------- |
| `Read` | 埋める | 埋めない | `true` |
| `WritePart` | 埋める | 埋めない | `true` |
| `WriteAll` | 埋めない | 埋めない | `true` |
| `Discard` | 埋めない | 埋めない | `false` |

- `plan(uses)` は、投入する順に並べた操作を先頭から処理する。同じ並びの中では、前の操作の後の状態を使う。台帳は変えない。
- `PlannedContents::fills()` は、埋める面と、その操作の `uses` の中の位置（`use_index`）を `uses` の順で返す。呼ぶ側は、その操作の直前の時点で埋めが効くようにする。
- `PlannedContents::commit()` は、計算した後の状態を台帳に入れる。投入できたときだけ呼ぶ。呼ばずに捨てれば台帳は変わらない。
- `is_defined` と `plan` は、次のとき `InvalidArgument` を返す。登録の無い画像、形式が持たない面、mip の数以上の mip、その mip の層の数以上の層。`plan` が拒んだときも台帳は変わらない。
- 3 次元の層の数は mip ごとに半分になり、下限は 1（奥行き 0 は層が無い）。

### `content_uses` の並び

| 時点 | 場合 | 操作 |
| ---- | ---- | ---- |
| 開始 | `Load`、`depth_ops`・`stencil_ops` が `None` | `Read` |
| 開始 | `Clear`・`DontCare` | `WriteAll` |
| 終わり | 解決先 | `WriteAll` |
| 終わり | 色・深度・ステンシルの `Discard` | `Discard` |
| 終わり | `Store`、操作の欄が `None` | なし |

- `DontCare` を `WriteAll` と数えるのは、パスを実行する側が開始で面の全体に値を書くことを前提にする。書かずに始める側は、この並びを `plan` に渡してはならない（描かれなかった画素が、中身のある面として数えられる）。この crate は、書いたかどうかを確かめない。
- 並びは、全部の添付の開始の操作、解決先の `WriteAll`、`Discard` の順。それぞれ色（枠の順）・深度・ステンシルの順で、解決先は枠の順。
- 面の種類は欄の役割で決まる。深度の欄とステンシルの欄の片方だけを置くと、もう片方の面の操作は出ない。
- `view_mask` が無いときの層は 1 枚（3 次元の色は `depth_slice`、ほかは `base_array_layer`）。
- `view_mask` があるときは、`WriteAll` が立っている view の層だけ、`Read` と `Discard` が 0 から最上位の view までの層。どれも `base_array_layer` を足し、小さい順に並ぶ。

## 外の crate からの試験

`crates/core/tests/graphics_render_pass_desc.rs`（feature `graphics`）が、公開のパスだけを使い、期待をリテラルで書いて、既定値・`new` が埋める値・欄を書き換えた記述子の読み戻し・`DontCare` を照らす。

`crates/core/tests/graphics_render_pass_check.rs`（feature `graphics`）が、拒む場合と通る境・複数に当たるときの順・`facts` の呼ばれ方・`u32::MAX` の値・結果の値を照らす。

`crates/core/tests/graphics_attachment_contents.rs`（feature `graphics`）が、操作ごとの前後の状態、`commit` しない計画、拒む面、`release`、`content_uses` の並びと層を照らし、面 3 つと操作 4 種の長さ 4 までの全部の並びで台帳の答えを状態を持たない式と比べる。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_render_pass_desc
cargo test -p fandhe-silicon-core --features graphics --doc render_pass_desc
cargo test -p fandhe-silicon-core --features graphics --test graphics_render_pass_check
cargo test -p fandhe-silicon-core --features graphics --doc render_pass_check
cargo test -p fandhe-silicon-core --features graphics --test graphics_attachment_contents
cargo test -p fandhe-silicon-core --features graphics --doc attachment_contents
```

## 完了の条件の確かめ（TASK-2251 の 4/4）

main の `1c87f731` で測った結果。この段はコードと試験を変えない。

### squash

| 段 | PR | squash | 足した `#[test]` |
| -- | -- | ------ | ---------------- |
| 1/4 | #22799 | `868a7d8e` | 5 |
| 2/4 | #22853 | `8662b072` | 21 |
| 3/4 | #22863 | `e3bde0d7` | 18 |

### 公開の名前

どれも `fandhe_silicon_core::graphics::…`（feature `graphics`）から使う。置き場は `crates/core/src/graphics/` の下のファイル。

| 段 | ファイル | 名前 |
| -- | -------- | ---- |
| 1/4 | `render_pass_desc.rs` | `LoadOp`・`StoreOp`・`Operations`・`Color`・`AttachmentSource`・`ColorAttachment`・`DepthAttachment`・`StencilAttachment`・`RenderPassTimestampWrites`・`RenderPassDescriptor` |
| 2/4 | `render_pass_check.rs` | `check_render_pass_descriptor`・`AttachmentResource`・`AttachmentRole`・`AttachmentFacts`・`RenderPassLimits`・`DepthStencilPlacement`・`CheckedRenderPass` |
| 3/4 | `attachment_contents.rs` | `AttachmentAspect`・`AttachmentSubresource`・`AttachmentContentUse`・`AttachmentShape`・`ContentFill`・`AttachmentContents`・`PlannedContents` |

3/4 は、`CheckedRenderPass` に読む口 `content_uses`（`render_pass_check.rs`）も足す。

### 試験の件数

| コマンド（先頭の `cargo test -p fandhe-silicon-core --features graphics` は省く） | passed / failed / ignored |
| ---- | ---- |
| `--test graphics_render_pass_desc` | 5 / 0 / 0 |
| `--test graphics_render_pass_check` | 21 / 0 / 0 |
| `--test graphics_attachment_contents` | 18 / 0 / 0 |
| `--doc graphics::render_pass_desc::`（`compile_fail` 1 を含む） | 2 / 0 / 0 |
| `--doc graphics::render_pass_check::` | 2 / 0 / 0 |
| `--doc graphics::attachment_contents::` | 1 / 0 / 0 |

節「確かめ方」の `--doc render_pass_desc` は部分一致なので、`check_render_pass_descriptor` の例 2 本も流れ、合わせて 4 本になる。

### feature なし

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core` | 成功。上の 3 つの試験のファイルは流れない |
| `cargo test -p fandhe-silicon-core --test graphics_render_pass_desc` | 終了コード 101。target が feature `graphics` を要るというエラー |

### 増減

1/4〜3/4 の squash ごとに、親との差を測った。

| 項目 | 測ったコマンド | 結果 |
| ---- | -------------- | ---- |
| `unsafe` | `git diff -U0 <squash>^ <squash> -- crates` の足し引きの行で `unsafe` を含むもの | 3 つとも 0 |
| `#[ignore]` | 同じ差の足し引きの行で、行頭が `#[ignore` のもの | 3 つとも 0 |
| 依存 | `git diff <squash>^ <squash> -- '*.toml' '*.lock'` | 外部の依存と feature の追加は 0。差は `crates/core/Cargo.toml` の `[[test]]` の登録 1 件ずつだけ |

### CI

| 欄 | 値 |
| -- | -- |
| run | `ci.yml` の `51085731230` |
| head | `e3bde0d7ab4ce794c7182788822a5c1ba8e2f57d`（3/4 の squash） |
| event・branch | `push`・`main` |
| 結論 | `success`（`PR title` の job だけ `skipped`、ほかの job は `success`） |
| 確かめたコマンド | `gh run view 51085731230 --json status,conclusion,headSha,event,headBranch,jobs` |
