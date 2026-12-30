//! instance と adapter の trait と、その値の型を持つ（TASK-2967）。
//! `InstanceDescriptor` と、その欄の型（`MemoryBudgetThresholds`・`ShaderLogOptions`・`GlBackendOptions`・`Gles3MinorVersion`・`GlDebugFns`・`GlFenceBehavior`）は
//! 値を持つだけで、背後実装を呼ぶ動きは持たない。
//! trait の `Instance`・`Adapter` は結果をコールバックで受ける口で、feature の条件なしで公開される。
//! その場で結果を返す `SyncInstance`・`SyncAdapter` と `AdapterList` は feature `sync-request` の裏にある。
//! 無効な構成では解決できず、下の例はコンパイルに失敗する。
//!
#![cfg_attr(not(feature = "sync-request"), doc = "```compile_fail,E0432")]
#![cfg_attr(feature = "sync-request", doc = "```")]
#![doc = "use fandhe_silicon_core::instance::{AdapterList, SyncAdapter, SyncInstance};"]
#![doc = "```"]

use core::any::Any;

use crate::adapter::{AdapterInfo, AdapterOptions, FeatureLevel, FeatureLevelSupport, NoSurface};
use crate::backend_set::BackendSet;
use crate::capability::{BackendKind, Capabilities};
use crate::device::{Device, DeviceRequest};
#[cfg(feature = "sync-request")]
use crate::diagnostic_message::DiagnosticMessage;
use crate::error::ContractError;
use crate::instance_flags::InstanceFlags;

/// メモリ予算の閾値。単位は、予算に対する百分率。
///
/// 欄は `Option<u8>` で、代入した値がそのまま返る。`None` は、その欄の閾値で拒まないことを表す。既定は 2 欄とも `None`。
///
/// 外の crate は `default()` の後に欄へ代入して組み立てる。
///
/// ```
/// use fandhe_silicon_core::instance::MemoryBudgetThresholds;
///
/// let mut thresholds = MemoryBudgetThresholds::default();
/// assert_eq!(thresholds.for_resource_creation, None);
/// assert_eq!(thresholds.for_device_loss, None);
/// thresholds.for_resource_creation = Some(80);
/// assert_eq!(thresholds.for_resource_creation, Some(80));
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::instance::MemoryBudgetThresholds;
///
/// let _thresholds = MemoryBudgetThresholds {
///     for_resource_creation: None,
///     for_device_loss: None,
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct MemoryBudgetThresholds {
    /// 資源の作成に当てる閾値（予算に対する百分率）。`None` は拒まない。
    pub for_resource_creation: Option<u8>,
    /// device のロストに当てる閾値（予算に対する百分率）。`None` は拒まない。
    pub for_device_loss: Option<u8>,
}

/// シェーダー（カーネル）の中から出したログを、診断の口で受け取るための指定。
///
/// 既定は受け取らない。`enabled` を立てた記述子で作る device は、`diagnostic_message::SHADER_LOG` が `S2` の
/// device に限られる。`buffer_bytes` は `enabled` に依らず `check` の範囲に入れる。既定から変えた `buffer_bytes` も、
/// ログを受け取れない device の要求では断る。
///
/// 外の crate は `default()` の後に欄へ代入して組み立てる。
///
/// ```
/// use fandhe_silicon_core::instance::ShaderLogOptions;
///
/// let mut options = ShaderLogOptions::default();
/// assert!(!options.enabled);
/// assert_eq!(options.buffer_bytes, ShaderLogOptions::DEFAULT_BUFFER_BYTES);
/// options.enabled = true;
/// options.buffer_bytes = 64 * 1024;
/// assert_eq!(options.check(), Ok(()));
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::instance::ShaderLogOptions;
///
/// let _options = ShaderLogOptions {
///     enabled: true,
///     buffer_bytes: 1024,
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ShaderLogOptions {
    /// ログを受け取るか。既定は `false`。
    pub enabled: bool,
    /// device の側でログを溜めるバッファの大きさ（バイト）。既定は [`Self::DEFAULT_BUFFER_BYTES`]。
    pub buffer_bytes: u32,
}

impl ShaderLogOptions {
    /// `buffer_bytes` の既定（1 MiB）。
    pub const DEFAULT_BUFFER_BYTES: u32 = 1 << 20;

