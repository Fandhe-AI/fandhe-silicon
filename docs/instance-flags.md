# 背後実装の指定の対応の試験（TASK-1390）

TASK-1390 の作業を進めるにあたり、試験の所在と動きを置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1390。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験 | `crates/core/tests/backend_name_mapping.rs` |
| 宣言 | `crates/core/Cargo.toml` の `[[test]]`（`name = "backend_name_mapping"`・`required-features = ["test-support"]`） |
| 使う部品 | `BackendKind`・`BackendSet`（TASK-139）・`StubDevice`・`check_webgpu_ports`・`WEBGPU_PORT_UNSUPPORTED` |
| 旗の型の全組の試験 | `crates/core/tests/instance_flags.rs`（feature の条件なし） |
| 旗の型の実装 | `crates/core/src/instance_flags.rs` |
| 旗の型の公開のパス | `fandhe_silicon_core::instance_flags::InstanceFlags`（feature の条件なし） |
| 絞りの実装 | `crates/core/src/strict_gate.rs`（公開のパス `fandhe_silicon_core::strict_gate`・feature の条件なし） |
| 絞りの試験 | `crates/core/tests/strict_gate.rs`（`[[test]]` の `name = "strict_gate"`・`required-features = ["test-support"]`） |

## 背後実装の指定の対応の試験（1/6）

試験の中に 6 行の表を持つ。4 行は `BackendKind` の `Vulkan`・`Metal`・`Dx12Compute`・`Gl` に当たり、残り 2 行は要素を持たない。`BackendKind::Cuda` に当たる行は無い。
`BackendKind` は `#[non_exhaustive]` なので、外の crate からは `_` の腕なしで `match` できない。網羅は `BackendSet::all()` の要素数と `to_kind` で実行時に確かめる。

| 試験 | 確かめること |
| ---- | ------------ |
| `every_backend_kind_is_a_row_or_the_cuda_element` | `BackendSet::all()` の bit が `0b1_1111`、要素が 5 つ。各要素の `BackendKind` が表のちょうど 1 行に当たるか、`Cuda` である |
| `named_rows_map_to_single_set_constants` | 4 行で `BackendSet::from_kind` が単独の定数と等しく、`to_kind` で元の値に戻る |
| `rows_without_an_element_leave_the_set_at_five` | 要素を持たない行が 2 つ。4 行の `from_kind` の和の `complement()` が `BackendSet::CUDA`。要素数は 5 のまま |
| `cuda_has_no_named_row` | 表のどの行も `Cuda` を持たない |
| `browser_port_keys_are_unsupported_on_the_stub_device` | 5 つの背後実装と 3 つのプロファイルの `StubDevice` で、`WEBGPU_DEVICE_PORT`・`WEBGPU_HANDLE_PORT` の `query_ex` が `WEBGPU_PORT_UNSUPPORTED`、`query` が `Unsupported`。`check_webgpu_ports` が通る |

## instance の旗の型（2/6）

`InstanceFlags` は旗ごとに 1 bit を持つ集合の型で、bit は非公開の field に持つ。`Default` は空の集合。`from_bits_retain` は既知の外の bit を保ち、`from_bits_truncate` は落とし、`from_bits` は `None` で拒む。

| 定数 | bit |
| ---- | --- |
| `DEBUG` | 0 |
| `VALIDATION` | 1 |
| `DISCARD_HAL_LABELS` | 2 |
| `ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER` | 3 |
| `GPU_BASED_VALIDATION` | 4 |
| `VALIDATION_INDIRECT_CALL` | 5 |
| `AUTOMATIC_TIMESTAMP_NORMALIZATION` | 6 |
| `STRICT_WEBGPU_COMPLIANCE` | 7 |

