//! 表示先の能力の問合せ・設定・取得・手放しの、背後実装に依らない側（TASK-654）。
//!
//! 照らしと状態の移り変わりをここに置き、下位の呼び出しは `__BackendSurface` に任せる。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    CurrentSurfaceTexture, SurfaceCapabilities, SurfaceColorSpaces, SurfaceConfiguration,
    SurfaceTexture, clamp_frame_latency, composite_alpha_mode_list, default_surface_configuration,
    present_mode_list, resolve_color_space, resolve_composite_alpha_mode, resolve_present_mode,
    validate_surface_format, validate_surface_size, validate_surface_usage,
    validate_surface_view_formats,
};
use fandhe_silicon_core::scoped_device::__backend_unscoped;

use super::{__BackendSurface, Surface};

/// 表示先の枠の識別子の払い出し。プロセスの中で重ならない。
static NEXT_SURFACE_ID: AtomicU64 = AtomicU64::new(1);

/// 表示先の設定と取得の状態。取得したテクスチャの表を兼ねる。
pub(super) struct State {
    surface_id: u64,
    /// 下位の設定を最初に呼んだ device。背後実装の位置と世代。呼んだ後は変えない。
    bound: Option<(usize, u64)>,
    configured: Option<Configured>,
    /// 手放していない取得。
    outstanding: Option<Outstanding>,
    /// 次の取得の番号。
    next_acquisition: u64,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            surface_id: NEXT_SURFACE_ID.fetch_add(1, Ordering::Relaxed),
            bound: None,
            configured: None,
            outstanding: None,
            next_acquisition: 1,
        }
    }
}

struct Configured {
    /// `Auto` の値を解決した設定。
    config: SurfaceConfiguration,
    backend_index: usize,
    generation: u64,
    device_id: u64,
}

struct Outstanding {
    backend_index: usize,
    acquisition: u64,
    generation: u64,
    device_id: u64,
    /// 渡した値が落ちると立つ。渡した値かどうかの照らしにも使う。
    dropped: Arc<AtomicBool>,
}

/// 照らし終えた device。
struct Accepted<'d> {
    backend_index: usize,
    /// 包みを 1 段外した device。
    device: &'d dyn Device,
    device_id: u64,
}