    /// `buffer_bytes` の上限（64 MiB。この値を含む）。
    pub const MAX_BUFFER_BYTES: u32 = 64 << 20;

    /// `buffer_bytes` が 1 以上 [`Self::MAX_BUFFER_BYTES`] 以下かを確かめる。
    ///
    /// # Errors
    ///
    /// 範囲の外: `ContractError::InvalidArgument`
    pub fn check(&self) -> Result<(), ContractError> {
        if (1..=Self::MAX_BUFFER_BYTES).contains(&self.buffer_bytes) {
            return Ok(());
        }
        Err(ContractError::InvalidArgument(format!(
            "shader log buffer size must be between 1 and {} bytes: {}",
            Self::MAX_BUFFER_BYTES,
            self.buffer_bytes
        )))
    }
}

impl Default for ShaderLogOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            buffer_bytes: Self::DEFAULT_BUFFER_BYTES,
        }
    }
}

/// GL の背後実装が GLES の context に求める、GLES 3 の minor の版（TASK-2609 のポインタ）。
///
/// デスクトップの GL の context には当たらない。`Automatic` 以外を指定してデスクトップの GL になったときは、
/// adapter の列挙の警告になる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Gles3MinorVersion {
    /// minor の版を指定しない。
    #[default]
    Automatic,
    /// GLES 3.0 を求める。
    Version0,
    /// GLES 3.2 を求める。
    Version2,
}

/// GL の背後実装が、物の名前とグループを GL に渡す関数を使うかの指定（TASK-2609 のポインタ）。
///
/// 関数を持つかは context で決まり、持たない context では使わない。Mali かは、読んだ GPU の名前が大文字と小文字を区別せず `mali` を含むかで決める。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GlDebugFns {
    /// GPU の名前が読めて `mali` を含まないときに使う。
    #[default]
    Auto,
    /// context が関数を持てば使う。名前が `mali` を含むか読めない GPU では、device の作成が `ContractError::Unsupported`。
    ForceEnabled,
    /// 使わない。
    Disabled,
}

/// GL の背後実装の fence の動作の指定（TASK-2609 のポインタ）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GlFenceBehavior {
    /// GL の sync object で投入の完了を確かめる。
    #[default]
    Normal,
    /// GL の背後実装は、この指定の device の作成を `ContractError::Unsupported` にする。
    AutoFinish,
}

