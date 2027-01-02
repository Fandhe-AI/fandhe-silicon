# Vulkan の compute パイプラインの生成の門（TASK-790）

Vulkan の背後実装の compute の口と `create_pipeline` の照らし、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/contract/src/backend_vulkan/compute.rs`。`VulkanDevice` の `ComputeOps`・計画の関数・生成の門 `PIPELINE_CREATION_ENABLED`（値は `cfg!(test)`。真になるのは契約の crate の単体試験のビルドだけ）
- `crates/contract/src/backend_vulkan.rs`。`Device::compute()` と `Device::accepted_pipeline_inputs` の上書き

## device の値

| 口 | 契約の crate の単体試験のビルド | ほかのビルド |
| -- | -------------------------------- | ------------ |
| `Device::compute()` | `Some` | `Some` |
| `Device::accepted_pipeline_inputs()` | `SpirV` だけ | 空 |
| `compute_extension_values` | `ComputeExtensionValues::new()` | `ComputeExtensionValues::new()` |

拒否の `reason` の末尾は、受け付ける種類が空のビルドでは `it accepts no inputs`、ほかは `accepted inputs are SpirV`。

`ComputeOps` の既定の本体を持つメソッドは上書きしない。

## `create_pipeline` の照らす順と返す値

上の行から順に照らし、当たった行の値を返す。1〜6 の拒否と、門を通らない入力は、パイプライン生成の下位の API を呼ばず、表も変えない。
1 行目のロストの確認は、未回収の投入の fence の状態を下位の API で取得し、ロストを観測すれば device をロストへ移すことがある。

| 順 | 照らすもの | 返す値 |
| -- | ---------- | ------ |
| 1 | device のロストの後 | `DeviceLost { generation }` |
| 2 | 入力が `Wgsl` か知らない variant | `Unsupported { op: "create_pipeline", backend: Vulkan }` |
| 2 | 入力が `SpirV`・`Wgsl` のほかの 9 種 | `ArtifactRejected { kind: "unsupported-input" }` |
| 3 | `slots` の重複 | `InvalidArgument` |
| 4 | `slots` の数が上限を超える | `InvalidArgument` |
| 5 | `slots` の番号が 30 を超えるか、device の `maxPerSetDescriptors` 以上 | `InvalidArgument` |
| 6 | 入口名が NUL を含む | `InvalidArgument` |
| 7 | 上の全部を通り、門の表の 1 行と語の列・入口名が完全に一致し、その行の番号が全部 `slots` にあり、行の要る版と `LocalSize` が device に収まる入力（契約の crate の単体試験のビルド） | パイプラインを作り `Ok(PipelineHandle)`。下位の失敗は次の節の値 |
| 7 | 上の全部を通ったほかの入力と、ほかのビルドの全部の入力 | `Unsupported { op: "create_pipeline", backend: Vulkan }` |

`slots` の数の上限は、物理 device の `maxPerStageDescriptorStorageBuffers`・`maxDescriptorSetStorageBuffers`・`maxPerStageResources` の最小。

`slots` の番号は 2 つの上限に照らす。決まった値 30（30 は通り、31 から拒む）と、物理 device の `maxPerSetDescriptors`
（番号がこの値以上なら拒む）。`slots` の並びで最初に外れた番号の拒否を返し、1 つの番号では 30 を先に照らす。番号の飛びは拒まない。
実効の Vulkan の版が 1.3 より古い device では `maxPerSetDescriptors` を読まずに 0 とし、`slots` が空でない配置を全部拒む。

どの上限も `request` の中で 1 回だけ読む。拒否の理由にソース・語の列・入口名は載らない。

門の表は `compute.rs` の `ADMITTED_KERNELS` で、行は次の 3 つ。語の列と入口名が 1 行と完全に一致し、その行の番号が
全部 `slots` にあり、行の要る版と `LocalSize` が device に収まる入力だけが門を通る。`slots` にほかの番号があってもよい。
一般の SPIR-V の検証はしない。

版と `LocalSize` は次のとおり照らす。

- 要る版が 1.3 の行は、実効の版が 1.3 以上の device だけを通す。実効の版を読んでいないときは 1.0 とする
- `LocalSize` の各軸が `maxComputeWorkGroupSize` 以下で、3 軸の積が `maxComputeWorkGroupInvocations` 以下

| 語の列 | 語数 | 入口名 | storage buffer の番号 | 定数のバイト数 |
| ------ | ---- | ------ | --------------------- | -------------- |
| `ADMITTED_WORDS` | 34 | `k` | なし | 0 |
| `SCALE_ADD_WORDS` | 414 | `main` | 0・1 | 8 |
| `INCREMENT_WORDS` | 340 | `main` | 0・1 | 0 |

`ADMITTED_WORDS` は storage buffer も push constant も使わず、何もしない compute の入口を持つ。
`SCALE_ADD_WORDS`・`INCREMENT_WORDS` の中身は `compute.rs` の定数。この 3 行の要る版は 1.0。

契約の crate の単体試験のビルドの門は、`test_kernels.rs` の次の 6 行も見る（TASK-507）。ほかのビルドには無い。
入口名は `main`、共有メモリは 0、要る版は 1.3（SPIR-V 1.6）。束縛の長さは、記録の時点に照らす
（[vulkan-dispatch-record](vulkan-dispatch-record.md)）。

| 語の列 | 語数 | storage buffer の番号 | 定数のバイト数 | `LocalSize` |
| ------ | ---- | --------------------- | -------------- | ----------- |
| `GEMM_WORDS` | 666 | 0・1・2 | 12 | `[8, 8, 1]` |
| `TOPK_WORDS` | 945 | 0・1・2 | 8 | `[64, 1, 1]` |
| `RELU_WORDS` | 352 | 0・1 | 4 | `[64, 1, 1]` |
| `EW_ADD_WORDS` | 534 | 0・1・2 | 4 | `[64, 1, 1]` |
| `BATCH_SCORES_WORDS` | 828 | 0・1・2 | 12 | `[16, 16, 1]` |
| `BATCH_TOPK_WORDS` | 1465 | 0・1・2 | 8 | `[256, 1, 1]` |

後の 3 つのソースは [vulkan-flow-kernels](vulkan-flow-kernels.md)。

実効の版が 1.3 より古い device では、番号のある配置を 5 行目が先に拒むので、この 6 行の版の照らしはその後の守りになる。

## 生成の順と持つ物

下位の呼び出しは、shader module、set 0 の layout（`slots` の各番号に storage buffer を 1 個）、pipeline layout（compute の段の
push constant 128 バイト）、compute パイプライン、shader module の破棄、記述子 pool（4 セット分）の順。
pool の大きさは storage buffer が `4 × slots の数` 個で、`slots` が空なら 1 個。
途中で失敗したら、作った物を逆の順に 1 回ずつ破棄してから返し、表も次の識別子も変えない。
表の 1 件は、`slots` の写し・カーネルの事実・記述子セットの空きの管理も持つ（`docs/vulkan-dispatch-record.md`）。

識別子は 1 から払い出し、再利用しない。尽きたら下位の API を呼ばずに
`BackendFailure { op: "create_pipeline", detail: "pipeline id space is exhausted" }` を返す。

## 下位の失敗の値

| 結果コード | 返す値 |
| ---------- | ------ |
| `ERROR_DEVICE_LOST` | `DeviceLost { generation }`。device をロストへ移す |
| `ERROR_OUT_OF_HOST_MEMORY`・`ERROR_OUT_OF_DEVICE_MEMORY` | `BackendFailure` |
| ほか（`create_shader_module`） | `ArtifactRejected { kind: "spir-v" }` |
| ほか（`create_compute_pipelines`） | `ArtifactRejected { kind: "compute-pipeline" }` |
| ほか（set layout・pipeline layout・記述子 pool の作成） | `BackendFailure` |

`DeviceLost` 以外の値は、失敗した呼び出しの名前と結果コードを持つ。`BackendFailure` の `op` は呼び出しの名前。

## device の破棄での解放

feature `hot-reload` のビルドでは、差し替えで使わなくなった物を先に破棄する（[pipeline-replace](pipeline-replace.md)）。
表の pool・パイプライン・pipeline layout・set layout は、device の `Drop` が queue の仕事を待った後、logical device を
破棄する前に 1 回ずつ破棄する。待ちを確かめられなかったときは破棄せずに手放す。

## 試験

device に触らない試験は `crates/contract/src/backend_vulkan/compute.rs` の `mod tests`。生成の順、失敗ごとの破棄の列、識別子の枯渇、
解放は、記録するだけの呼び出しで確かめる。

device の要る試験は `crates/contract/tests/backend_vulkan_create_pipeline.rs`（どれも `#[ignore]`）。
この試験は門が閉じたビルドの契約の crate を外から使う。

