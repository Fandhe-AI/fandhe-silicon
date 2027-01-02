//! 背後実装を束ねる instance `BundledInstance` の作成・列挙・選択、adapter からの device の作成、記述子を受ける device の要求を持つ（TASK-2967）。
//!
//! 記述子の集合とビルドが持つ集合の積だけを作り、別の背後実装へは倒さない。

#![forbid(unsafe_code)]

pub(crate) mod part;
mod select;
#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::Arc;

use fandhe_silicon_core::adapter::{AdapterConsumption, AdapterInfo, AdapterOptions};
use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::capability_entries::CapabilityEntries;
use fandhe_silicon_core::compute_extension::SyncCombination;
use fandhe_silicon_core::cuda_tile::TileEntry;
use fandhe_silicon_core::device::{Device, DeviceRequest};
use fandhe_silicon_core::diagnostic_message::SHADER_LOG;
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::diagnostic_message::{DiagnosticMessage, LogKind};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::{
    Adapter, BackendError, Instance, InstanceDescriptor, RequestAdapterCallback,
    RequestDeviceCallback, ShaderLogOptions,
};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::instance::{AdapterList, SyncAdapter, SyncInstance};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::limit_value::LimitValueQuery;
use fandhe_silicon_core::scoped_device::__backend_with_flags;
use fandhe_silicon_core::strict_gate::StrictFeatureGate;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::TextureFormatFeatures;
use fandhe_silicon_core::value_key::ValueKey;

use crate::build_backends::enabled_backends;
#[cfg(feature = "graphics")]
use crate::surface::{__BackendSurface, Surface, SurfaceSource};
#[cfg(feature = "graphics")]
use crate::surface_handles::{RawDisplay, RawWindow};
use part::{AdapterPart, BackendPart, PartContext, PartCtor, PartList};

/// `new` と `request_with` が渡す、背後実装ごとの部品を作る関数の表。表に無い種類は `NOT_PROVIDED` になる。
///
/// ビルドの集合で絞った種類だけを呼ぶので、数えない target の行は呼ばれない。
const PARTS: &[(BackendKind, &PartCtor)] = &[
    #[cfg(all(feature = "backend-gl", not(target_arch = "wasm32")))]
    (BackendKind::Gl, &crate::backend_gl::part),
];

/// 部品の無い背後実装の失敗の理由。
const NOT_PROVIDED: &str = "adapter enumeration is not provided";

/// シェーダーのログを受け取る device を作れる背後実装の集合。
///
/// 無い背後実装の名指しは、部品を作る前に断る。背後実装の `SHADER_LOG` の答えに `S2` がありうるものだけを入れる。
#[cfg(feature = "sync-request")]
const SHADER_LOG_BACKENDS: BackendSet = BackendSet::METAL;

/// ログを受け取れない背後実装・device が断る指定か。
///
/// 受け取る指定のほか、既定と違う大きさの指定も含む。使わない大きさを黙って無視しない。
fn asks_for_shader_log(options: &ShaderLogOptions) -> bool {
    options.enabled || options.buffer_bytes != ShaderLogOptions::DEFAULT_BUFFER_BYTES
}

/// シェーダーのログの受け取りを断る値。
fn shader_log_unsupported(backend: BackendKind) -> ContractError {
    ContractError::Unsupported {
        op: "request(shader log)",
        backend,
    }
}

/// 背後実装ごとの部品を 1 つに束ねた instance。
///
/// - 列挙は `BackendKind` の宣言の順で、背後実装の中は部品が返す順。条件を指定しない選択は先頭を返す。
/// - 電力の好みは、ほかの条件で残った候補が 2 つ以上のときだけ当て、合うものが無ければ失敗する。
/// - CUDA の adapter は性能の高低を見分ける手段が無く、`HighPerformance` では合うものと数えるので選ばれうる。
pub struct BundledInstance {
    shared: Arc<Shared>,
}

/// 1 回の列挙の結果。失敗は、列挙に失敗した背後実装と理由の組。
struct Listing {
    adapters: Vec<Arc<dyn AdapterPart>>,
    failures: Vec<(BackendKind, String)>,
}

/// `BundledInstance` の中身。束ねた集合は `parts` の種類の列が表す。
struct Shared {
    parts: Vec<(BackendKind, Arc<dyn BackendPart>)>,
    errors: Vec<BackendError>,
    context: PartContext,
}