impl Surface<'_> {
    /// `device` で表示先に設定できる値を返す。
    ///
    /// 表示モードと合成の方式の一覧は、下位が報告した具体の値に、解決できる `Auto` の値を足したもの。
    ///
    /// # Errors
    ///
    /// 上から順に照らす。
    ///
    /// - 表示先の背後実装に無い種類の device: `Unsupported`
    /// - ロストした device: `DeviceLost`
    /// - 別の instance の device: `InvalidArgument`
    /// - 下位の失敗: 下位の値のまま
    pub fn get_capabilities(
        &self,
        device: &dyn Device,
    ) -> Result<SurfaceCapabilities, ContractError> {
        let accepted = self.accept("get_capabilities", device)?;
        capabilities_of(self.lower(accepted.backend_index), accepted.device)
    }

    /// `device` の能力から、幅 `width`・高さ `height` の既定の設定を作る。大きさは照らさない。
    ///
    /// # Errors
    ///
    /// [`Self::get_capabilities`] の失敗と、能力の形式の一覧が空のときの `InvalidArgument`。
    pub fn get_default_config(
        &self,
        device: &dyn Device,
        width: u32,
        height: u32,
    ) -> Result<SurfaceConfiguration, ContractError> {
        let accepted = self.accept("get_default_config", device)?;
        let capabilities = capabilities_of(self.lower(accepted.backend_index), accepted.device)?;
        default_surface_configuration(&capabilities, width, height)
    }

    /// 表示先を `config` で設定する。
    ///
    /// 取得したテクスチャの値を落としていれば、下位の設定の前に手放す。値が残っている間は断る。
    /// `std::mem::forget` した値は落ちないので残ったままになり、[`Self::discard_texture`] にも渡せないため、
    /// その表示先の設定は断り続ける。
    ///
    /// # Errors
    ///
    /// 次のときは下位の設定を呼ばず、前の設定と状態を変えない。
    ///
    /// - 表示先の背後実装に無い種類の device: `Unsupported`
    /// - ロストした device: `DeviceLost`
    /// - 別の instance の device: `InvalidArgument`
    /// - 下位の設定を前に呼んだ device と違う device: `Unsupported`
    /// - 取得したテクスチャが残っている: `InvalidArgument`
    /// - 幅か高さが 0、または device の上限を超える: `InvalidArgument`
    /// - 能力に無い値: `InvalidArgument`
    ///
    /// 能力の読み取りか下位の設定が失敗したときは、下位の値を返し、未設定になる。
    pub fn configure(
        &mut self,
        device: &dyn Device,
        config: &SurfaceConfiguration,
    ) -> Result<(), ContractError> {
        let Accepted {
            backend_index,
            device,
            device_id,
        } = self.accept("configure", device)?;
        let generation = device.generation();
        if self
            .state
            .bound
            .is_some_and(|bound| bound != (backend_index, generation))
        {
            return Err(ContractError::Unsupported {
                op: "configure",
                backend: device.backend(),
            });
        }
        if self
            .state
            .outstanding
            .as_ref()
            .is_some_and(|o| !o.dropped.load(Ordering::Acquire))
        {
            return Err(ContractError::InvalidArgument(
                "surface: cannot configure while an acquired texture is alive".into(),
            ));
        }
        validate_surface_size(
            config.width,
            config.height,
            device.limits().max_texture_size,
        )?;

        let lower = self.lower(backend_index);
        let read = capabilities_of(lower, device)
            .and_then(|caps| Ok((caps, lower.frame_latency_range(device)?)));
        let (capabilities, range) = match read {
            Ok(read) => read,
            Err(error) => {
                self.state.configured = None;
                return Err(error);
            }
        };
        let resolved = resolve(config, &capabilities, range, device.backend());
        let resolved = match resolved {
            Ok(resolved) => resolved,
            Err(error) => {
                // 下位が返した範囲が壊れているときだけ、下位の失敗として未設定にする。
                if matches!(error, ContractError::BackendFailure { .. }) {
                    self.state.configured = None;
                }
                return Err(error);
            }
        };

        self.reclaim_dropped();
        self.state.bound = Some((backend_index, generation));
        // 下位の失敗の後に前の設定を残さないよう、呼ぶ前に外す。
        self.state.configured = None;
        self.backends[backend_index]
            .1
            .configure(device, &resolved)?;
        self.state.configured = Some(Configured {
            config: resolved,
            backend_index,
            generation,
            device_id,
        });
        Ok(())
    }

    /// 今の設定。`Auto` の項目は選んだ値。未設定なら `None`。下位の API を呼ばない。
    pub fn get_configuration(&self) -> Option<SurfaceConfiguration> {
        self.state.configured.as_ref().map(|c| c.config.clone())
    }

    /// 次のテクスチャを取得する。
    ///
    /// `Success`・`Suboptimal` のテクスチャは [`Self::discard_texture`] へ渡すか、落とす。落とした値は、次の取得か設定の
    /// 中で手放す。値が残っている間の取得は、下位を呼ばずに `Ok(Validation)` を返す。`std::mem::forget` した値は
    /// 残ったままになる。`Outdated` などテクスチャを持たない結果は、設定を変えない。
    ///
    /// # Errors
    ///
    /// - 未設定: `InvalidArgument`
    /// - 設定した device のロスト: `DeviceLost`
    pub fn get_current_texture(
        &mut self,
    ) -> Result<CurrentSurfaceTexture<SurfaceTexture>, ContractError> {
        let Some(configured) = self.state.configured.as_ref() else {
            return Err(ContractError::InvalidArgument(
                "surface: the surface is not configured".into(),
            ));
        };
        let (backend_index, generation, device_id) = (
            configured.backend_index,
            configured.generation,
            configured.device_id,
        );
        if let Some(generation) = self.lower(backend_index).lost_generation() {
            return Err(ContractError::DeviceLost { generation });
        }
        self.reclaim_dropped();
        if self.state.outstanding.is_some() {
            return Ok(CurrentSurfaceTexture::Validation);
        }
        // 番号を使い切ったら、前の番号を使い回さずに断る。
        let Some(next) = self.state.next_acquisition.checked_add(1) else {
            return Ok(CurrentSurfaceTexture::Validation);
        };
        let acquisition = std::mem::replace(&mut self.state.next_acquisition, next);
        let surface_id = self.state.surface_id;
        let result = self.backends[backend_index]
            .1
            .acquire(surface_id, acquisition)
            .map_err(|generation| ContractError::DeviceLost { generation })?;

        let mut hand_out = || {
            let texture =
                SurfaceTexture::__backend_new(generation, surface_id, acquisition, device_id);
            self.state.outstanding = Some(Outstanding {
                backend_index,
                acquisition,
                generation,
                device_id,
                dropped: texture.__backend_dropped_flag(),
            });
            texture
        };
        Ok(match result {
            CurrentSurfaceTexture::Success(()) => CurrentSurfaceTexture::Success(hand_out()),
            CurrentSurfaceTexture::Suboptimal(()) => CurrentSurfaceTexture::Suboptimal(hand_out()),
            CurrentSurfaceTexture::Timeout => CurrentSurfaceTexture::Timeout,
            CurrentSurfaceTexture::Occluded => CurrentSurfaceTexture::Occluded,
            CurrentSurfaceTexture::Outdated => CurrentSurfaceTexture::Outdated,
            CurrentSurfaceTexture::Lost => CurrentSurfaceTexture::Lost,
            // 知らない結果は、テクスチャを渡さない側にする。
            _ => CurrentSurfaceTexture::Validation,
        })
    }

    /// 取得したテクスチャを、表示せずに手放す。失敗を返さない。
    ///
    /// この表示先の今の取得の値でなければ、下位を呼ばない（別の表示先の値・もう手放した値）。
    pub fn discard_texture(&mut self, texture: SurfaceTexture) {
        let current = self.state.outstanding.as_ref().is_some_and(|o| {
            texture.__backend_surface_id() == self.state.surface_id
                && texture.__backend_acquisition() == o.acquisition
                && texture.__backend_generation() == o.generation
                && texture.__backend_device_id() == o.device_id
                && Arc::ptr_eq(&texture.__backend_dropped_flag(), &o.dropped)
        });
        if current {
            self.discard_outstanding();
        }
    }

    /// 値が落ちた取得を手放す。
    fn reclaim_dropped(&mut self) {
        if self
            .state
            .outstanding
            .as_ref()
            .is_some_and(|o| o.dropped.load(Ordering::Acquire))
        {
            self.discard_outstanding();
        }
    }

    /// 表から外してから下位を呼ぶので、1 つの取得を 2 回は手放さない。
    fn discard_outstanding(&mut self) {
        if let Some(outstanding) = self.state.outstanding.take() {
            self.backends[outstanding.backend_index]
                .1
                .discard(outstanding.acquisition);
        }
    }

    fn lower(&self, backend_index: usize) -> &dyn __BackendSurface {
        &*self.backends[backend_index].1
    }

    /// 背後実装の種類、ロスト、instance の順に照らす。
    fn accept<'d>(
        &self,
        op: &'static str,
        device: &'d dyn Device,
    ) -> Result<Accepted<'d>, ContractError> {
        let backend: BackendKind = device.backend();
        let Some(backend_index) = self.backends.iter().position(|(kind, _)| *kind == backend)
        else {
            return Err(ContractError::Unsupported { op, backend });
        };
        if let Some(generation) = device.lost_generation() {
            return Err(ContractError::DeviceLost { generation });
        }
        let device = __backend_unscoped(device);
        let device_id = self.lower(backend_index).accept_device(device)?;
        Ok(Accepted {
            backend_index,
            device,
            device_id,
        })
    }
}

