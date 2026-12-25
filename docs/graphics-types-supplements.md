# 描画の公開の型と操作の trait の今の値の補い（TASK-837）

[graphics-types.md](graphics-types.md) の「今の値」の後にある補いの節を、1 ファイルの大きさの上限のために主題で分けて移した。節の本文は原文のまま。本文の「上の節」は graphics-types.md の各節を指す。

## 今の値の補い

照らした commit は `c866522`。上の節の値は記録の時点のままで、書き換えない。今の値は次のとおり（コードの事実だけ）。`destroy_offscreen_target` の所在は [texture-view-destroy-copy](texture-view-destroy-copy.md)（TASK-372）。

### `crates/core/src/graphics.rs` の所在

| 頁の行 | 頁の値 | 今の値 |
| ------ | ------ | ------ |
| `:26`〜`:30`（型の表） | `PixelFormat :27`・`DepthFormat :48`・`CompareFunction :67`・`DepthConfig :89`・`RenderEncoder :132` | `:29`・`:50`・`:102`・`:124`・`:167` |
| `:38` | `pub trait GraphicsOps` は `:202`、操作は 10 個 | `:237`、操作は 11 個 |
| `:40`（操作の一覧） | 10 個 | 上の 10 個に `destroy_offscreen_target` が加わる（`create_offscreen_target_with_depth` の次。`:293`） |
| `:161`（4/4 の表の 1） | `GraphicsOps` の 10 操作が `:204`〜`:283` | 11 操作が `:239`〜`:341` |

### doctest の行

| 頁の行 | 頁の値 | 今の値 |
| ------ | ------ | ------ |
| `:48`〜`:50` | `PixelFormat` line 15・`DepthFormat` line 38・`CompareFunction` line 55 | line 17・line 40・line 90 |
| `:51` | `DepthConfig` line 78 | line 113 |
| `:52`〜`:54`・`:162` | `RenderEncoder` line 105・line 119・line 126 | line 140・line 154・line 161 |
| `:55` | `GraphicsOps` line 196 | line 231 |
| `:56`・`:163` | `GraphicsOps::submit_render` line 269 | line 327 |
| 追加 | 頁に無い | `GraphicsOps::destroy_offscreen_target` に通常の doctest（line 275）と `compile_fail`（line 285）が 1 件ずつ |

### 件数

| 頁の行 | 頁の値 | 今の値 |
| ------ | ------ | ------ |
| `:64`・`:162` | `--doc graphics` は通常 3 件・`compile_fail` 6 件（計 9 件） | 通常 11 件・`compile_fail` 7 件（計 18 件。`graphics/target_check.rs` などの doctest も同じ絞りに入る）。すべて `ok` |
| `:166` | `stub_device_graphics` 13 件・`device_trait_shape` 7 件・`stub_device` の `--lib` 7 件 | 13 件・8 件・27 件 |
| `:164` | `public_items_total=10388` | `public_items_total=14693`（`documents=10`・`wgpu_type_refs_total=0`・`wgpu_other_refs_total=0`） |
| `:169` | `lib.rs:31` は `#![forbid(unsafe_code)]` | `crates/core/src/lib.rs:39` |

`:162` の `render_target` の `compile_fail` 2 件（line 21・line 28）と、`:165` の `core_features=5 forwarded=5 forward_violations=0` は今も同じ。

その後 `crates/core/src/graphics/surface.rs`（TASK-654）の doctest が 4 本（通常 2・`compile_fail` 2）加わり、`52f4438` では `--doc graphics` は通常 13 件・`compile_fail` 9 件（計 22 件）。すべて `ok`。

### 操作の数

| 頁の行 | 頁の値 | 今の値 |
| ------ | ------ | ------ |
| `:82` | `StubGraphics` の 10 操作 | 11 操作（`destroy_offscreen_target` は `crates/core/src/stub_device.rs:766`）。表に無い 11 個目の振る舞いは [texture-view-destroy-copy](texture-view-destroy-copy.md) |
| `:132`・`:136` | `FixedGraphics` が 10 操作を実装 | 11 操作（`crates/core/tests/graphics_types.rs:4` と同じ） |

### スクリプトの行