impl BundledInstance {
    /// `descriptor` の集合とビルドが持つ集合の積から instance を作る。
    ///
    /// 部品を渡すのは GL だけ。積に GL が無いか、GL の部品を作れなければ `DeviceUnavailable` を返す。
    ///
    /// # 呼んだスレッドへの影響
    ///
    /// 積に GL があるときは、端末の EGL のライブラリとドライバーを開いて初期化する（Apple の target では開かない）。
    /// GL を開いた後は、次の呼び出しが、呼んだスレッドの current の context と、選んだ client API を置き換えて、戻さない。
    ///
    /// - `new` と `request_with`
    /// - 返した instance の `enumerate_adapters`・`request_adapter`・`request_adapter_then`。呼ぶたびに GL の adapter を
    ///   列挙するので、条件に合う adapter が無くても置き換わる
    /// - GL の adapter の device の作成、その device の GL を呼ぶ操作と破棄
    /// - 検証の旗で作ったときは、GL の部品の最後の持ち主（instance・adapter・device のどれか）の破棄も
    ///
    /// このスレッドで自分の GL か EGL の context を使うなら、呼んだ後に current にし直すか、別のスレッドで呼ぶ。
    /// GL が要らなければ、記述子の `backends` から `BackendSet::GL` を外す。
    ///
    /// # プロセスへの影響
    ///
    /// - 検証の旗があると、EGL と GL にメッセージを受け取る関数を登録することがある。EGL の登録は解除せず、GL の登録も
    ///   解除できないことがある。登録した後は、この crate を含むライブラリをプロセスから外さないこと（外すと、GL か
    ///   EGL が無くなった関数を呼びうる）
    /// - この crate の最後の GL の部品を落とすと、同じ display をほかの利用者が使っていても `eglTerminate` を呼ぶ
    ///
    /// # Errors
    ///
    /// - 積が空: `ContractError::InvalidCombination`
    /// - `shader_log.buffer_bytes` が範囲の外: `ContractError::InvalidArgument`
    /// - 部品を 1 つも作れない: `ContractError::DeviceUnavailable`
    ///
    /// ```
    /// use fandhe_silicon_contract::instance::BundledInstance;
    /// use fandhe_silicon_core::backend_set::BackendSet;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::instance::InstanceDescriptor;
    ///
    /// let mut descriptor = InstanceDescriptor::default();
    /// descriptor.backends = BackendSet::DX12_COMPUTE;
    /// let result = BundledInstance::new(&descriptor);
    /// assert!(matches!(result, Err(ContractError::InvalidCombination(_))));
    /// ```
    pub fn new(descriptor: &InstanceDescriptor) -> Result<Self, ContractError> {
        Self::from_parts(descriptor, enabled_backends(), PARTS)
    }

    /// `new` の本体。ビルドの集合 `enabled` と部品を作る関数 `parts` を引数で受ける。
    ///
    /// 一部だけ作れないときは `Ok` で、失敗は `errors` に作る順で残る。部品には `InstanceFlags::effective` を当てた旗を渡す。
    pub(crate) fn from_parts(
        descriptor: &InstanceDescriptor,
        enabled: BackendSet,
        parts: &[(BackendKind, &PartCtor)],
    ) -> Result<Self, ContractError> {
        let mut descriptor = descriptor.clone();
        descriptor.flags = descriptor.flags.effective();
        let kinds: Vec<BackendKind> = descriptor
            .backends
            .intersection(enabled)
            .iter()
            .filter_map(BackendSet::to_kind)
            .collect();
        if kinds.is_empty() {
            let requested: Vec<BackendKind> = descriptor
                .backends
                .iter()
                .filter_map(BackendSet::to_kind)
                .collect();
            return Err(ContractError::InvalidCombination(format!(
                "none of the requested backends {requested:?} is included in this build"
            )));
        }
        descriptor.shader_log.check()?;

        let mut created = Vec::new();
        let mut failures = Vec::new();
        for kind in kinds {
            let result = match parts.iter().find(|(k, _)| *k == kind) {
                Some((_, ctor)) => ctor(&descriptor),
                None => Err(NOT_PROVIDED.to_owned()),
            };
            match result {
                Ok(part) => created.push((kind, part)),
                Err(reason) => failures.push((kind, reason)),
            }
        }

        if created.is_empty() {
            return Err(ContractError::DeviceUnavailable(format!(
                "no backend could be created ({})",
                join_reasons(&failures)
            )));
        }

        let errors = backend_errors(failures);
        Ok(Self {
            shared: Arc::new(Shared {
                parts: created,
                errors,
                context: PartContext {
                    flags: descriptor.flags,
                    memory_budget_thresholds: descriptor.memory_budget_thresholds,
                    shader_log: descriptor.shader_log,
                },
            }),
        })
    }