口は `empty`・`all`・`bits`・`from_bits`・`from_bits_retain`・`from_bits_truncate`・`from_name`・`contains`・`intersects`・`is_all`・`is_empty`・`union`・`intersection`・`difference`・`symmetric_difference`・`complement`・`insert`・`remove`・`set`・`toggle`・`iter`・`iter_names` がある。`iter` と `iter_names` のほかは `const fn`。
`is_all` は 8 つの旗を全部持てば真で、`complement` は持っていない旗の集合を返す（どちらも既知の外の bit は見ない・残さない）。
`iter` は持っている旗を bit の順に返し、既知の外の bit があればまとめた値を末尾に 1 つ返す。`iter_names` は旗と定数名の組を返し、`from_name` は定数名と大小文字を区別して完全一致した旗を返す。
組の値は `debugging()`（`DEBUG`・`VALIDATION`・`VALIDATION_INDIRECT_CALL`）と `advanced_debugging()`（`debugging()` に `GPU_BASED_VALIDATION` を足したもの）。
`effective` は `GPU_BASED_VALIDATION` を含む値に `VALIDATION` を足して返し、含まない値はそのまま返す。元の値は書き換えない。

| 試験 | 確かめること |
| ---- | ------------ |
| doctest（型と公開の関数ごとに 1 本、計 26 本） | 型の `Default` が空であること、各口の返し |
| `bit_positions_are_fixed` | 8 定数の bit が `1 << 0` から `1 << 7` |
| `all_has_eight_flags` | `all()` が `0xFF` で 8 つの旗 |
| `default_is_empty` | `Default` が `empty()` と等しい |
| `from_bits_rejects_unknown_and_truncate_drops` | 既知の外の bit を `from_bits` が拒み、`from_bits_truncate` が落とす |
| `debugging_contents` | 3 つの旗で `GPU_BASED_VALIDATION` を含まない |
| `advanced_debugging_contents` | `debugging()` に `GPU_BASED_VALIDATION` を足した値と等しい |
| `effective_adds_validation_only_with_gpu_based` | `GPU_BASED_VALIDATION` を含むときだけ `VALIDATION` が足され、元の値は変わらない |
| `insert_remove_match_union_difference` | `insert`・`remove` が `union`・`difference` と同じ結果 |

## STRICT を立てたときの機能 ID の絞り（3/6）

`strict_gate` は `InstanceFlags::STRICT_WEBGPU_COMPLIANCE` を立てたときに、能力の問合せの機能 ID の答えを絞る。
`is_strictly_allowed` が true の 18 の鍵、`FEATURE_SURFACE`、`texture` の `TEXTURE_RENDER_ATTACHMENT`・`TEXTURE_TRANSIENT_ATTACHMENT`・`TEXTURE_MULTISAMPLE`、`sampler` の `SAMPLER_SEPARATE_MIN_MAG_FILTER`、`feature:` でも `cap:` でも始まらない鍵は、旗の有無に依らず答えを変えない。
旗があるとき、`feature:` か `cap:` で始まる残りの鍵は、段階 `Unsupported`・理由 `NotSupported`・根拠なしの値になる。元の答えが `Unsupported` で別の理由でも、`NotSupported` に置き換わる。
ほかの 7 つの旗は結果を変えない。
`FEATURE_MAPPABLE_PRIMARY_BUFFERS` の `Unsupported` は、旗の下では、対応付けの用途とほかの用途の併用の制限を表す。バッファの対応付けの 4 つの操作は、旗では拒まない（[buffer-map-ports](./buffer-map-ports.md)）。

許可の 18 の鍵（`feature_key` の定数名）: `DEPTH_CLIP_CONTROL`・`DEPTH32FLOAT_STENCIL8`・`TEXTURE_COMPRESSION_BC`・`TEXTURE_COMPRESSION_BC_SLICED_3D`・`TEXTURE_COMPRESSION_ETC2`・`TEXTURE_COMPRESSION_ASTC`・`TEXTURE_COMPRESSION_ASTC_SLICED_3D`・`TIMESTAMP_QUERY`・`INDIRECT_FIRST_INSTANCE`・`SHADER_F16`・`RG11B10UFLOAT_RENDERABLE`・`BGRA8UNORM_STORAGE`・`FLOAT32_FILTERABLE`・`FLOAT32_BLENDABLE`・`DUAL_SOURCE_BLENDING`・`CLIP_DISTANCES`・`IMMEDIATES`・`PRIMITIVE_INDEX`。