/// GL の背後実装への指定。
///
/// 外の crate は `default()` の後に欄へ代入して組み立てる。
///
/// ```
/// use fandhe_silicon_core::instance::{
///     Gles3MinorVersion, GlBackendOptions, GlDebugFns, GlFenceBehavior,
/// };
///
/// let mut options = GlBackendOptions::default();
/// assert_eq!(options.gles_minor_version, Gles3MinorVersion::Automatic);
/// options.gles_minor_version = Gles3MinorVersion::Version2;
/// assert_eq!(options.gles_minor_version, Gles3MinorVersion::Version2);
/// assert_eq!(options.debug_fns, GlDebugFns::Auto);
/// options.debug_fns = GlDebugFns::Disabled;
/// assert_eq!(options.debug_fns, GlDebugFns::Disabled);
/// assert_eq!(options.fence_behavior, GlFenceBehavior::Normal);
/// options.fence_behavior = GlFenceBehavior::AutoFinish;
/// assert_eq!(options.fence_behavior, GlFenceBehavior::AutoFinish);
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::instance::{
///     Gles3MinorVersion, GlBackendOptions, GlDebugFns, GlFenceBehavior,
/// };
///
/// let _options = GlBackendOptions {
///     gles_minor_version: Gles3MinorVersion::Automatic,
///     debug_fns: GlDebugFns::Auto,
///     fence_behavior: GlFenceBehavior::Normal,
/// };
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GlBackendOptions {
    /// GLES の context に求める minor の版。既定は `Automatic`。
    pub gles_minor_version: Gles3MinorVersion,
    /// 物の名前とグループを GL に渡す関数の使い方。既定は `Auto`。
    pub debug_fns: GlDebugFns,
    /// 投入の完了の確かめ方。既定は `Normal`。
    pub fence_behavior: GlFenceBehavior,
}

/// instance を作るときに渡す記述子。
///
/// 外の crate は `default()` の後に欄へ代入して組み立てる。
///
/// ```
/// use fandhe_silicon_core::backend_set::BackendSet;
/// use fandhe_silicon_core::instance::{
///     GlBackendOptions, InstanceDescriptor, MemoryBudgetThresholds, ShaderLogOptions,
/// };
/// use fandhe_silicon_core::instance_flags::InstanceFlags;
///
/// let mut descriptor = InstanceDescriptor::default();
/// assert_eq!(descriptor.backends, BackendSet::all());
/// assert_eq!(descriptor.flags, InstanceFlags::empty());
/// assert_eq!(descriptor.memory_budget_thresholds, MemoryBudgetThresholds::default());
/// assert_eq!(descriptor.shader_log, ShaderLogOptions::default());
/// assert_eq!(descriptor.gl, GlBackendOptions::default());
/// descriptor.backends = BackendSet::VULKAN;
/// assert_eq!(descriptor.backends, BackendSet::VULKAN);
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::backend_set::BackendSet;
/// use fandhe_silicon_core::instance::{
///     GlBackendOptions, InstanceDescriptor, MemoryBudgetThresholds, ShaderLogOptions,
/// };
/// use fandhe_silicon_core::instance_flags::InstanceFlags;
///
/// let _descriptor = InstanceDescriptor {
///     backends: BackendSet::all(),
///     flags: InstanceFlags::empty(),
///     memory_budget_thresholds: MemoryBudgetThresholds::default(),
///     shader_log: ShaderLogOptions::default(),
///     gl: GlBackendOptions::default(),
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InstanceDescriptor {
    /// 使う背後実装の集合。既定は `BackendSet::all()`。
    pub backends: BackendSet,
    /// instance の旗。既定は空。
    pub flags: InstanceFlags,
    /// メモリ予算の閾値。既定は 2 欄とも `None`。
    pub memory_budget_thresholds: MemoryBudgetThresholds,
    /// シェーダーのログの受け取りの指定。既定は受け取らない。
    pub shader_log: ShaderLogOptions,
    /// GL の背後実装への指定。
    pub gl: GlBackendOptions,
}

// `BackendSet` は `Default` を持たないため、derive にせず手で書く。
impl Default for InstanceDescriptor {
    fn default() -> Self {
        Self {
            backends: BackendSet::all(),
            flags: InstanceFlags::empty(),
            memory_budget_thresholds: MemoryBudgetThresholds::default(),
            shader_log: ShaderLogOptions::default(),
            gl: GlBackendOptions::default(),
        }
    }
}

/// 背後実装 1 つの失敗。どの背後実装が、どの値で失敗したかを持つ。
///
/// 外の crate は `new` で作る。構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::instance::BackendError;
///
/// let _error = BackendError {
///     backend: BackendKind::Metal,
///     error: ContractError::DeviceMismatch,
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BackendError {
    /// 失敗した背後実装。
    pub backend: BackendKind,
    /// 失敗の値。
    pub error: ContractError,
}

impl BackendError {
    /// 2 欄を受けて値を作る。
    #[must_use]
    pub fn new(backend: BackendKind, error: ContractError) -> Self {
        Self { backend, error }
    }
}

/// `Adapter` を 1 つ得る操作の結果を受けるコールバック。1 回だけ実行される。
///
/// native では `Send` が要る。`Send` でない値を持つ関数は渡せない。
///
/// ```compile_fail,E0277
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::instance::{Adapter, RequestAdapterCallback};
///
/// let not_send = std::rc::Rc::new(0);
/// let _callback: RequestAdapterCallback =
///     Box::new(move |_: Result<Box<dyn Adapter>, ContractError>| drop(not_send));
/// ```
#[cfg(not(target_arch = "wasm32"))]
pub type RequestAdapterCallback = Box<dyn FnOnce(Result<Box<dyn Adapter>, ContractError>) + Send>;

/// `Adapter` を 1 つ得る操作の結果を受けるコールバック。1 回だけ実行される。wasm32 では `Send` が要らない。
#[cfg(target_arch = "wasm32")]
pub type RequestAdapterCallback = Box<dyn FnOnce(Result<Box<dyn Adapter>, ContractError>)>;

/// device を得る操作の結果を受けるコールバック。1 回だけ実行される。native では `Send` が要る。
#[cfg(not(target_arch = "wasm32"))]
pub type RequestDeviceCallback = Box<dyn FnOnce(Result<Box<dyn Device>, ContractError>) + Send>;

/// device を得る操作の結果を受けるコールバック。1 回だけ実行される。wasm32 では `Send` が要らない。
#[cfg(target_arch = "wasm32")]
pub type RequestDeviceCallback = Box<dyn FnOnce(Result<Box<dyn Device>, ContractError>)>;

/// adapter。能力の問合せと情報を持ち、device を作る。
///
/// - device を作る 2 つの method は `&self` を取り、呼んだ後も adapter の値は呼び手に残る。
/// - 作成が `Ok` を返した adapter は、以後の作成に `ContractError::InvalidArgument` を返す。
///   `Err` で終わった作成は回数に数えない。
/// - 実装は、`Instance` の破棄後も device を作れ、返した device を `Instance`・`Adapter` の破棄後も使えるようにする。
/// - `dyn Adapter` は `&dyn Any` へ変換でき、`downcast_ref` で実装の型を参照できる。
pub trait Adapter: Capabilities + Any + Send + Sync {
    /// adapter の情報を返す。
    fn info(&self) -> &AdapterInfo;

    /// 段階 `level` への対応を返す。既定の実装は `info().backend` から答える。
    fn feature_level_support(&self, level: FeatureLevel) -> FeatureLevelSupport {
        crate::adapter::feature_level_support(self.info().backend, level)
    }

    /// device を作り、結果を `callback` に渡す。`callback` は 1 回だけ実行する。
    ///
    /// 要求を見るだけで拒めるときは、この method が戻る前に実行する。渡す `Result` は `SyncAdapter::request_device` の戻り値と揃える。
    fn request_device_then(&self, req: DeviceRequest, callback: RequestDeviceCallback);
}

/// `adapter` の具体型が `T` なら `Some(&T)`、違えば `None` を返す。
///
/// 判定は `core::any::Any` の型の照合だけで行い、`unsafe` を使わない。
/// `Box<dyn Adapter>` は `&*boxed` で渡す。`&dyn SyncAdapter` もそのまま渡せる（TASK-2929 のポインタ）。
///
/// ```
/// use fandhe_silicon_core::adapter::AdapterInfo;
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::device::DeviceRequest;
/// use fandhe_silicon_core::instance::{as_custom_adapter, Adapter, RequestDeviceCallback};
///
/// macro_rules! uncalled {
///     ($name:ident) => {
///         struct $name;
///         impl Capabilities for $name {
///             fn query(&self, _: FeatureId) -> CapabilityLevel { unreachable!() }
///             fn limits(&self) -> &LimitsTable { unreachable!() }
///         }
///         impl Adapter for $name {
///             fn info(&self) -> &AdapterInfo { unreachable!() }
///             fn request_device_then(&self, _: DeviceRequest, _: RequestDeviceCallback) {
///                 unreachable!()
///             }
///         }
///     };
/// }
/// uncalled!(Mine);
/// uncalled!(Other);
///
/// let adapter: Box<dyn Adapter> = Box::new(Mine);
/// assert!(as_custom_adapter::<Mine>(&*adapter).is_some());
/// assert!(as_custom_adapter::<Other>(&*adapter).is_none());
/// ```
pub fn as_custom_adapter<T: Adapter>(adapter: &dyn Adapter) -> Option<&T> {
    let any: &dyn Any = adapter;
    any.downcast_ref::<T>()
}

/// instance。背後実装の集合を持ち、adapter を選ぶ。型の引数 `S` は表示先の型。
///
/// `dyn Instance` は `&dyn Any` へ変換でき、`downcast_ref` で実装の型を参照できる。
pub trait Instance<S = NoSurface>: Any + Send + Sync {
    /// この instance が持つ背後実装の集合を返す。
    fn backends(&self) -> BackendSet;

    /// 背後実装ごとの失敗を返す。
    fn backend_errors(&self) -> &[BackendError];

    /// 条件に合う adapter を 1 つ選び、結果を `callback` に渡す。`callback` は 1 回だけ実行する。
    ///
    /// 要求を見るだけで拒めるときは、この method が戻る前に実行する。渡す `Result` は `SyncInstance::request_adapter` の戻り値と揃える。
    fn request_adapter_then(&self, options: &AdapterOptions<S>, callback: RequestAdapterCallback);
}

/// `instance` の具体型が `T` なら `Some(&T)`、違えば `None` を返す。型の引数 `S` は表示先の型で、`instance` から決まる。
///
/// 判定は `as_custom_adapter` と同じで、`unsafe` を使わない。`Box<dyn Instance>` は `&*boxed` で渡す（TASK-2929 のポインタ）。
///
/// ```
/// use fandhe_silicon_core::adapter::AdapterOptions;
/// use fandhe_silicon_core::backend_set::BackendSet;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::instance::{
///     as_custom_instance, BackendError, Instance, RequestAdapterCallback,
/// };
///
/// macro_rules! empty {
///     ($name:ident) => {
///         struct $name;
///         impl Instance for $name {
///             fn backends(&self) -> BackendSet { BackendSet::empty() }
///             fn backend_errors(&self) -> &[BackendError] { &[] }
///             fn request_adapter_then(&self, _: &AdapterOptions, callback: RequestAdapterCallback) {
///                 callback(Err(ContractError::DeviceUnavailable("no adapter".into())))
///             }
///         }
///     };
/// }
/// empty!(Mine);
/// empty!(Other);
///
/// let instance: Box<dyn Instance> = Box::new(Mine);
/// assert!(as_custom_instance::<Mine, _>(&*instance).is_some());
/// assert!(as_custom_instance::<Other, _>(&*instance).is_none());
/// ```
pub fn as_custom_instance<T: Instance<S>, S: 'static>(instance: &dyn Instance<S>) -> Option<&T> {
    let any: &dyn Any = instance;
    any.downcast_ref::<T>()
}