| 試験 | 確かめること |
| ---- | ------------ |
| `compute_port_is_present_and_accepts_no_inputs` | `compute()` が `Some`、受け付ける種類が空、`compute_extension_values` が `ComputeExtensionValues::new()` |
| `spirv_and_wgsl_are_unsupported` | `SpirV` と `Wgsl` が `Unsupported` で、その後も確保できる |
| `other_inputs_are_rejected_as_artifacts` | 残り 9 種が `ArtifactRejected`。11 種とも問合せの値と成否が一致する |
| `layout_and_entry_point_are_checked_before_the_gate` | 重複した `slots` と NUL を含む入口名の拒否、入力の種類が重複より先 |
| `create_pipeline_after_the_loss_returns_device_lost` | 模擬のロストの後は `DeviceLost` |

もう 1 組は `compute.rs` の `mod pipeline_device_tests` で、契約の crate の単体試験のビルドで動く。
下位の作成へ進める入力は、門の表の行と一致し、その行の番号が `slots` に全部あるものだけ。この module の試験は
`ADMITTED_WORDS` の行を使う。

| 試験 | 確かめること |
| ---- | ------------ |
| `create_pipeline_returns_a_handle` | `slots` が `[]`・`[0]`・`[0, 1, 4]` で `Ok`。識別子が全部違い、device の識別子を持つ |
| `accepted_inputs_match_the_kind_check` | 受け付ける種類が `SpirV` だけで、11 種とも問合せの値と成否が一致する |
| `pipelines_are_released_with_the_device` | 64 個作り、投入の完了の後に device を落とせて、作り直した device でも `Ok` |
| `create_pipeline_after_the_loss_leaves_the_table_unchanged`（feature `fault-injection`） | 模擬のロストの後は `DeviceLost` で、表の件数と最後の識別子が変わらない |

