#include <metal_stdlib>
using namespace metal;

// N・G の入口。束縛は入力 buffer(0..k)、出力 buffer(k)、印 buffer(k+1)、定数 buffer(k+2)。
// 1 threadgroup は 256 thread で、要素の添字は (base_group + 位置) * 256 + thread 番号。

struct Params {
  ulong n;
  ulong m;
  ulong base_group;
  uint phase;
  uint pad;
};

constant ulong kBlock = 256;

kernel void fandhe_native_f16_fma_n(
    device const half* a [[buffer(0)]],
    device const half* b [[buffer(1)]],
    device const half* c [[buffer(2)]],
    device half* out [[buffer(3)]],
    device uint* marker [[buffer(4)]],
    constant Params& p [[buffer(5)]],
    uint tid [[thread_index_in_threadgroup]],
    uint3 tgpig [[threadgroup_position_in_grid]]) {
  ulong g = p.base_group + tgpig.x;
  ulong i = g * kBlock + tid;
  if (g == 0 && tid == 0) {
    marker[0] = 0x4E;
  }
  if (i < p.n) {
    out[i] = fma(a[i], b[i], c[i]);
  }
}

kernel void fandhe_native_subgroup_sum_u32_n(
    device const uint* x [[buffer(0)]],
    device uint* out [[buffer(1)]],
    device uint* marker [[buffer(2)]],
    constant Params& p [[buffer(3)]],
    threadgroup uint* partials [[threadgroup(0)]],
    uint tid [[thread_index_in_threadgroup]],
    uint3 tgpig [[threadgroup_position_in_grid]],
    uint lane [[thread_index_in_simdgroup]],
    uint simd_idx [[simdgroup_index_in_threadgroup]],
    uint simd_count [[simdgroups_per_threadgroup]]) {
  ulong g = p.base_group + tgpig.x;
  ulong i = g * kBlock + tid;
  if (g == 0 && tid == 0) {
    marker[0] = 0x4E;
  }
  uint v = i < p.n ? x[i] : 0u;
  uint s = simd_sum(v);
  if (lane == 0) {
    partials[simd_idx] = s;
  }
  threadgroup_barrier(mem_flags::mem_threadgroup);
  if (tid == 0) {
    uint total = 0u;
    for (uint k = 0; k < simd_count; ++k) {
      total += partials[k];
    }
    out[g] = total;
  }
}

kernel void fandhe_native_subgroup_sum_f32_n(
    device const float* x [[buffer(0)]],
    device float* out [[buffer(1)]],
    device uint* marker [[buffer(2)]],
    constant Params& p [[buffer(3)]],
    threadgroup float* partials [[threadgroup(0)]],
    uint tid [[thread_index_in_threadgroup]],
    uint3 tgpig [[threadgroup_position_in_grid]],
    uint lane [[thread_index_in_simdgroup]],
    uint simd_idx [[simdgroup_index_in_threadgroup]],
    uint simd_count [[simdgroups_per_threadgroup]]) {
  ulong g = p.base_group + tgpig.x;
  ulong i = g * kBlock + tid;
  if (g == 0 && tid == 0) {
    marker[0] = 0x4E;
  }
  float v = i < p.n ? x[i] : 0.0f;
  float s = simd_sum(v);
  if (lane == 0) {
    partials[simd_idx] = s;
  }
  threadgroup_barrier(mem_flags::mem_threadgroup);
  if (tid == 0) {
    float total = 0.0f;
    for (uint k = 0; k < simd_count; ++k) {
      total += partials[k];
    }
    out[g] = total;
  }
}

// G の入口。simd_sum と float の atomic を使わず、threadgroup のメモリと整数の atomic で再現する。
// 印は全体の番号 0 の thread 0 だけが 0x47 を 1 回書く。
kernel void fandhe_native_f16_fma_g(
    device const half* a [[buffer(0)]],
    device const half* b [[buffer(1)]],
    device const half* c [[buffer(2)]],
    device half* out [[buffer(3)]],
    device uint* marker [[buffer(4)]],
    constant Params& p [[buffer(5)]],
    uint tid [[thread_index_in_threadgroup]],
    uint3 tgpig [[threadgroup_position_in_grid]]) {
  ulong g = p.base_group + tgpig.x;
  ulong i = g * kBlock + tid;
  if (g == 0 && tid == 0) {
    marker[0] = 0x47;
  }
  if (i < p.n) {
    out[i] = half(fma(float(a[i]), float(b[i]), float(c[i])));
  }
}