/// device をその場で返す口を持つ adapter。
#[cfg(feature = "sync-request")]
pub trait SyncAdapter: Adapter {
    /// device を作って返す。1 回だけの約束は `Adapter` と同じ。
    ///
    /// # Errors
    ///
    /// 消費済みなら `ContractError::InvalidArgument`。作成の失敗はその値を返し、呼び直せる。
    fn request_device(&self, req: DeviceRequest) -> Result<Box<dyn Device>, ContractError>;
}

/// 列挙の結果。得られた adapter の列と、背後実装ごとの失敗の列と、失敗でない診断の列を持つ。
///
/// 外の crate は `new` で作る。構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::instance::AdapterList;
///
/// let _list = AdapterList {
///     adapters: Vec::new(),
///     errors: Vec::new(),
///     messages: Vec::new(),
/// };
/// ```
#[cfg(feature = "sync-request")]
#[non_exhaustive]
pub struct AdapterList {
    /// 得られた adapter の列。
    pub adapters: Vec<Box<dyn SyncAdapter>>,
    /// 背後実装ごとの失敗の列。
    pub errors: Vec<BackendError>,
    /// 失敗でない診断の列。adapter を返さなかった理由などで、文言は約束にしない。
    pub messages: Vec<DiagnosticMessage>,
}

