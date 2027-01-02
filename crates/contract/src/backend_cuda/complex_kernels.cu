// 複素数の 12 演算を f32 と f16 で行う入口（TASK-2803）。束縛は入力 slot 0..k、出力 k、定数 k+1（Params 1 つ）。
// 1 block は 256 thread で、要素の添字は (base_group + blockIdx.x) * 256 + threadIdx.x。添字が n 以上の thread は何もしない。
// 複素数の要素 i は実部が p[2*i]、虚部が p[2*i+1]。

#define FANDHE_COMPLEX_BLOCK 256u

struct Params {
  unsigned long long n;
  unsigned long long base_group;
};

// 16 ビットの浮動小数のビット列と f32 の間を整数演算だけで変換する。16 ビットへの丸めは偶数への丸め。
static __device__ float fandhe_complex_bits16_to_f32(unsigned short h) {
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

static __device__ unsigned short fandhe_complex_f32_to_bits16(float f) {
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

// この thread が受け持つ要素の添字。
static __device__ unsigned long long fandhe_complex_index(const Params p) {
  return (p.base_group + blockIdx.x) * FANDHE_COMPLEX_BLOCK + threadIdx.x;
}

// 商の実部と虚部。除数の成分の大きさの比べ方で式を分ける。
static __device__ void fandhe_complex_divide(float a, float b, float c, float d, float* re, float* im) {
  if (fabsf(c) >= fabsf(d)) {
    float r = d / c;
    float e = c + d * r;
    *re = (a + b * r) / e;
    *im = (b - a * r) / e;
  } else {
    float r = c / d;
    float e = c * r + d;
    *re = (a * r + b) / e;
    *im = (b * r - a) / e;
  }
}

static __device__ bool fandhe_complex_is_infinite(float x) {
  return (__float_as_uint(x) & 0x7FFFFFFFu) == 0x7F800000u;
}

// 絶対値。両方が 0、どちらかが無限大、どちらかが NaN、の順に分け、残りは大きいほうの成分で割ってから求める。
static __device__ float fandhe_complex_magnitude(float a, float b) {
  if (a == 0.0f && b == 0.0f) {
    return 0.0f;
  }
  if (fandhe_complex_is_infinite(a) || fandhe_complex_is_infinite(b)) {
    return __uint_as_float(0x7F800000u);
  }
  if (a != a || b != b) {
    return __uint_as_float(0x7FC00000u);
  }
  float s = fabsf(a) > fabsf(b) ? fabsf(a) : fabsf(b);
  float x = a / s;
  float y = b / s;
  return s * sqrtf(x * x + y * y);
}

extern "C" __global__ void fandhe_complex_real_f32(
    const unsigned int* a,
    unsigned int* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[i] = a[2 * i];
  }
}

extern "C" __global__ void fandhe_complex_imag_f32(
    const unsigned int* a,
    unsigned int* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[i] = a[2 * i + 1];
  }
}

extern "C" __global__ void fandhe_complex_from_parts_f32(
    const unsigned int* re,
    const unsigned int* im,
    unsigned int* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[2 * i] = re[i];
    out[2 * i + 1] = im[i];
  }
}

extern "C" __global__ void fandhe_complex_eq_f32(
    const float* a,
    const float* b,
    unsigned char* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = a[2 * i];
    float a_im = a[2 * i + 1];
    float b_re = b[2 * i];
    float b_im = b[2 * i + 1];
    out[i] = (a_re == b_re && a_im == b_im) ? 1 : 0;
  }
}

extern "C" __global__ void fandhe_complex_ne_f32(
    const float* a,
    const float* b,
    unsigned char* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = a[2 * i];
    float a_im = a[2 * i + 1];
    float b_re = b[2 * i];
    float b_im = b[2 * i + 1];
    out[i] = (a_re == b_re && a_im == b_im) ? 0 : 1;
  }
}

extern "C" __global__ void fandhe_complex_add_f32(
    const float* a,
    const float* b,
    float* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = a[2 * i];
    float a_im = a[2 * i + 1];
    float b_re = b[2 * i];
    float b_im = b[2 * i + 1];
    out[2 * i] = a_re + b_re;
    out[2 * i + 1] = a_im + b_im;
  }
}

extern "C" __global__ void fandhe_complex_sub_f32(
    const float* a,
    const float* b,
    float* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = a[2 * i];
    float a_im = a[2 * i + 1];
    float b_re = b[2 * i];
    float b_im = b[2 * i + 1];
    out[2 * i] = a_re - b_re;
    out[2 * i + 1] = a_im - b_im;
  }
}

extern "C" __global__ void fandhe_complex_mul_f32(
    const float* a,
    const float* b,
    float* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = a[2 * i];
    float a_im = a[2 * i + 1];
    float b_re = b[2 * i];
    float b_im = b[2 * i + 1];
    out[2 * i] = a_re * b_re - a_im * b_im;
    out[2 * i + 1] = a_re * b_im + a_im * b_re;
  }
}

extern "C" __global__ void fandhe_complex_div_f32(
    const float* a,
    const float* b,
    float* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = a[2 * i];
    float a_im = a[2 * i + 1];
    float b_re = b[2 * i];
    float b_im = b[2 * i + 1];
    float re;
    float im;
    fandhe_complex_divide(a_re, a_im, b_re, b_im, &re, &im);
    out[2 * i] = re;
    out[2 * i + 1] = im;
  }
}

extern "C" __global__ void fandhe_complex_neg_f32(
    const unsigned int* a,
    unsigned int* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[2 * i] = a[2 * i] ^ 0x80000000u;
    out[2 * i + 1] = a[2 * i + 1] ^ 0x80000000u;
  }
}