| 頁の行 | 頁の値 | 今の値 |
| ------ | ------ | ------ |
| `:124` | `scripts/build-profiles.sh:93`〜`:94`（core の `graphics` だけの組） | `:96`〜`:97` |
| `:125` | `scripts/build-profiles.sh:95`〜`:96`（`test-support,graphics` の組） | `:98`〜`:99` |
| `:126` | `scripts/build-profiles.sh:32`〜`:33`（契約の crate の組） | 組の一覧は `:33`〜`:37`、ビルドの呼び出しは `:81`〜`:85` |
| `:127` | `scripts/wasm-verify.sh:39` | `:41` |
| `:128` | `scripts/public-api-check.sh:307` | `:307`（変わらない） |

## 今の値の補い（base 8deff9f）

上の「今の値」「今の値の補い」の表は記録の時点の値で、書き換えない。今の値は次のとおり（コードの事実だけ）。TASK-837 のポインタ。

### `crates/core/src/graphics.rs` の所在

数えたコマンドは `grep -n 'pub enum PixelFormat\|pub enum DepthFormat\|pub enum CompareFunction\|pub struct DepthConfig\|pub struct RenderEncoder\|pub trait GraphicsOps' crates/core/src/graphics.rs` と、`GraphicsOps` の本体の `    fn ` の行（`grep -n '^    fn ' crates/core/src/graphics.rs` の `:490` 以降）。

| 項目 | 今の値 |
| ---- | ------ |
| 型の行 | `PixelFormat :31`・`DepthFormat :52`・`CompareFunction :104`・`DepthConfig :126`・`RenderEncoder :169` |
| `pub trait GraphicsOps` | `:490` |
| 操作の数 | 19 個（`fn` の行は `:492`〜`:666`） |
| `destroy_offscreen_target` | `:546` |
| `submit_render` | `:659` |
| 状態を設定する 8 操作 | `set_pipeline :579`・`set_vertex_buffer :586`・`set_index_buffer :596`・`set_immediates :606`・`set_viewport :623`・`set_scissor_rect :630`・`set_blend_constant :637`・`set_stencil_reference :644` |

### doctest の行と件数

数えたコマンドは `cargo test -p fandhe-silicon-core --features graphics,test-support --doc graphics`。すべて `ok`。

| 項目 | 今の値 |
| ---- | ------ |
| 件数 | 通常 22 件・`compile_fail` 22 件（計 44 件）。`graphics/` 以下の `draw_range.rs`・`pass_state.rs`・`surface.rs`・`target_check.rs` の doctest も同じ絞りに入る |
| 型の `compile_fail` | `PixelFormat` line 19・`DepthFormat` line 42・`CompareFunction` line 92・`RenderEncoder` line 156・line 163 |
| 通常の doctest | `DepthConfig` line 115・`RenderEncoder` line 142・`GraphicsOps` line 233・`GraphicsOps::destroy_offscreen_target` line 528 |
| `GraphicsOps` の `compile_fail,E0046` | 8 本（line 245・276・307・338・369・400・431・462） |
| 操作の `compile_fail,E0382` | `GraphicsOps::destroy_offscreen_target` line 538・`GraphicsOps::submit_render` line 652 |
| `Default` を持たない型の `compile_fail,E0277` | 4 本（`pass_state.rs` の `Viewport` line 18・`ScissorRect` line 51、`draw_range.rs` の `DrawRange` line 19・`IndexedDrawRange` line 52） |

### 操作の数と試験の件数

| 頁の行 | 頁の値 | 今の値 |
| ------ | ------ | ------ |
| 操作の数 | `GraphicsOps` は 11 操作 | 19 操作（上の 11 個に、状態を設定する 8 操作が加わる。8 操作は [render-pass-types.md](render-pass-types.md)・TASK-838） |
| `StubGraphics` | 11 操作 | `impl GraphicsOps for StubGraphics` は `crates/core/src/stub_device.rs:781`、操作は 19 個。`destroy_offscreen_target` は `:826`、`submit_render` は `:977` |
| `FixedGraphics` | 11 操作 | `crates/core/tests/graphics_types.rs:21` の `impl GraphicsOps for FixedGraphics`、操作は 19 個 |
| `stub_device_graphics` | 13 件 | 13 件（`--test stub_device_graphics`） |
| `device_trait_shape` | 8 件 | 8 件（`--test device_trait_shape`） |
| `graphics_types` | 4 件 | 4 件（`--test graphics_types`） |
| `stub_device` の `--lib` | 27 件 | 43 件（`--features test-support,graphics --lib stub_device`） |
| `crates/core/src/lib.rs` | `:39` | `:39` |