    /// `source` のウィンドウに表示先を作る。束ねた背後実装ごとに、束ねた順で下位の表示先を作る。
    ///
    /// - 1 つでも作れれば `Ok`。作れなかった背後実装と理由は [`Surface::backend_errors`] で読める。
    /// - 返した表示先は instance の中身を共有所有で持つので、instance の値を先に落としてよい。
    /// - 表示先を作れる背後実装が 1 つも無いときは、ハンドルを取り出さない。
    ///
    /// # Errors
    ///
    /// - 表示先を作れる背後実装が 1 つも無い: `ContractError::Unsupported`
    /// - ハンドルを取り出せない・null・ディスプレイの不足や食い違い: `ContractError::InvalidArgument`
    /// - 1 つも作れない: 束ねた順で最初の `Unsupported` でない失敗。無ければ最初の `Unsupported`
    #[cfg(feature = "graphics")]
    pub fn create_surface<'w>(
        &self,
        source: SurfaceSource<'w>,
    ) -> Result<Surface<'w>, ContractError> {
        if self
            .shared
            .parts
            .iter()
            .all(|(_, part)| part.surfaces().is_none())
        {
            // `from_parts` は部品が 1 つも無い instance を作らない。
            return Err(surface_unsupported(self.shared.parts[0].0));
        }
        // 取り出しは利用者のコードなので 1 回だけにし、どの部品にも同じ値を渡す。
        let (window, display) = source.__resolve(None)?;
        self.create_surface_from_raw(source, window, display)
    }

    /// `create_surface` のうち、照らし終えた生の値を部品へ渡す所。
    #[cfg(feature = "graphics")]
    fn create_surface_from_raw<'w>(
        &self,
        source: SurfaceSource<'w>,
        window: RawWindow,
        display: Option<RawDisplay>,
    ) -> Result<Surface<'w>, ContractError> {
        // `source` より後に置き、途中で巻き戻るときも下位の表示先が作成元より先に落ちるようにする。
        let mut surfaces: Vec<(BackendKind, Box<dyn __BackendSurface>)> = Vec::new();
        let mut failures: Vec<BackendError> = Vec::new();
        for (kind, part) in &self.shared.parts {
            let created = match part.surfaces() {
                Some(maker) => maker.create_surface(window, display),
                None => Err(surface_unsupported(*kind)),
            };
            match created {
                Ok(surface) => surfaces.push((*kind, surface)),
                Err(error) => failures.push(BackendError::new(*kind, error)),
            }
        }
        if surfaces.is_empty() {
            let unsupported =
                |failure: &BackendError| matches!(failure.error, ContractError::Unsupported { .. });
            let chosen = failures
                .iter()
                .position(|failure| !unsupported(failure))
                .unwrap_or(0);
            return Err(failures.swap_remove(chosen).error);
        }
        let instance = Arc::clone(&self.shared);
        Ok(Surface::__backend_new(surfaces, failures, source, instance))
    }

    /// 部品ごとに 1 回ずつ列挙し、束ねた順の 1 つの列にする。
    ///
    /// 列挙できた部品の警告は、束ねた順に `on_warnings` へ渡す。
    fn list(&self, mut on_warnings: impl FnMut(BackendKind, Vec<String>)) -> Listing {
        let mut listing = Listing {
            adapters: Vec::new(),
            failures: Vec::new(),
        };
        for (kind, part) in &self.shared.parts {
            match Arc::clone(part).adapters() {
                Ok(PartList { adapters, warnings }) => {
                    listing.adapters.extend(adapters);
                    on_warnings(*kind, warnings);
                }
                Err(reason) => listing.failures.push((*kind, reason)),
            }
        }
        listing
    }

    /// 列挙して `options` に合う adapter を 1 つ選ぶ。
    fn pick(&self, options: &AdapterOptions) -> Result<BundledAdapter, ContractError> {
        let Listing { adapters, failures } = self.list(|_, _| {});
        match select::select(&adapters, options, select::no_surface) {
            Ok(index) => Ok(BundledAdapter::new(
                Arc::clone(&adapters[index]),
                self.shared.context,
            )),
            Err(miss) => Err(self.selection_error(miss, &failures)),
        }
    }

    /// 選べなかったときの失敗の値。束ねた背後実装の名前と、列挙の失敗の理由を載せる。
    fn selection_error(
        &self,
        miss: select::Miss,
        failures: &[(BackendKind, String)],
    ) -> ContractError {
        let error = match self.shared.parts.as_slice() {
            [(kind, _)] => miss.single(*kind),
            parts => {
                let names: Vec<String> =
                    parts.iter().map(|(kind, _)| format!("{kind:?}")).collect();
                ContractError::DeviceUnavailable(format!(
                    "{} (backends {})",
                    miss.phrase(),
                    names.join(", ")
                ))
            }
        };
        match error {
            ContractError::DeviceUnavailable(text) if !failures.is_empty() => {
                ContractError::DeviceUnavailable(format!("{text}; {}", join_reasons(failures)))
            }
            other => other,
        }
    }
}