device に触らない `test_kernels.rs` の `mod tests` は、次を確かめる。

| 試験 | 確かめること |
| ---- | ------------ |
| `the_words_are_the_fixed_spirv_modules` | 6 つの語の列の SHA-256 |
| `every_added_row_checks_the_lengths_and_the_version_its_words_need` | 足した行が要る長さの関数を持ち、SPIR-V 1.6 の行が 1.3 を要る |
| `a_device_outside_the_version_or_the_local_size_is_refused_before_any_call` | 版 1.2、`LocalSize` の各軸か総数が 1 足りない上限で、下位を呼ばずに `Unsupported`。ちょうどの上限では作る |

device の要らない試験は `crates/contract/tests/backend_vulkan_pipeline_gate.rs`（ソースの行を照らす）。

| 試験 | 確かめること |
| ---- | ------------ |
| `pipeline_creation_gate_stays_closed_outside_unit_tests` | 門の値の行、門の呼び出しと拒否の返却の行、門と表と版・大きさの照らしの本体がある。照らしは `admit_pipeline` に 1 つだけあり、作成がそれを下位の作成より前に通る |
| `a_replacement_follows_the_creation_gate_and_builds_without_a_lock` | 中身の差し替えも同じ `admit_pipeline` を通る（[pipeline-replace](pipeline-replace.md)） |
| `creation_loss_is_settled_after_the_table_lock` | ロストの印を立てる行が表の錠を持つブロックの中にあり、ロストへ移す行がそのブロックより後にある |
| `pipelines_are_released_before_the_device_is_destroyed` | `VulkanDevice` の `Drop` で待ちの後にパイプラインの解放があり、logical device の破棄は `Native` の `Drop` にある |