extern "C" __global__ void fandhe_complex_conj_f32(
    const unsigned int* a,
    unsigned int* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[2 * i] = a[2 * i];
    out[2 * i + 1] = a[2 * i + 1] ^ 0x80000000u;
  }
}

extern "C" __global__ void fandhe_complex_abs_f32(
    const float* a,
    float* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[i] = fandhe_complex_magnitude(a[2 * i], a[2 * i + 1]);
  }
}

extern "C" __global__ void fandhe_complex_real_f16(
    const unsigned short* a,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[i] = a[2 * i];
  }
}

extern "C" __global__ void fandhe_complex_imag_f16(
    const unsigned short* a,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[i] = a[2 * i + 1];
  }
}

extern "C" __global__ void fandhe_complex_from_parts_f16(
    const unsigned short* re,
    const unsigned short* im,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[2 * i] = re[i];
    out[2 * i + 1] = im[i];
  }
}

extern "C" __global__ void fandhe_complex_eq_f16(
    const unsigned short* a,
    const unsigned short* b,
    unsigned char* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = fandhe_complex_bits16_to_f32(a[2 * i]);
    float a_im = fandhe_complex_bits16_to_f32(a[2 * i + 1]);
    float b_re = fandhe_complex_bits16_to_f32(b[2 * i]);
    float b_im = fandhe_complex_bits16_to_f32(b[2 * i + 1]);
    out[i] = (a_re == b_re && a_im == b_im) ? 1 : 0;
  }
}

extern "C" __global__ void fandhe_complex_ne_f16(
    const unsigned short* a,
    const unsigned short* b,
    unsigned char* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = fandhe_complex_bits16_to_f32(a[2 * i]);
    float a_im = fandhe_complex_bits16_to_f32(a[2 * i + 1]);
    float b_re = fandhe_complex_bits16_to_f32(b[2 * i]);
    float b_im = fandhe_complex_bits16_to_f32(b[2 * i + 1]);
    out[i] = (a_re == b_re && a_im == b_im) ? 0 : 1;
  }
}

extern "C" __global__ void fandhe_complex_add_f16(
    const unsigned short* a,
    const unsigned short* b,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = fandhe_complex_bits16_to_f32(a[2 * i]);
    float a_im = fandhe_complex_bits16_to_f32(a[2 * i + 1]);
    float b_re = fandhe_complex_bits16_to_f32(b[2 * i]);
    float b_im = fandhe_complex_bits16_to_f32(b[2 * i + 1]);
    out[2 * i] = fandhe_complex_f32_to_bits16(a_re + b_re);
    out[2 * i + 1] = fandhe_complex_f32_to_bits16(a_im + b_im);
  }
}

extern "C" __global__ void fandhe_complex_sub_f16(
    const unsigned short* a,
    const unsigned short* b,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = fandhe_complex_bits16_to_f32(a[2 * i]);
    float a_im = fandhe_complex_bits16_to_f32(a[2 * i + 1]);
    float b_re = fandhe_complex_bits16_to_f32(b[2 * i]);
    float b_im = fandhe_complex_bits16_to_f32(b[2 * i + 1]);
    out[2 * i] = fandhe_complex_f32_to_bits16(a_re - b_re);
    out[2 * i + 1] = fandhe_complex_f32_to_bits16(a_im - b_im);
  }
}

extern "C" __global__ void fandhe_complex_mul_f16(
    const unsigned short* a,
    const unsigned short* b,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = fandhe_complex_bits16_to_f32(a[2 * i]);
    float a_im = fandhe_complex_bits16_to_f32(a[2 * i + 1]);
    float b_re = fandhe_complex_bits16_to_f32(b[2 * i]);
    float b_im = fandhe_complex_bits16_to_f32(b[2 * i + 1]);
    out[2 * i] = fandhe_complex_f32_to_bits16(a_re * b_re - a_im * b_im);
    out[2 * i + 1] = fandhe_complex_f32_to_bits16(a_re * b_im + a_im * b_re);
  }
}

extern "C" __global__ void fandhe_complex_div_f16(
    const unsigned short* a,
    const unsigned short* b,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    float a_re = fandhe_complex_bits16_to_f32(a[2 * i]);
    float a_im = fandhe_complex_bits16_to_f32(a[2 * i + 1]);
    float b_re = fandhe_complex_bits16_to_f32(b[2 * i]);
    float b_im = fandhe_complex_bits16_to_f32(b[2 * i + 1]);
    float re;
    float im;
    fandhe_complex_divide(a_re, a_im, b_re, b_im, &re, &im);
    out[2 * i] = fandhe_complex_f32_to_bits16(re);
    out[2 * i + 1] = fandhe_complex_f32_to_bits16(im);
  }
}

extern "C" __global__ void fandhe_complex_neg_f16(
    const unsigned short* a,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[2 * i] = (unsigned short)(a[2 * i] ^ 0x8000u);
    out[2 * i + 1] = (unsigned short)(a[2 * i + 1] ^ 0x8000u);
  }
}

extern "C" __global__ void fandhe_complex_conj_f16(
    const unsigned short* a,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[2 * i] = a[2 * i];
    out[2 * i + 1] = (unsigned short)(a[2 * i + 1] ^ 0x8000u);
  }
}

extern "C" __global__ void fandhe_complex_abs_f16(
    const unsigned short* a,
    unsigned short* out,
    Params p) {
  unsigned long long i = fandhe_complex_index(p);
  if (i < p.n) {
    out[i] = fandhe_complex_f32_to_bits16(fandhe_complex_magnitude(fandhe_complex_bits16_to_f32(a[2 * i]), fandhe_complex_bits16_to_f32(a[2 * i + 1])));
  }
}