| 公開項目 | 動き |
| -------- | ---- |
| `STRICT_ALLOWED_FEATURES` | 18 の鍵の配列。`FEATURE_QUERY_KEYS` の並びの順 |
| `is_strictly_allowed` | 鍵が配列に入っているかを返す |
| `apply_strict` | 旗・鍵・元の答えから、絞った答えまたは元の答えを返す純粋関数 |
| `StrictFeatureGate` | `Capabilities` を包む型。`query`・`query_ex`・`query_list` に `apply_strict` を当てる。`query_entries` は絞られる鍵で内側を呼ばず要素の空の表を返す。`limits`・`texture_format_features`・`query_value`・`tile_entries`・`query_sync_combination`・`instance_flags_supported` は包んだ値のまま |
| `new`・`flags`・`inner`・`into_inner` | 組み立てと取り出し |

`query` の段階は `query_ex` の段階と一致する。`query_list` は機能の一覧だけを絞り、上限・downlevel・形式の一覧は包んだ値のまま返す。

| 試験 | 確かめること |
| ---- | ------------ |
| `allowed_set_has_18_distinct_listed_keys` | 18 件で重複が無く、すべて `FEATURE_QUERY_KEYS` に入る |
| `apply_strict_without_flag_returns_answer` | 旗なしでは全鍵で答えが変わらない |
| `apply_strict_with_flag_gates_only_listed_keys_outside_set` | 旗ありで `FEATURE_QUERY_KEYS` のうち許可の集合の外の鍵だけが絞られ、`WEBGPU_DEVICE_PORT`・`WEBGPU_HANDLE_PORT`・`FEATURE_SURFACE` は変わらない |
| `other_flags_do_not_gate` | `STRICT_WEBGPU_COMPLIANCE` 以外の旗では全鍵で答えが変わらない |
| `gate_query_matches_query_ex_level` | `query` と `query_ex` の段階が一致する |
| `gate_forwards_limits_and_format_features` | 上限の表と形式ごとの能力の値が包んだ値のまま |
| `gate_query_list_forwards_inner_and_gates_features` | 機能の一覧だけ絞られ、ほかの一覧は包んだ値と同じ |
| `accessors_return_parts` | 組み立てと取り出しの往復 |
| `query_entries_is_gated_without_calling_inner` | 旗ありで、絞られる鍵の `query_entries` は内側を呼ばず要素の空の表を返し、許可の鍵と前置きの無い鍵は内側の値が返る |
| `only_feature_and_cap_prefixes_are_gated` | 旗ありで `feature:x`・`cap:x` が絞られ、前置きの違う鍵とコロンの無い `feature`・`cap` は変わらない。旗なしではどれも変わらない |

## 旗の型の全組の試験（4/6）

`crates/core/tests/instance_flags.rs` は feature なしで流れ、`fandhe_silicon_core::instance_flags::InstanceFlags` の公開のパスだけを使う。
期待値は生の `u32` の演算と字面の名前で作る。

