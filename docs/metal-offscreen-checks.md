# Metal の背後実装の描画先の作成の入力の検査と失敗の値（TASK-382）の所在と本リポの現状

Metal の背後実装の `create_offscreen_target`・`create_offscreen_target_with_depth` が、Metal の呼び出しの前に照らす順と、作れなかったときに返す値の、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-382。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 照らしの順 | `crates/contract/src/backend_metal.rs` の `offscreen_target_request`（`imp` の外。device に触らない） | 同ファイル |
| 失敗の値 | 同ファイルの `create_target`（`imp` の外。device に触らない） | 同ファイル |
| 入力の計画 | 同ファイルの `offscreen_target_plan`（色）・`offscreen_pair_plan`（色と深度の組。深度のバイト数が必ずある）（共通の crate の検査の関数を呼ぶ。所在は [offscreen-target-check](offscreen-target-check.md)） | 同ファイル |
| 照らし終えた内容 | 同ファイルの module `checked_target` の `CheckedTarget`（`imp` の外。device に触らない）。フィールドは module の外から書けず、作る口は入力の計画を通す `color`・`color_and_depth` だけ。Metal のテクスチャを作る `new_target`・`new_target_texture` は、この値だけを受ける | 同ファイル |
| 形式の写し | `imp` の中の `metal_target_format`。色と深度の形式を、Metal の形式と用途に写す | 同ファイル |
| 作成の 2 つ | `imp` の中の `impl GraphicsOps for MetalDevice`（作る形・表・破棄は [metal-offscreen-target](metal-offscreen-target.md)） | 同ファイル |
| 試験専用の差し込み | `imp` の中の `TargetCreationProbe`（`#[cfg(all(test, feature = "graphics"))]`）。Metal の作成を呼びに来た回数を数え、指定した回を作れなかったことにする。製品のビルドには無い | 同ファイル |
| device に触らない試験 | `backend_metal::offscreen_request_tests`（`#[cfg(all(test, feature = "graphics"))]`） | 下の「確かめ方」 |
| device の要る試験 | `backend_metal` の `imp::offscreen_check_device_tests`（`#[cfg(all(test, feature = "graphics"))]`）と `crates/contract/tests/backend_metal_offscreen_checks.rs`（`#![cfg(target_os = "macos")]`。feature は `backend-metal`・`graphics`。模擬の 1 本だけが `fault-injection` の下） | 下の「確かめ方（4/6）」 |
| 4 GiB の 1 枚の試験 | `crates/contract/tests/backend_metal_offscreen_large.rs`（`#![cfg(target_os = "macos")]`。feature は `backend-metal`・`graphics`） | 下の「4 GiB の 1 枚の試験（5/6）」 |

## 入力の検査と失敗の値（1/6〜3/6）

2 つの口は、次の順に照らしてから作る。

1. ロストの後は、呼んだ時点の `generation()` を載せた `DeviceLost`。0 や上限を超える幅・高さを渡しても同じ。
2. 登録済みの完了の callback を駆動し、払い出す世代を読む。駆動の間にロストしたら、3 に進まず `DeviceLost`。
3. 幅か高さが 0、または device が持つ `limits().max_texture_size` を超えれば `InvalidArgument`。上限ちょうどは通す。
4. 形式を Metal の形式に写す。写せない値は `Unsupported`。
5. Metal のテクスチャを作り、表に入れる。

- 深度つきの口は、色と深度の両方の 3・4 を終えてから、色のテクスチャを作る。
- 1〜4 で返すときは、Metal のテクスチャの作成を呼ばず、描画先の表と次の識別子を変えない。
- Metal が作れなかったときと、識別子が尽きたときは `AllocationFailed { requested_bytes }`。`requested_bytes` は、作れなかったテクスチャの形式の 1 画素のバイト数 × 幅 × 高さ。

| 作れなかったテクスチャ | 1 画素のバイト数 |
| ---------------------- | ---------------- |
| 色の `Rgba8Unorm`・`Bgra8Unorm` | 4 |
| 色の `Rgba32Float` | 16 |
| 深度の `Depth32Float` | 4（色の形式によらない） |

- 深度のテクスチャが作れなかったときは、先に作った色を表から外してから返す。外した識別子は再び払い出さない。
- 深度つきの口が返す 2 つの handle の世代は同じ。

### 確かめ方

