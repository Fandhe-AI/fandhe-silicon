//! 表示装置の HDR 情報の型と、提示の時刻の型の置き場（TASK-2321）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 状態を持たない。

/// 表示装置の HDR 情報。
///
/// 得られない項目は `None`。
///
/// 構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::graphics::DisplayHdrInfo;
/// let _ = DisplayHdrInfo {
///     luminance: None,
///     headroom: None,
///     chromaticity: None,
///     coarse: None,
///     bits_per_color: None,
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DisplayHdrInfo {
    /// 輝度。
    pub luminance: Option<DisplayLuminance>,
    /// ヘッドルーム。
    pub headroom: Option<DisplayHeadroom>,
    /// 色度。
    pub chromaticity: Option<DisplayChromaticity>,
    /// 大まかな範囲。
    pub coarse: Option<DisplayCoarseRange>,
    /// 色の成分あたりのビット数。
    pub bits_per_color: Option<u8>,
}

impl DisplayHdrInfo {
    /// 欄の順の引数から値を作る。
    #[doc(hidden)]
    pub fn __backend_new(
        luminance: Option<DisplayLuminance>,
        headroom: Option<DisplayHeadroom>,
        chromaticity: Option<DisplayChromaticity>,
        coarse: Option<DisplayCoarseRange>,
        bits_per_color: Option<u8>,
    ) -> Self {
        Self {
            luminance,
            headroom,
            chromaticity,
            coarse,
            bits_per_color,
        }
    }
}

/// 有限でない値を `None` に写す。
fn finite(value: Option<f32>) -> Option<f32> {
    value.filter(|v| v.is_finite())
}

/// 2 成分のどちらかが有限でなければ `None` に写す。
fn finite_pair(value: Option<[f32; 2]>) -> Option<[f32; 2]> {
    value.filter(|v| v.iter().all(|c| c.is_finite()))
}

/// 表示装置の輝度。
///
/// 値を作るときに有限でない数は `None` になる。
///
/// ```
/// use fandhe_silicon_core::graphics::DisplayLuminance;
/// let l = DisplayLuminance::__backend_new(Some(f32::INFINITY), Some(600.0), Some(f32::NAN), None);
/// assert_eq!(l.max_nits, None);
/// assert_eq!(l.max_full_frame_nits, Some(600.0));
/// assert_eq!(l.min_nits, None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DisplayLuminance {
    /// 最大の輝度（nit）。
    pub max_nits: Option<f32>,
    /// 画面全体を光らせるときの最大の輝度（nit）。
    pub max_full_frame_nits: Option<f32>,
    /// 最小の輝度（nit）。
    pub min_nits: Option<f32>,
    /// SDR の白の輝度（nit）。
    pub sdr_white_nits: Option<f32>,
}

impl DisplayLuminance {
    /// 欄の順の引数から値を作る。有限でない数は `None` にする。
    #[doc(hidden)]
    pub fn __backend_new(
        max_nits: Option<f32>,
        max_full_frame_nits: Option<f32>,
        min_nits: Option<f32>,
        sdr_white_nits: Option<f32>,
    ) -> Self {
        Self {
            max_nits: finite(max_nits),
            max_full_frame_nits: finite(max_full_frame_nits),
            min_nits: finite(min_nits),
            sdr_white_nits: finite(sdr_white_nits),
        }
    }
}

/// 表示装置のヘッドルーム。
///
/// 値を作るときに有限でない数は `None` になる。
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DisplayHeadroom {
    /// 現在の値。
    pub current: Option<f32>,
    /// 潜在的な値。
    pub potential: Option<f32>,
    /// 基準の値。
    pub reference: Option<f32>,
}

impl DisplayHeadroom {
    /// 欄の順の引数から値を作る。有限でない数は `None` にする。
    #[doc(hidden)]
    pub fn __backend_new(
        current: Option<f32>,
        potential: Option<f32>,
        reference: Option<f32>,
    ) -> Self {
        Self {
            current: finite(current),
            potential: finite(potential),
            reference: finite(reference),
        }
    }
}