数えたコマンドは、`awk` で `stub_device.rs:781` と `graphics_types.rs:21` の `impl` の本体の `    fn ` の行を数えたもの、`cargo test -p fandhe-silicon-core --features test-support,graphics --test <名前>`、`grep -n 'forbid(unsafe_code)' crates/core/src/lib.rs`。

## 描画パスの状態の操作の型の試験の補い

状態を設定する 8 操作を足した後に加わった試験の名前・所在・確かめ方（TASK-838 のポインタ）。

| 試験 | 所在 | 確かめること |
| ---- | ---- | ------------ |
| `GraphicsOps` の `compile_fail,E0046` 8 本 | `crates/core/src/graphics.rs` の `GraphicsOps` の rustdoc（line 245〜462） | 状態を設定する 8 操作のうち 1 つを欠く実装が、操作の欠けで通らない |
| `Default` を持たない 4 型の `compile_fail,E0277` | `crates/core/src/graphics/pass_state.rs`（`Viewport`・`ScissorRect`）、`crates/core/src/graphics/draw_range.rs`（`DrawRange`・`IndexedDrawRange`） | `T: Default` を求める関数に型を渡すコードが通らない |
| `pass_state_ops_reject_encoder_of_another_device` | `crates/core/tests/graphics_pass_stub.rs` | 別の device で作った記録先を渡すと、8 操作すべてが `DeviceMismatch` を返し、記録先は持ち主の device で使い続けられる |

```text
cargo test -p fandhe-silicon-core --features graphics,test-support --doc graphics
cargo test -p fandhe-silicon-core --features graphics,test-support --test graphics_pass_stub
```

`graphics_pass_stub` は `6 passed; 0 failed; 0 ignored`。

## 今の値の補い（base 2f36d3d）

上の節の表と文は記録時点の値で、書き換えていない。今の値は次のとおり（実行環境は GPU なしの Linux）。

記録の値は、直前の「今の値の補い（base 8deff9f）」の値。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| `graphics.rs` の所在・型の行 | `PixelFormat :31`・`DepthFormat :52`・`CompareFunction :104`・`DepthConfig :126`・`RenderEncoder :169` → `:32`・`:53`・`:105`・`:127`・`:170` | `grep -n 'pub enum PixelFormat\|pub enum DepthFormat\|pub enum CompareFunction\|pub struct DepthConfig\|pub struct RenderEncoder' crates/core/src/graphics.rs` |
| 同・`pub trait GraphicsOps` | `:490` → `:808` | `grep -n 'pub trait GraphicsOps' crates/core/src/graphics.rs` |
| 同・操作の数 | 19 個（`fn` の行は `:492`〜`:666`）→ 23 個（`:810`〜`:1028`）。足されたのは mesh shader の描画の 4 操作 `draw_mesh_tasks`（`:978`）・`draw_mesh_tasks_indirect`（`:985`）・`multi_draw_mesh_tasks_indirect`（`:993`）・`multi_draw_mesh_tasks_indirect_count`（`:1002`）で、操作の型は [draw-ops-types.md](draw-ops-types.md)（TASK-839） | `awk '/pub trait GraphicsOps/{f=1} f && /^    fn /{print NR": "$0}' crates/core/src/graphics.rs` |
| 同・`destroy_offscreen_target` / `submit_render` | `:546` / `:659` → `:864` / `:1021` | 上と同じ |
| 同・状態を設定する 8 操作 | `set_pipeline :579`・`set_vertex_buffer :586`・`set_index_buffer :596`・`set_immediates :606`・`set_viewport :623`・`set_scissor_rect :630`・`set_blend_constant :637`・`set_stencil_reference :644` → `:897`・`:904`・`:914`・`:924`・`:941`・`:948`・`:955`・`:962` | 上と同じ |
| doctest の件数 | 通常 22 件・`compile_fail` 22 件（計 44 件）→ 通常 27 件・`compile_fail` 26 件（計 53 件）。通常が 5 件、`compile_fail` が 4 件増えた。すべて `ok` | `cargo test -p fandhe-silicon-core --features graphics,test-support --doc graphics` |
| 型の `compile_fail` の行 | `PixelFormat` line 19・`DepthFormat` line 42・`CompareFunction` line 92・`RenderEncoder` line 156・line 163 → line 20・43・93・157・164 | 上と同じ |
| 通常の doctest の行 | `DepthConfig` line 115・`RenderEncoder` line 142・`GraphicsOps` line 233・`destroy_offscreen_target` line 528 → line 116・143・234・846。ほかに `GraphicsOps` の mesh shader の描画の通る例 4 本（line 562・633・704・775。各 1 操作だけを足した実装がコンパイルに通る）が加わった | 上と同じ |
| `GraphicsOps` の `compile_fail,E0046` | 8 本（line 245〜462）→ 12 本（line 247・282・317・352・387・422・457・492・527・598・669・740）。mesh shader の描画の 4 操作の分が 527・598・669・740 | `grep -n 'compile_fail,E0046' crates/core/src/graphics.rs` |
| 操作の `compile_fail,E0382` | `destroy_offscreen_target` line 538・`submit_render` line 652 → line 856・1014 | `grep -n 'compile_fail,E0382' crates/core/src/graphics.rs` |
| `StubGraphics` | `impl GraphicsOps for StubGraphics` は `stub_device.rs:781`、操作は 19 個、`destroy_offscreen_target` は `:826`、`submit_render` は `:977` → `:782`、23 個、`:827`、`:1029` | `grep -n 'impl GraphicsOps for' crates/core/src/stub_device.rs`、`awk` で `impl` の本体の `    fn ` の行を数える |
| `FixedGraphics` | `graphics_types.rs:21`、操作は 19 個 → `:21` のまま、23 個 | `awk '/impl GraphicsOps for FixedGraphics/{f=1;next} f && /^}/{exit} f && /^    fn /{c++} END{print c}' crates/core/tests/graphics_types.rs` |
| `stub_device` の `--lib` | 43 件 → 47 件 | `cargo test -p fandhe-silicon-core --features test-support,graphics --lib stub_device` |
| 描画パスの状態の操作の型の試験の補いの `GraphicsOps` の `compile_fail,E0046` | 8 本（line 245〜462）→ 12 本（line 247〜740）。状態を設定する 8 操作の分は line 247〜492 の 8 本 | `grep -n 'compile_fail,E0046' crates/core/src/graphics.rs` |
| 変わらない値 | `stub_device_graphics` 13 件・`device_trait_shape` 8 件・`graphics_types` 4 件・`graphics_pass_stub` 6 件・`crates/core/src/lib.rs` の `:39`・`Default` を持たない型の `compile_fail,E0277` 4 本（`pass_state.rs` line 18・51、`draw_range.rs` line 19・52） | `cargo test -p fandhe-silicon-core --features test-support,graphics --test <名前>`、`grep -n 'forbid(unsafe_code)' crates/core/src/lib.rs` |