/// 表示先を作れない背後実装の失敗の値。
#[cfg(feature = "graphics")]
fn surface_unsupported(backend: BackendKind) -> ContractError {
    ContractError::Unsupported {
        op: "create_surface",
        backend,
    }
}

/// `descriptor` を使い、`req.backend` の背後実装だけで device を 1 つ作る。
///
/// 部品を渡すのは GL だけ。ほかの背後実装は、名指しが通っても `DeviceUnavailable` を返す。
///
/// GL を名指すと、端末の EGL のライブラリとドライバーを開いて初期化し（Apple の target では開かない）、呼んだ
/// スレッドの current の context と client API を置き換えて、戻さない。自分の GL か EGL の context を使うなら、
/// 呼んだ後に current にし直すか、別のスレッドで呼ぶ。返した device の操作と破棄も、呼んだスレッドの current の
/// context を置き換える。GL 以外を名指せば、GL は開かない。
/// プロセスに残る影響（ライブラリを外さないこと・`eglTerminate`）は [`BundledInstance::new`] と同じ。
///
/// # Errors
///
/// - `req.backend` が記述子の集合かビルドの集合に無い: `ContractError::InvalidCombination`
/// - `shader_log.buffer_bytes` が範囲の外: `ContractError::InvalidArgument`
/// - `shader_log.enabled` を立てるか `shader_log.buffer_bytes` を既定から変え、名指した背後実装か device がログを受け取れない:
///   `ContractError::Unsupported`
/// - 部品を作れない・列挙の失敗・adapter が 0 件: `ContractError::DeviceUnavailable`
/// - 部品の device の作成の失敗: 部品が返した値のまま
///
/// ```
/// use fandhe_silicon_contract::instance::request_with;
/// use fandhe_silicon_core::backend_set::BackendSet;
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::instance::InstanceDescriptor;
///
/// let mut descriptor = InstanceDescriptor::default();
/// descriptor.backends = BackendSet::VULKAN;
/// let req = DeviceRequest {
///     backend: BackendKind::Metal,
///     profile: Profile::ComputeOnly,
///     ownership: DeviceOwnership::ProductIndependent,
/// };
/// let result = request_with(&descriptor, req);
/// assert!(matches!(result, Err(ContractError::InvalidCombination(_))));
/// ```
#[cfg(feature = "sync-request")]
pub fn request_with(
    descriptor: &InstanceDescriptor,
    req: DeviceRequest,
) -> Result<Box<dyn Device>, ContractError> {
    request_from_parts(
        descriptor,
        enabled_backends(),
        PARTS,
        SHADER_LOG_BACKENDS,
        req,
    )
}