| 試験 | 確かめること |
| ---- | ------------ |
| `each_constant_is_one_distinct_bit` | 8 定数が位置 0〜7 の互いに異なる 1 bit で、和が `0xFF`（`all()` の bit）になる |
| `strict_constant_is_bit_seven_and_not_in_presets` | `STRICT_WEBGPU_COMPLIANCE` が bit 7 の 1 bit で、`all()` に入り、`Default`・`debugging()`・`advanced_debugging()` に入らない |
| `all_256_values_round_trip` | 0〜255 で `from_bits`・`from_bits_truncate`・`bits` が往復し、`contains` が各 bit と一致し、`is_empty` が 0 のときだけ真 |
| `bits_outside_known_are_rejected_or_dropped` | bit 8〜31 の 1 bit、`256`、`u32::MAX`、既知の 256 通りとの和で、`from_bits` が `None`、`from_bits_truncate` が既知の bit だけ残す |
| `default_is_empty` | `Default` の bit が 0 で `empty()` と等しい |
| `presets_have_expected_bits` | `debugging()` が `0b10_0011`、`advanced_debugging()` が `0b11_0011`。`debugging()` は `GPU_BASED_VALIDATION` を含まない |
| `effective_over_all_256_values` | `GPU_BASED_VALIDATION` を含む値は `VALIDATION` を足した値、含まない値は元の値になる。元の値は変わらず、2 回当てても結果は同じ |
| `set_operations_at_boundaries` | 空・全部・1 bit の 10 値と全 256 値を両方の順で組み、`union`・`intersection`・`difference`・`contains`・`intersects`・`insert`・`remove` が生の演算と一致する |
| `from_bits_retain_keeps_every_bit` | 0〜255 と、既知の外の bit の見本との和で、`bits` が渡した値のまま。0〜255 では `from_bits` の値と等しい |
| `is_all_ignores_unknown_bits` | 0〜255 では `0xFF` だけ真。`0xFF` と既知の外の bit の和は真、既知の外の bit だけは偽 |
| `is_empty_is_false_for_unknown_bits` | 既知の外の bit だけの値で偽 |
| `complement_over_all_256_values` | 0〜255 で `!b & 0xFF`。既知の外の bit を足しても同じ |
| `symmetric_difference_toggle_and_set_match_raw_bits` | 境界の値と全 256 値を両方の順で組み、既知の外の bit を足した値も含めて、`symmetric_difference`・`set`・`toggle` が生の演算と一致する。`toggle` を 2 回で元の値 |
| `iter_yields_flags_in_declaration_order` | 0〜255 で立っている bit の昇順に返る。既知の外の bit 2 つは末尾の 1 値にまとまる。返った値の `union` が元の値で、空は 0 個 |
| `iter_names_pairs_names_with_flags` | `all()` で宣言の順の名前と旗の 8 組。既知の外の bit を足しても同じ。空と既知の外の bit だけは 0 個 |
| `from_name_is_exact_and_case_sensitive` | 8 つの定数名が対応する旗を返し、空文字列・小文字・前後の空白・`ALL`・`UNKNOWN` は `None` |

## 旗の有無で絞りが変わる試験（5/6）

`crates/core/tests/strict_gate.rs` は `test-support` の裏で流れ、公開のパスだけを使う。
`StubDevice`（機能の鍵ごとに非対応の同じ答えを返す）と、答えを選べる `CapabilityTable`（既定は段階 `S3`・根拠 `RuntimeApi`）を `StrictFeatureGate` で包む。
包んだ値との比較は `gate.inner()` と行う。絞られた値の期待は試験の中に字面で書く。
「全部の鍵」は `FEATURE_QUERY_KEYS` の 79 件に `WEBGPU_DEVICE_PORT`・`WEBGPU_HANDLE_PORT` を足した 81 件。