/// 表示装置の原色と白色点の色度。各欄は x・y の組。
///
/// 値を作るときに、x・y のどちらかが有限でない欄は `None` になる。
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DisplayChromaticity {
    /// 赤の原色。
    pub red: Option<[f32; 2]>,
    /// 緑の原色。
    pub green: Option<[f32; 2]>,
    /// 青の原色。
    pub blue: Option<[f32; 2]>,
    /// 白色点。
    pub white: Option<[f32; 2]>,
}

impl DisplayChromaticity {
    /// 欄の順の引数から値を作る。有限でない成分を持つ欄は `None` にする。
    #[doc(hidden)]
    pub fn __backend_new(
        red: Option<[f32; 2]>,
        green: Option<[f32; 2]>,
        blue: Option<[f32; 2]>,
        white: Option<[f32; 2]>,
    ) -> Self {
        Self {
            red: finite_pair(red),
            green: finite_pair(green),
            blue: finite_pair(blue),
            white: finite_pair(white),
        }
    }
}

/// 表示装置の大まかな範囲。
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DisplayCoarseRange {
    /// HDR の表示ができるか。
    pub high_dynamic_range: Option<bool>,
    /// 色域。
    pub gamut: Option<DisplayGamut>,
}

impl DisplayCoarseRange {
    /// 欄の順の引数から値を作る。
    #[doc(hidden)]
    pub fn __backend_new(high_dynamic_range: Option<bool>, gamut: Option<DisplayGamut>) -> Self {
        Self {
            high_dynamic_range,
            gamut,
        }
    }
}

/// 表示装置の色域。
///
/// 外の crate の `match` にはワイルドカードの腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::DisplayGamut;
/// fn name(g: DisplayGamut) -> &'static str {
///     match g {
///         DisplayGamut::Srgb => "srgb",
///         DisplayGamut::DisplayP3 => "p3",
///         DisplayGamut::Rec2020 => "2020",
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DisplayGamut {
    /// sRGB の色域。
    Srgb,
    /// Display P3 の色域。
    DisplayP3,
    /// Rec. 2020 の色域。
    Rec2020,
}

/// 提示の時刻。ナノ秒の整数を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PresentationTimestamp(u128);

impl PresentationTimestamp {
    /// ナノ秒の値から作る。
    pub const fn from_nanos(ns: u128) -> Self {
        Self(ns)
    }

    /// ナノ秒の値を返す。
    pub const fn as_nanos(self) -> u128 {
        self.0
    }