試験の所在（mesh shader の描画の 4 操作に足した分。TASK-839 のポインタ。詳細は [draw-ops-types.md](draw-ops-types.md)）は次のとおり。

| 試験 | 所在 | 本数・確かめること |
| ---- | ---- | ------------------ |
| mesh shader の描画の通る例 | `crates/core/src/graphics.rs` の `GraphicsOps` の rustdoc（line 562・633・704・775） | doctest 4 本（通常）。各 `compile_fail,E0046` の例に、欠けた 1 操作だけを足すとコンパイルが通る |
| `graphics_ops_doctest_shape` | `crates/core/tests/graphics_ops_doctest_shape.rs`（`Cargo.toml` の `[[test]]`、`required-features = ["graphics"]`） | 1 本（`each_e0046_example_lacks_exactly_one_operation`）。`GraphicsOps` の操作が 28 個で、局所の実装を持つ `compile_fail,E0046` の例が 17 本、各例が trait の全操作から異なる 1 操作だけを除いた集合であること、mesh shader の 4 操作それぞれに例があることを、ソースの文字列から確かめる |
| `FixedGraphics` の mesh shader の呼び出し | `crates/core/tests/graphics_types.rs` の `graphics_ops_is_implementable_and_object_safe`（293〜299 行目） | 4 操作の呼び出しが固定で `Ok(())`。`graphics_types` は 4 本のまま |

```text
cargo test -p fandhe-silicon-core --features graphics,test-support --doc graphics
cargo test -p fandhe-silicon-core --features graphics --test graphics_ops_doctest_shape
cargo test -p fandhe-silicon-core --features graphics --test graphics_types
```

## 今の値の補い（`backend-metal,fault-injection` の組を足した後）

上の表と文は記録時点の値で、書き換えていない。`scripts/build-profiles.sh` の `NATIVE_SETS` に 1 組が加わり、core の組の行が 1 行ずれた。

