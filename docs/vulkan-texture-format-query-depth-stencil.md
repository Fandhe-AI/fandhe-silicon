# Vulkan の形式の鍵の問合せ: 深度・ステンシル

深度・ステンシルの行と形式の選び・選んだ形式でのテクスチャの作成・問合せと作成の試験・完了の条件の確かめを置く。
所在と 8 ビット系は [vulkan-texture-format-query](vulkan-texture-format-query.md) にある。

## 深度・ステンシル 5 形式の行と形式の選び（TASK-1328 の 2/6）

`TEXTURE_FORMAT_TABLE` に 5 行（`Stencil8`・`Depth16Unorm`・`Depth24Plus`・`Depth24PlusStencil8`・`Depth32FloatStencil8`）を足し、表は 117 行になる。規則は `FormatRule::DepthStencil { candidates }`。`Depth32Float` の行は無い。

### 値の決め方

行ごとに、候補の形式を順に見て、optimal tiling の形式特性が `DEPTH_STENCIL_ATTACHMENT` を含む最初の形式を選ぶ。値は選びの記録だけから決める。

| 鍵 | 候補（この順） |
| -- | -------------- |
| `Stencil8` | `S8_UINT`・`D24_UNORM_S8_UINT`・`D32_SFLOAT_S8_UINT` |
| `Depth16Unorm` | `D16_UNORM` |
| `Depth24Plus` | `X8_D24_UNORM_PACK32`・`D32_SFLOAT` |
| `Depth24PlusStencil8` | `D24_UNORM_S8_UINT`・`D32_SFLOAT_S8_UINT` |
| `Depth32FloatStencil8` | `D32_SFLOAT_S8_UINT` |

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 捕捉が無い（実効の版が 1.1 未満を含む）・その行の候補が捕捉に無い | `S0` | なし | なし |
| 候補のどれかが bit を含み、選べた | `S2` | なし | `RuntimeApi` |
| 捕捉が成り立ち、どの候補も bit を含まない | `Unsupported` | `NotSupported` | `RuntimeApi` |

候補が 1 つの行（`Depth16Unorm`・`Depth32FloatStencil8`）は、ほかの形式が bit を持っていても選ばない。

### 選びと記録

`format_query::select_depth_stencil` が、捕捉した `FormatSnapshot` から 5 鍵の選び（`Selected(形式)`・`NoCandidate`・`NotCaptured`）を作る純粋な関数で、下位の API を呼ばない。`capture_format_features` が捕捉の最後に 1 回だけ呼び、結果を `FormatSnapshot` の欄に持つ。`query`・`query_ex` は `format_query_of` を通してこの記録だけを見て値を返し、選び直さない。形式は `pub(super)` の型で、公開の型には出ない。

候補の 1 テクセルのバイト数は静的な表 `DEPTH_STENCIL_CANDIDATES`（`S8_UINT` 1・`D16_UNORM` 2・`X8_D24_UNORM_PACK32` 4・`D32_SFLOAT` 4・`D24_UNORM_S8_UINT` 4・`D32_SFLOAT_S8_UINT` 8）にあり、`depth_stencil_texel_bytes` で引く。

### 捕捉

`open_device` が渡す形式の一覧は `captured_formats()`（形式特性を読む行の形式のあとに、6 つの候補が決まった順で続く）。下位の呼び出しは既存の閉包 1 か所のままで、`unsafe` は増えない。保持する bit は、候補の形式では `DEPTH_STENCIL_ATTACHMENT` だけに絞る。保持の枠 `FORMAT_SLOTS` は表の行数に候補の数を足した大きさ。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `depth_stencil_rows_are_five_with_the_listed_candidates` | 5 行の規則と候補の順、`Depth32Float` の行が無いこと |
| `selection_follows_candidate_order` | 3 つの代替する行で、先頭が持つ・先頭が無く後ろが持つ・どれも持たない場合の選び |
| `single_candidate_rows_do_not_substitute` | 候補が 1 つの 2 行が、ほかの形式の bit に影響されないこと |
| `depth_stencil_values_are_s0_without_capture` | 捕捉が無い・候補を捕捉していない・版が 1.1 未満のときの `S0` |
| `values_follow_the_recorded_choice` | 保持した bit が食い違っても値が記録に従うこと、同じ入力で同じ記録になること |
| `depth_candidates_keep_only_their_bit_and_do_not_move_other_rows` | bit の絞りと、ほかの行の値が変わらないこと |
| `captured_formats_hold_each_candidate_once_within_the_slots` | 候補が 1 回ずつで、枠に収まり、重ねて渡しても形式ごとに 1 回しか読まないこと |
| `depth_stencil_texel_bytes_are_the_listed_values` | バイト数の表 |
| `depth_stencil_keys_pass_the_common_table_checks` | 共通の表の検査が通ること |
| `table_keys_are_the_listed_formats`・`common_table_checks_pass_for_every_capture_state` | 117 行の鍵の一致と、深度の記録の状態を足した共通の検査 |
| `capability_of_routes_depth_stencil_keys` | `vulkan_capability_of` 越しの 5 鍵の値と、繰り返しても同じこと |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## 選んだ形式でのテクスチャの作成（TASK-1328 の 3/6）

`Stencil8`・`Depth24Plus`・`Depth24PlusStencil8` の `create_texture` は、`open_device` が捕捉した深度・ステンシルの選びの記録（`TextureContext::depth_stencil`）から image の形式を引く。作成は選び直さない。

### 形式の引き方

`texture_format_of` が次の順で `VkFormat` と 1 テクセルのバイト数を返す。