| 試験 | 確かめること |
| ---- | ------------ |
| `allowed_set_is_18_distinct_listed_keys` | 許可の集合が 18 件で重複が無く、すべて `FEATURE_QUERY_KEYS` に入る。一覧の 79 件のうち `is_strictly_allowed` が偽の鍵は 61 件 |
| `without_flags_every_answer_is_the_inner_answer` | 旗なしで、全部の鍵の `query_ex`（全欄）と `query` が包んだ値と同じ |
| `strict_keeps_18_keys_and_gates_the_other_61` | `STRICT` ありで、18 の鍵は包んだ値のまま、残り 61 は段階 `Unsupported`・理由 `NotSupported`・根拠なし。`query_list` の機能の一覧も同じ |
| `strict_query_level_matches_query_ex_level` | 旗なし・`STRICT`・`all()` の 3 通りで、全部の鍵の `query` が `query_ex` の段階と一致する |
| `strict_leaves_port_keys_unchanged` | `STRICT` ありでも 2 つの口の鍵が `WEBGPU_PORT_UNSUPPORTED` のまま |
| `the_other_seven_flags_change_nothing` | `all()` から `STRICT` を除いた 7 つの旗で、全部の鍵の答えが旗なしと同じ |
| `limits_downlevel_and_formats_do_not_depend_on_flags` | 3 通りの旗で、`limits`・上限と downlevel と形式の一覧と各鍵・`TextureFormat::all()` ごとの形式の能力が包んだ値と同じ |
| `strict_rejects_requirements_outside_the_set` | 集合の外の 61 の鍵への要求が、旗なしで通り、`STRICT` ありで `CapabilityInsufficient`（`actual` は `Unsupported`）。集合の内の要求は通る。内外が混ざる列では最初の外の鍵が返る |
| `already_unsupported_keys_become_not_supported` | 元の答えが理由 `NoApi` の鍵で、`STRICT` ありのとき集合の外は理由 `NotSupported` になり、集合の内は `NoApi` のまま。旗なしではどちらも `NoApi` |
| `strict_gates_every_extension_key` | 公開の 17 の鍵の一覧と `UNIFIED_MEMORY`・`MEMORY_PLACEMENT`・`MEMORY_HEAP` を重なりを除いてつないだ 218 件（`cap:` が 211、`feature:SUBGROUP.` が 7）が、`STRICT` ありで `query`・`query_ex`・`query_entries` とも絞られる |
| `extension_keys_follow_the_inner_without_strict` | 旗なしと、`STRICT` を除いた 7 つの旗で、218 件の `query`・`query_ex`・`query_entries` が包んだ値と同じ |
| `strict_keeps_surface_and_texture_usage_keys` | `STRICT` ありでも、`FEATURE_SURFACE`・テクスチャの 3 つの鍵・`SAMPLER_SEPARATE_MIN_MAG_FILTER` が包んだ値と同じ |
| `strict_does_not_change_texture_creation_checks` | 描画先・一時的な描画先・標本の数 4 の記述子で、`validate_texture_capabilities` の結果が旗の有無で等しい。テクスチャの 3 つの鍵を順に `NoApi` にした表でも等しい |
| `strict_rejects_requirements_on_extension_keys` | 218 件の鍵への段階 `S1` の要求が、旗なしで通り、`STRICT` ありで `CapabilityInsufficient`（`actual` は `Unsupported`） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support --test backend_name_mapping
cargo test -p fandhe-silicon-core --lib instance_flags
cargo test -p fandhe-silicon-core --doc instance_flags
cargo test -p fandhe-silicon-core --lib strict_gate
cargo test -p fandhe-silicon-core --doc strict_gate
cargo test -p fandhe-silicon-core --test instance_flags
cargo test -p fandhe-silicon-core --features test-support --test strict_gate
```

## 完了の条件の確かめ（6/6）

6/6（#15460）で本リポで観測できた事実だけを記録する（ポインタ: `docs/spec/05-tasks.md` の TASK-1390）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | `instance_flags`・`strict_gate` が feature の条件なしで公開されている | `grep -nE 'pub mod (instance_flags\|strict_gate)\|forbid' crates/core/src/lib.rs` | `lib.rs:71` に `pub mod instance_flags;`・`lib.rs:82` に `pub mod strict_gate;`。どちらも `cfg` の属性なし。`lib.rs:53` に `#![forbid(unsafe_code)]` |
| 2 | 試験の宣言の数 | `grep -c '#\[test\]'` | `src/instance_flags.rs` 8・`src/strict_gate.rs` 8・`tests/backend_name_mapping.rs` 5・`tests/instance_flags.rs` 8・`tests/strict_gate.rs` 9。`#[ignore]` は 0 |
| 3 | 背後実装の指定の対応の試験 | `cargo test -p fandhe-silicon-core --features test-support --test backend_name_mapping` | `every_backend_kind_is_a_row_or_the_cuda_element`・`named_rows_map_to_single_set_constants`・`rows_without_an_element_leave_the_set_at_four`・`cuda_has_no_named_row`・`browser_port_keys_are_unsupported_on_the_stub_device` の 5 本が passed |
| 4 | 旗の型の全組の試験 | `cargo test -p fandhe-silicon-core --test instance_flags` | `each_constant_is_one_distinct_bit`・`strict_constant_is_bit_seven_and_not_in_presets`・`all_256_values_round_trip`・`bits_outside_known_are_rejected_or_dropped`・`default_is_empty`・`presets_have_expected_bits`・`effective_over_all_256_values`・`set_operations_at_boundaries` の 8 本が passed |
| 5 | 旗の有無で絞りが変わる試験 | `cargo test -p fandhe-silicon-core --features test-support --test strict_gate` | `allowed_set_is_18_distinct_listed_keys`・`without_flags_every_answer_is_the_inner_answer`・`strict_keeps_18_keys_and_gates_the_other_61`・`strict_query_level_matches_query_ex_level`・`strict_leaves_port_keys_unchanged`・`the_other_seven_flags_change_nothing`・`limits_downlevel_and_formats_do_not_depend_on_flags`・`strict_rejects_requirements_outside_the_set`・`already_unsupported_keys_become_not_supported` の 9 本が passed |
| 6 | crate の中の試験と doctest | `cargo test -p fandhe-silicon-core` に `--lib instance_flags`・`--lib strict_gate`・`--doc instance_flags`・`--doc strict_gate` | 8 passed・8 passed・17 passed・8 passed（failed は全部 0）。`--lib` の名前は `instance_flags::tests::` の 8 本（`bit_positions_are_fixed`・`all_has_eight_flags`・`default_is_empty`・`from_bits_rejects_unknown_and_truncate_drops`・`debugging_contents`・`advanced_debugging_contents`・`effective_adds_validation_only_with_gpu_based`・`insert_remove_match_union_difference`）と `strict_gate::tests::` の 8 本（`allowed_set_has_18_distinct_listed_keys`・`apply_strict_without_flag_returns_answer`・`apply_strict_with_flag_gates_only_listed_keys_outside_set`・`other_flags_do_not_gate`・`gate_query_matches_query_ex_level`・`gate_forwards_limits_and_format_features`・`gate_query_list_forwards_inner_and_gates_features`・`accessors_return_parts`） |
| 7 | 公開 API の検査 | `make public-api-check`・`make public-name-check`・`make public-api-webgpu-check`・`make public-api-sdk-check`・`make core-deps-check`・`make doctest-error-code-check` | 終了コードはいずれも 0。`record:` の行は `documents=10 public_items_total=21419`（参照の欄は 0）・`public_items_total=18700 name_hits_total=0 source_hits_total=0 field_hits_total=0`・`public_items_total=4818 blocking_wait_names_total=0 pipeline_input_violations_total=0 interop_violations_total=0`・`sdk_type_refs_total=0 sdk_other_refs_total=0`・`unexpected=0 missing=0 forward_violations=0`。`doctest-error-code-check` は `doctest error codes ok` |
| 8 | 依存 0・unsafe 0 | 5 つの実装・試験の PR（`d4bc2970`・`1569fcfc`・`cf3be674`・`6cc97ca7`・`4ff4dfef`）ごとの `git show --format= <sha> -- Cargo.lock deps-approved.toml`・`git show --format= -U0 <sha> -- crates` の変更行の `unsafe` の数・5 つのファイルの `grep -c unsafe`・`cargo tree -p fandhe-silicon-core -e normal --depth 1` | 2 つのファイルの差は全 PR で 0 行。`crates` の変更行の `unsafe` は全 PR で 0。5 つのファイルの `unsafe` は 0。`crates/core/Cargo.toml` の差は `[[test]]` の `backend_name_mapping`・`strict_gate`（`required-features = ["test-support"]`）だけ。`cargo tree` は 1 行（`fandhe-silicon-core` だけ） |
| 9 | crate 全体の試験 | `cargo test -p fandhe-silicon-core --features test-support` | 合計 1974 passed・0 failed・7 ignored・終了コード 0 |