事実と、それを守る試験の対応は次のとおり。

| 事実 | 守る試験 |
| ---- | -------- |
| 固定の入力で `Ok(PipelineHandle)` | `create_pipeline_returns_a_handle`・`accepted_inputs_match_the_kind_check` |
| ロストの後の `DeviceLost` と、表が変わらないこと | `create_pipeline_after_the_loss_leaves_the_table_unchanged`・`create_pipeline_after_the_loss_returns_device_lost` |
| 作成の失敗で返す値と、作りかけの物の破棄 | `mod tests` の、記録するだけの呼び出しの試験 |
| 作成が `ERROR_DEVICE_LOST` を返した後に、device をロストへ移すこと | `creation_loss_is_settled_after_the_table_lock`。ソースの行で守り、device で起こして確かめてはいない |
| device の `Drop` で 1 回ずつ破棄すること | `pipelines_are_released_with_the_device`・`release_destroys_each_object_once_unless_leaking` |
| logical device の破棄より前という順 | `pipelines_are_released_before_the_device_is_destroyed`。ソースの並びで守る |

## 語の列の検証

次の 34 語は `ADMITTED_WORDS` と同じ順。ファイルに書いて `spirv-val` に渡すコマンドは次のとおり。

```sh
words="0x07230203 0x00010000 0x00000000 0x00000005 0x00000000 0x00020011
0x00000001 0x0003000e 0x00000000 0x00000001 0x0004000f 0x00000005
0x00000003 0x0000006b 0x00060010 0x00000003 0x00000011 0x00000001
0x00000001 0x00000001 0x00020013 0x00000001 0x00030021 0x00000002
0x00000001 0x00050036 0x00000001 0x00000003 0x00000000 0x00000002
0x000200f8 0x00000004 0x000100fd 0x00010038"
file="$(mktemp)"
python3 -c 'import struct,sys; sys.stdout.buffer.write(struct.pack("<34I", *(int(w, 16) for w in sys.argv[1].split())))' "$words" > "$file"
spirv-val --target-env vulkan1.0 "$file"
```

ほかの 2 つの語の列は `compute.rs` の定数。語を小端の 32 ビットで並べたバイト列の SHA-256 は次のとおり。

| 語の列 | 語数 | SHA-256 |
| ------ | ---- | ------- |
| `SCALE_ADD_WORDS` | 414 | `bb6c76f1e8b8ab84c30711bbbd45a42e510dd707657921e61e55024717ecf1e2` |
| `INCREMENT_WORDS` | 340 | `168409b71ef845d856833288311013937209f39f709b639323840bac898a4164` |

次のコマンドは、`compute.rs` から 2 つの語の列を取り出して、語数と SHA-256 を出す。

```sh
python3 -I - crates/contract/src/backend_vulkan/compute.rs <<'PY'
import hashlib, re, struct, sys
source = open(sys.argv[1], encoding="utf-8").read()
for name in ("SCALE_ADD_WORDS", "INCREMENT_WORDS"):
    body = re.search(r"const " + name + r": \[u32; \d+\] = \[(.*?)\];", source, re.S).group(1)
    words = [int(word, 0) for word in re.findall(r"0x[0-9a-fA-F]+|\d+", body)]
    digest = hashlib.sha256(struct.pack(f"<{len(words)}I", *words)).hexdigest()
    print(name, len(words), digest)
PY
```