| 表の行 | 記録の値 → 今の値 | 測ったコマンド |
| ------ | ----------------- | -------------- |
| 「スクリプトの行」の表の `:124`（core の `graphics` だけの組） | `:96`〜`:97` → `:99`〜`:100` | `grep -n 'features graphics' scripts/build-profiles.sh` |
| 同じ表の `:125`（`test-support,graphics` の組） | `:98`〜`:99` → `:101`〜`:102` | `grep -n 'features test-support,graphics' scripts/build-profiles.sh` |
| 同じ表の `:126`（契約の crate の組） | 組の一覧は `:33`〜`:37` → 一覧は `:34`〜`:53`（`graphics` を含む組は `:36`・`:37`）、ビルドの呼び出しは `:81`〜`:85` → `:80`〜`:85` | `sed -n 34,53p scripts/build-profiles.sh`、`grep -n 'cargo build -p "${PKG}"' scripts/build-profiles.sh` |

## 今の値の補い（base 78c172a）

記録時点の表と既存の節は書き換えない。以下は base `78c172a` に TASK-2961 の 3/4 を当てた後の値（実行環境は GPU なしの Linux）。所在は [capability-requirements](capability-requirements.md)。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「今の値の補い（base 2f36d3d）」の `graphics_ops_doctest_shape` の行（操作が 23 個） | 23 個 → 必須の操作が 23 個、既定の本体を持つ操作が 2 個（`create_render_pipeline_with_requirements`・`create_render_pipeline_with_depth_and_requirements`）。`compile_fail,E0046` の例は 12 本のまま | `cargo test -p fandhe-silicon-core --features graphics --test graphics_ops_doctest_shape` |
| 「device の口と試験用の device（2/4）」の `draw`・`draw_ex` の行（何もせず `Unsupported`） | 要求の列が空の印では同じ。要求の列を持つ印では、照らしの後に列を当て、満たさなければ `CapabilityInsufficient` | `cargo test -p fandhe-silicon-core --features test-support,graphics --test graphics_pipeline_requirements` |
| 「今の値の補い（base 2f36d3d）」の `graphics_types` の本数（4 本） | 4 本 → 7 本 | `cargo test -p fandhe-silicon-core --features graphics --test graphics_types` |

## 描画の記録先の破棄の hook（TASK-872）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-872。ポインタのみ）。

`RenderEncoder` は、破棄されると `Drop` で背後実装の hook の `close` に自分の識別子を渡す。hook の trait と持ち方は `CommandEncoder` と同じ物を使う（`crates/core/src/execution/submit.rs` の `__BackendSharedEncoderCloser`・`EncoderCloser`）。

| 項目 | 事実 |
| ---- | ---- |
| `__backend_new_shared(generation, id, device_id, closer)` | hook を持つ記録先を作る。`closer` は `Arc<dyn __BackendSharedEncoderCloser>` |
| `__backend_disarm_closer(&mut self)` | hook を外す。外した後の破棄では `close` を呼ばない |
| `__backend_new`・`__backend_new_rejected` | hook を持たない記録先を作る。破棄では何も呼ばない |
| `submit_render` に渡した記録先 | 値で渡るので、渡した先で破棄されるときに `close` が呼ばれる |
| 識別子 | hook に渡るのは識別子だけ。`CommandEncoder` と同じ値の識別子が出る背後実装は、型ごとに別の hook を渡す |
| `Debug` | 欄の名前と値を出し、hook は出さない（末尾が `..`） |
| `StubDevice` | 記録先が使う描画先の表 `RecordedTargets` が hook を兼ね、記録先を捨てたときと `submit_render` に渡したときに、その記録先の分だけを消す |
| `ScopedDevice`・`ValidationLayer` | 中の device が返した記録先をそのまま返す |

| 試験 | 確かめること |
| ---- | ------------ |
| `crates/core/tests/graphics_encoder_closer.rs`（5 本） | 破棄ごとに `close` が 1 回、自分の識別子で呼ばれる。外した後は呼ばれない。`Debug` の形。hook を持つ記録先が `Send + Sync` で、別のスレッドで破棄しても呼ばれる |
| `stub_device` の `dropping_a_render_encoder_clears_only_its_own_record` | 捨てた記録先と投入した記録先の分だけが表から消え、拒否の記録先は表を変えない。device を先に破棄した後の記録先の破棄も通る |
| `stub_device` の `wrapped_devices_pass_the_encoder_with_its_hook` | 包む型を通した記録先でも同じ |

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_encoder_closer
cargo test -p fandhe-silicon-core --features test-support,graphics,api-validation --lib stub_device
```
