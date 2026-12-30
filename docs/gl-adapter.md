# GL の背後実装の adapter の列挙（TASK-2596・TASK-2603・TASK-2604・TASK-2608・TASK-2609・TASK-2610）

GL の背後実装の adapter の列挙の所在と、模擬の部品で確かめた動きを置く。
対応は TASK-2596・TASK-2603・TASK-2604・TASK-2608・TASK-2609・TASK-2610（private spec 側の記録に従う。ポインタのみ）。

## adapter の列挙

`crates/contract/src/backend_gl/adapter.rs` にある（TASK-2596 のポインタ）。`#![forbid(unsafe_code)]` で、公開の項目を持たない。
部品 `GlPart` は、context 1 つとその順番（`SharedContext`。[gl-device](gl-device.md)）を持つ。context を current にする口（`MarkSource`）は、EGL の `EglSource`（[gl-egl-context](gl-egl-context.md)）、WGL の `WglSource`（`wgl/system.rs`。Windows だけ）と、試験の型（`simulation.rs` の `SimulatedMarks` と、`context.rs` の試験の中の型）が実装する。

| 項目 | 事実 | 試験（`backend_gl::adapter` の下） |
| ---- | ---- | ---- |
| 件数 | 列挙ごとに順番を取って `GL_VERSION` を読み、下限（デスクトップ 3.3、ES 3.0）を満たし、シェーダー言語の版も読めれば adapter を 1 つ返す | `tests::an_adapter_is_listed_only_at_or_above_the_minimum_version` |
| 版が読めないとき | 0 件で、失敗にしない | `tests::a_failed_version_query_lists_nothing`・`tests::an_unreadable_shading_language_version_lists_nothing` |
| adapter を出さない理由 | 列挙の結果の `messages` に、出どころが GL の警告として 1 件載る | `tests::an_unlisted_context_leaves_its_reason`・`bundled_tests::the_reason_of_an_unlisted_adapter_is_a_warning` |
| GLES の minor の版の指定の無視 | デスクトップの GL の部品で記述子の指定が `Automatic` 以外なら、列挙のたびに `Ignoring specified GLES minor version as OpenGL is used` の警告を 1 件積む。adapter を出さないときは、その理由の警告と両方が載る | `tests::a_minor_version_ignored_on_desktop_gl_is_warned_at_every_listing` |
| 版の保持 | adapter は、context の種類と版・profile・シェーダー言語の版を持つ | `tests::the_adapter_keeps_the_versions_it_was_listed_with` |
| 印を作れないとき | 列挙の失敗（口の理由の文字列） | `tests::a_missing_mark_is_a_failure_and_not_an_empty_list`・`bundled_tests::a_missing_mark_is_reported_with_the_other_adapters` |
| 順番が来ないとき | 上限まで待って列挙の失敗にし、呼び出しは 1 回もしない | `tests::a_turn_that_never_comes_is_a_failure_and_makes_no_call` |
| 共有 | 返す adapter はどれも同じ部品を共有所有し、adapter が在る間は口が落ちない | `tests::listed_adapters_share_one_part_and_keep_its_source_alive` |
| 情報 | `backend` は `BackendKind::Gl`。ほかの欄は列挙のときに 1 回読み（下の「情報の読み方」）、返すときは GL を呼ばない | `tests::the_adapter_belongs_to_gl_and_keeps_its_information` |
| 能力の問合せと上限 | 鍵の問合せは理由 `NotSupported` の `Unsupported`、同期の組と値の問合せは `Unsupported`、上限はどれも 0 | `tests::the_adapter_answers_that_nothing_is_supported` |
| 電力の好み | どの好みにも合わないと答える | `tests::the_adapter_fits_no_preference` |
| device の作成 | adapter の context に [gl-device](gl-device.md) の device を作る。device の診断の名前は adapter の名前で、読めなかったときは空の文字列 | `tests::a_device_keeps_the_name_of_its_adapter`・`tests::a_device_of_an_unnamed_adapter_has_an_empty_name`・`tests::running_out_of_memory_ends_every_adapter_of_the_context` |
| fence の動作の指定 | 記述子の `gl.fence_behavior` が `Normal` でなくても adapter は列挙する。その adapter の device の作成は、GL を呼ばずに `Unsupported` | `tests::an_auto_finish_fence_opens_no_device` |