## コマンド

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::compute
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_create_pipeline
cargo test -p fandhe-silicon-contract --test backend_vulkan_pipeline_gate
```

1 つ目は単体試験のビルドの device の要る試験が、2 つ目は device の要る試験の全部が `ignored` になる。
device の要る試験を流すときは `-- --ignored` を足す。

## 完了の条件の確かめ（5/6）

| 段 | PR | 短い SHA |
| -- | -- | -------- |
| 1/6 | #22731 | `d4e9173d` |
| 2/6 | #22735 | `1e60336d` |
| 3/6 | #22750 | `ea212fb8` |
| 4/6 | #22774 | `3ba00034` |

### 試験

| ファイルと module | device の要否 | 本数 | 名前 | 数えたコマンド |
| ----------------- | ------------- | ---- | ---- | -------------- |
| `crates/contract/src/backend_vulkan/compute.rs` の `mod tests` | 要らない | 18 | `accepted_inputs_follow_the_gate_value`・`checks_run_in_a_fixed_order`・`creation_runs_in_order_and_ids_start_at_one`・`descriptor_pool_size_overflow_is_rejected`・`driver_failures_are_mapped_per_call`・`duplicate_slots_report_the_first_repeated_number`・`each_failed_creation_destroys_what_was_made`・`entry_point_with_nul_is_rejected`・`every_input_variant_is_classified_with_and_without_the_gate`・`exhausted_ids_call_nothing`・`gate_admits_only_the_fixed_words_and_entry_point`・`gate_is_open_in_the_unit_test_build`・`push_constant_range_and_descriptor_pool_sizes`・`release_destroys_each_object_once_unless_leaking`・`set_layout_bindings_keep_the_given_order`・`slot_count_is_limited`・`slots_become_bindings_in_the_given_order`・`storage_buffer_limit_is_the_smallest_of_the_three_limits` | A から B を除く |
| `crates/contract/tests/backend_vulkan_create_pipeline.rs` | 要る（門が閉じたビルド） | 5 | `compute_port_is_present_and_accepts_no_inputs`・`create_pipeline_after_the_loss_returns_device_lost`・`layout_and_entry_point_are_checked_before_the_gate`・`other_inputs_are_rejected_as_artifacts`・`spirv_and_wgsl_are_unsupported` | C |
| `crates/contract/src/backend_vulkan/compute.rs` の `mod pipeline_device_tests` | 要る（単体試験のビルド） | 5 | `accepted_inputs_match_the_kind_check`・`create_pipeline_after_the_loss_leaves_the_table_unchanged`・`create_pipeline_returns_a_handle`・`pipelines_are_released_with_the_device`・`pipelines_record_where_they_came_from` | B |
| `crates/contract/tests/backend_vulkan_pipeline_gate.rs` | 要らない | 4 | `creation_loss_is_settled_after_the_table_lock`・`no_pipeline_origin_runs_in_product_builds`・`pipeline_creation_gate_stays_closed_outside_unit_tests`・`pipelines_are_released_before_the_device_is_destroyed` | D |

```sh
# A
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::compute -- --list
# B
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::compute -- --list --ignored
# C
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_create_pipeline -- --list --ignored
# D（`--features backend-vulkan` を足しても同じ本数）
cargo test -p fandhe-silicon-contract --test backend_vulkan_pipeline_gate -- --list
```

### 依存の増減

外部の依存と feature の追加は 0。4 つの squash の `*.toml`・`*.lock` の差は、2/6 の `crates/contract/Cargo.toml` の `[[test]]` 1 項目だけ。
各 `<SHA>` に次のコマンドを流した。

```sh
git diff --stat <SHA>^ <SHA> -- '*.toml' '*.lock'
```

### CI

main の push の `ci.yml` の run `51006348960`（headSha `9621cb1746ce48d1f6242a0be5c853e7b3fce2e3`。4/6 の squash を祖先に持つ）の結論は `success`。

```sh
git merge-base --is-ancestor 3ba00034 9621cb1746ce48d1f6242a0be5c853e7b3fce2e3
gh run view 51006348960 --json conclusion,headSha,jobs
```
