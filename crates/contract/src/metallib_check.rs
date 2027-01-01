//! `PipelineInput::Metallib` のバイト列を、Metal に渡す前に照らす（TASK-1680 のポインタ）。
//!
//! 欄の指す先がずれた `metallib` を Metal に渡すと、値を返さずにプロセスが止まることがある。ここでは、読み方の
//! 分かる形だけを通し、読めない形と分からない値は全部断る。形式に公式の文書は無く、非公式の解析と観察に基づく。
//! 通った中身が安全だとは言えないので、受け付けるのは信頼できる `metallib` だけという条件は変わらない。
//!
//! Metal にも device にもファイルにも触らない。呼び手は `backend_metal` の `function_from_metallib`。

/// 先頭の固定の部分の長さ。
const HEADER_LEN: u64 = 88;
/// ファイルの種類の欄の位置と、実行のライブラリの値。
const FILE_TYPE_AT: usize = 10;
const EXECUTABLE: u8 = 0;
/// 関数の種類（`TYPE`）として通す値。順に vertex・fragment・kernel・visible・intersection。
///
/// どれも Metal の公開の列挙に在る種類。ほかの値は、対応が分からないので断る。
const FUNCTION_TYPES: [u8; 5] = [0, 1, 2, 4, 6];

/// 4 つの区画の 1 つ。`start..end` がファイルの中の範囲。
#[derive(Debug, Clone, Copy)]
struct Section {
    start: u64,
    end: u64,
}