`BundledInstance::from_parts` に GL の部品と Metal の模擬の部品を渡した試験（`backend_gl::adapter::bundled_tests`）が示すこと。

| 条件 | 動き | 試験 |
| ---- | ---- | ---- |
| 集合に GL が無い | GL の部品を作らず、列挙にも選択にも GL が出ない | `a_set_without_gl_builds_lists_and_selects_no_gl` |
| 集合が GL だけ | 列挙は GL の 1 件 | `a_gl_only_set_lists_the_gl_adapter_alone` |
| GL とほかの背後実装 | 列挙の順は GL が後 | `the_gl_adapter_is_listed_last` |
| GL の部品を作れない | GL を束ねた集合から外し、理由を `backend_errors` に残す | `a_gl_part_that_cannot_be_built_leaves_the_others` |
| 版が下限に満たない | GL は束ねた集合に在って 0 件。失敗の一覧に出ず、選択の失敗の文にも理由は載らない | `a_version_below_the_minimum_lists_no_gl_adapter_and_is_not_a_failure` |

- 製品の口からの到達は [gl-egl-context](gl-egl-context.md) の「公開の instance からの到達」にある。上の試験は、部品を模擬の口で作る

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::adapter`。

## 版の読み方

`crates/contract/src/backend_gl/version.rs` の `examine` にある（TASK-2603 のポインタ）。`#![forbid(unsafe_code)]`。
`GL_VERSION`、profile、`GL_SHADING_LANGUAGE_VERSION` の順に問い合わせる。

| 項目 | 事実 | 試験（`backend_gl::version::tests`） |
| ---- | ---- | ---- |
| 版 | 空白の前の `<major>.<minor>` を読む。minor は、先頭が `0` なら 0、それ以外は末尾の `0` を除いた数（`3.10` は 3.1）。読めなければ、最後の ` ES ` の後ろを GLES の版として読む | `versions_are_read_and_judged_against_the_minimum` |
| 読めない版 | どちらの形でも読めない文字列、数字でない文字を含む major・minor、255 を超える数、値が無いとき。ほかの問い合わせをしない | `an_unreadable_version_is_rejected` |
| profile | デスクトップの 3.2 以上だけ問い合わせる。core のビットが無ければ compatibility で、問い合わせの失敗も同じ。3.2 未満は legacy。値は adapter を出すかを変えない | `the_profile_is_asked_only_where_it_exists_and_changes_no_decision`・`a_failed_profile_query_still_lists_the_context` |
| デスクトップの GLSL の版 | major×100＋minor×10。450 を超えたら 450 | `the_desktop_shading_language_is_capped_at_450` |
| GLSL ES の版 | 最後の ` ES ` の後ろから読んだ major×100＋minor×10 | `the_es_shading_language_is_used_as_is` |
| 出さない理由の文 | 理由ごとに違う英語の文。文言は約束にしない | `each_rejection_has_its_own_sentence` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::version`。

## 情報の読み方

`crates/contract/src/backend_gl/info.rs` の `read` にある（TASK-2604 のポインタ）。`#![forbid(unsafe_code)]`。
adapter を出すと決めた後に、`GL_RENDERER`・`GL_VENDOR`・`GL_VERSION` の順に問い合わせる。