#[cfg(feature = "sync-request")]
impl AdapterList {
    /// adapter の列と失敗の列を受けて、診断が空の値を作る。
    #[must_use]
    pub fn new(adapters: Vec<Box<dyn SyncAdapter>>, errors: Vec<BackendError>) -> Self {
        Self {
            adapters,
            errors,
            messages: Vec::new(),
        }
    }

    /// 診断の列を `messages` に置き換えた値を返す。
    #[must_use]
    pub fn with_messages(mut self, messages: Vec<DiagnosticMessage>) -> Self {
        self.messages = messages;
        self
    }
}

/// 結果をその場で返す口を持つ instance。
#[cfg(feature = "sync-request")]
pub trait SyncInstance<S = NoSurface>: Instance<S> {
    /// adapter を列挙して返す。
    ///
    /// # Errors
    ///
    /// 列挙そのものが失敗したときは、その値を返す。
    fn enumerate_adapters(&self) -> Result<AdapterList, ContractError>;

    /// 条件に合う adapter を 1 つ選んで返す。
    ///
    /// # Errors
    ///
    /// 選べないときは、その値を返す。
    fn request_adapter(
        &self,
        options: &AdapterOptions<S>,
    ) -> Result<Box<dyn SyncAdapter>, ContractError>;
}
