// N の 4 入口。束縛は入力 slot 0..k、出力 k、印 k+1、定数 k+2（Params 1 つ）。
// 1 block は 256 thread で、要素の添字は (base_group + blockIdx.x) * 256 + threadIdx.x。
// 印は全体の番号 0 の thread 0 だけが 0x4E を 1 回書く。

#define FANDHE_NATIVE_BLOCK 256u
#define FANDHE_NATIVE_WARPS 8u

struct Params {
  unsigned long long n;
  unsigned long long m;
  unsigned long long base_group;
  unsigned int phase;
  unsigned int pad;
};

extern "C" __global__ void fandhe_native_f16_fma_n(
    const unsigned short* a,
    const unsigned short* b,
    const unsigned short* c,
    unsigned short* out,
    unsigned int* marker,
    Params p) {
  unsigned long long g = p.base_group + blockIdx.x;
  unsigned long long i = g * FANDHE_NATIVE_BLOCK + threadIdx.x;
  if (g == 0 && threadIdx.x == 0) {
    marker[0] = 0x4E;
  }
  if (i < p.n) {
    unsigned short r;
    asm("fma.rn.f16 %0, %1, %2, %3;" : "=h"(r) : "h"(a[i]), "h"(b[i]), "h"(c[i]));
    out[i] = r;
  }
}

extern "C" __global__ void fandhe_native_subgroup_sum_u32_n(
    const unsigned int* x,
    unsigned int* out,
    unsigned int* marker,
    Params p) {
  __shared__ unsigned int partials[FANDHE_NATIVE_WARPS];
  unsigned long long g = p.base_group + blockIdx.x;
  unsigned long long i = g * FANDHE_NATIVE_BLOCK + threadIdx.x;
  if (g == 0 && threadIdx.x == 0) {
    marker[0] = 0x4E;
  }
  unsigned int v = i < p.n ? x[i] : 0u;
  for (unsigned int off = 16; off > 0; off >>= 1) {
    v += __shfl_down_sync(0xffffffffu, v, off);
  }
  if ((threadIdx.x & 31u) == 0) {
    partials[threadIdx.x >> 5] = v;
  }
  __syncthreads();
  if (threadIdx.x == 0) {
    unsigned int total = 0u;
    for (unsigned int k = 0; k < FANDHE_NATIVE_WARPS; ++k) {
      total += partials[k];
    }
    out[g] = total;
  }
}

extern "C" __global__ void fandhe_native_subgroup_sum_f32_n(
    const float* x,
    float* out,
    unsigned int* marker,
    Params p) {
  __shared__ float partials[FANDHE_NATIVE_WARPS];
  unsigned long long g = p.base_group + blockIdx.x;
  unsigned long long i = g * FANDHE_NATIVE_BLOCK + threadIdx.x;
  if (g == 0 && threadIdx.x == 0) {
    marker[0] = 0x4E;
  }
  float v = i < p.n ? x[i] : 0.0f;
  for (unsigned int off = 16; off > 0; off >>= 1) {
    v += __shfl_down_sync(0xffffffffu, v, off);
  }
  if ((threadIdx.x & 31u) == 0) {
    partials[threadIdx.x >> 5] = v;
  }
  __syncthreads();
  if (threadIdx.x == 0) {
    float total = 0.0f;
    for (unsigned int k = 0; k < FANDHE_NATIVE_WARPS; ++k) {
      total += partials[k];
    }
    out[g] = total;
  }
}

// phase 0 は出力の m 要素を 0 にし、phase 1 は x[i] を out[i % m] へ加える。
extern "C" __global__ void fandhe_native_atomic_add_f32_n(
    const float* x,
    float* out,
    unsigned int* marker,
    Params p) {
  unsigned long long g = p.base_group + blockIdx.x;
  unsigned long long i = g * FANDHE_NATIVE_BLOCK + threadIdx.x;
  if (p.phase == 0) {
    if (i < p.m) {
      out[i] = 0.0f;
    }
    return;
  }
  if (g == 0 && threadIdx.x == 0) {
    marker[0] = 0x4E;
  }
  if (p.m == 0) {
    return;
  }
  if (i < p.n) {
    atomicAdd(&out[i % p.m], x[i]);
  }
}