impl Drop for Surface<'_> {
    /// 手放していない取得を、下位の表示先が落ちる前に手放す。
    fn drop(&mut self) {
        self.discard_outstanding();
    }
}

/// 下位が報告した能力に、解決できる `Auto` の値を足して返す。
fn capabilities_of(
    lower: &dyn __BackendSurface,
    device: &dyn Device,
) -> Result<SurfaceCapabilities, ContractError> {
    let mut capabilities = lower.capabilities(device)?;
    capabilities.present_modes = present_mode_list(&capabilities.present_modes);
    capabilities.alpha_modes = composite_alpha_mode_list(&capabilities.alpha_modes);
    Ok(capabilities)
}

/// 設定を能力と照らし、`Auto` の値を解決し、遅延の回数を範囲に丸める。
fn resolve(
    config: &SurfaceConfiguration,
    capabilities: &SurfaceCapabilities,
    (min, max): (u32, u32),
    backend: BackendKind,
) -> Result<SurfaceConfiguration, ContractError> {
    validate_surface_format(config.format, config.color_space, capabilities)?;
    let spaces = capabilities
        .format_capabilities
        .iter()
        .find(|c| c.format == config.format)
        .map_or(SurfaceColorSpaces::empty(), |c| c.color_spaces);
    let mut resolved = config.clone();
    resolved.color_space = resolve_color_space(
        config.color_space,
        config.format,
        &capabilities.formats,
        spaces,
    )?;
    validate_surface_usage(config.usage, capabilities.usages)?;
    validate_surface_view_formats(config.format, &config.view_formats)?;
    resolved.present_mode = resolve_present_mode(config.present_mode, &capabilities.present_modes)?;
    resolved.alpha_mode =
        resolve_composite_alpha_mode(config.alpha_mode, &capabilities.alpha_modes)?;
    resolved.desired_maximum_frame_latency =
        clamp_frame_latency(config.desired_maximum_frame_latency, min, max).ok_or_else(|| {
            ContractError::BackendFailure {
                op: "configure",
                backend,
                detail: "the reported frame latency range is empty".into(),
            }
        })?;
    Ok(resolved)
}

#[cfg(test)]
mod tests;