| 欄 | 事実 | 試験（`backend_gl::info::tests`） |
| ---- | ---- | ---- |
| `name`・`driver_info` | `GL_RENDERER` と `GL_VERSION` の文字列そのまま | `the_name_and_the_driver_info_are_the_strings_as_they_are` |
| `vendor` | 小文字にした `GL_VENDOR` に含まれる語を表の順に探し、最初に当たった語の番号。どれも含まなければ 0 | `the_vendor_number_follows_the_first_word_in_the_table_order` |
| `device_type` | 小文字にした `GL_RENDERER` か `GL_VENDOR` に統合 GPU の語があれば `IntegratedGpu`、無くて `GL_RENDERER` に CPU の実装の語があれば `Cpu`、どちらも無ければ `Other` | `the_device_type_follows_the_words_of_the_renderer`・`two_vendors_are_integrated_whatever_the_renderer_is` |
| 読めない文字列 | null なら、その欄だけが `ReadFailed`。種別は残りの文字列で決める | `a_null_string_fails_only_its_own_field` |
| UTF-8 でない文字列 | `name`・`driver_info` は、置き換えずに `ReadFailed`。語は、読める部分で探す | `bytes_that_are_not_utf8_are_not_replaced_in_a_value` |
| ほかの欄 | `Unavailable(NoSource)` | `the_name_and_the_driver_info_are_the_strings_as_they_are` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::info`。

## sRGB のクリアの判定

`crates/contract/src/backend_gl/clear.rs` の `dialect` にある（TASK-2608 のポインタ）。`#![forbid(unsafe_code)]`。
sRGB のテクスチャを、GL の clear の代わりにシェーダーでクリアするかを列挙のときに決め、結果を adapter が持つ。device を開くときの使い方は [gl-device](gl-device.md) の「sRGB のクリアのプログラム」。

| 項目 | 事実 | 試験（`backend_gl::adapter::tests`） |
| ---- | ---- | ---- |
| 当たる `GL_RENDERER` | 小文字にした文字列に `mesa` と `intel` の両方を含み、空白・`(`・`)` で区切った語に、3 文字で最後が `l` の語（`skl` など）がある | `srgb_is_cleared_by_a_shader_for_the_affected_renderers` |
| 当たったときの値 | クリアのシェーダーの言語の版。デスクトップの context は GLSL 3.30、GLES の context は GLSL ES 3.00 | 同上 |
| 利用者が作った context | どの `GL_RENDERER` でも GL の clear を使う | 同上 |
| `GL_RENDERER` が読めないとき | null なら GL の clear を使う | `an_unreadable_renderer_is_not_affected` |

- `GL_RENDERER` は「情報の読み方」で読んだ値を使い、問い合わせを足さない
- `SharedContext::new` が作る値は、いつも基盤が作った context として扱う。利用者が作った context の値を作るのは試験だけ

## debug の関数の選び方

`crates/contract/src/backend_gl/debug.rs` の `DebugFns` にある（TASK-2610 のポインタ）。`#![forbid(unsafe_code)]`。
物の名前とグループを GL に渡す関数を使うかを、列挙のときに決め、結果を adapter が持つ。指定は `Auto`・`ForceEnabled`・`Disabled` の 3 つで、`BackendPart::adapters` の列挙は、記述子の `gl.debug_fns`（`GlDebugFns`。既定は `Auto`。TASK-2609 のポインタ）を使う。

