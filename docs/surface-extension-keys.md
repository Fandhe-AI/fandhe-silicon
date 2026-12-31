# 表示の拡張の能力の鍵（TASK-2356）

表示の拡張を能力の問合せで問う 20 の鍵と、鍵ごとの答えを決める関数の所在を置く。

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 鍵・一覧・状態の型・関数 | `crates/core/src/surface_extension_key.rs`。公開のパスは `fandhe_silicon_core::surface_extension_key`（feature の条件なし） |

## 鍵

鍵の文字列は、定数の名前の頭に `cap:` を付けたもの。一覧 `SURFACE_EXTENSION_KEYS` は次の順。鍵があることは、その機能を使えることを意味しない。

| 定数 | 問うこと |
| ---- | -------- |
| `SURFACE_PRESENT_FENCE` | 提示の完了をフェンスで通知できるか |
| `SURFACE_PRESENT_MODE_SWITCH` | swapchain を作り直さずに提示モードを切り替えられるか |
| `SURFACE_PRESENT_NUMBER_WAIT` | 提示に番号を付け、その番号の提示を待てるか |
| `SURFACE_LATEST_READY_PRESENT` | 準備できた最新の画像を出す FIFO の提示モードを使えるか |
| `SURFACE_DAMAGE_RECTS` | 更新した矩形を指定して提示できるか |
| `SURFACE_SHARED_IMAGE` | 提示の画像を表示の側と共有して使えるか |
| `SURFACE_PRESENT_TIMING` | 提示の時刻を扱えるか |
| `SURFACE_FRAME_START_PACING` | フレームの開始の時機を調整できるか |
| `SURFACE_LOW_LATENCY` | 表示の低遅延のモードを使えるか |
| `SURFACE_PRESENT_INTERVAL_CONTROL` | 提示の間隔を制御できるか |
| `SURFACE_PRESENT_SYNC` | 複数の表示装置の提示を同期できるか |
| `SURFACE_EXCLUSIVE_FULLSCREEN` | 排他的な全画面で表示できるか |
| `SURFACE_HEADLESS` | ウィンドウなしの表示先を作れるか |
| `SURFACE_DIRECT_DISPLAY` | ディスプレイへ直接表示できるか |
| `SURFACE_PROTECTED_CONTENT` | 保護コンテンツの表示先を作れるか |
| `SURFACE_STEREO` | ステレオの表示先を作れるか |
| `SURFACE_MULTISAMPLED` | マルチサンプルの swapchain を作れるか |
| `SURFACE_SUSPEND_RETENTION` | 中断の間も swapchain を保てるか |
| `SURFACE_COLOR_SPACE_DISPLAY_P3_LINEAR` | 線形の色空間 `display p3 linear` を指定できるか |
| `SURFACE_COLOR_SPACE_REC2020_LINEAR` | 線形の色空間 `rec 2020 linear` を指定できるか |

## 答えの決まり方

`surface_extension_query(backend, surface, state, key)` は、次の順で答えを決める。`surface` は同じ device の `FEATURE_SURFACE` の答え。

| 順 | 条件 | 答え |
| -- | ---- | ---- |
| 1 | `key` が一覧に無い | `UNLISTED_FEATURE_QUERY` |
| 2 | `surface` の段階が `Unsupported` か `S0` | `surface` のまま |
| 3 | `backend` が `Metal` | `Unsupported`・`Undocumented`・根拠なし |
| 4 | `backend` が `Vulkan` | 次の表 |
| 5 | そのほかの `backend` | `UNLISTED_FEATURE_QUERY` |

`Vulkan` の鍵ごとの答え。

| 鍵 | 答え |
| -- | ---- |
| `PRESENT_FENCE`・`PRESENT_MODE_SWITCH`・`PRESENT_NUMBER_WAIT`・`DAMAGE_RECTS`・`LOW_LATENCY`・`PRESENT_SYNC`・`EXCLUSIVE_FULLSCREEN`・`HEADLESS`・`DIRECT_DISPLAY` | `state` で決まる |
| `PROTECTED_CONTENT`・`STEREO`・`MULTISAMPLED`・`SUSPEND_RETENTION`・`COLOR_SPACE_DISPLAY_P3_LINEAR`・`COLOR_SPACE_REC2020_LINEAR` | `Unsupported`・`Undocumented`・根拠なし |
| そのほかの鍵 | `UNLISTED_FEATURE_QUERY` |

表の鍵は `SURFACE_` を省いて書く。`state` で決まる答えは次の 3 つ。

| `state` | 段階 | 理由 | 根拠 |
| ------- | ---- | ---- | ---- |
| `Enabled` | `S2` | なし | `RuntimeApi` |
| `NotEnabled` | `Unsupported` | `NotSupported` | `RuntimeApi` |
| `Unavailable` | `S0` | なし | なし |

## 背後実装の答え

Metal・CUDA・Vulkan の能力を決める純粋関数は、同じ捕捉の `FEATURE_SURFACE` の答えを `surface_extension_query` に渡す。どの device も表示の拡張を有効にしないので、`state` は `NotEnabled`。20 の鍵の答えはどれも同じで、`FEATURE_SURFACE` の答えと等しい。

| 背後実装 | 関数 | 段階 | 理由 | 根拠 |
| -------- | ---- | ---- | ---- | ---- |
| Metal | `metal_capability_of` | `Unsupported` | `NotSupported` | なし |
| CUDA | `cuda_capability_of` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| Vulkan（捕捉あり） | `vulkan_capability_of` | `Unsupported` | `NotSupported` | なし |
| Vulkan（捕捉なし） | `vulkan_capability_of` | `S0` | なし | なし |

「捕捉なし」は、関数に `None` を渡したときの値。

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/surface_extension_keys.rs` | 鍵の文字列と並び・ほかの一覧と重ならないこと・`surface` の段階 `S1`〜`S6` のそれぞれでの 300 通りの組の答え・`Unsupported` と `S0` の `surface` がそのまま返ること・一覧に無い鍵。feature `test-support` で、共通の規則の検査と、要求の拒否 |
| `crates/core/tests/strict_gate.rs` | `STRICT_WEBGPU_COMPLIANCE` の旗で 20 の鍵が絞られること |
| `crates/contract/src/backend_metal.rs`・`backend_cuda.rs` の `surface_extension_query_tests` | 捕捉と probe の値の組ごとの 20 の鍵の答え・名前の近い ID・共通の規則の検査。device は要らない |
| `crates/contract/src/backend_vulkan.rs` の `tests` の `surface_extension_keys_answer_like_the_surface_key`・`ids_next_to_the_surface_extension_keys_stay_unlisted`・`surface_extension_keys_pass_the_common_checks` | 捕捉が無い場合を含む、同じ確かめ。device は要らない |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test surface_extension_keys
cargo test -p fandhe-silicon-core --features test-support --test surface_extension_keys
cargo test -p fandhe-silicon-core --features test-support --test strict_gate
cargo test -p fandhe-silicon-core --doc surface_extension_key
cargo test -p fandhe-silicon-contract --all-features --lib surface_extension
```