device の要らない試験（Linux でも流れる）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib offscreen_request_tests
```

`test result: ok. 9 passed; 0 failed; 0 ignored` の形で通る。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `the_request_checks_drives_checks_again_and_then_plans` | ロストの照らし、駆動、もう 1 度の照らし、入力の計画の順に 1 回ずつ呼び、駆動の後の世代を返す |
| `a_lost_device_wins_over_rejected_sizes_without_driving` | ロスト済みなら、0 と上限超過の幅・高さでも `DeviceLost` で、駆動も計画も呼ばない |
| `a_loss_during_the_drive_is_returned_before_the_plan` | 駆動の間にロストしたら、計画を呼ばずに `DeviceLost` |
| `rejected_sizes_are_invalid_argument_for_every_format` | 3 つの色の形式と深度の有無のどれでも、0 と上限超過が `InvalidArgument` で、同じ引数なら同じ値。形式の写しは呼ばない |
| `each_target_pairs_its_own_format_with_its_own_bytes` | 色だけの口と組の口が、色の 3 形式と 3 つの大きさ（16384×16384 を含む）で、色には色の形式とバイト数、深度には深度の形式とバイト数を組にし、幅と高さを入れ替えない |
| `a_format_without_a_native_counterpart_is_returned_as_is` | 形式の写しのエラーをそのまま返す。組の口は、色と深度のどちらが写せなくてもエラー |
| `a_failed_creation_reports_the_bytes_of_its_own_format` | 作れなかったときの値が、`Rgba32Float` の色と深度のそれぞれで、その描画先のバイト数で、表に入れない |
| `an_exhausted_table_reports_the_same_value_and_drops_the_resource_once` | 識別子が尽きたときも同じ値で、作った資源は 1 回だけ落ちる |
| `a_created_resource_is_registered_under_the_returned_id` | 作れたときは、表が払い出した識別子を返す |

macOS の型検査:

```bash
cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal,graphics,fault-injection -- -D warnings
```

## device の要る試験（4/6）

どの試験も Metal の device に触るので `#[ignore]` を付けてあり、専用の実機の回でだけ流す。

`imp::offscreen_check_device_tests` の 5 本は、具体型の device で、描画先の表の件数・次の識別子・Metal の作成を呼びに来た回数も照らす。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `zero_and_over_limit_sizes_are_rejected_before_the_metal_call` | 0 と 16384 を超える幅・高さの 6 組が、3 つの形式と 2 つの口で `InvalidArgument`。呼び直しても同じ値で、作成の回数は 0、表と次の識別子は変わらない。その後の作成は通る |
| `the_boundary_is_the_limit_held_by_the_device` | `max_texture_size` を 8 にした device で、9 は `InvalidArgument`、8×8 は 2 つの口とも通る |
| `an_injected_color_failure_reports_the_bytes_of_the_color_format` | 色のテクスチャを作れなかったことにすると、2 つの口とも色の形式のバイト数の `AllocationFailed`。深度の作成は呼ばず、表は変わらない。その後の作成は通る |
| `an_injected_depth_failure_reports_the_depth_bytes_and_removes_the_color` | 深度のテクスチャを作れなかったことにすると、色の 3 形式のどれでも 4 × 幅 × 高さの `AllocationFailed`。色は表に残らず、その識別子は再び払い出されない |
| `rejected_sizes_are_device_lost_after_a_loss` | ロストの後は、0 と上限超過の幅・高さでも、その時点の世代の `DeviceLost`。作成の回数は 0、表は変わらない |

`crates/contract/tests/backend_metal_offscreen_checks.rs` の 2 本は、公開の口（`MetalDeviceProvider::request` が返す `Box<dyn Device>`）から作る。1 本目は feature `fault-injection` の無い組でも流れる。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `zero_and_over_limit_sizes_are_invalid_argument_through_the_public_device` | 0 と `limits().max_texture_size` を超える幅・高さが、3 つの形式と 2 つの口で `InvalidArgument`。前後に作った描画先の識別子が続く |
| `simulated_allocation_failure::a_simulated_allocation_failure_leaves_the_device_creating_targets` | 故障の差し込みのデコレータ `FaultInjecting`（筋書き `AllocationFails`）越しの作成が、渡した大きさの `AllocationFailed`。device の作成は呼ばれず、その後の作成は通る |

デコレータは作成の呼び出しの全体を差し替えるので、背後実装が計算した `requested_bytes` は見ない。計算した値は、`TargetCreationProbe` を使う 2 本が確かめる。

### 確かめ方（4/6）

macOS で、device を使わずに数だけ確かめる（`--ignored` は付けない）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib offscreen_check_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_offscreen_checks
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_offscreen_checks
```

順に `5 ignored`・`1 ignored`・`2 ignored` の形で通る。Linux では 1 つ目の module はコンパイルされず、ほかの 2 つは `running 0 tests` になる。

## 4 GiB の 1 枚の試験（5/6）

`crates/contract/tests/backend_metal_offscreen_large.rs` の `one_target_of_four_gib_is_created_or_reports_its_exact_bytes` は、入力の検査を通る最大の描画先（16384×16384 の `Rgba32Float`、4,294,967,296 バイト）を公開の口で 1 枚だけ作る。

| 返った値 | 試験の扱い |
| -------- | ---------- |
| `Ok` | 描かずにすぐ破棄し、`created` の行を出して通る |
| `AllocationFailed { requested_bytes: 4294967296 }` | `failed` の行を出して通る |
| ほかの `Err` | 落ちる |

- 出る行は `offscreen_large: created 16384x16384 Rgba32Float requested_bytes=4294967296` の形（`--nocapture` を付ける）。
- `created` の行は、作成が通ったことだけを示す。作れなかったときの値は、`TargetCreationProbe` を使う上の 2 本が確かめる。
- 4 GiB を確保するので、`#[ignore]` の理由にそれを書き、ほかの device の試験とは別のファイルに置く。専用の実機の回で単独で流す。

### 確かめ方（5/6）

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_offscreen_large
```

macOS では `1 ignored` の形で通る（`--ignored` は付けない）。Linux では `running 0 tests` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/6〜3/6 | 入力の検査と失敗の値 | #4603・#4604・#4605 |
| 4/6 | device の要る試験 | #4606 |
| 5/6 | 4 GiB の 1 枚の試験 | #4607 |
