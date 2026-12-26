# 作ったパイプラインの中身を利用者に見せる口（TASK-542）

`contract` の背後実装が、作ったパイプラインの中身を型を消した借用で利用者に見せる口の、部品の所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。

## 背後実装によらない部品（2/4）

| 名前 | 場所 | 動き |
| ---- | ---- | ---- |
| `API_SHADER_MODULE_AS_CUSTOM` | `crates/core/src/capability.rs` | 能力の問合せの鍵。値は `api:wgpu/src/api/shader_module.rs:as_custom:31` |
| `API_PIPELINE_CACHE_AS_CUSTOM` | 同上 | 能力の問合せの鍵。値は `api:wgpu/src/api/pipeline_cache.rs:as_custom:93` |
| `read_native` | `crates/core/src/device.rs` | 型を消した借用を、指定した型として閉包に 1 回だけ渡す。型が違えば閉包を呼ばずに `None` |

2 つの鍵は、鍵の一覧（`FEATURE_QUERY_KEYS`・`DOWNLEVEL_QUERY_KEYS`・`LIMIT_QUERY_KEYS`）に入れない。

```sh
cargo test -p fandhe-silicon-core --test native_function_parts
```