// G の 4 入口。warp の shuffle と float の atomic の加算の命令を使わず、共有メモリと整数の比較交換で再現する。
// 印は全体の番号 0 の thread 0 だけが 0x47 を 1 回書く。
// f16 の積和は f32 の fmaf の後に f16 へ丸めるため、N の fma.rn.f16 と二重丸めでまれに最終ビットがずれうる。
extern "C" __global__ void fandhe_native_f16_fma_g(
    const unsigned short* a,
    const unsigned short* b,
    const unsigned short* c,
    unsigned short* out,
    unsigned int* marker,
    Params p) {
  unsigned long long g = p.base_group + blockIdx.x;
  unsigned long long i = g * FANDHE_NATIVE_BLOCK + threadIdx.x;
  if (g == 0 && threadIdx.x == 0) {
    marker[0] = 0x47;
  }
  if (i < p.n) {
    float fa;
    float fb;
    float fc;
    asm("cvt.f32.f16 %0, %1;" : "=f"(fa) : "h"(a[i]));
    asm("cvt.f32.f16 %0, %1;" : "=f"(fb) : "h"(b[i]));
    asm("cvt.f32.f16 %0, %1;" : "=f"(fc) : "h"(c[i]));
    float v = fmaf(fa, fb, fc);
    unsigned short r;
    asm("cvt.rn.f16.f32 %0, %1;" : "=h"(r) : "f"(v));
    out[i] = r;
  }
}

extern "C" __global__ void fandhe_native_subgroup_sum_u32_g(
    const unsigned int* x,
    unsigned int* out,
    unsigned int* marker,
    Params p) {
  __shared__ unsigned int buf[FANDHE_NATIVE_BLOCK];
  unsigned long long g = p.base_group + blockIdx.x;
  unsigned long long i = g * FANDHE_NATIVE_BLOCK + threadIdx.x;
  if (g == 0 && threadIdx.x == 0) {
    marker[0] = 0x47;
  }
  buf[threadIdx.x] = i < p.n ? x[i] : 0u;
  __syncthreads();
  for (unsigned int s = FANDHE_NATIVE_BLOCK / 2; s > 0; s >>= 1) {
    if (threadIdx.x < s) {
      buf[threadIdx.x] += buf[threadIdx.x + s];
    }
    __syncthreads();
  }
  if (threadIdx.x == 0) {
    out[g] = buf[0];
  }
}

extern "C" __global__ void fandhe_native_subgroup_sum_f32_g(
    const float* x,
    float* out,
    unsigned int* marker,
    Params p) {
  __shared__ float buf[FANDHE_NATIVE_BLOCK];
  unsigned long long g = p.base_group + blockIdx.x;
  unsigned long long i = g * FANDHE_NATIVE_BLOCK + threadIdx.x;
  if (g == 0 && threadIdx.x == 0) {
    marker[0] = 0x47;
  }
  buf[threadIdx.x] = i < p.n ? x[i] : 0.0f;
  __syncthreads();
  for (unsigned int s = FANDHE_NATIVE_BLOCK / 2; s > 0; s >>= 1) {
    if (threadIdx.x < s) {
      buf[threadIdx.x] += buf[threadIdx.x + s];
    }
    __syncthreads();
  }
  if (threadIdx.x == 0) {
    out[g] = buf[0];
  }
}

// phase 0 は出力の m 要素を 0 にし、phase 1 は x[i] を out[i % m] へ比較交換の繰り返しで加える。
extern "C" __global__ void fandhe_native_atomic_add_f32_g(
    const float* x,
    unsigned int* out,
    unsigned int* marker,
    Params p) {
  unsigned long long g = p.base_group + blockIdx.x;
  unsigned long long i = g * FANDHE_NATIVE_BLOCK + threadIdx.x;
  if (p.phase == 0) {
    if (i < p.m) {
      out[i] = 0u;
    }
    return;
  }
  if (g == 0 && threadIdx.x == 0) {
    marker[0] = 0x47;
  }
  if (p.m == 0) {
    return;
  }
  if (i < p.n) {
    unsigned long long j = i % p.m;
    unsigned int old = out[j];
    unsigned int assumed;
    do {
      assumed = old;
      old = atomicCAS(&out[j], assumed, __float_as_uint(__uint_as_float(assumed) + x[i]));
    } while (assumed != old);
  }
}
