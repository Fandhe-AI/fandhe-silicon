# GL の背後実装のテクスチャの view（TASK-2652）

GL の背後実装が、テクスチャの view を作って破棄する関数の所在と、模擬で確かめた動きを置く。
対応は TASK-2652（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 作成と破棄 | `crates/contract/src/backend_gl/device/textures.rs` の `GlDevice::create_view`・`destroy_view` | 同ファイル |
| view の値 | 同じファイルの `LiveTexture::views`。元のテクスチャの欄が、view の識別子ごとに、共通の検査 `resolve_texture_view`（[texture-view-descriptor](texture-view-descriptor.md)）が返した値を持つ。読むのは `GlDevice::view_value` | 同ファイル |
| view の型 | 共通の `TextureView`。元のテクスチャのハンドルを借用する | `crates/core/src/texture/view.rs` |
| GL の呼び出し | 無い。GL に view の物は無い | `a_view_is_a_range_of_its_texture_that_gl_does_not_know` |
| 使う所 | 束縛の組（[gl-bind-group](gl-bind-group.md)）が `view_value` を読む | `crates/contract/src/backend_gl/device/bind_groups.rs` の `bindable_view` |
| 作成と破棄を呼ぶ所 | 試験だけ。`Device::textures()` は `None` | `grep -rnE '\.(create\|destroy)_view\(' crates/contract/src/backend_gl` |

## 動き

試験は `backend_gl::device::textures::tests`。

| 事実 | 試験 |
| ---- | ---- |
| view は、aspect・形式・次元・mip の範囲・層の範囲を持つ。元のテクスチャの、確保したときの target と作ったときの値は、テクスチャの表から答える | `a_view_is_a_range_of_its_texture_that_gl_does_not_know` |
| 形式は、元のテクスチャの形式か、aspect を選んだときはその面の形式だけ。テクスチャを作るときに `view_formats` に並べた形式でも、違えば `InvalidArgument` | `a_view_has_the_format_of_its_texture_or_of_one_aspect` |
| 範囲・用途がテクスチャに合わない view は `InvalidArgument`。用途と次元に要る機能が足りない view は `CapabilityInsufficient`。機能は、引数で受けた答えで照らす | `a_view_the_texture_or_the_device_cannot_have_is_not_made` |
| 照らす順は、ロスト（`DeviceLost`）、テクスチャの device（`DeviceMismatch`）、表に在るテクスチャか（`InvalidArgument`）、記述子。段と層の数は、ハンドルではなく表のもの | `a_view_is_made_only_of_a_texture_the_device_holds` |
| 断ると、view は増えない | `a_view_the_texture_or_the_device_cannot_have_is_not_made` |
| 破棄した view と、元のテクスチャを破棄した view は、`view_value` が `InvalidArgument` で断る。破棄せずに落とした view は、元のテクスチャの破棄まで表に残る | `a_view_lasts_until_it_or_its_texture_is_destroyed` |
| この device の表に無い view の破棄は、何もしない | 同上 |
| 数は `texture_counts` の `views` が答える | 同上・`a_view_is_a_range_of_its_texture_that_gl_does_not_know` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device::textures`。

試験は模擬の口だけを使う。本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-texture-create](gl-texture-create.md)
- [gl-bind-group](gl-bind-group.md)
- [texture-view-descriptor](texture-view-descriptor.md)
