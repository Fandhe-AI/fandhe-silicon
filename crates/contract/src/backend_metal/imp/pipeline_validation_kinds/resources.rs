//! 常駐していない資源と、テクスチャの型の不一致の種類（TASK-1571 のポインタ）。
//!
//! どちらも、正しい形の対照が通った後にだけ不正な形を投入し、通らなければ対照の結果を `Err` で返す。投入のたびに終わりを待つので、同じ資源を
//! 使う投入が重なることは無い。資源は、この module の関数が戻るまで生かす。

use super::*;

/// `store_pointer` は、束縛した `target` の番地をバッファに書く。`read_through` は、その番地から 1 語を読む。
const THROUGH_POINTER: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    struct Slot { device const uint* target; };\n\
    kernel void store_pointer(device const uint* target [[buffer(0)]], device Slot* slot [[buffer(1)]]) {\n\
        slot->target = target;\n\
    }\n\
    kernel void read_through(device const Slot* slot [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = *slot->target;\n\
        dst[1] = 1;\n\
    }\n";

/// 読み出し先のバッファと、その番地をカーネルが書いた 8 バイトのバッファ。番地は出力に出さない。
struct Pointed {
    target: BufferHandle,
    slot: BufferHandle,
}

impl Bench {
    /// 番地を書く投入も対照の 1 つ。0 のままなら、書けなかったとみなす。
    fn pointed(&self, store_pointer: &PipelineHandle, value: u32) -> Result<Pointed, Observation> {
        let target = buffer(&self.device, &value.to_le_bytes().repeat(16));
        let slot = buffer(&self.device, &[0; 8]);
        self.control(
            Submission::new(store_pointer, &[(0, &target), (1, &slot)]),
            &slot,
            |written| written != [0, 0],
        )?;
        Ok(Pointed { target, slot })
    }
}

/// 別のバッファの中の番地からだけ届くバッファを、どの常駐の集合にも入れずに読む。
///
/// 対照は別のバッファを使い、集合に入れて読む。不正な形のバッファは一度も集合に入れない。
pub(super) fn non_resident(armed: &Armed<'_>) -> Result<Observation, Observation> {
    let bench = armed.bench;
    let device = &bench.device;
    let create = |entry| bench.pipeline(THROUGH_POINTER, entry, &[0, 1]);
    let (store_pointer, read_through) = (create("store_pointer")?, create("read_through")?);

    let resident = bench.pointed(&store_pointer, 7)?;
    let absent = bench.pointed(&store_pointer, 9)?;

    let set = must("residency set", device.create_residency_set());
    must(
        "residency set",
        device.residency_set_add(&set, &resident.target),
    );
    must("residency set", device.residency_set_commit(&set));
    let dst = buffer(device, &[0; 8]);
    bench.control(
        Submission {
            sets: &[&set],
            ..Submission::new(&read_through, &[(0, &resident.slot), (1, &dst)])
        },
        &dst,
        |written| written == [7, 1],
    )?;
    device.release_residency_set(set);

    let dst = buffer(device, &[0; 8]);
    let bindings = [(0, &absent.slot), (1, &dst)];
    Ok(armed.submit_invalid(true, Submission::new(&read_through, &bindings)))
}

/// 束縛したバッファにある資源の識別子を、3D か 2D のテクスチャとして 1 画素だけ読む。
#[cfg(feature = "graphics")]
const THROUGH_IDENTIFIER: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    struct Volume { texture3d<uint, access::read> image; };\n\
    struct Plane { texture2d<uint, access::read> image; };\n\
    kernel void read_as_3d(constant Volume& slot [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = slot.image.read(uint3(0, 0, 0)).x;\n\
        dst[1] = 1;\n\
    }\n\
    kernel void read_as_2d(constant Plane& slot [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = slot.image.read(uint2(0, 0)).x;\n\
        dst[1] = 1;\n\
    }\n";

/// 1×1×1 の 3D のテクスチャを、2D のテクスチャとして読む。どちらの投入でも常駐の集合に入れる。
///
/// 配列とそうでない型の組は、正しい使い方になる device があるので使わない。
#[cfg(feature = "graphics")]
pub(super) fn texture_type(armed: &Armed<'_>) -> Result<Observation, Observation> {
    let bench = armed.bench;
    let device = &bench.device;
    let create = |entry| bench.pipeline(THROUGH_IDENTIFIER, entry, &[0, 1]);
    let (as_3d, as_2d) = (create("read_as_3d")?, create("read_as_2d")?);

    let set = must("residency set", device.create_residency_set());
    // 幅・高さ・奥行きは、既定の 1 のまま使う。
    let descriptor = MTLTextureDescriptor::new();
    descriptor.setTextureType(MTLTextureType::Type3D);
    descriptor.setPixelFormat(MTLPixelFormat::R32Uint);
    descriptor.setStorageMode(MTLStorageMode::Private);
    descriptor.setUsage(MTLTextureUsage::ShaderRead);
    let texture = device
        .device
        .newTextureWithDescriptor(&descriptor)
        .expect("3D texture");
    {
        // 常駐の集合の表はバッファだけを数えるので、背後の集合へ直接足す。
        let residency = device.lock_residency();
        let native = residency.native(set.__backend_id()).expect("live set");
        native.addAllocation(ProtocolObject::from_ref(&*texture));
        MTLResidencySet::commit(&**native);
    }
    let identifier = texture.gpuResourceID().to_raw();
    let slot = buffer(device, &identifier.to_le_bytes());

    let dst = buffer(device, &[0; 8]);
    let (bindings, sets) = ([(0, &slot), (1, &dst)], [&set]);
    let submission = |pipeline| Submission {
        sets: &sets,
        ..Submission::new(pipeline, &bindings)
    };
    // 画素の値は決まっていないので、最後まで走ったことだけを照らす。
    bench.control(submission(&as_3d), &dst, |written| written[1] == 1)?;
    Ok(armed.submit_invalid(true, submission(&as_2d)))
}