| 項目 | 事実 | 試験（`backend_gl::adapter::tests`） |
| ---- | ---- | ---- |
| `Auto` | context が関数を持つと示し、小文字の `GL_RENDERER` が `mali` を含まないときだけ使う | `debug_functions_follow_the_setting_the_renderer_and_the_context`・`listing_chooses_the_debug_functions_automatically` |
| `ForceEnabled` | `mali` を含む GPU では、device を開くと、GL を呼ばずに `Unsupported`。ほかの GPU では、context が関数を持つと示せば使い、示さなければ使わない | `debug_functions_follow_the_setting_the_renderer_and_the_context`・`forcing_the_debug_functions_on_mali_opens_no_device` |
| `Disabled` | 使わない | `debug_functions_follow_the_setting_the_renderer_and_the_context` |
| 記述子の指定 | 部品が持つ指定で列挙した adapter が選ぶ。`ForceEnabled` は、GPU の名前が `mali` を含むか読めなければ、device の作成が `Unsupported`。指定に依らず adapter は列挙する | `the_given_setting_chooses_the_debug_functions_of_the_listed_adapter`・`backend_gl::adapter::bundled_tests::the_debug_functions_of_the_descriptor_reach_the_device_creation` |
| 関数を持つと示す条件 | デスクトップの GL 4.3 以上、GLES 3.2 以上、拡張 `GL_KHR_debug` のどれか | `the_context_offers_debug_functions_by_version_or_extension` |
| 拡張の問い合わせ | 版だけで決まらず、答えで結果が変わるときだけ読む | `extensions_are_read_only_when_they_change_the_choice` |
| 読めないとき | `GL_RENDERER` が読めなければ `mali` を含むときと同じ。拡張の名前が 1 つでも読めなければ、拡張は無いものとする | `an_unreadable_string_never_turns_the_debug_functions_on` |

- 選んだ結果は、device を開くときに [gl-device](gl-device.md) の「名前を送るかの門」へ渡る
- 選び方が見るのは版と拡張の名前だけで、関数ポインタは見ない。呼ぶ側は [gl-device](gl-device.md) の「物に名前を付ける」

## 完了の条件の確かめ（TASK-2596 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `e9013286a6479f6380db1de3069242f869e0c613`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/4〜3/4 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `58252cf3`（#22948）・`64c76092`（#22977）・`e9013286`（#22984）。どれも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 103 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | 上の 2 つの表の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::adapter` | 終了コード 0。13 passed、0 failed。表の 13 個がすべて出力にあり、ok |
| 4 | main の push の CI | `gh run view 51517320635 --json status,conclusion,headSha` と `git merge-base --is-ancestor e9013286 e9013286a6479f6380db1de3069242f869e0c613` | run `51517320635`（headSha `e9013286a6479f6380db1de3069242f869e0c613`）は completed / success。祖先の確かめは終了コード 0 |