1. 表 `FORMATS` にある形式は、その行の値。記録は見ない（`Depth16Unorm` は `D16_UNORM`・2 バイト）
2. 3 形式のどれかなら、その鍵の選んだ形式を記録から引く
3. 選んだ形式のバイト数を候補の表から引く

どこかで引けないとき（記録が無い・どの候補も持たない・捕捉に候補が無い）と、`Depth32FloatStencil8` は `Unsupported` で、下位の API を呼ばない。バイト数の計算は従来どおり `checked_mul` で、あふれは `InvalidArgument`。

用途は `is_depth_stencil_format()` が真の形式（`Stencil8` を含む）の `RENDER_ATTACHMENT` を `DEPTH_STENCIL_ATTACHMENT` に写す。それ以外の形式は `COLOR_ATTACHMENT`。

記録から来る形式は `format_properties` の問合せと `create_image` に渡る。`unsafe` の個数は変わらず、`texture.rs` の 2 か所の `// SAFETY:` の文だけが形式の出どころに合わせて変わる。

### 試験

device に触らない `texture.rs` の単体試験。

| 試験 | 照らす値 |
| ---- | -------- |
| `substituted_formats_use_the_recorded_format` | 3 形式で、候補ごとに「その候補だけを持つ」記録から作った image の形式とバイト数が記録のとおり |
| `substituted_formats_without_a_record_are_unsupported_and_call_nothing` | 記録なし・`NoCandidate`・`NotCaptured` で 3 形式とも `Unsupported`、下位の呼び出しは 0 件 |
| `depth32_float_stencil8_stays_unsupported` | 候補を持つ記録でも `Unsupported`、呼び出し 0 件 |
| `table_formats_ignore_the_record` | `FORMATS` の 39 形式は記録によらず行の値 |
| `substituted_bytes_follow_the_selected_format_and_reject_overflow` | 選んだ形式ごとのバイト数と、あふれの `InvalidArgument` |
| `depth_stencil_render_attachment_maps_to_depth_stencil_usage` | 深度・ステンシルの形式は `DEPTH_STENCIL_ATTACHMENT`、色の形式は `COLOR_ATTACHMENT` |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- texture format_query capability_of_
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## 深度・ステンシルの問合せと作成の試験（TASK-1328 の 4/6）

深度・ステンシル 5 鍵の値を、公開の口だけを呼ぶ device の要る試験で確かめる。試験は `tests/backend_vulkan_texture_format_query.rs` にあり、`ComputeOnly` と、feature `graphics` を足したときの `Graphics` の各プロファイルで流す。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `depth_stencil_format_keys_pass_the_common_frame` | `query`・`query_ex`・共通の枠の検査 | 5 鍵（`Stencil8`・`Depth16Unorm`・`Depth24Plus`・`Depth24PlusStencil8`・`Depth32FloatStencil8`）とも `S0`・`S2`・`Unsupported` のどれかで、理由と根拠が値ごとに決まった形。`query` の値は `query_ex` の値と同じ。値は標準出力に出す |
| `depth_stencil_queries_match_2d_texture_creation` | `query_ex`・`create_texture`・`destroy_texture` | `Depth32FloatStencil8` を除く 4 形式で、用途 `RENDER_ATTACHMENT` の 4x4・1 mip・1 層・1 サンプルの 2D テクスチャを作る。値が `S2` なら作れて形式と次元が要求のとおりで、`Unsupported` なら `create_texture` の `Unsupported` を返す |
| `depth_stencil_values_do_not_change_across_queries_and_creation` | `query_ex`・`query`・`create_texture`・`destroy_texture` | 同じ device で問合せを繰り返しても、作成を挟んでも、5 鍵の値が変わらない。同じ記述子の作成の成否は 2 回で同じ |

`#[ignore = "requires a Vulkan device"]` を付けてあり、device の無い環境では数えるだけで走らせない。作ったテクスチャは `destroy_texture` で破棄する。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

device の試験のファイルは、どちらの feature の組でも `0 passed; 0 failed; 13 ignored` と数えられる。

## 完了の条件の確かめ（TASK-1328 の 6/6）

記録の正は private spec 側にある（TASK-1328。ポインタのみ）。

時点のコミット: `ba7b6253`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の深度・ステンシル 5 鍵の行 | 下の `grep -cE`（表の全体は、マクロの行と `FeatureRow { … }` の直書きの行の和） | `5`（表の全体は `109` + `8` = `117`） |
| 2 | 5 行の候補と形式の選びの単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- depth_stencil selection_follows single_candidate` | `8 passed; 0 failed; 0 ignored` |
| 3 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ texture` | `103 passed; 0 failed; 0 ignored` |
| 4 | `backend-vulkan` だけの組の単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- format_query texture` | `86 passed; 0 failed; 0 ignored` |
| 5 | 5 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 13 ignored` |
| 6 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 7 | 依存の差と `deps-approved.toml` | `git diff --stat b806d398^ ba7b6253 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 8 | 4/6 の試験を含む main の push の CI | `gh run view 48821555201 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor ba7b6253 <headSha>` | `success`・headSha `ba7b6253a2fbedef4c7b73b09ef1b1e109b42115`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -cE 'feature: TEXFORMAT_(STENCIL8|DEPTH16_UNORM|DEPTH24_PLUS|DEPTH24_PLUS_STENCIL8|DEPTH32_FLOAT_STENCIL8),' crates/contract/src/backend_vulkan/format_query.rs
5
$ grep -cE '^    ([a-z0-9_]+_)?row!\(' crates/contract/src/backend_vulkan/format_query.rs
109
$ grep -cE '^    FeatureRow \{$' crates/contract/src/backend_vulkan/format_query.rs
8
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
13
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
13
$ gh run view 48821555201 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"ba7b6253a2fbedef4c7b73b09ef1b1e109b42115"}
```