    /// `earlier` からの経過のナノ秒を返す。`earlier` が後なら `None`、等しければ `Some(0)`。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::PresentationTimestamp;
    /// let a = PresentationTimestamp::from_nanos(10);
    /// let b = PresentationTimestamp::from_nanos(25);
    /// assert_eq!(b.checked_duration_since(a), Some(15));
    /// assert_eq!(a.checked_duration_since(b), None);
    /// ```
    pub const fn checked_duration_since(self, earlier: Self) -> Option<u128> {
        self.0.checked_sub(earlier.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NON_FINITE: [f32; 3] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    const KEPT: [f32; 5] = [0.0, -0.0, f32::MAX, f32::MIN_POSITIVE, -1.5];

    fn luminance_fields(v: [Option<f32>; 4]) -> [Option<f32>; 4] {
        let l = DisplayLuminance::__backend_new(v[0], v[1], v[2], v[3]);
        [
            l.max_nits,
            l.max_full_frame_nits,
            l.min_nits,
            l.sdr_white_nits,
        ]
    }

    fn headroom_fields(v: [Option<f32>; 3]) -> [Option<f32>; 3] {
        let h = DisplayHeadroom::__backend_new(v[0], v[1], v[2]);
        [h.current, h.potential, h.reference]
    }

    fn chromaticity_fields(v: [Option<[f32; 2]>; 4]) -> [Option<[f32; 2]>; 4] {
        let c = DisplayChromaticity::__backend_new(v[0], v[1], v[2], v[3]);
        [c.red, c.green, c.blue, c.white]
    }

    #[test]
    fn non_finite_luminance_is_none() {
        let base = [Some(1.0), Some(2.0), Some(3.0), Some(4.0)];
        for i in 0..base.len() {
            for bad in NON_FINITE {
                let mut input = base;
                input[i] = Some(bad);
                let mut expected = base;
                expected[i] = None;
                assert_eq!(luminance_fields(input), expected);
            }
        }
    }

    #[test]
    fn non_finite_headroom_is_none() {
        let base = [Some(1.0), Some(2.0), Some(3.0)];
        for i in 0..base.len() {
            for bad in NON_FINITE {
                let mut input = base;
                input[i] = Some(bad);
                let mut expected = base;
                expected[i] = None;
                assert_eq!(headroom_fields(input), expected);
            }
        }
    }

    #[test]
    fn non_finite_chromaticity_component_makes_field_none() {
        let base = [
            Some([0.1, 0.2]),
            Some([0.3, 0.4]),
            Some([0.5, 0.6]),
            Some([0.7, 0.8]),
        ];
        for (i, original) in [[0.1, 0.2], [0.3, 0.4], [0.5, 0.6], [0.7, 0.8]]
            .into_iter()
            .enumerate()
        {
            for bad in NON_FINITE {
                for pair in [[bad, original[1]], [original[0], bad], [bad, bad]] {
                    let mut input = base;
                    input[i] = Some(pair);
                    let mut expected = base;
                    expected[i] = None;
                    assert_eq!(chromaticity_fields(input), expected);
                }
            }
        }
    }

    #[test]
    fn finite_values_are_kept_bit_for_bit() {
        for v in KEPT {
            let bits = Some(v.to_bits());
            for got in luminance_fields([Some(v); 4]) {
                assert_eq!(got.map(f32::to_bits), bits);
            }
            for got in headroom_fields([Some(v); 3]) {
                assert_eq!(got.map(f32::to_bits), bits);
            }
            for got in chromaticity_fields([Some([v, v]); 4]) {
                assert_eq!(
                    got.map(|p| p.map(f32::to_bits)),
                    Some([v.to_bits(), v.to_bits()])
                );
            }
        }
    }

    #[test]
    fn absent_values_stay_absent() {
        assert_eq!(luminance_fields([None; 4]), [None; 4]);
        assert_eq!(headroom_fields([None; 3]), [None; 3]);
        assert_eq!(chromaticity_fields([None; 4]), [None; 4]);
    }

    #[test]
    fn constructors_keep_field_order() {
        let luminance = DisplayLuminance::__backend_new(Some(1.0), None, None, None);
        let headroom = DisplayHeadroom::__backend_new(Some(2.0), None, None);
        let chromaticity = DisplayChromaticity::__backend_new(Some([0.1, 0.2]), None, None, None);
        let coarse = DisplayCoarseRange::__backend_new(Some(false), Some(DisplayGamut::Rec2020));
        assert_eq!(coarse.high_dynamic_range, Some(false));
        assert_eq!(coarse.gamut, Some(DisplayGamut::Rec2020));

        let info = DisplayHdrInfo::__backend_new(
            Some(luminance),
            Some(headroom),
            Some(chromaticity),
            Some(coarse),
            Some(10),
        );
        assert_eq!(info.luminance, Some(luminance));
        assert_eq!(info.headroom, Some(headroom));
        assert_eq!(info.chromaticity, Some(chromaticity));
        assert_eq!(info.coarse, Some(coarse));
        assert_eq!(info.bits_per_color, Some(10));
    }

    #[test]
    fn timestamp_difference() {
        let t = PresentationTimestamp::from_nanos(100);
        let later = PresentationTimestamp::from_nanos(130);
        assert_eq!(t.checked_duration_since(t), Some(0));
        assert_eq!(t.checked_duration_since(later), None);
        assert_eq!(later.checked_duration_since(t), Some(30));

        let max = PresentationTimestamp::from_nanos(u128::MAX);
        let zero = PresentationTimestamp::from_nanos(0);
        assert_eq!(max.checked_duration_since(zero), Some(u128::MAX));
        assert_eq!(zero.checked_duration_since(max), None);
    }

    #[test]
    fn timestamp_order_and_round_trip() {
        for ns in [0, 1, u128::from(u64::MAX) + 1, u128::MAX] {
            assert_eq!(PresentationTimestamp::from_nanos(ns).as_nanos(), ns);
        }
        assert!(PresentationTimestamp::from_nanos(1) < PresentationTimestamp::from_nanos(2));
    }
}