kernel void fandhe_native_subgroup_sum_u32_g(
    device const uint* x [[buffer(0)]],
    device uint* out [[buffer(1)]],
    device uint* marker [[buffer(2)]],
    constant Params& p [[buffer(3)]],
    threadgroup uint* buf [[threadgroup(0)]],
    uint tid [[thread_index_in_threadgroup]],
    uint3 tgpig [[threadgroup_position_in_grid]]) {
  ulong g = p.base_group + tgpig.x;
  ulong i = g * kBlock + tid;
  if (g == 0 && tid == 0) {
    marker[0] = 0x47;
  }
  buf[tid] = i < p.n ? x[i] : 0u;
  threadgroup_barrier(mem_flags::mem_threadgroup);
  for (uint s = 128; s > 0; s >>= 1) {
    if (tid < s) {
      buf[tid] += buf[tid + s];
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
  }
  if (tid == 0) {
    out[g] = buf[0];
  }
}

kernel void fandhe_native_subgroup_sum_f32_g(
    device const float* x [[buffer(0)]],
    device float* out [[buffer(1)]],
    device uint* marker [[buffer(2)]],
    constant Params& p [[buffer(3)]],
    threadgroup float* buf [[threadgroup(0)]],
    uint tid [[thread_index_in_threadgroup]],
    uint3 tgpig [[threadgroup_position_in_grid]]) {
  ulong g = p.base_group + tgpig.x;
  ulong i = g * kBlock + tid;
  if (g == 0 && tid == 0) {
    marker[0] = 0x47;
  }
  buf[tid] = i < p.n ? x[i] : 0.0f;
  threadgroup_barrier(mem_flags::mem_threadgroup);
  for (uint s = 128; s > 0; s >>= 1) {
    if (tid < s) {
      buf[tid] += buf[tid + s];
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
  }
  if (tid == 0) {
    out[g] = buf[0];
  }
}

// phase 0 が出力を 0 にし、phase 1 が x[i] を比較交換の繰り返しで out[i % m] へ加える。
kernel void fandhe_native_atomic_add_f32_g(
    device const float* x [[buffer(0)]],
    device atomic_uint* out [[buffer(1)]],
    device uint* marker [[buffer(2)]],
    constant Params& p [[buffer(3)]],
    uint tid [[thread_index_in_threadgroup]],
    uint3 tgpig [[threadgroup_position_in_grid]]) {
  ulong g = p.base_group + tgpig.x;
  ulong i = g * kBlock + tid;
  if (p.phase == 0) {
    if (i < p.m) {
      atomic_store_explicit(&out[i], 0u, memory_order_relaxed);
    }
    return;
  }
  if (g == 0 && tid == 0) {
    marker[0] = 0x47;
  }
  if (i < p.n) {
    ulong j = i % p.m;
    uint old = atomic_load_explicit(&out[j], memory_order_relaxed);
    while (!atomic_compare_exchange_weak_explicit(
        &out[j], &old, as_type<uint>(as_type<float>(old) + x[i]),
        memory_order_relaxed, memory_order_relaxed)) {
    }
  }
}

#if __METAL_VERSION__ >= 300
// phase 0 が出力を 0 にし、phase 1 が x[i] を out[i % m] へ加える。印は phase 1 だけが書く。
kernel void fandhe_native_atomic_add_f32_n(
    device const float* x [[buffer(0)]],
    device atomic<float>* out [[buffer(1)]],
    device uint* marker [[buffer(2)]],
    constant Params& p [[buffer(3)]],
    uint tid [[thread_index_in_threadgroup]],
    uint3 tgpig [[threadgroup_position_in_grid]]) {
  ulong g = p.base_group + tgpig.x;
  ulong i = g * kBlock + tid;
  if (p.phase == 0) {
    if (i < p.m) {
      atomic_store_explicit(&out[i], 0.0f, memory_order_relaxed);
    }
    return;
  }
  if (g == 0 && tid == 0) {
    marker[0] = 0x4E;
  }
  if (i < p.n) {
    atomic_fetch_add_explicit(&out[i % p.m], x[i], memory_order_relaxed);
  }
}
#endif
