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

// 16 ビットの浮動小数のビット列と f32 の間を整数演算だけで変換する。G の積和が使う。
// 16 ビットへの丸めは偶数への丸めで、非正規化数・無限大・NaN・オーバーフローとアンダーフローを扱う。
static __device__ float fandhe_native_bits16_to_f32(unsigned short h) {
  unsigned int sign = ((unsigned int)h & 0x8000u) << 16;
  unsigned int ex = ((unsigned int)h >> 10) & 0x1Fu;
  unsigned int man = (unsigned int)h & 0x3FFu;
  unsigned int out;
  if (ex == 31u) {
    out = sign | 0x7F800000u | (man << 13);
    if (man != 0u) {
      out |= 0x00400000u;
    }
  } else if (ex != 0u) {
    out = sign | ((ex + 112u) << 23) | (man << 13);
  } else if (man == 0u) {
    out = sign;
  } else {
    unsigned int e = 113u;
    while ((man & 0x400u) == 0u) {
      man <<= 1;
      e -= 1u;
    }
    man &= 0x3FFu;
    out = sign | (e << 23) | (man << 13);
  }
  return __uint_as_float(out);
}

static __device__ unsigned short fandhe_native_f32_to_bits16(float f) {
  unsigned int x = __float_as_uint(f);
  unsigned int sign = (x >> 16) & 0x8000u;
  unsigned int ex = (x >> 23) & 0xFFu;
  unsigned int man = x & 0x7FFFFFu;
  int e = (int)ex - 112;
  unsigned int r;
  if (ex == 255u) {
    r = 0x7C00u;
    if (man != 0u) {
      r |= 0x200u | (man >> 13);
    }
  } else if (e >= 31) {
    r = 0x7C00u;
  } else if (e <= 0) {
    if (e < -10) {
      r = 0u;
    } else {
      unsigned int m = man | 0x800000u;
      unsigned int shift = (unsigned int)(14 - e);
      r = m >> shift;
      unsigned int rem = m & ((1u << shift) - 1u);
      unsigned int mid = 1u << (shift - 1u);
      if (rem > mid || (rem == mid && (r & 1u) != 0u)) {
        r += 1u;
      }
    }
  } else {
    r = ((unsigned int)e << 10) | (man >> 13);
    unsigned int rem = man & 0x1FFFu;
    if (rem > 0x1000u || (rem == 0x1000u && (r & 1u) != 0u)) {
      r += 1u;
    }
  }
  return (unsigned short)(sign | r);
}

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
    float fa = fandhe_native_bits16_to_f32(a[i]);
    float fb = fandhe_native_bits16_to_f32(b[i]);
    float fc = fandhe_native_bits16_to_f32(c[i]);
    float v = fmaf(fa, fb, fc);
    out[i] = fandhe_native_f32_to_bits16(v);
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
    // 初めの値は、0 を 0 に替える atomicCAS で読む（値は変わらない）。ほかの thread と同時に触る要素を普通の読み取りで読まない。
    unsigned int old = atomicCAS(&out[j], 0u, 0u);
    unsigned int assumed;
    do {
      assumed = old;
      old = atomicCAS(&out[j], assumed, __float_as_uint(__uint_as_float(assumed) + x[i]));
    } while (assumed != old);
  }
}