/// `at` から `N` バイトを読む。バイト列を越えれば `None`。
fn read<const N: usize>(bytes: &[u8], at: u64) -> Option<[u8; N]> {
    let at = usize::try_from(at).ok()?;
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn read_u16(bytes: &[u8], at: u64) -> Option<u64> {
    read(bytes, at).map(|b| u64::from(u16::from_le_bytes(b)))
}

fn read_u32(bytes: &[u8], at: u64) -> Option<u64> {
    read(bytes, at).map(|b| u64::from(u32::from_le_bytes(b)))
}

fn read_u64(bytes: &[u8], at: u64) -> Option<u64> {
    read(bytes, at).map(u64::from_le_bytes)
}

/// `start` からのタグの列を `ENDT` まで読み、`(名前, 中身の位置, 中身の長さ)` を `visit` に渡す。返すのは `ENDT` の次の位置。
///
/// タグは名前の 4 バイト・長さの 2 バイト・中身で、`ENDT` は名前だけ。`limit` を越える列は断る。
fn walk_tags(
    bytes: &[u8],
    start: u64,
    limit: u64,
    mut visit: impl FnMut([u8; 4], u64, u64) -> Result<(), String>,
) -> Result<u64, String> {
    let unended = || format!("tags at {start} do not end with ENDT before {limit}");
    let mut at = start;
    loop {
        let name_end = at.checked_add(4).ok_or_else(unended)?;
        if name_end > limit {
            return Err(unended());
        }
        let name: [u8; 4] = read(bytes, at).ok_or_else(unended)?;
        if &name == b"ENDT" {
            return Ok(name_end);
        }
        let length = read_u16(bytes, name_end).ok_or_else(unended)?;
        let content = name_end.checked_add(2).ok_or_else(unended)?;
        let next = content.checked_add(length).ok_or_else(unended)?;
        if next > limit {
            return Err(unended());
        }
        visit(name, content, length)?;
        at = next;
    }
}

/// 先頭の表の `field` にある位置と大きさから区画を作る。`extra` は大きさの欄に数えない先頭のバイト数。
fn section(bytes: &[u8], field: u64, extra: u64, name: &str) -> Result<Section, String> {
    let (Some(start), Some(size)) = (read_u64(bytes, field), read_u64(bytes, field + 8)) else {
        return Err(format!("the {name} fields cannot be read"));
    };
    let end = start.checked_add(extra).and_then(|at| at.checked_add(size));
    let length = bytes.len() as u64;
    match end {
        Some(end) if start >= HEADER_LEN && end <= length => Ok(Section { start, end }),
        _ => Err(format!(
            "the {name} section (offset {start}, size {size}) is outside the file of {length} bytes"
        )),
    }
}

/// 1 つの関数のタグの群れから読んだ値。
#[derive(Default)]
struct Function {
    name: Option<()>,
    kind: Option<u8>,
    offsets: Option<[u64; 3]>,
    bitcode_size: Option<u64>,
}

/// `slot` に 1 回だけ値を入れる。同じタグが 2 つある群れは、どちらが読まれるか分からないので断る。
fn once<T>(slot: &mut Option<T>, value: Option<T>, tag: &str) -> Result<(), String> {
    match (slot.is_some(), value) {
        (false, Some(value)) => {
            *slot = Some(value);
            Ok(())
        }
        (true, _) => Err(format!("a function has two {tag} tags")),
        (false, None) => Err(format!("the {tag} tag has an unexpected length")),
    }
}

/// 関数 1 つのタグの列（`start` から `limit` まで）を読み、値を区画と照らす。返すのは `ENDT` の次の位置。
fn check_function(
    bytes: &[u8],
    start: u64,
    limit: u64,
    public: Section,
    private: Section,
    bitcode: Section,
) -> Result<u64, String> {
    let mut found = Function::default();
    let after = walk_tags(bytes, start, limit, |name, at, length| match &name {
        b"NAME" => once(&mut found.name, (length > 0).then_some(()), "NAME"),
        b"TYPE" => {
            let value = (length == 1).then(|| read::<1>(bytes, at)).flatten();
            once(&mut found.kind, value.map(|[v]| v), "TYPE")
        }
        b"OFFT" => {
            let value = (length == 24)
                .then(|| {
                    Some([
                        read_u64(bytes, at)?,
                        read_u64(bytes, at + 8)?,
                        read_u64(bytes, at + 16)?,
                    ])
                })
                .flatten();
            once(&mut found.offsets, value, "OFFT")
        }
        b"MDSZ" => {
            let value = (length == 8).then(|| read_u64(bytes, at)).flatten();
            once(&mut found.bitcode_size, value, "MDSZ")
        }
        _ => Ok(()),
    })?;
    if found.name.is_none() {
        return Err("a function has no NAME tag".into());
    }
    let Some(kind) = found.kind else {
        return Err("a function has no TYPE tag".into());
    };
    if !FUNCTION_TYPES.contains(&kind) {
        return Err(format!("function type {kind} is not accepted"));
    }
    let Some([in_public, in_private, in_bitcode]) = found.offsets else {
        return Err("a function has no OFFT tag".into());
    };
    for (offset, section, name) in [
        (in_public, public, "public metadata"),
        (in_private, private, "private metadata"),
        (in_bitcode, bitcode, "bitcode"),
    ] {
        if offset >= section.end - section.start {
            return Err(format!("the {name} offset {offset} is outside its section"));
        }
    }
    if let Some(size) = found.bitcode_size
        && size > bitcode.end - bitcode.start - in_bitcode
    {
        return Err(format!("the bitcode size {size} is outside its section"));
    }
    // public metadata の塊は、4 バイトの大きさの欄とタグの列。大きさの欄は使わず、列の終わりを照らす。
    let block = public.start + in_public;
    if read_u32(bytes, block).is_none() || public.end - block < 4 {
        return Err(format!("the public metadata at {block} is too short"));
    }
    walk_tags(bytes, block + 4, public.end, |_, _, _| Ok(()))?;
    Ok(after)
}

/// `bytes` が、読み方の分かる形の実行の `metallib` かを照らす。違えば理由の文を返す。
///
/// 順は、先頭の印・ファイルの種類・全体の大きさ・4 つの区画の範囲と重なり・関数の一覧・一覧の後のタグの列。
pub(crate) fn check_metallib(bytes: &[u8]) -> Result<(), String> {
    let length = bytes.len() as u64;
    if length < HEADER_LEN {
        return Err(format!("{length} bytes are shorter than the header"));
    }
    if !bytes.starts_with(b"MTLB") {
        return Err("the data does not start with MTLB".into());
    }
    match bytes.get(FILE_TYPE_AT) {
        Some(&EXECUTABLE) => {}
        other => {
            return Err(format!(
                "file type {} is not an executable library",
                other.copied().unwrap_or_default()
            ));
        }
    }
    let said = read_u64(bytes, 16).unwrap_or_default();
    if said != length {
        return Err(format!(
            "the size field says {said} bytes but the data has {length}"
        ));
    }
    // 関数の一覧の大きさの欄は、先頭の件数の 4 バイトを数えない。
    let list = section(bytes, 24, 4, "function list")?;
    let public = section(bytes, 40, 0, "public metadata")?;
    let private = section(bytes, 56, 0, "private metadata")?;
    let bitcode = section(bytes, 72, 0, "bitcode")?;
    let mut ranges = [list, public, private, bitcode];
    ranges.sort_by_key(|s| (s.start, s.end));
    if ranges.windows(2).any(|w| w[1].start < w[0].end) {
        return Err("two sections overlap".into());
    }

    let count = read_u32(bytes, list.start).ok_or("the function count cannot be read")?;
    let mut at = list.start + 4;
    for _ in 0..count {
        let size = read_u32(bytes, at)
            .filter(|_| list.end - at >= 4)
            .ok_or_else(|| format!("the function group at {at} cannot be read"))?;
        let end = check_function(bytes, at + 4, list.end, public, private, bitcode)?;
        // 大きさの欄が自身の 4 バイトを数えるかは確かめていないので、どちらの数え方も通し、ほかの値は断る。
        if size != end - at && size != end - at - 4 {
            return Err(format!(
                "the function group at {at} ends at {end} but its size says {size}"
            ));
        }
        at = end;
    }
    if at != list.end {
        return Err(format!(
            "the function groups end at {at} but the list ends at {}",
            list.end
        ));
    }
    // 一覧と public metadata の間にタグの列があれば、`ENDT` で終わる。
    if list.end < public.start {
        walk_tags(bytes, list.end, public.start, |_, _, _| Ok(()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 手で組む `metallib`。関数は 1 つで、タグの並びは `tags`。
    fn library(tags: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut group = Vec::new();
        for (name, content) in tags {
            group.extend_from_slice(*name);
            group.extend((content.len() as u16).to_le_bytes());
            group.extend_from_slice(content);
        }
        group.extend(b"ENDT");
        let mut list = 1_u32.to_le_bytes().to_vec();
        list.extend((group.len() as u32 + 4).to_le_bytes());
        list.extend(&group);
        let extension = b"ENDT".to_vec();
        let mut metadata = 4_u32.to_le_bytes().to_vec();
        metadata.extend(b"ENDT");
        let bitcode = vec![0xab_u8; 16];
        let list_at = HEADER_LEN;
        let public_at = list_at + (list.len() + extension.len()) as u64;
        let private_at = public_at + metadata.len() as u64;
        let bitcode_at = private_at + metadata.len() as u64;
        let total = bitcode_at + bitcode.len() as u64;
        let mut out = b"MTLB".to_vec();
        out.resize(16, 0);
        out.extend(total.to_le_bytes());
        for (offset, size) in [
            (list_at, list.len() as u64 - 4),
            (public_at, metadata.len() as u64),
            (private_at, metadata.len() as u64),
            (bitcode_at, bitcode.len() as u64),
        ] {
            out.extend(offset.to_le_bytes());
            out.extend(size.to_le_bytes());
        }
        for part in [list, extension, metadata.clone(), metadata, bitcode] {
            out.extend(part);
        }
        out
    }

    fn offsets(public: u64, private: u64, bitcode: u64) -> Vec<u8> {
        [public, private, bitcode]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }

    fn tags() -> Vec<(&'static [u8; 4], Vec<u8>)> {
        vec![
            (b"NAME", b"k\0".to_vec()),
            (b"TYPE", vec![2]),
            (b"MDSZ", 16_u64.to_le_bytes().to_vec()),
            (b"OFFT", offsets(0, 0, 0)),
        ]
    }

    /// `tags` のうち `name` のタグの中身を `content` にする。
    fn with(name: &[u8; 4], content: Vec<u8>) -> Vec<u8> {
        let mut tags = tags();
        for tag in &mut tags {
            if tag.0 == name {
                tag.1 = content.clone();
            }
        }
        library(&tags)
    }

    fn refused(bytes: &[u8], part: &str) {
        let why = check_metallib(bytes).expect_err(part);
        assert!(why.contains(part), "{part}: {why}");
    }

    fn patched(at: usize, new: &[u8]) -> Vec<u8> {
        let mut out = library(&tags());
        out[at..at + new.len()].copy_from_slice(new);
        out
    }

    /// バイト列の入力は、一時ファイルを作る前にこの検査を通る。
    #[test]
    fn the_bytes_are_checked_before_their_file_is_written() {
        let source = include_str!("backend_metal/imp/metallib_input.rs");
        let body = &source[source
            .find("fn function_from_metallib(")
            .expect("the entry")..];
        let checked = body.find("check_metallib(bytes)").expect("the check");
        let written = body.find("with_temporary_file(").expect("the file");
        assert!(checked < written);
    }

    #[test]
    fn a_well_formed_library_passes() {
        assert_eq!(check_metallib(&library(&tags())), Ok(()));
        for kind in FUNCTION_TYPES {
            assert_eq!(check_metallib(&with(b"TYPE", vec![kind])), Ok(()), "{kind}");
        }
        // 知らない名前のタグは読み飛ばす。
        let mut more = tags();
        more.push((b"RFLT", vec![0; 8]));
        assert_eq!(check_metallib(&library(&more)), Ok(()));
    }

    #[test]
    fn the_header_is_checked() {
        let whole = library(&tags());
        refused(b"", "shorter than the header");
        refused(&whole[..87], "shorter than the header");
        refused(&patched(0, b"MTLA"), "does not start with MTLB");
        refused(&patched(10, &[2]), "file type 2");
        refused(&patched(16, &[0]), "size field");
        let mut grown = whole.clone();
        grown.push(0);
        refused(&grown, "size field");
        refused(&whole[..whole.len() - 1], "size field");
    }

    #[test]
    fn the_sections_stay_inside_the_file_and_apart() {
        for field in [24, 40, 56, 72] {
            let huge = u64::MAX.to_le_bytes();
            refused(&patched(field, &huge), "outside the file");
            refused(&patched(field + 8, &huge), "outside the file");
            refused(&patched(field, &0_u64.to_le_bytes()), "outside the file");
        }
        // 足してもあふれず、ファイルの終わりを 1 バイトだけ越える。
        refused(&patched(80, &17_u64.to_le_bytes()), "outside the file");
        let whole = library(&tags());
        let public = read_u64(&whole, 40).unwrap();
        refused(&patched(56, &public.to_le_bytes()), "overlap");
    }

    #[test]
    fn the_function_list_is_read_to_its_end() {
        let whole = library(&tags());
        let group = HEADER_LEN as usize + 4;
        refused(&patched(HEADER_LEN as usize, &[2]), "function group");
        refused(&patched(group, &[3, 0, 0, 0]), "function group");
        refused(&patched(group, &[0xff; 4]), "function group");
        let size = read_u32(&whole, group as u64).unwrap() as u32;
        refused(
            &patched(group, &(size - 1).to_le_bytes()),
            "but its size says",
        );
        // 大きさの欄が自身を数えない形も通る。
        assert_eq!(
            check_metallib(&patched(group, &(size - 4).to_le_bytes())),
            Ok(())
        );
        // 群れの大きさより手前に `ENDT` がある形。
        let mut early = tags();
        early.push((b"ENDT", Vec::new()));
        refused(&library(&early), "but its size says");
        // 件数が 0 なら、群れの分が余る。
        refused(&patched(HEADER_LEN as usize, &[0]), "the list ends at");
        // 一覧の後のタグの列の終わりが崩れた形。
        let extension = read_u64(&whole, 40).unwrap() as usize - 4;
        refused(&patched(extension, b"XX"), "ENDT");
    }

    #[test]
    fn a_function_needs_one_known_type_and_offsets_inside_their_sections() {
        for kind in [3, 5, 7, 0xfd, 0xff] {
            refused(&with(b"TYPE", vec![kind]), "is not accepted");
        }
        refused(&with(b"TYPE", vec![2, 0]), "TYPE tag has an unexpected");
        refused(&with(b"OFFT", vec![0; 16]), "OFFT tag has an unexpected");
        refused(&with(b"MDSZ", vec![0; 4]), "MDSZ tag has an unexpected");
        refused(&with(b"NAME", Vec::new()), "NAME tag has an unexpected");
        for (at, name) in [(0, "public metadata"), (1, "private"), (2, "bitcode")] {
            let mut values = [0_u64; 3];
            values[at] = 16;
            let [a, b, c] = values;
            refused(&with(b"OFFT", offsets(a, b, c)), name);
        }
        refused(
            &with(b"MDSZ", 17_u64.to_le_bytes().to_vec()),
            "bitcode size",
        );
        for (missing, part) in [(0, "no NAME"), (1, "no TYPE"), (3, "no OFFT")] {
            let mut list = tags();
            list.remove(missing);
            refused(&library(&list), part);
        }
        for twice in 0..4 {
            let mut list = tags();
            let again = list[twice].clone();
            list.push(again);
            refused(&library(&list), "two");
        }
    }

    #[test]
    fn the_public_metadata_block_ends_with_endt() {
        let whole = library(&tags());
        let public = read_u64(&whole, 40).unwrap() as usize;
        refused(&patched(public + 4, b"X"), "ENDT");
        // 4〜7 バイト目を指すと、塊の残りが読めない。
        refused(&with(b"OFFT", offsets(5, 0, 0)), "public metadata at");
        refused(&with(b"OFFT", offsets(4, 0, 0)), "ENDT");
    }

    /// 1 バイトをどの値にしても、panic せずに値で返る。
    #[test]
    fn no_single_byte_makes_the_check_panic() {
        let whole = library(&tags());
        for at in 0..whole.len() {
            for value in 0..=u8::MAX {
                let mut bytes = whole.clone();
                bytes[at] = value;
                let _ = check_metallib(&bytes);
            }
        }
        for cut in 0..whole.len() {
            assert!(check_metallib(&whole[..cut]).is_err());
        }
    }

    /// 関数が 1 つの compute のライブラリと同じ配置（全長 3662）の組み立て。中身は埋め草。
    fn compute_layout() -> Vec<u8> {
        let mut out = b"MTLB".to_vec();
        out.resize(16, 0);
        out.extend(3662_u64.to_le_bytes());
        for value in [88_u64, 126, 222, 8, 230, 8, 238, 3424] {
            out.extend(value.to_le_bytes());
        }
        out.extend(1_u32.to_le_bytes());
        out.extend(126_u32.to_le_bytes());
        let mut tag = |name: &[u8; 4], content: &[u8]| {
            out.extend_from_slice(name);
            out.extend((content.len() as u16).to_le_bytes());
            out.extend_from_slice(content);
        };
        tag(b"NAME", b"relu_f32\0");
        tag(b"TYPE", &[2]);
        tag(b"HASH", &[0x5a; 32]);
        tag(b"MDSZ", &3424_u64.to_le_bytes());
        tag(b"OFFT", &[0; 24]);
        tag(b"VERS", &[1; 8]);
        out.extend(b"ENDTENDT");
        for _ in 0..2 {
            out.extend(4_u32.to_le_bytes());
            out.extend(b"ENDT");
        }
        out.resize(3662, 0xab);
        out
    }

    /// 欄の指す先がずれる 1 バイトの書き換えを、どれも断る。
    #[test]
    fn single_byte_changes_that_move_a_field_are_refused() {
        let whole = compute_layout();
        assert_eq!(check_metallib(&whole), Ok(()));
        type Value = fn(u8) -> u8;
        let flip: Value = |v| v ^ 0xff;
        let zero: Value = |_| 0;
        let full: Value = |_| 0xff;
        let low: Value = |v| v ^ 1;
        let all = [flip, zero, full, low];
        for (from, to, values) in [
            (40, 40, &all[..]),
            (41, 47, &[flip, low][..]),
            (111, 114, &all[..]),
            (117, 117, &[flip, full, low][..]),
            (176, 183, &[flip, low][..]),
            (226, 229, &all[..]),
        ] {
            for at in from..=to {
                for (i, value) in values.iter().enumerate() {
                    let mut bytes = whole.clone();
                    bytes[at] = value(bytes[at]);
                    assert!(check_metallib(&bytes).is_err(), "{at} {i}");
                }
            }
        }
        // 0 は vertex の値なので、形としては通る。
        let mut vertex = whole;
        vertex[117] = 0;
        assert_eq!(check_metallib(&vertex), Ok(()));
    }
}