品質ゲートの終了コード: `make check`・`make verify`・`make deny`・`make deps-check`・`make build-profiles`・`make wasm-verify` はいずれも 0。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1390）。確かめた base は `4ff4dfef3a581f718921c4bb39059ec013f73ca3`。

### 再実行の契機

- `crates/core/src/instance_flags.rs`・`crates/core/src/strict_gate.rs`・`crates/core/tests/backend_name_mapping.rs`・`crates/core/tests/instance_flags.rs`・`crates/core/tests/strict_gate.rs` を変えたとき。
- 公開 API の検査のスクリプトを変えたとき。

## 段の表

| 段 | Issue | 題 |
| -- | ----- | -- |
| 1/6 | #15455 | 背後実装の指定の対応の総当たりの試験 |
| 2/6 | #15456 | instance の旗の型 |
| 3/6 | #15457 | STRICT を立てたときの機能 ID の絞り |
| 4/6 | #15458 | 旗の型の全組の試験 |
| 5/6 | #15459 | 旗の有無で絞りが変わる試験 |
| 6/6 | #15460 | 完了の条件の確かめ |
| 7/7 | #22742 | 残りの集合の操作 |
| 8/8 | #22756 | STRICT の絞りを拡張の鍵にも効かせる |

## 約束を満たせる旗の集合の問合せ（TASK-1393）