/// `request_with` の本体。ビルドの集合 `enabled`・部品を作る関数 `parts`・ログを受け取れる背後実装の集合 `loggable` を引数で受ける。
#[cfg(feature = "sync-request")]
fn request_from_parts(
    descriptor: &InstanceDescriptor,
    enabled: BackendSet,
    parts: &[(BackendKind, &PartCtor)],
    loggable: BackendSet,
    req: DeviceRequest,
) -> Result<Box<dyn Device>, ContractError> {
    let named = BackendSet::from_kind(req.backend);
    if !descriptor.backends.contains(named) {
        return Err(ContractError::InvalidCombination(format!(
            "backend {:?} is not included in the descriptor",
            req.backend
        )));
    }
    if !enabled.contains(named) {
        return Err(ContractError::InvalidCombination(format!(
            "backend {:?} is not included in this build",
            req.backend
        )));
    }
    descriptor.shader_log.check()?;
    if asks_for_shader_log(&descriptor.shader_log) && !loggable.contains(named) {
        return Err(shader_log_unsupported(req.backend));
    }
    // ビルドの集合の位置に名指しだけを渡し、ほかの背後実装の部品を作らない。
    let instance = BundledInstance::from_parts(descriptor, named, parts)?;
    let Listing { adapters, failures } = instance.list(|_, _| {});
    let Some(part) = adapters.into_iter().next() else {
        return Err(instance.selection_error(select::Miss::NoAdapters, &failures));
    };
    BundledAdapter::new(part, instance.shared.context).create_device(req)
}

/// 失敗の組を `Metal: <理由>; Vulkan: <理由>` の形に並べる。
fn join_reasons(failures: &[(BackendKind, String)]) -> String {
    let detail: Vec<String> = failures
        .iter()
        .map(|(kind, reason)| format!("{kind:?}: {reason}"))
        .collect();
    detail.join("; ")
}

/// 失敗の組を、問合せで返す値にする。
fn backend_errors(failures: Vec<(BackendKind, String)>) -> Vec<BackendError> {
    failures
        .into_iter()
        .map(|(kind, reason)| BackendError::new(kind, ContractError::DeviceUnavailable(reason)))
        .collect()
}

impl Instance for BundledInstance {
    fn backends(&self) -> BackendSet {
        self.shared
            .parts
            .iter()
            .fold(BackendSet::empty(), |set, (kind, _)| {
                set.union(BackendSet::from_kind(*kind))
            })
    }

    fn backend_errors(&self) -> &[BackendError] {
        &self.shared.errors
    }

    /// GL の部品を持つ instance では、呼んだスレッドの current の context を置き換える（[`BundledInstance::new`] の
    /// 「呼んだスレッドへの影響」）。
    fn request_adapter_then(&self, options: &AdapterOptions, callback: RequestAdapterCallback) {
        callback(
            self.pick(options)
                .map(|adapter| Box::new(adapter) as Box<dyn Adapter>),
        );
    }
}

#[cfg(feature = "sync-request")]
impl SyncInstance for BundledInstance {
    /// 一部の列挙の失敗は `errors` に、部品の警告とためたログは `messages` に添え、全部の部品が失敗したときだけ `Err` を返す。
    ///
    /// GL の部品を持つ instance では、呼んだスレッドの current の context を置き換える（[`BundledInstance::new`] の
    /// 「呼んだスレッドへの影響」）。
    fn enumerate_adapters(&self) -> Result<AdapterList, ContractError> {
        let mut messages = Vec::new();
        let Listing { adapters, failures } = self.list(|kind, warnings| {
            messages.extend(
                warnings
                    .iter()
                    .map(|warning| DiagnosticMessage::from_log(kind, LogKind::Warning, warning)),
            );
        });
        if failures.len() == self.shared.parts.len() {
            return Err(ContractError::DeviceUnavailable(format!(
                "no adapters could be enumerated ({})",
                join_reasons(&failures)
            )));
        }
        for (kind, part) in &self.shared.parts {
            messages.extend(
                part.take_logs()
                    .into_iter()
                    .map(|(log, body)| DiagnosticMessage::from_log(*kind, log, &body)),
            );
        }
        let adapters = adapters
            .into_iter()
            .map(|part| {
                Box::new(BundledAdapter::new(part, self.shared.context)) as Box<dyn SyncAdapter>
            })
            .collect();
        Ok(AdapterList::new(adapters, backend_errors(failures)).with_messages(messages))
    }

    /// GL の部品を持つ instance では、呼んだスレッドの current の context を置き換える（[`BundledInstance::new`] の
    /// 「呼んだスレッドへの影響」）。
    fn request_adapter(
        &self,
        options: &AdapterOptions,
    ) -> Result<Box<dyn SyncAdapter>, ContractError> {
        self.pick(options)
            .map(|adapter| Box::new(adapter) as Box<dyn SyncAdapter>)
    }
}