## 完了の条件の確かめ（TASK-2603 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `9c30a1de7375d1d16affbc5b8ffdd9aca173d444`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 2/6・3/6 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `64e0c9d9`（#23046）・`c7a1954c`（#23051）。どれも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count` | 終了コード 0。`--lib` は 146 passed、`backend_gl_unsafe_count` は 1 passed。どれも 0 failed |
| 3 | 「版の読み方」の表と adapter の 2 つの表の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::version` と、同じ組の `--lib backend_gl::adapter` | どちらも終了コード 0。7 passed と 17 passed（`tests` 10・`bundled_tests` 7）、どれも 0 failed。表の試験がすべて出力にあり、ok |
| 4 | main の push の CI | `gh run view 51708156471 --json status,conclusion,headSha` と `git merge-base --is-ancestor c7a1954c 6e294caa15521b603dedeee3dc139c579961a6d5` | run `51708156471`（headSha `6e294caa15521b603dedeee3dc139c579961a6d5`）は completed / success。祖先の確かめは終了コード 0 |
| 5 | `unsafe` の個数の表と依存の記録が変わっていないこと | `git diff --name-only <squash>~1 <squash> -- crates/contract/tests/backend_gl_unsafe_count.rs Cargo.lock deps-approved.toml` を squash ごと | どちらも出力は空 |

## 完了の条件の確かめ（TASK-2604 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `861412c0472bd81ce74ac28c710606364c8dfb9e`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 2/6 の squash と PR | `git merge-base --is-ancestor 86488768 <時点のコミット>` | `86488768`（#23082）。終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count` | 終了コード 0。`--lib` は 152 passed、`backend_gl_unsafe_count` は 1 passed。どれも 0 failed |
| 3 | 「情報の読み方」の表の試験と、adapter の情報の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::info` と、同じ組の `--lib backend_gl::adapter::tests::the_adapter_belongs_to_gl_and_keeps_its_information` | どちらも終了コード 0。6 passed と 1 passed、どれも 0 failed。表の試験がすべて出力にあり、ok |
| 4 | main の push の CI | `gh run view 51740229176 --json status,conclusion,headSha` と `git merge-base --is-ancestor 86488768 51024ad3bea8d7483677cc6dd9c5499d76e3c265` | run `51740229176`（headSha `51024ad3bea8d7483677cc6dd9c5499d76e3c265`）は completed / success。祖先の確かめは終了コード 0 |
| 5 | `unsafe` の個数の表の前からある行と依存の記録が変わっていないこと | `git diff --numstat 86488768~1 86488768 -- crates/contract/tests/backend_gl_unsafe_count.rs` と `git diff --name-only 86488768~1 86488768 -- Cargo.lock deps-approved.toml` | 前者は足した 5 行・消した 0 行（足したのは `src/backend_gl/info.rs` の 1 項目）。後者の出力は空 |

## 完了の条件の確かめ（TASK-2609 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `8763ac0c19d76312a68828b0ccd7614a7a1fcd9a`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 2/6・3/6・4/6 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `10d0027b`（#23529）・`6fa23ad2`（#23531）・`b42591ae`（#23540）。どれも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count` | 終了コード 0。`--lib` は 826 passed、11 ignored、`backend_gl_unsafe_count` は 1 passed。どれも 0 failed |
| 3 | 記述子の試験（手元） | `cargo test -p fandhe-silicon-core --test instance_descriptor` | 終了コード 0。8 passed、0 failed |
| 4 | 段が足した試験のうち、この頁・[gl-egl-context](gl-egl-context.md)・[gl-wgl-context](gl-wgl-context.md)・[instance-adapter](instance-adapter.md) の表にあるもの（手元） | 3 つの squash の差分が足した試験の関数の名前を、4 頁の表の行と 2・3 の出力に照らす | 17 本（名前は 16。`an_auto_finish_fence_opens_no_device` は `backend_gl::adapter::tests` と `backend_gl::wgl::tests` の両方）がすべて出力にあり、ok |
| 5 | GL の指定の欄と値 | 時点のコミットの `crates/core/src/instance.rs` と `crates/contract/src/backend_gl/adapter.rs`、2・3 の試験 | `GlBackendOptions` の欄は `gles_minor_version`・`debug_fns`・`fence_behavior` の 3 つ。`Gles3MinorVersion` の値は `Automatic`・`Version0`・`Version2` の 3 つ。`fence_behavior` が `AutoFinish` の device の作成は `Unsupported` |
| 6 | `unsafe` の個数の表と依存の記録が変わっていないこと | `git diff --name-only <squash>~1 <squash> -- crates/contract/tests/backend_gl_unsafe_count.rs Cargo.lock deps-approved.toml` を squash ごと | どれも出力は空 |
| 7 | 4/6 を含む main の push の CI | `gh run list --workflow ci.yml --branch main --event push` と `git merge-base --is-ancestor b42591ae <headSha>`。PR の CI は `gh run view 52742845538 --json status,conclusion,headSha,jobs` と `git diff --quiet 544b7a1e b42591ae` | 4/6 を含む main の push の success は確かめていない。run `52744822689`（headSha `b42591ae2d4c63db61ee519743086c765ad2066e`）と run `52744984301`（headSha `8763ac0c19d76312a68828b0ccd7614a7a1fcd9a`）はどちらも completed / cancelled。祖先の確かめはどちらも終了コード 0。PR #23540 の run `52742845538`（headSha `544b7a1e3a0596fbcbfe23ab9134321434c4af47`）は completed / success で、macOS の 2 ジョブは skipped。`b42591ae` との差分の確かめは終了コード 0 |

この 3 つの欄の試験は模擬の口だけを使い、欄の指定を変えて本物の GL の context で流した結果は、この頁に無い。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-device](gl-device.md)
- [instance-adapter](instance-adapter.md)