`Capabilities::instance_flags_supported` は、立てたときの約束を満たせる旗の集合を `InstanceFlags` で返す。既定の本体は空の集合を返す。
値は記述子に立てた旗に依らない。集合に無い旗は、約束を満たせると答えていない旗で、立てたときの動きはこの値から決まらない（`STRICT_WEBGPU_COMPLIANCE` の絞りは、この値を見ずに `StrictFeatureGate` が当てる）。

| 包む型 | 返す値 |
| ------ | ------ |
| `StrictFeatureGate`・`ScopedDevice`・`ValidationLayer`、`contract` の中の adapter・`Shared` の device・試験用の包み | 内側の値のまま |
| `FaultInjecting` | 筋書きが `CapabilityQueryFails` なら内側を呼ばずに空の集合。ほかは内側の値のまま |

| 試験 | 確かめること |
| ---- | ------------ |
| `crates/core/tests/instance_flags_supported.rs` の `the_default_is_the_empty_set` | 既定の本体が空の集合を返す |
| 同 `the_strict_gate_forwards_the_set_for_any_flags` | 旗の 256 通りで、`StrictFeatureGate` が内側を 1 回だけ呼び、その値を返す |
| 同 `the_fault_decorator_empties_the_set_only_when_the_query_fails` | `FaultInjecting` の 2 つの返し（`fault-injection` の裏） |
| `crates/contract/src/instance/tests.rs` の `the_supported_flags_do_not_depend_on_the_descriptor_flags` | 記述子の旗が 4 通りのどれでも、adapter と、そこから作った device が部品の値を返す |
| `scoped_device_forward.rs`・`validation_layer_forward.rs`・`shared_device_forward.rs`・`the_probe_forwards_every_method_of_the_traits` | 包む型が内側の同じ操作を呼ぶ |

```sh
cargo test -p fandhe-silicon-core --features fault-injection --test instance_flags_supported
cargo test -p fandhe-silicon-contract --all-features --lib instance::tests::the_supported_flags
```

## CUDA の device の約束を満たせる旗の集合（TASK-1393）

`crates/contract/src/backend_cuda.rs` の `SUPPORTED_INSTANCE_FLAGS` を、CUDA の device の `instance_flags_supported` が返す。

| 旗 | 集合 | 今のコードの事実 |
| -- | ---- | ---------------- |
| `DISCARD_HAL_LABELS` | 入る | ラベルを driver へ渡す呼び出しが無い |
| `ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER` | 入る | 適合しない adapter を見分けて除く検査が無い |
| `STRICT_WEBGPU_COMPLIANCE` | 入る | 絞りは device を包む側（`StrictFeatureGate`・`scoped_device`）が当てる |
| `DEBUG`・`VALIDATION`・`GPU_BASED_VALIDATION`・`AUTOMATIC_TIMESTAMP_NORMALIZATION` | 入らない | 旗に応じる動きが無い |
| `VALIDATION_INDIRECT_CALL` | 入る | `dispatch_indirect_ex` は、旗に依らず、読んだグループの数を起動の前に照らす（[dispatch-indirect](dispatch-indirect.md)） |

| 試験 | 確かめること |
| ---- | ------------ |
| `the_supported_set_follows_the_table_of_every_flag` | 8 つの旗の入る・入らないが表のとおりで、既知の外の bit が無い |
| `crates/contract/tests/backend_cuda_capability.rs` の `the_supported_instance_flags_reach_both_ownerships`（`#[ignore]`） | `ProductIndependent` と `Shared` の device が同じ集合を返し、`VALIDATION` と `GPU_BASED_VALIDATION` がどちらも無い |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib supported_instance_flags_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability the_supported_instance_flags -- --ignored --nocapture
```