/// 部品の能力の問合せを、`StrictFeatureGate` に渡せる形にする。
struct PartQueries(Arc<dyn AdapterPart>);

impl Capabilities for PartQueries {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.0.query_ex(feature)
    }

    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.0.query_list(list)
    }

    fn query_sync_combination(&self, combination: SyncCombination) -> CapabilityQuery {
        self.0.query_sync_combination(combination)
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.0.texture_format_features(format)
    }

    fn query_entries(&self, key: FeatureId) -> CapabilityEntries {
        self.0.query_entries(key)
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.0.query_value(key)
    }

    fn tile_entries(&self) -> Vec<TileEntry> {
        self.0.tile_entries()
    }

    fn instance_flags_supported(&self) -> InstanceFlags {
        self.0.instance_flags_supported()
    }
}

/// `BundledInstance` が返す adapter。情報は部品の値で、能力の問合せは記述子の旗で絞った値を返す。
///
/// device は 1 つの値につき 1 回だけ作れる。
struct BundledAdapter {
    gate: StrictFeatureGate<PartQueries>,
    context: PartContext,
    consumption: AdapterConsumption,
}

impl BundledAdapter {
    fn new(part: Arc<dyn AdapterPart>, context: PartContext) -> Self {
        Self {
            gate: StrictFeatureGate::new(PartQueries(part), context.flags),
            context,
            consumption: AdapterConsumption::new(),
        }
    }

    fn part(&self) -> &dyn AdapterPart {
        self.gate.inner().0.as_ref()
    }

    /// device を作る 2 つの method の本体。作れた device には記述子の旗を持たせて返す。
    ///
    /// # Errors
    ///
    /// - `req.backend` が adapter の背後実装と違う: `ContractError::InvalidCombination`
    /// - ログを受け取る指定か、既定と違うログの大きさの指定で、adapter の `SHADER_LOG` が `S2` でない: `ContractError::Unsupported`
    /// - 消費済みか、別の作成の最中: `ContractError::InvalidArgument`
    /// - 部品の失敗: 部品が返した値のまま（呼び直せる）
    fn create_device(&self, req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        let backend = self.part().info().backend;
        if req.backend != backend {
            return Err(ContractError::InvalidCombination(format!(
                "{backend:?} adapter cannot serve backend {:?}",
                req.backend
            )));
        }
        if asks_for_shader_log(&self.context.shader_log)
            && self.gate.query_ex(SHADER_LOG).level != CapabilityLevel::S2
        {
            return Err(shader_log_unsupported(backend));
        }
        let attempt = self.consumption.try_begin("request_device")?;
        let device = self.part().create_device(req, self.context)?;
        attempt.commit();
        Ok(__backend_with_flags(device, self.context.flags))
    }
}

impl Capabilities for BundledAdapter {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.gate.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.gate.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.gate.query_ex(feature)
    }

    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.gate.query_list(list)
    }

    fn query_sync_combination(&self, combination: SyncCombination) -> CapabilityQuery {
        self.gate.query_sync_combination(combination)
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.gate.texture_format_features(format)
    }

    fn query_entries(&self, key: FeatureId) -> CapabilityEntries {
        self.gate.query_entries(key)
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.gate.query_value(key)
    }

    fn tile_entries(&self) -> Vec<TileEntry> {
        self.gate.tile_entries()
    }

    fn instance_flags_supported(&self) -> InstanceFlags {
        self.gate.instance_flags_supported()
    }
}

impl Adapter for BundledAdapter {
    fn info(&self) -> &AdapterInfo {
        self.part().info()
    }

    fn request_device_then(&self, req: DeviceRequest, callback: RequestDeviceCallback) {
        callback(self.create_device(req));
    }
}

#[cfg(feature = "sync-request")]
impl SyncAdapter for BundledAdapter {
    fn request_device(&self, req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        self.create_device(req)
    }
}

impl fmt::Debug for BundledInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let backends: Vec<BackendKind> = self.shared.parts.iter().map(|(kind, _)| *kind).collect();
        f.debug_struct("BundledInstance")
            .field("backends", &backends)
            .field("errors", &self.shared.errors)
            .finish()
    }
}
