//! 分表二进制导出（v2）：给 Unity/小游戏等对启动速度敏感的运行时用。
//!
//! 源格式仍是 `.tbl` / `.tblschema`；这里只生成派生数据文件，不进 Git。
//!
//! 整个项目导出一个 `config.bytes`（bundle）：
//! ```text
//! magic "TBLB" | version u16=2 | kind u16=2 | node_count u16
//! 每个节点: name(u16+utf8) | offset u64 | len u64
//! 节点数据区（每个节点是下面这种 table payload）...
//! ```
//! 单节点 payload 布局（little-endian）：
//! ```text
//! magic "TBLB" | version u16 | kind u16 | col_count u16 | row_count u32
//! schema_hash u64 | sep_count u16 | sep 键值对...
//! 每列: name(u16+utf8) | type(u16+utf8) | tag u8 | offset u64 | len u64
//! 数据区（按列连续存放）：
//!   int32/int64/float32/float64: 定长数组
//!   bool: 每行 1 字节
//!   string/composite: (row_count+1) 个 u32 偏移 + UTF-8 blob
//! ```
//!
//! 复合类型（Tuple / List / Set / Map / 嵌套）仍按原文本编码为字符串，
//! 由读取端用生成代码里的 `TblParse` 解析；数值列按 bitpack 压缩，未压缩时零拷贝。
//! 常量按 5 列字符串（name/type/value/export/desc）编码；枚举没有数据文件。

use std::path::Path;

use anyhow::Result;

use crate::model::{Constant, Export, Project, Table};
use crate::types::{BaseType, Paradigm, SepKey, SeparatorsSection, TblType, TypeParam};

use super::{DataFilter, ExportFile, ExportResult, FileStatus};

pub const MAGIC: &[u8; 4] = b"TBLB";
pub const VERSION: u16 = 5;
pub const KIND_TABLE: u16 = 0;
pub const KIND_CONSTANT: u16 = 1;
pub const KIND_BUNDLE: u16 = 2;
/// 一个项目一个二进制包（Unity 的 TextAsset 用 .bytes 扩展名）。
pub const BUNDLE_FILE: &str = "config.bytes";

/// 列数据类型标签。读取端必须与这里保持一致。
pub const TAG_I32: u8 = 0;
pub const TAG_I64: u8 = 1;
pub const TAG_F32: u8 = 2;
pub const TAG_F64: u8 = 3;
pub const TAG_BOOL: u8 = 4;
pub const TAG_STR: u8 = 5;
/// 复合类型：v1 存原文本（分号/逗号等由文件头里的分隔符解释）。
pub const TAG_RAW: u8 = 6;
/// bitpack：数据块 = base i64 + bit_width u8 + packed bits。
pub const TAG_I32_PACKED: u8 = 7;
pub const TAG_I64_PACKED: u8 = 8;
pub const TAG_BOOL_PACKED: u8 = 9;
/// 三层整数数组：base/width + leaf_count + shape counts + packed leaves。
pub const TAG_INT3_I32: u8 = 10;
pub const TAG_INT3_I64: u8 = 11;
pub const TAG_NUM1_I32: u8 = 12;
pub const TAG_NUM1_I64: u8 = 13;
pub const TAG_NUM2_I32: u8 = 14;
pub const TAG_NUM2_I64: u8 = 15;
/// Map<K, List<V>>，K/V 都是数值。
pub const TAG_MAP_LIST_NUM: u8 = 16;
/// 固定元组 Tuple2/3/4：base/width + packed leaves（每行 arity 个，无计数）。
pub const TAG_TUPLE_NUM_I32: u8 = 17;
pub const TAG_TUPLE_NUM_I64: u8 = 18;
/// Map<K,V> 与 Map<K,TupleN<...>>：key/value 两条 bitpack 流。
pub const TAG_MAP_NUM: u8 = 19;
/// List<Map<K,V>>：每行多个 Map，key/value 两条 bitpack 流。
pub const TAG_LIST_MAP_NUM: u8 = 20;
/// Map<K1, Map<K2,V>>：外键/内键/值三条 bitpack 流。
pub const TAG_MAP_MAP_NUM: u8 = 21;
/// 通用列级值去重：inner_tag + 唯一值块 + 行索引。
pub const TAG_DEDUP: u8 = 22;
/// 3D 数值数组：shape 字典 + 叶子按最内层位置分流 + 位置内字典。
pub const TAG_INT3_SHAPE_POS_I32: u8 = 23;
pub const TAG_INT3_SHAPE_POS_I64: u8 = 24;
/// 整数列 delta：first i64 + delta_base i64 + width u8 + packed deltas。
pub const TAG_I32_DELTA: u8 = 25;
pub const TAG_I64_DELTA: u8 = 26;
/// 整数列 RLE：run_count + 值流 + 长度流。
pub const TAG_I32_RLE: u8 = 27;
pub const TAG_I64_RLE: u8 = 28;
/// 字符串表：长度按最大长度选 bit 宽，替代 u32 偏移表。
pub const TAG_STR_PACKED: u8 = 29;
/// 字符串前向复用：与上一行共享前缀，只存后缀；每 64 行强制断点。
pub const TAG_STR_FRONT: u8 = 36;
/// 全量 bundle 的全局池引用：本地唯一值 -> 类型池下标。
pub const TAG_GLOBAL_REF: u8 = 30;
/// 分层字典编码：整值去重 + 每层计数/位置字典 + 叶子字典/bitpack。
pub const TAG_LAYERED: u8 = 31;
/// 标量按“值 - 行号”编码，连续 id 会退化为常量。
pub const TAG_I32_ROW_PACKED: u8 = 32;
pub const TAG_I64_ROW_PACKED: u8 = 33;
pub const TAG_I32_ROW_RLE: u8 = 34;
pub const TAG_I64_ROW_RLE: u8 = 35;

/// BIN 导出列范围。BIN 主要给客户端，默认 Client；需要服务端时显式选 Server/All。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BinSide {
    #[default]
    Client,
    Server,
    All,
}

impl BinSide {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "client" | "c" => Some(Self::Client),
            "server" | "s" => Some(Self::Server),
            "all" | "both" | "cs" => Some(Self::All),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Server => "server",
            Self::All => "all",
        }
    }

    fn includes(self, export: &Export) -> bool {
        match self {
            Self::Client => matches!(export, Export::ClientServer | Export::ClientOnly),
            Self::Server => matches!(export, Export::ClientServer | Export::ServerOnly),
            Self::All => !matches!(export, Export::None),
        }
    }
}

/// BIN 压缩等级：compact = 分层/字典/截断码（默认）；fast = 只用 V4 定长 typed 编码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BinLevel {
    #[default]
    Compact,
    Fast,
}

impl BinLevel {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "compact" => Some(Self::Compact),
            "fast" => Some(Self::Fast),
            _ => None,
        }
    }
}

/// FNV-1a 64：只用于“schema 是否变了”的快速校验，不作为安全哈希。
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_str(out: &mut Vec<u8>, s: &str) {
    push_u16(out, s.len().min(u16::MAX as usize) as u16);
    out.extend_from_slice(&s.as_bytes()[..s.len().min(u16::MAX as usize)]);
}

/// 列类型标签：标量走定长数组，其余（含所有复合类型）v1 存原文本。
fn is_struct_type(t: &TblType, structs: &std::collections::HashSet<String>) -> bool {
    match t.paradigm {
        Paradigm::Ref => t.ref_name.as_deref().is_some_and(|n| structs.contains(n)),
        Paradigm::List => matches!(t.params.first(), Some(crate::types::TypeParam::Ref(n)) if structs.contains(n)),
        _ => false,
    }
}

pub fn tag_of(tbl_type: Option<&TblType>) -> u8 {
    tag_of_with_structs(tbl_type, None)
}

fn tag_of_with_structs(
    tbl_type: Option<&TblType>,
    structs: Option<&std::collections::HashSet<String>>,
) -> u8 {
    let Some(t) = tbl_type else { return TAG_STR };
    if let Some(structs) = structs {
        if is_struct_type(t, structs) { return TAG_RAW; }
    }
    match t.paradigm {
        Paradigm::Base => match t.params.first() {
            Some(crate::types::TypeParam::Base(BaseType::Int)) => TAG_I32,
            Some(crate::types::TypeParam::Base(BaseType::Long | BaseType::Date)) => TAG_I64,
            Some(crate::types::TypeParam::Base(BaseType::Float)) => TAG_F32,
            Some(crate::types::TypeParam::Base(BaseType::Double)) => TAG_F64,
            Some(crate::types::TypeParam::Base(BaseType::Bool)) => TAG_BOOL,
            Some(crate::types::TypeParam::Base(BaseType::Str | BaseType::Txt)) | None => TAG_STR,
            Some(crate::types::TypeParam::Ref(_)) => TAG_I32,
        },
        // 顶层引用在数据层就是 int id
        Paradigm::Ref => TAG_I32,
        _ => TAG_RAW,
    }
}

fn parse_i32(s: &str) -> i32 {
    s.trim().parse::<i32>().unwrap_or(0)
}
fn parse_i64(s: &str) -> i64 {
    s.trim().parse::<i64>().unwrap_or(0)
}

/// 复合类型叶子：bool 统一编成 0/1，其余按整数解析。
fn parse_num_leaf(s: &str) -> i64 {
    match s.trim() {
        "true" => 1,
        "false" => 0,
        v => v.parse::<i64>().unwrap_or(0),
    }
}
fn parse_f32(s: &str) -> f32 {
    s.trim().parse::<f32>().unwrap_or(0.0)
}
fn parse_f64(s: &str) -> f64 {
    s.trim().parse::<f64>().unwrap_or(0.0)
}
fn parse_bool(s: &str) -> bool {
    matches!(s.trim(), "true" | "1")
}

/// 全量 bundle 的按类型全局池。只在 config.bytes 中使用；split 单表 inline。
pub(crate) struct BinPool {
    entries: Vec<PoolEntry>,
    by_type: std::collections::HashMap<String, usize>,
    value_ids: Vec<std::collections::HashMap<String, u32>>,
    used: std::cell::RefCell<std::collections::HashSet<String>>,
}

struct PoolEntry {
    type_str: String,
    count: u32,
    tag: u8,
    block: Vec<u8>,
}

impl BinPool {
    fn entry(&self, type_str: &str) -> Option<&PoolEntry> {
        self.by_type.get(type_str).map(|&i| &self.entries[i])
    }
    fn value_id(&self, type_str: &str, value: &str) -> Option<u32> {
        self.by_type.get(type_str).and_then(|&i| self.value_ids[i].get(value).copied())
    }
    fn mark_used(&self, type_str: &str) {
        self.used.borrow_mut().insert(type_str.to_string());
    }
}

struct ColSpec {
    name: String,
    type_str: String,
    /// 实际存储 tag（可能是 bitpack 版本）。
    tag: u8,
    block: Vec<u8>,
}

impl ColSpec {
    fn new(name: String, type_str: String, logical_tag: u8, values: Vec<String>) -> Self {
        let (tag, block) = encode_column(logical_tag, &values);
        Self { name, type_str, tag, block }
    }

    /// 表列：先算正常编码，再算通用去重编码，取实际字节更小者。
    fn new_typed(
        name: String,
        type_str: String,
        logical_tag: u8,
        values: Vec<String>,
        sep: &SeparatorsSection,
        structs: Option<&std::collections::HashSet<String>>,
        pool: Option<&BinPool>,
        level: BinLevel,
    ) -> Self {
        let t = TblType::parse(&type_str);
        let normal = encode_normal(t.as_ref(), logical_tag, &values, sep, structs, level);
        let mut best = (normal.0, normal.1);
        if let Some((tag, block)) = encode_dedup(t.as_ref(), logical_tag, &values, sep, structs, level) {
            if block.len() < best.1.len() {
                best = (tag, block);
            }
        }
        if let Some(pool) = pool {
            if let Some((tag, block)) = encode_global_ref(&type_str, &values, pool) {
                if block.len() < best.1.len() {
                    pool.mark_used(&type_str);
                    best = (tag, block);
                }
            }
        }
        Self { name, type_str, tag: best.0, block: best.1 }
    }
}

/// 正常编码：按类型走 typed 编码，失败则退回标量/原文本。
fn encode_normal(
    t: Option<&TblType>,
    logical_tag: u8,
    values: &[String],
    sep: &SeparatorsSection,
    structs: Option<&std::collections::HashSet<String>>,
    level: BinLevel,
) -> (u8, Vec<u8>) {
    if let Some(t) = t {
        if !has_struct_target(t, structs) {
            if let Some(encoded) = encode_typed(t, values, sep, level) {
                return encoded;
            }
        }
    }
    encode_column(logical_tag, values)
}

fn encode_typed(t: &TblType, values: &[String], sep: &SeparatorsSection, level: BinLevel) -> Option<(u8, Vec<u8>)> {
    let layered = |t: &TblType| {
        if level == BinLevel::Compact { encode_layered(t, values, sep) } else { None }
    };
    match t.paradigm {
        Paradigm::List => best_encoding(
            encode_num1(t, values, &sep.list),
            layered(t),
        ),
        Paradigm::Set => encode_num1(t, values, &sep.set),
        Paradigm::Tuple2 => encode_tuple(t, 2, values, &sep.tuple2),
        Paradigm::Tuple3 => encode_tuple(t, 3, values, &sep.tuple3),
        Paradigm::Tuple4 => encode_tuple(t, 4, values, &sep.tuple4),
        Paradigm::Tuple5 => encode_tuple(t, 5, values, &sep.tuple5),
        Paradigm::Tuple6 => encode_tuple(t, 6, values, &sep.tuple6),
        Paradigm::ListTuple2 => encode_list_tuple(t, 2, values, &sep.list_tuple2.list, &sep.list_tuple2.tuple),
        Paradigm::ListTuple3 => encode_list_tuple(t, 3, values, &sep.list_tuple3.list, &sep.list_tuple3.tuple),
        Paradigm::ListTuple4 => encode_list_tuple(t, 4, values, &sep.list_tuple4.list, &sep.list_tuple4.tuple),
        Paradigm::ListTuple5 => encode_list_tuple(t, 5, values, &sep.list_tuple5.list, &sep.list_tuple5.tuple),
        Paradigm::ListTuple6 => encode_list_tuple(t, 6, values, &sep.list_tuple6.list, &sep.list_tuple6.tuple),
        // 原生数组与同层 List 共用单元格表示，因此共用编码器与 tag。
        Paradigm::Array => best_encoding(encode_num1(t, values, &sep.list), layered(t)),
        Paradigm::Array2 => best_encoding(encode_num2(t, values, sep), layered(t)),
        Paradigm::Array3 => best_encoding(encode_int3_best(t, values, sep), layered(t)),
        Paradigm::ListList => best_encoding(encode_num2(t, values, sep), layered(t)),
        Paradigm::ListListList => best_encoding(encode_int3_best(t, values, sep), layered(t)),
        Paradigm::Map => encode_map_num(t, values, &sep.map.entry, &sep.map.kv, None),
        Paradigm::MapTuple2 => encode_map_num(t, values, &sep.map_tuple2.entry, &sep.map_tuple2.kv, Some(&sep.map_tuple2.tuple)),
        Paradigm::MapTuple3 => encode_map_num(t, values, &sep.map_tuple3.entry, &sep.map_tuple3.kv, Some(&sep.map_tuple3.tuple)),
        Paradigm::MapTuple4 => encode_map_num(t, values, &sep.map_tuple4.entry, &sep.map_tuple4.kv, Some(&sep.map_tuple4.tuple)),
        Paradigm::MapTuple5 => encode_map_num(t, values, &sep.map_tuple5.entry, &sep.map_tuple5.kv, Some(&sep.map_tuple5.tuple)),
        Paradigm::MapTuple6 => encode_map_num(t, values, &sep.map_tuple6.entry, &sep.map_tuple6.kv, Some(&sep.map_tuple6.tuple)),
        Paradigm::MapList => encode_map_list(t, values, sep),
        Paradigm::ListMap => encode_list_map(t, values, &sep.list_map),
        Paradigm::MapMap => encode_map_map(t, values, &sep.map_map),
        _ => None,
    }
}

fn best_encoding(a: Option<(u8, Vec<u8>)>, b: Option<(u8, Vec<u8>)>) -> Option<(u8, Vec<u8>)> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b.1.len() < a.1.len() { b } else { a }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

const LAYERED_CP: usize = 64;

/// 变长位流写入器（LSB-first，与 pack_bits 一致）。
struct BitWriter {
    buf: Vec<u8>,
    n: usize,
}

impl BitWriter {
    fn new() -> Self {
        Self { buf: Vec::new(), n: 0 }
    }
    fn push_msb(&mut self, v: u64, width: u8) {
        for i in (0..width).rev() {
            if self.n % 8 == 0 {
                self.buf.push(0);
            }
            if ((v >> i) & 1) != 0 {
                let b = self.n / 8;
                self.buf[b] |= 1 << (self.n % 8);
            }
            self.n += 1;
        }
    }
    fn bit_len(&self) -> usize {
        self.n
    }
    fn finish(self) -> Vec<u8> {
        self.buf
    }
}

/// 截断二进制码：k 个符号，前 th 个用 L 位，其余 L+1 位。
fn trunc_shape(k: usize) -> (u8, usize) {
    if k <= 1 {
        return (0, 0);
    }
    let l = (usize::BITS - 1 - k.leading_zeros()) as usize;
    let th = (1usize << (l + 1)) - k;
    (l as u8, th)
}

/// 频率排序的字典 + 截断码索引；每 64 个值一个 bit 偏移检查点，读取端可跳转。
fn pack_trunc_index(ids: &[u64], k: usize) -> Vec<u8> {
    let (l, th) = trunc_shape(k);
    let mut w = BitWriter::new();
    let mut cps: Vec<u32> = Vec::with_capacity((ids.len() + LAYERED_CP - 1) / LAYERED_CP);
    for (i, &id) in ids.iter().enumerate() {
        if i % LAYERED_CP == 0 {
            cps.push(w.bit_len() as u32);
        }
        if k <= 1 {
            continue;
        }
        let id = id as usize;
        if id < th {
            w.push_msb(id as u64, l);
        } else {
            w.push_msb((id + th) as u64, l + 1);
        }
    }
    let mut out = Vec::with_capacity(cps.len() * 4 + w.bit_len() / 8 + 1);
    for cp in cps {
        out.extend_from_slice(&cp.to_le_bytes());
    }
    out.extend_from_slice(&w.finish());
    out
}

fn trunc_index_len(ids: &[u64], k: usize) -> usize {
    let (l, th) = trunc_shape(k);
    let codes: usize = if k <= 1 { 0 } else {
        ids.iter().map(|&id| if (id as usize) < th { l as usize } else { l as usize + 1 }).sum()
    };
    let cps = (ids.len() + LAYERED_CP - 1) / LAYERED_CP;
    cps * 4 + (codes + 7) / 8
}

/// 按出现频率排序的字典（频率高的拿截断码的短码）。
fn freq_dict(vals: &[u64]) -> (Vec<u64>, Vec<u64>) {
    let mut freq = std::collections::HashMap::<u64, u64>::new();
    for &v in vals {
        *freq.entry(v).or_insert(0) += 1;
    }
    let mut syms: Vec<(u64, u64)> = freq.into_iter().collect();
    syms.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut id_of = std::collections::HashMap::<u64, u64>::new();
    let uniq: Vec<u64> = syms.iter().map(|&(v, _)| v).collect();
    for (i, &(v, _)) in syms.iter().enumerate() {
        id_of.insert(v, i as u64);
    }
    let ids = vals.iter().map(|v| id_of[v]).collect();
    (uniq, ids)
}

fn encode_layered_position(vals: &[i64]) -> Vec<u8> {
    let uvals: Vec<u64> = vals.iter().map(|&v| v as u64).collect();
    let (uniq, ids) = freq_dict(&uvals);
    let (base, width, dict_bits) = pack_u64_stream(&uniq);
    let idx_width = bits_needed(uniq.len().saturating_sub(1) as i128);
    let trunc_len = 1 + 4 + 8 + 1 + dict_bits.len() + trunc_index_len(&ids, uniq.len());
    let fixed_len = 1 + 4 + 8 + 1 + dict_bits.len() + 1 + pack_bits_len(ids.len(), idx_width);
    let use_fixed = fixed_len < trunc_len;
    let dict_len = if use_fixed { fixed_len } else { trunc_len };
    let (raw_base, raw_width, raw_bits) = pack_stream(vals);
    let raw_len = 1 + 8 + 1 + raw_bits.len();
    let mut best = if dict_len < raw_len {
        let mut out = Vec::new();
        out.push(if use_fixed { 4 } else { 1 });
        out.extend_from_slice(&(uniq.len() as u32).to_le_bytes());
        out.extend_from_slice(&base.to_le_bytes());
        out.push(width);
        out.extend_from_slice(&dict_bits);
        if use_fixed {
            out.push(idx_width);
            out.extend_from_slice(&pack_bits(&ids, idx_width));
        } else {
            out.extend_from_slice(&pack_trunc_index(&ids, uniq.len()));
        }
        out
    } else {
        let mut out = Vec::new();
        out.push(0);
        out.extend_from_slice(&raw_base.to_le_bytes());
        out.push(raw_width);
        out.extend_from_slice(&raw_bits);
        out
    };
    // 差分候选：first + zigzag(delta) 的 raw / 频率字典。
    if vals.len() > 1 {
        let mut zz = Vec::with_capacity(vals.len() - 1);
        let mut ok = true;
        for w in vals.windows(2) {
            let d = w[1] as i128 - w[0] as i128;
            if d < i64::MIN as i128 || d > i64::MAX as i128 {
                ok = false;
                break;
            }
            zz.push(((d as i64) << 1) as u64 ^ ((d as i64) >> 63) as u64);
        }
        if ok {
            let (db, dw, dbits) = pack_u64_stream(&zz);
            let dlen = 1 + 8 + 8 + 1 + dbits.len();
            if dlen < best.len() {
                let mut out = Vec::new();
                out.push(2);
                out.extend_from_slice(&vals[0].to_le_bytes());
                out.extend_from_slice(&db.to_le_bytes());
                out.push(dw);
                out.extend_from_slice(&dbits);
                best = out;
            }
            let (ud, uds) = freq_dict(&zz);
            let (udb, udw, udbits) = pack_u64_stream(&ud);
            let uidx_width = bits_needed(ud.len().saturating_sub(1) as i128);
            let utrunc_len = 1 + 8 + 4 + 8 + 1 + udbits.len() + trunc_index_len(&uds, ud.len());
            let ufixed_len = 1 + 8 + 4 + 8 + 1 + udbits.len() + 1 + pack_bits_len(uds.len(), uidx_width);
            let ufixed = ufixed_len < utrunc_len;
            let udlen = if ufixed { ufixed_len } else { utrunc_len };
            if udlen < best.len() {
                let mut out = Vec::new();
                out.push(if ufixed { 5 } else { 3 });
                out.extend_from_slice(&vals[0].to_le_bytes());
                out.extend_from_slice(&(ud.len() as u32).to_le_bytes());
                out.extend_from_slice(&udb.to_le_bytes());
                out.push(udw);
                out.extend_from_slice(&udbits);
                if ufixed {
                    out.push(uidx_width);
                    out.extend_from_slice(&pack_bits(&uds, uidx_width));
                } else {
                    out.extend_from_slice(&pack_trunc_index(&uds, ud.len()));
                }
                best = out;
            }
        }
    }
    best
}

/// 计数流：直接 bitpack（min 基准）或频率字典 + 截断码索引，取更小者。
fn encode_counts(vals: &[u32]) -> Vec<u8> {
    let nums: Vec<i64> = vals.iter().map(|&v| v as i64).collect();
    let (base, width, bits) = pack_stream(&nums);
    let mut best = Vec::with_capacity(14 + bits.len());
    best.extend_from_slice(&(vals.len() as u32).to_le_bytes());
    best.push(0);
    best.extend_from_slice(&base.to_le_bytes());
    best.push(width);
    best.extend_from_slice(&bits);
    let uvals: Vec<u64> = vals.iter().map(|&v| v as u64).collect();
    let (uniq, ids) = freq_dict(&uvals);
    if uniq.len() > 1 {
        let (db, dw, dbits) = pack_u64_stream(&uniq);
        let idx_len = trunc_index_len(&ids, uniq.len());
        let dict_len = 1 + 4 + 8 + 1 + dbits.len() + idx_len;
        if dict_len + 4 < best.len() {
            let mut out = Vec::with_capacity(dict_len + 4);
            out.extend_from_slice(&(vals.len() as u32).to_le_bytes());
            out.push(1);
            out.extend_from_slice(&(uniq.len() as u32).to_le_bytes());
            out.extend_from_slice(&db.to_le_bytes());
            out.push(dw);
            out.extend_from_slice(&dbits);
            out.extend_from_slice(&pack_trunc_index(&ids, uniq.len()));
            best = out;
        }
    }
    best
}

fn pack_u64_stream(vals: &[u64]) -> (u64, u8, Vec<u8>) {
    let min = vals.iter().copied().min().unwrap_or(0);
    let max = vals.iter().copied().max().unwrap_or(0);
    let width = bits_needed((max - min) as i128);
    let deltas: Vec<u64> = vals.iter().map(|v| v - min).collect();
    (min, width, pack_bits(&deltas, width))
}

/// 整数 List 家族的分层编码：
/// flags | [cell index stream] | cell_count | dim |
/// count_stream(outer) | [dim>=2: mid_pos_count + count_stream...] | [dim==3: leaf_pos_count + count_stream...] |
/// position_count | positions...
fn encode_layered(t: &TblType, values: &[String], sep: &SeparatorsSection) -> Option<(u8, Vec<u8>)> {
    let dims = match t.paradigm {
        Paradigm::List | Paradigm::Array => 1u8,
        Paradigm::ListList | Paradigm::Array2 => 2u8,
        Paradigm::ListListList | Paradigm::Array3 => 3u8,
        _ => return None,
    };
    numeric_params(&t.params)?;
    let (unique, indexes) = unique_values(values);
    let (cells, cell_dedup) = if unique.len() < values.len() {
        (unique.as_slice(), true)
    } else {
        (values, false)
    };
    let mut outer: Vec<u32> = Vec::with_capacity(cells.len());
    let mut mid_pos: Vec<Vec<u32>> = Vec::new();
    let mut leaf_pos: Vec<Vec<u32>> = Vec::new();
    let mut positions: Vec<Vec<i64>> = Vec::new();
    fn push_val(positions: &mut Vec<Vec<i64>>, k: usize, v: i64) {
        if positions.len() <= k {
            positions.resize_with(k + 1, Vec::new);
        }
        positions[k].push(v);
    }
    for raw in cells {
        let raw = raw.trim();
        match dims {
            1 => {
                let items: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(&sep.list).collect() };
                outer.push(items.len() as u32);
                for (k, item) in items.iter().enumerate() {
                    push_val(&mut positions, k, parse_num_leaf(item));
                }
            }
            2 => {
                let blocks: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(&sep.list_list.list).collect() };
                outer.push(blocks.len() as u32);
                for (j, block) in blocks.iter().enumerate() {
                    let rows: Vec<&str> = if block.trim().is_empty() { Vec::new() } else { block.split(&sep.list_list.item).collect() };
                    if mid_pos.len() <= j {
                        mid_pos.resize_with(j + 1, Vec::new);
                    }
                    mid_pos[j].push(rows.len() as u32);
                    for (k, item) in rows.iter().enumerate() {
                        push_val(&mut positions, k, parse_num_leaf(item));
                    }
                }
            }
            _ => {
                let blocks: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(&sep.list_list_list.list).collect() };
                outer.push(blocks.len() as u32);
                for (j, block) in blocks.iter().enumerate() {
                    let rows: Vec<&str> = if block.trim().is_empty() { Vec::new() } else { block.split(&sep.list_list_list.middle).collect() };
                    if mid_pos.len() <= j {
                        mid_pos.resize_with(j + 1, Vec::new);
                    }
                    mid_pos[j].push(rows.len() as u32);
                    for row in rows {
                        let items: Vec<&str> = if row.trim().is_empty() { Vec::new() } else { row.split(&sep.list_list_list.item).collect() };
                        let n = items.len();
                        for k in 0..n {
                            if leaf_pos.len() <= k {
                                leaf_pos.resize_with(k + 1, Vec::new);
                            }
                            leaf_pos[k].push(n as u32);
                        }
                        for (k, item) in items.iter().enumerate() {
                            push_val(&mut positions, k, parse_num_leaf(item));
                        }
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    out.push(if cell_dedup { 1 } else { 0 });
    if cell_dedup {
        let (_, index_block) = encode_index_stream(&indexes, bits_needed(unique.len().saturating_sub(1) as i128));
        out.extend_from_slice(&index_block);
    }
    out.extend_from_slice(&(cells.len() as u32).to_le_bytes());
    out.push(dims);
    out.extend_from_slice(&encode_counts(&outer));
    if dims >= 2 {
        out.push(mid_pos.len() as u8);
        for vals in &mid_pos {
            out.extend_from_slice(&encode_counts(vals));
        }
    }
    if dims == 3 {
        out.push(leaf_pos.len() as u8);
        for vals in &leaf_pos {
            out.extend_from_slice(&encode_counts(vals));
        }
    }
    out.push(positions.len() as u8);
    for vals in &positions {
        out.extend_from_slice(&encode_layered_position(vals));
    }
    Some((TAG_LAYERED, out))
}

/// 通用列级去重：相同值只存一份，行存 bitpack 索引。
fn encode_dedup(
    t: Option<&TblType>,
    logical_tag: u8,
    values: &[String],
    sep: &SeparatorsSection,
    structs: Option<&std::collections::HashSet<String>>,
    level: BinLevel,
) -> Option<(u8, Vec<u8>)> {
    if values.len() < 2 {
        return None;
    }
    let (unique, indexes) = unique_values(values);
    if unique.len() == values.len() {
        return None;
    }
    let (inner_tag, inner_block) = encode_normal(t, logical_tag, &unique, sep, structs, level);
    let (_, index_block) = encode_index_stream(&indexes, bits_needed(unique.len().saturating_sub(1) as i128));
    let mut out = Vec::with_capacity(10 + inner_block.len() + index_block.len());
    out.push(inner_tag);
    out.extend_from_slice(&(unique.len() as u32).to_le_bytes());
    out.extend_from_slice(&(inner_block.len() as u32).to_le_bytes());
    out.extend_from_slice(&inner_block);
    out.extend_from_slice(&index_block);
    Some((TAG_DEDUP, out))
}

fn unique_values(values: &[String]) -> (Vec<String>, Vec<u64>) {
    let mut seen = std::collections::HashMap::<&str, u32>::new();
    let mut unique: Vec<String> = Vec::new();
    let mut indexes: Vec<u64> = Vec::with_capacity(values.len());
    for v in values {
        if let Some(&id) = seen.get(v.as_str()) {
            indexes.push(id as u64);
        } else {
            let id = unique.len() as u32;
            seen.insert(v.as_str(), id);
            unique.push(v.clone());
            indexes.push(id as u64);
        }
    }
    (unique, indexes)
}

fn encode_index_stream(indexes: &[u64], width: u8) -> (u8, Vec<u8>) {
    let bits = pack_bits(indexes, width);
    let raw: Vec<i64> = indexes.iter().map(|&x| x as i64).collect();
    let rle = pack_rle_values(&raw).unwrap_or_default();
    if 1 + rle.len() < 1 + 1 + bits.len() {
        let mut out = vec![1];
        out.extend_from_slice(&rle);
        (1, out)
    } else {
        let mut out = vec![0, width];
        out.extend_from_slice(&bits);
        (0, out)
    }
}

fn encode_global_ref(type_str: &str, values: &[String], pool: &BinPool) -> Option<(u8, Vec<u8>)> {
    let entry = pool.entry(type_str)?;
    let (unique, indexes) = unique_values(values);
    let mut local_to_pool = Vec::with_capacity(unique.len());
    for v in &unique {
        local_to_pool.push(pool.value_id(type_str, v)? as u64);
    }
    let pool_width = bits_needed(entry.count.saturating_sub(1) as i128);
    let (_, index_block) = encode_index_stream(&indexes, bits_needed(unique.len().saturating_sub(1) as i128));
    let mut out = Vec::with_capacity(5 + pack_bits_len(local_to_pool.len(), pool_width) + index_block.len());
    out.extend_from_slice(&(unique.len() as u32).to_le_bytes());
    out.push(pool_width);
    out.extend_from_slice(&pack_bits(&local_to_pool, pool_width));
    out.extend_from_slice(&index_block);
    Some((TAG_GLOBAL_REF, out))
}

fn has_struct_target(t: &TblType, structs: Option<&std::collections::HashSet<String>>) -> bool {
    structs.is_some_and(|set| t.ref_targets().iter().any(|n| set.contains(*n)))
}

fn numeric_leaf(p: Option<&TypeParam>) -> Option<bool> {
    match p {
        Some(TypeParam::Base(BaseType::Int | BaseType::Bool)) | Some(TypeParam::Ref(_)) => Some(false),
        Some(TypeParam::Base(BaseType::Long | BaseType::Date)) => Some(true),
        _ => None,
    }
}

/// 所有参数都是整数类叶子时返回 `Some(是否含 64 位)`；任一参数不是数值则返回 None。
fn numeric_params(params: &[TypeParam]) -> Option<bool> {
    let mut is64 = false;
    for p in params {
        if numeric_leaf(Some(p))? { is64 = true; }
    }
    Some(is64)
}

/// 一维数值序列：List / Set（计数 + 叶子流）。
fn encode_num1(t: &TblType, values: &[String], item_sep: &str) -> Option<(u8, Vec<u8>)> {
    let is64 = numeric_params(&t.params)?;
    let mut counts = Vec::with_capacity(values.len());
    let mut leaves = Vec::new();
    for raw in values {
        let raw = raw.trim();
        let items: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(item_sep).collect() };
        counts.push(items.len() as u32);
        for item in items { leaves.push(parse_num_leaf(item)); }
    }
    let tag = if is64 { TAG_NUM1_I64 } else { TAG_NUM1_I32 };
    Some((tag, pack_flat_leaves(&leaves, &counts)))
}

/// 固定元组：每行 arity 个数值叶子，无形状计数。
fn encode_tuple(t: &TblType, arity: usize, values: &[String], field_sep: &str) -> Option<(u8, Vec<u8>)> {
    let is64 = numeric_params(&t.params)?;
    let mut leaves = Vec::with_capacity(values.len() * arity);
    for raw in values {
        let raw = raw.trim();
        let fields: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(field_sep).collect() };
        if fields.is_empty() {
            leaves.extend(std::iter::repeat(0).take(arity));
        } else {
            if fields.len() != arity { return None; }
            for f in fields { leaves.push(parse_num_leaf(f)); }
        }
    }
    let (base, width, bits) = pack_stream(&leaves);
    let mut out = Vec::new();
    out.extend_from_slice(&base.to_le_bytes());
    out.push(width);
    out.extend_from_slice(&bits);
    let tag = if is64 { TAG_TUPLE_NUM_I64 } else { TAG_TUPLE_NUM_I32 };
    Some((tag, out))
}

/// List<TupleN>：计数 = 元组个数；叶子数 = 元组个数 × arity。
fn encode_list_tuple(
    t: &TblType,
    arity: usize,
    values: &[String],
    list_sep: &str,
    field_sep: &str,
) -> Option<(u8, Vec<u8>)> {
    let is64 = numeric_params(&t.params)?;
    let mut counts = Vec::with_capacity(values.len());
    let mut leaves = Vec::new();
    for raw in values {
        let raw = raw.trim();
        let items: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(list_sep).collect() };
        counts.push(items.len() as u32);
        for item in items {
            let fields: Vec<&str> = if item.trim().is_empty() { Vec::new() } else { item.split(field_sep).collect() };
            if fields.len() != arity { return None; }
            for f in fields { leaves.push(parse_num_leaf(f)); }
        }
    }
    let tag = if is64 { TAG_NUM1_I64 } else { TAG_NUM1_I32 };
    Some((tag, pack_flat_leaves(&leaves, &counts)))
}

/// Map<K,V> / Map<K,TupleN>：每行条目数 + key 流 + value 流。
fn encode_map_num(
    t: &TblType,
    values: &[String],
    entry_sep: &str,
    kv_sep: &str,
    tuple_sep: Option<&str>,
) -> Option<(u8, Vec<u8>)> {
    let value_arity = tuple_sep.map_or(1, |_| t.params.len() - 1);
    numeric_params(&t.params)?;
    let mut counts = Vec::with_capacity(values.len());
    let mut keys = Vec::new();
    let mut vals = Vec::new();
    for raw in values {
        let raw = raw.trim();
        let entries: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(entry_sep).collect() };
        counts.push(entries.len() as u32);
        for entry in entries {
            let kv: Vec<&str> = entry.splitn(2, kv_sep).collect();
            let (k, v) = if kv.len() == 2 { (kv[0], kv[1]) } else { (entry, "") };
            keys.push(parse_num_leaf(k));
            if value_arity == 1 {
                vals.push(parse_num_leaf(v));
            } else {
                let fields: Vec<&str> = if v.trim().is_empty() { Vec::new() } else { v.split(tuple_sep.unwrap()).collect() };
                if fields.len() != value_arity { return None; }
                for f in fields { vals.push(parse_num_leaf(f)); }
            }
        }
    }
    Some((TAG_MAP_NUM, pack_two_streams(&keys, &vals, &counts)))
}

/// List<Map<K,V>>：每行 Map 数 + 每个 Map 的条目数。
fn encode_list_map(
    t: &TblType,
    values: &[String],
    sep: &crate::types::ListMapSep,
) -> Option<(u8, Vec<u8>)> {
    numeric_params(&t.params)?;
    let mut counts = Vec::with_capacity(values.len());
    let mut keys = Vec::new();
    let mut vals = Vec::new();
    for raw in values {
        let raw = raw.trim();
        let maps: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(&sep.list).collect() };
        counts.push(maps.len() as u32);
        for map in maps {
            let entries: Vec<&str> = if map.trim().is_empty() { Vec::new() } else { map.split(&sep.entry).collect() };
            counts.push(entries.len() as u32);
            for entry in entries {
                let kv: Vec<&str> = entry.splitn(2, &sep.kv).collect();
                let (k, v) = if kv.len() == 2 { (kv[0], kv[1]) } else { (entry, "") };
                keys.push(parse_num_leaf(k));
                vals.push(parse_num_leaf(v));
            }
        }
    }
    Some((TAG_LIST_MAP_NUM, pack_two_streams(&keys, &vals, &counts)))
}

/// Map<K1, Map<K2,V>>：外键 / 内键 / 值三条流。
fn encode_map_map(
    t: &TblType,
    values: &[String],
    sep: &crate::types::MapMapSep,
) -> Option<(u8, Vec<u8>)> {
    numeric_params(&t.params)?;
    let mut counts = Vec::with_capacity(values.len());
    let mut outer_keys = Vec::new();
    let mut inner_keys = Vec::new();
    let mut vals = Vec::new();
    for raw in values {
        let raw = raw.trim();
        let entries: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(&sep.entry).collect() };
        counts.push(entries.len() as u32);
        for entry in entries {
            let kv: Vec<&str> = entry.splitn(2, &sep.kv).collect();
            let (k, inner) = if kv.len() == 2 { (kv[0], kv[1]) } else { (entry, "") };
            outer_keys.push(parse_num_leaf(k));
            let inner_entries: Vec<&str> = if inner.trim().is_empty() { Vec::new() } else { inner.split(&sep.inner_entry).collect() };
            counts.push(inner_entries.len() as u32);
            for ie in inner_entries {
                let ikv: Vec<&str> = ie.splitn(2, &sep.inner_kv).collect();
                let (ik, iv) = if ikv.len() == 2 { (ikv[0], ikv[1]) } else { (ie, "") };
                inner_keys.push(parse_num_leaf(ik));
                vals.push(parse_num_leaf(iv));
            }
        }
    }
    let (ob, ow, obits) = pack_stream(&outer_keys);
    let (ib, iw, ibits) = pack_stream(&inner_keys);
    let (vb, vw, vbits) = pack_stream(&vals);
    let (count_width, count_bits) = pack_counts(&counts);
    let mut out = Vec::new();
    out.extend_from_slice(&ob.to_le_bytes()); out.push(ow);
    out.extend_from_slice(&ib.to_le_bytes()); out.push(iw);
    out.extend_from_slice(&vb.to_le_bytes()); out.push(vw);
    out.push(count_width);
    out.extend_from_slice(&count_bits);
    out.extend_from_slice(&obits);
    out.extend_from_slice(&ibits);
    out.extend_from_slice(&vbits);
    Some((TAG_MAP_MAP_NUM, out))
}

/// 两列 bitpack 流：keyBase|keyWidth|valBase|valWidth|counts...|keys|vals。
fn pack_two_streams(keys: &[i64], vals: &[i64], counts: &[u32]) -> Vec<u8> {
    let (kb, kw, kbits) = pack_stream(keys);
    let (vb, vw, vbits) = pack_stream(vals);
    let (count_width, count_bits) = pack_counts(counts);
    let mut out = Vec::new();
    out.extend_from_slice(&kb.to_le_bytes()); out.push(kw);
    out.extend_from_slice(&vb.to_le_bytes()); out.push(vw);
    out.push(count_width);
    out.extend_from_slice(&count_bits);
    out.extend_from_slice(&kbits);
    out.extend_from_slice(&vbits);
    out
}

fn encode_num2(t: &TblType, values: &[String], sep: &SeparatorsSection) -> Option<(u8, Vec<u8>)> {
    let is64 = numeric_leaf(t.params.first())?;
    let mut counts = Vec::new();
    let mut leaves = Vec::new();
    for raw in values {
        let raw = raw.trim();
        let blocks: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(&sep.list_list.list).collect() };
        counts.push(blocks.len() as u32);
        for block in blocks {
            let rows: Vec<&str> = if block.trim().is_empty() { Vec::new() } else { block.split(&sep.list_list.item).collect() };
            counts.push(rows.len() as u32);
            for row in rows { leaves.push(parse_num_leaf(row)); }
        }
    }
    let tag = if is64 { TAG_NUM2_I64 } else { TAG_NUM2_I32 };
    Some((tag, pack_flat_leaves(&leaves, &counts)))
}

fn encode_map_list(t: &TblType, values: &[String], sep: &SeparatorsSection) -> Option<(u8, Vec<u8>)> {
    let key64 = numeric_leaf(t.params.first())?;
    let val64 = numeric_leaf(t.params.get(1))?;
    let mut counts = Vec::new();
    let mut keys = Vec::new();
    let mut vals = Vec::new();
    for raw in values {
        let raw = raw.trim();
        let entries: Vec<&str> = if raw.is_empty() { Vec::new() } else { raw.split(&sep.map_list.entry).collect() };
        counts.push(entries.len() as u32);
        for entry in entries {
            let kv: Vec<&str> = entry.splitn(2, &sep.map_list.kv).collect();
            let (k, v) = if kv.len() == 2 { (kv[0], kv[1]) } else { (entry, "") };
            keys.push(parse_num_leaf(k));
            let items: Vec<&str> = if v.trim().is_empty() { Vec::new() } else { v.split(&sep.map_list.item).collect() };
            counts.push(items.len() as u32);
            for item in items { vals.push(parse_num_leaf(item)); }
        }
    }
    let (kb, kw, kbits) = pack_stream(&keys);
    let (vb, vw, vbits) = pack_stream(&vals);
    let _ = (key64, val64);
    let (count_width, count_bits) = pack_counts(&counts);
    let mut out = Vec::new();
    out.extend_from_slice(&kb.to_le_bytes());
    out.push(kw);
    out.extend_from_slice(&vb.to_le_bytes());
    out.push(vw);
    out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
    out.push(count_width);
    out.extend_from_slice(&count_bits);
    out.extend_from_slice(&kbits);
    out.extend_from_slice(&vbits);
    Some((TAG_MAP_LIST_NUM, out))
}

fn pack_flat_leaves(leaves: &[i64], counts: &[u32]) -> Vec<u8> {
    let (base, width, bits) = pack_stream(leaves);
    let (count_width, count_bits) = pack_counts(counts);
    let mut out = Vec::new();
    out.extend_from_slice(&base.to_le_bytes());
    out.push(width);
    out.extend_from_slice(&(leaves.len() as u32).to_le_bytes());
    out.push(count_width);
    out.extend_from_slice(&count_bits);
    out.extend_from_slice(&bits);
    out
}

/// 字符串前向复用：prefix_width | prefix_bits | suffix_width | suffix_bits | suffix_bytes。
/// 前缀按字节比较；每 64 行强制 prefix=0，读取端最坏回退 64 行。
fn pack_string_front(values: &[String]) -> Vec<u8> {
    if values.is_empty() {
        return vec![0, 0, 0, 0];
    }
    let bytes: Vec<&[u8]> = values.iter().map(|s| s.as_bytes()).collect();
    let mut prefixes: Vec<u64> = Vec::with_capacity(values.len());
    let mut suffixes: Vec<u64> = Vec::with_capacity(values.len());
    let mut blob = Vec::new();
    for (i, cur) in bytes.iter().enumerate() {
        let n = if i % 64 == 0 {
            0
        } else {
            let prev = bytes[i - 1];
            let m = prev.len().min(cur.len());
            let mut k = 0;
            while k < m && prev[k] == cur[k] {
                k += 1;
            }
            k
        };
        prefixes.push(n as u64);
        suffixes.push((cur.len() - n) as u64);
        blob.extend_from_slice(&cur[n..]);
    }
    let pw = bits_needed(*prefixes.iter().max().unwrap_or(&0) as i128);
    let pbits = pack_bits(&prefixes, pw);
    let sw = bits_needed(*suffixes.iter().max().unwrap_or(&0) as i128);
    let sbits = pack_bits(&suffixes, sw);
    let mut out = Vec::with_capacity(2 + pbits.len() + sbits.len() + blob.len());
    out.push(pw);
    out.extend_from_slice(&pbits);
    out.push(sw);
    out.extend_from_slice(&sbits);
    out.extend_from_slice(&blob);
    out
}

/// 计数数组：按最大值选 bit 宽；宽度写在块头。
fn pack_counts(counts: &[u32]) -> (u8, Vec<u8>) {
    let max = counts.iter().copied().max().unwrap_or(0);
    let width = bits_needed(max as i128);
    let values: Vec<u64> = counts.iter().map(|&n| n as u64).collect();
    (width, pack_bits(&values, width))
}

fn pack_stream(values: &[i64]) -> (i64, u8, Vec<u8>) {
    let min = values.iter().copied().min().unwrap_or(0);
    let max = values.iter().copied().max().unwrap_or(0);
    let width = bits_needed((max as i128) - (min as i128));
    let deltas: Vec<u64> = values.iter().map(|v| (*v as i128 - min as i128) as u64).collect();
    (min, width, pack_bits(&deltas, width))
}

/// 3D 编码选择：普通形状+叶子 vs shape 字典+按位置分流，取更小者。
fn encode_int3_best(t: &TblType, values: &[String], sep: &SeparatorsSection) -> Option<(u8, Vec<u8>)> {
    let plain = encode_int3(t, values, sep);
    let shaped = encode_int3_shape_pos(t, values, sep);
    match (plain, shaped) {
        (Some(a), Some(b)) => Some(if b.1.len() < a.1.len() { b } else { a }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// 三层整数数组：`List<List<List<int|long|date|@Ref>>>`。
///
/// block = base i64 | bit_width u8 | leaf_count u32 | shape counts u32... | packed leaves
/// shape counts 顺序：每个表行 outer_count；每个 outer 的 middle_count；每个 middle 的 inner_count。
fn encode_int3(t: &TblType, values: &[String], sep: &SeparatorsSection) -> Option<(u8, Vec<u8>)> {
    let leaf_tag = match t.params.first()? {
        TypeParam::Base(BaseType::Int | BaseType::Bool) => TAG_INT3_I32,
        TypeParam::Base(BaseType::Long | BaseType::Date) => TAG_INT3_I64,
        TypeParam::Ref(_) => TAG_INT3_I32,
        _ => return None,
    };
    let mut leaves: Vec<i64> = Vec::new();
    let mut shape: Vec<u32> = Vec::new();
    for raw in values {
        let raw = raw.trim();
        if raw.is_empty() {
            shape.push(0);
            continue;
        }
        let blocks: Vec<&str> = raw.split(&sep.list_list_list.list).collect();
        shape.push(blocks.len() as u32);
        for block in blocks {
            let block = block.trim();
            let rows: Vec<&str> = if block.is_empty() { Vec::new() } else { block.split(&sep.list_list_list.middle).collect() };
            shape.push(rows.len() as u32);
            for row in rows {
                let row = row.trim();
                let items: Vec<&str> = if row.is_empty() { Vec::new() } else { row.split(&sep.list_list_list.item).collect() };
                shape.push(items.len() as u32);
                for item in items {
                    leaves.push(parse_num_leaf(item));
                }
            }
        }
    }
    let min = leaves.iter().copied().min().unwrap_or(0);
    let max = leaves.iter().copied().max().unwrap_or(0);
    let width = bits_needed((max as i128) - (min as i128));
    let (count_width, count_bits) = pack_counts(&shape);
    let mut out = Vec::new();
    out.extend_from_slice(&min.to_le_bytes());
    out.push(width);
    out.extend_from_slice(&(leaves.len() as u32).to_le_bytes());
    out.push(count_width);
    out.extend_from_slice(&count_bits);
    let deltas: Vec<u64> = leaves.iter().map(|v| (*v as i128 - min as i128) as u64).collect();
    out.extend_from_slice(&pack_bits(&deltas, width));
    Some((leaf_tag, out))
}

/// 3D 数值数组的强编码：shape 字典 + 叶子按最内层位置分流 + 位置内 raw/字典取小。
///
/// block = value_count u32 | shape_count u32 | shapes(varint len+counts) |
///         shape_index_width u8 | shape_index_bits |
///         position_count u8 | positions...
/// position = mode u8（0 raw / 1 dict）; raw: base i64|width u8|bits;
///            dict: dict_count u32|base i64|width u8|bits|index_width u8|index_bits。
fn encode_int3_shape_pos(t: &TblType, values: &[String], sep: &SeparatorsSection) -> Option<(u8, Vec<u8>)> {
    let leaf_tag = match t.params.first()? {
        TypeParam::Base(BaseType::Int | BaseType::Bool) => TAG_INT3_SHAPE_POS_I32,
        TypeParam::Base(BaseType::Long | BaseType::Date) => TAG_INT3_SHAPE_POS_I64,
        TypeParam::Ref(_) => TAG_INT3_SHAPE_POS_I32,
        _ => return None,
    };
    let mut shapes: Vec<Vec<u32>> = Vec::new();
    let mut shape_ids: Vec<u64> = Vec::with_capacity(values.len());
    let mut shape_map: std::collections::HashMap<Vec<u32>, u32> = std::collections::HashMap::new();
    let mut positions: Vec<Vec<i64>> = Vec::new();
    for raw in values {
        let raw = raw.trim();
        let mut counts = Vec::new();
        if raw.is_empty() {
            counts.push(0);
        } else {
            let blocks: Vec<&str> = raw.split(&sep.list_list_list.list).collect();
            counts.push(blocks.len() as u32);
            for block in blocks {
                let block = block.trim();
                let rows: Vec<&str> = if block.is_empty() { Vec::new() } else { block.split(&sep.list_list_list.middle).collect() };
                counts.push(rows.len() as u32);
                for row in rows {
                    let row = row.trim();
                    let items: Vec<&str> = if row.is_empty() { Vec::new() } else { row.split(&sep.list_list_list.item).collect() };
                    counts.push(items.len() as u32);
                    for (k, item) in items.iter().enumerate() {
                        if positions.len() <= k {
                            positions.resize_with(k + 1, Vec::new);
                        }
                        positions[k].push(parse_num_leaf(item));
                    }
                }
            }
        }
        let id = match shape_map.get(&counts) {
            Some(&id) => id,
            None => {
                let id = shapes.len() as u32;
                shape_map.insert(counts.clone(), id);
                shapes.push(counts);
                id
            }
        };
        shape_ids.push(id as u64);
    }
    let mut out = Vec::new();
    out.extend_from_slice(&(values.len() as u32).to_le_bytes());
    out.extend_from_slice(&(shapes.len() as u32).to_le_bytes());
    for s in &shapes {
        push_varint(&mut out, s.len() as u64);
        for &n in s {
            push_varint(&mut out, n as u64);
        }
    }
    let shape_width = bits_needed(shapes.len().saturating_sub(1) as i128);
    out.push(shape_width);
    out.extend_from_slice(&pack_bits(&shape_ids, shape_width));
    out.push(positions.len() as u8);
    for vals in &positions {
        let (raw_base, raw_width, raw_bits) = pack_stream(vals);
        let raw_len = 1 + 8 + 1 + raw_bits.len();
        let mut uniq: Vec<i64> = Vec::new();
        let mut seen = std::collections::HashMap::<i64, u64>::new();
        let mut idx: Vec<u64> = Vec::with_capacity(vals.len());
        for &v in vals {
            let id = *seen.entry(v).or_insert_with(|| {
                let n = uniq.len() as u64;
                uniq.push(v);
                n
            });
            idx.push(id);
        }
        let (dict_base, dict_width, dict_bits) = pack_stream(&uniq);
        let idx_width = bits_needed(uniq.len().saturating_sub(1) as i128);
        let dict_len = 1 + 4 + 8 + 1 + dict_bits.len() + 1 + pack_bits_len(idx.len(), idx_width);
        if dict_len < raw_len {
            out.push(1);
            out.extend_from_slice(&(uniq.len() as u32).to_le_bytes());
            out.extend_from_slice(&dict_base.to_le_bytes());
            out.push(dict_width);
            out.extend_from_slice(&dict_bits);
            out.push(idx_width);
            out.extend_from_slice(&pack_bits(&idx, idx_width));
        } else {
            out.push(0);
            out.extend_from_slice(&raw_base.to_le_bytes());
            out.push(raw_width);
            out.extend_from_slice(&raw_bits);
        }
    }
    Some((leaf_tag, out))
}

fn push_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn pack_bits_len(count: usize, width: u8) -> usize {
    (count * width as usize + 7) / 8
}

/// 尝试 bitpack；只有实际更省字节时采用。格式：base i64 + bit_width u8 + packed。
fn encode_column(tag: u8, values: &[String]) -> (u8, Vec<u8>) {
    match tag {
        TAG_I32 => return encode_int_column(values, TAG_I32, TAG_I32_PACKED, TAG_I32_DELTA, TAG_I32_RLE, TAG_I32_ROW_PACKED, TAG_I32_ROW_RLE),
        TAG_I64 => return encode_int_column(values, TAG_I64, TAG_I64_PACKED, TAG_I64_DELTA, TAG_I64_RLE, TAG_I64_ROW_PACKED, TAG_I64_ROW_RLE),
        TAG_BOOL => {
            let packed = pack_bool(values);
            if packed.len() < values.len() {
                return (TAG_BOOL_PACKED, packed);
            }
        }
        TAG_STR | TAG_RAW => {
            let raw = raw_block(tag, values);
            let mut best = (tag, raw);
            let packed = pack_string_table(values);
            if packed.len() < best.1.len() {
                best = (TAG_STR_PACKED, packed);
            }
            let front = pack_string_front(values);
            if front.len() < best.1.len() {
                best = (TAG_STR_FRONT, front);
            }
            return best;
        }
        _ => {}
    }
    (tag, raw_block(tag, values))
}

/// 整数标量：raw / bitpack / delta 三选一。
fn encode_int_column(values: &[String], raw_tag: u8, packed_tag: u8, delta_tag: u8, rle_tag: u8, row_tag: u8, row_rle_tag: u8) -> (u8, Vec<u8>) {
    let raw = raw_block(raw_tag, values);
    let mut best = (raw_tag, raw);
    if let Some(block) = pack_int(values, 32, 4) {
        if block.len() < best.1.len() {
            best = (packed_tag, block);
        }
    }
    if let Some(block) = pack_int(values, 64, 8) {
        if block.len() < best.1.len() {
            best = (packed_tag, block);
        }
    }
    if let Some(block) = pack_int_delta(values) {
        if block.len() < best.1.len() {
            best = (delta_tag, block);
        }
    }
    if let Some(block) = pack_int_rle(values) {
        if block.len() < best.1.len() {
            best = (rle_tag, block);
        }
    }
    if let Some(block) = pack_int_row_offset(values) {
        if block.len() < best.1.len() {
            best = (row_tag, block);
        }
    }
    if let Some(block) = pack_int_row_offset_rle(values) {
        if block.len() < best.1.len() {
            best = (row_rle_tag, block);
        }
    }
    best
}

fn raw_block(tag: u8, values: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    match tag {
        TAG_I32 => for v in values { out.extend_from_slice(&parse_i32(v).to_le_bytes()); },
        TAG_I64 => for v in values { out.extend_from_slice(&parse_i64(v).to_le_bytes()); },
        TAG_F32 => for v in values { out.extend_from_slice(&parse_f32(v).to_le_bytes()); },
        TAG_F64 => for v in values { out.extend_from_slice(&parse_f64(v).to_le_bytes()); },
        TAG_BOOL => for v in values { out.push(if parse_bool(v) { 1 } else { 0 }); },
        _ => {
            let mut offsets: Vec<u32> = Vec::with_capacity(values.len() + 1);
            let mut blob: Vec<u8> = Vec::new();
            offsets.push(0);
            for v in values {
                blob.extend_from_slice(v.as_bytes());
                offsets.push(blob.len() as u32);
            }
            for off in offsets { out.extend_from_slice(&off.to_le_bytes()); }
            out.extend_from_slice(&blob);
        }
    }
    out
}

fn pack_int(values: &[String], native_bits: u8, native_bytes: usize) -> Option<Vec<u8>> {
    if values.is_empty() { return None; }
    let nums: Vec<i64> = values.iter().map(|v| parse_i64(v)).collect();
    let min = *nums.iter().min()?;
    let max = *nums.iter().max()?;
    let span = (max as i128) - (min as i128);
    let width = bits_needed(span);
    if width >= native_bits { return None; }
    let bits = values.len() * width as usize;
    let packed_len = 8 + 1 + (bits + 7) / 8;
    if packed_len >= values.len() * native_bytes { return None; }
    let mut out = Vec::with_capacity(packed_len);
    out.extend_from_slice(&min.to_le_bytes());
    out.push(width as u8);
    out.extend_from_slice(&pack_bits(&nums.iter().map(|n| (*n as i128 - min as i128) as u64).collect::<Vec<_>>(), width));
    Some(out)
}

/// 字符串表：count u32 | len_width u8 | packed lengths | UTF-8 blob。
fn pack_string_table(values: &[String]) -> Vec<u8> {
    let max_len = values.iter().map(|v| v.len()).max().unwrap_or(0);
    let width = bits_needed(max_len as i128);
    let lens: Vec<u64> = values.iter().map(|v| v.len() as u64).collect();
    let mut out = Vec::with_capacity(5 + pack_bits_len(values.len(), width) + values.iter().map(|v| v.len()).sum::<usize>());
    out.extend_from_slice(&(values.len() as u32).to_le_bytes());
    out.push(width);
    out.extend_from_slice(&pack_bits(&lens, width));
    for v in values {
        out.extend_from_slice(v.as_bytes());
    }
    out
}

/// 整数 RLE：run_count u32 | value_base i64 | value_width u8 | value_bits | len_base u32 | len_width u8 | len_bits。
fn pack_int_rle(values: &[String]) -> Option<Vec<u8>> {
    if values.is_empty() {
        return None;
    }
    let nums: Vec<i64> = values.iter().map(|v| parse_i64(v)).collect();
    pack_rle_values(&nums)
}

fn pack_rle_values(nums: &[i64]) -> Option<Vec<u8>> {
    if nums.is_empty() {
        return None;
    }
    let mut runs: Vec<i64> = Vec::new();
    let mut lens: Vec<i64> = Vec::new();
    let mut cur = nums[0];
    let mut n: i64 = 1;
    for &v in &nums[1..] {
        if v == cur {
            n += 1;
        } else {
            runs.push(cur);
            lens.push(n);
            cur = v;
            n = 1;
        }
    }
    runs.push(cur);
    lens.push(n);
    let (vb, vw, vbits) = pack_stream(&runs);
    let (lb, lw, lbits) = pack_stream(&lens);
    let mut out = Vec::with_capacity(18 + vbits.len() + lbits.len());
    out.extend_from_slice(&(runs.len() as u32).to_le_bytes());
    out.extend_from_slice(&vb.to_le_bytes());
    out.push(vw);
    out.extend_from_slice(&vbits);
    out.extend_from_slice(&(lb as u32).to_le_bytes());
    out.push(lw);
    out.extend_from_slice(&lbits);
    Some(out)
}

/// 值 - 行号 + RLE：id 只在少数区间变化时非常小。
fn pack_int_row_offset_rle(values: &[String]) -> Option<Vec<u8>> {
    let offsets = row_offsets(values)?;
    pack_rle_values(&offsets)
}

fn row_offsets(values: &[String]) -> Option<Vec<i64>> {
    if values.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(values.len());
    for (i, v) in values.iter().enumerate() {
        let d = parse_i64(v) as i128 - i as i128;
        if d < i64::MIN as i128 || d > i64::MAX as i128 {
            return None;
        }
        out.push(d as i64);
    }
    Some(out)
}

/// 值 - 行号：连续 id 会变成常量；block = base i64 | bit_width u8 | packed offsets。
fn pack_int_row_offset(values: &[String]) -> Option<Vec<u8>> {
    if values.is_empty() {
        return None;
    }
    let nums = row_offsets(values)?;
    let min = *nums.iter().min()?;
    let max = *nums.iter().max()?;
    let width = bits_needed((max as i128) - (min as i128));
    let mut out = Vec::with_capacity(9 + pack_bits_len(nums.len(), width));
    out.extend_from_slice(&min.to_le_bytes());
    out.push(width);
    let packed: Vec<u64> = nums.iter().map(|n| (*n as i128 - min as i128) as u64).collect();
    out.extend_from_slice(&pack_bits(&packed, width));
    Some(out)
}

/// 整数 delta：first i64 | delta_base i64 | bit_width u8 | packed deltas。
fn pack_int_delta(values: &[String]) -> Option<Vec<u8>> {
    if values.len() < 2 {
        return None;
    }
    let nums: Vec<i64> = values.iter().map(|v| parse_i64(v)).collect();
    let deltas: Vec<i128> = nums.windows(2).map(|w| w[1] as i128 - w[0] as i128).collect();
    let min = *deltas.iter().min()?;
    let max = *deltas.iter().max()?;
    if min < i64::MIN as i128 || max > i64::MAX as i128 {
        return None;
    }
    let width = bits_needed(max - min);
    let mut out = Vec::with_capacity(17 + pack_bits_len(deltas.len(), width));
    out.extend_from_slice(&nums[0].to_le_bytes());
    out.extend_from_slice(&(min as i64).to_le_bytes());
    out.push(width);
    let packed: Vec<u64> = deltas.iter().map(|d| (d - min) as u64).collect();
    out.extend_from_slice(&pack_bits(&packed, width));
    Some(out)
}

fn pack_bool(values: &[String]) -> Vec<u8> {
    // bool 也用 base+width 结构，读取端统一解析；base=0, width=1。
    let mut out = Vec::with_capacity(9 + (values.len() + 7) / 8);
    out.extend_from_slice(&0i64.to_le_bytes());
    out.push(1);
    let bits: Vec<u64> = values.iter().map(|v| if parse_bool(v) { 1 } else { 0 }).collect();
    out.extend_from_slice(&pack_bits(&bits, 1));
    out
}

fn bits_needed(v: i128) -> u8 {
    if v <= 0 { return 0; }
    (128 - v.leading_zeros()) as u8
}

fn pack_bits(values: &[u64], width: u8) -> Vec<u8> {
    let mut out = vec![0u8; (values.len() * width as usize + 7) / 8];
    if width == 0 { return out; }
    let mut bit = 0usize;
    for &v in values {
        for j in 0..width {
            if (v >> j) & 1 != 0 {
                out[bit / 8] |= 1 << (bit % 8);
            }
            bit += 1;
        }
    }
    out
}

/// 计算一个 Table 的 schema 指纹：节点名 + 列名 + 列类型 + 列标签。
pub fn schema_hash_table(table: &Table) -> u64 {
    schema_hash_table_with_structs(table, None)
}

pub(crate) fn schema_hash_table_with_structs(
    table: &Table,
    structs: Option<&std::collections::HashSet<String>>,
) -> u64 {
    schema_hash_table_with_structs_side(table, structs, BinSide::All)
}

pub(crate) fn schema_hash_table_with_structs_side(
    table: &Table,
    structs: Option<&std::collections::HashSet<String>>,
    side: BinSide,
) -> u64 {
    let mut buf = Vec::new();
    push_str(&mut buf, &table.name);
    push_u16(&mut buf, KIND_TABLE);
    for f in &table.schema.fields {
        if !include_field(f, side) { continue; }
        push_str(&mut buf, &f.name);
        let ty = field_type_for(f, side);
        push_str(&mut buf, &ty);
        // schema hash 用逻辑 tag；bitpack 只是存储编码，不改变 schema。
        buf.push(tag_of_with_structs(TblType::parse(&ty).as_ref(), structs));
    }
    fnv1a64(&buf)
}

/// BIN 该侧实际使用的类型；`All` 用 canonical（双端异构时无法同时写两种类型）。
fn field_type_for(f: &crate::model::FieldDef, side: BinSide) -> String {
    use crate::type_pair::Side;
    match side {
        BinSide::Client => f.type_for(Side::Client).unwrap_or_else(|| f.canonical_type()),
        BinSide::Server => f.type_for(Side::Server).unwrap_or_else(|| f.canonical_type()),
        BinSide::All => f.canonical_type(),
    }
}

/// BIN 是否包含该表列。id 是客户端字典 key，即使标了 s 也要保留。
fn include_field(f: &crate::model::FieldDef, side: BinSide) -> bool {
    use crate::type_pair::Side;
    if f.is_aux() { return false; }
    if f.name == "id" { return true; }
    match side {
        BinSide::Client => f.exported(Side::Client),
        BinSide::Server => f.exported(Side::Server),
        BinSide::All => f.exported(Side::Client) || f.exported(Side::Server),
    }
}

/// 只写该表实际用到的分隔符；BIN 不再把 40 个 key 复制到每个节点。
fn sep_pairs_for_table(
    table: &Table,
    side: BinSide,
    structs: Option<&std::collections::HashSet<String>>,
    sep: &SeparatorsSection,
) -> Vec<(String, String)> {
    let mut keys = std::collections::BTreeSet::new();
    let mut all = false;
    for f in &table.schema.fields {
        if !include_field(f, side) { continue; }
        let ty = field_type_for(f, side);
        let Some(t) = TblType::parse(&ty) else { continue };
        if structs.is_some_and(|set| is_struct_type(&t, set)) {
            // Struct 原文内部还需要 Struct/List_Struct/嵌套容器分隔符；按全量保留最稳。
            all = true;
            break;
        }
        keys.extend(t.paradigm.sep_keys().iter().copied());
    }
    if all {
        return sep_pairs(sep);
    }
    SepKey::ALL
        .iter()
        .filter(|k| keys.contains(k))
        .map(|k| (k.as_directive_key().to_string(), k.get(sep).to_string()))
        .collect()
}

fn sep_pairs(sep: &SeparatorsSection) -> Vec<(String, String)> {
    SepKey::ALL
        .iter()
        .map(|k| (k.as_directive_key().to_string(), k.get(sep).to_string()))
        .collect()
}

/// 编码一张 Table（单节点 payload）。
pub fn encode_table(table: &Table, sep: &SeparatorsSection) -> Vec<u8> {
    encode_table_with_structs(table, sep, None, BinSide::All, None, BinLevel::Compact)
}

fn encode_table_with_structs(
    table: &Table,
    sep: &SeparatorsSection,
    structs: Option<&std::collections::HashSet<String>>,
    side: BinSide,
    pool: Option<&BinPool>,
    level: BinLevel,
) -> Vec<u8> {
    let cols: Vec<ColSpec> = table
        .schema
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| include_field(f, side))
        .map(|(ci, f)| {
            let ty = field_type_for(f, side);
            ColSpec::new_typed(
                f.name.clone(),
                ty.clone(),
                tag_of_with_structs(TblType::parse(&ty).as_ref(), structs),
                table.records.iter().map(|r| r.get(ci).cloned().unwrap_or_default()).collect(),
                sep,
                structs,
                pool,
                level,
            )
        })
        .collect();
    encode_payload(
        &table.name,
        KIND_TABLE,
        schema_hash_table_with_structs_side(table, structs, side),
        &cols,
        &sep_pairs_for_table(table, side, structs, sep),
        table.records.len() as u32,
    )
}

fn encode_payload(
    _node: &str,
    kind: u16,
    schema_hash: u64,
    cols: &[ColSpec],
    sep_pairs: &[(String, String)],
    row_count: u32,
) -> Vec<u8> {
    let header = |offsets: &[(u64, u64)]| -> Vec<u8> {
        let mut h = Vec::new();
        h.extend_from_slice(MAGIC);
        push_u16(&mut h, VERSION);
        push_u16(&mut h, kind);
        push_u16(&mut h, cols.len() as u16);
        push_u32(&mut h, row_count);
        push_u64(&mut h, schema_hash);
        push_u16(&mut h, sep_pairs.len() as u16);
        for (k, v) in sep_pairs {
            push_str(&mut h, k);
            push_str(&mut h, v);
        }
        for (i, c) in cols.iter().enumerate() {
            push_str(&mut h, &c.name);
            push_str(&mut h, &c.type_str);
            h.push(c.tag);
            push_u64(&mut h, offsets[i].0);
            push_u64(&mut h, offsets[i].1);
        }
        h
    };
    let blocks: Vec<&[u8]> = cols.iter().map(|c| c.block.as_slice()).collect();
    let zeros: Vec<(u64, u64)> = vec![(0, 0); cols.len()];
    let header_len = header(&zeros).len() as u64;
    let mut offsets = Vec::with_capacity(cols.len());
    let mut cur = header_len;
    for b in &blocks {
        offsets.push((cur, b.len() as u64));
        cur += b.len() as u64;
    }
    let mut out = header(&offsets);
    for b in blocks {
        out.extend_from_slice(b);
    }
    out
}

/// 常量表的固定列：name / type / value / export / desc（全部按字符串存）。
pub const CONST_COLS: [&str; 5] = ["name", "type", "value", "export", "desc"];

pub fn schema_hash_constant(constant: &Constant) -> u64 {
    let mut buf = Vec::new();
    push_str(&mut buf, &constant.name);
    push_u16(&mut buf, KIND_CONSTANT);
    for c in CONST_COLS {
        push_str(&mut buf, c);
        buf.push(TAG_STR);
    }
    fnv1a64(&buf)
}

/// 编码一张 Constant（5 列字符串，行 = 条目）。
pub fn encode_constant(constant: &Constant, sep: &SeparatorsSection) -> Vec<u8> {
    encode_constant_side(constant, sep, BinSide::All)
}

fn encode_constant_side(constant: &Constant, sep: &SeparatorsSection, side: BinSide) -> Vec<u8> {
    let entries: Vec<&crate::model::ConstEntry> = constant
        .entries
        .iter()
        .filter(|e| !e.name.is_empty() && side.includes(&e.export))
        .collect();
    let cols: Vec<ColSpec> = vec![
        ColSpec::new("name".into(), "str".into(), TAG_STR, entries.iter().map(|e| e.name.clone()).collect()),
        ColSpec::new("type".into(), "str".into(), TAG_STR, entries.iter().map(|e| e.tbl_type.clone()).collect()),
        ColSpec::new("value".into(), "str".into(), TAG_STR, entries.iter().map(|e| e.value.clone()).collect()),
        ColSpec::new("export".into(), "str".into(), TAG_STR, entries.iter().map(|e| e.export.to_tbl().to_string()).collect()),
        ColSpec::new("desc".into(), "str".into(), TAG_STR, entries.iter().map(|e| e.desc.clone()).collect()),
    ];
    let sep_pairs = sep_pairs(sep);
    let row_count = entries.len() as u32;
    encode_payload(&constant.name, KIND_CONSTANT, schema_hash_constant(constant), &cols, &sep_pairs, row_count)
}

/// 编码整个项目的 bundle（节点名排序，保证字节稳定）。
pub fn encode_bundle(mut entries: Vec<(String, Vec<u8>)>, pool: Option<&BinPool>) -> Vec<u8> {
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let used: Vec<&PoolEntry> = if let Some(pool) = pool {
        let used = pool.used.borrow();
        let mut v: Vec<&PoolEntry> = pool
            .entries
            .iter()
            .filter(|e| used.contains(&e.type_str))
            .collect();
        v.sort_by(|a, b| a.type_str.cmp(&b.type_str));
        v
    } else {
        Vec::new()
    };
    let header = |pool_offsets: &[(u64, u64)], node_offsets: &[(u64, u64)]| -> Vec<u8> {
        let mut h = Vec::new();
        h.extend_from_slice(MAGIC);
        push_u16(&mut h, VERSION);
        push_u16(&mut h, KIND_BUNDLE);
        push_u32(&mut h, used.len() as u32);
        for (i, e) in used.iter().enumerate() {
            push_str(&mut h, &e.type_str);
            push_u32(&mut h, e.count);
            h.push(e.tag);
            push_u64(&mut h, pool_offsets[i].0);
            push_u64(&mut h, pool_offsets[i].1);
        }
        push_u16(&mut h, entries.len() as u16);
        for (i, (name, _)) in entries.iter().enumerate() {
            push_str(&mut h, name);
            push_u64(&mut h, node_offsets[i].0);
            push_u64(&mut h, node_offsets[i].1);
        }
        h
    };
    let zeros_pool: Vec<(u64, u64)> = vec![(0, 0); used.len()];
    let zeros_nodes: Vec<(u64, u64)> = vec![(0, 0); entries.len()];
    let mut cur = header(&zeros_pool, &zeros_nodes).len() as u64;
    let mut pool_offsets = Vec::with_capacity(used.len());
    for e in &used {
        pool_offsets.push((cur, e.block.len() as u64));
        cur += e.block.len() as u64;
    }
    let mut node_offsets = Vec::with_capacity(entries.len());
    for (_, payload) in &entries {
        node_offsets.push((cur, payload.len() as u64));
        cur += payload.len() as u64;
    }
    let mut out = header(&pool_offsets, &node_offsets);
    for e in &used {
        out.extend_from_slice(&e.block);
    }
    for (_, payload) in entries {
        out.extend_from_slice(&payload);
    }
    out
}
fn build_bin_pool(
    project: &Project,
    filter: &DataFilter,
    structs: &std::collections::HashSet<String>,
) -> BinPool {
    use std::collections::{BTreeMap, HashMap, HashSet};
    let sep = &project.schema.separators;
    // 先统计每个 (type, value) 出现在多少个列里；只池化跨列重复的值。
    let mut freq: BTreeMap<String, HashMap<String, u32>> = BTreeMap::new();
    for group in &project.groups {
        if !filter.matches_group(&group.name) {
            continue;
        }
        for table in &group.tables {
            if table.deleted || !filter.matches_node(&table.name) {
                continue;
            }
            for (ci, f) in table.schema.fields.iter().enumerate() {
                if !include_field(f, filter.bin_side) {
                    continue;
                }
                let ty = field_type_for(f, filter.bin_side);
                let mut seen = HashSet::new();
                for r in &table.records {
                    let v = r.get(ci).cloned().unwrap_or_default();
                    if seen.insert(v.clone()) {
                        *freq.entry(ty.clone()).or_default().entry(v).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    let mut entries = Vec::new();
    let mut by_type = HashMap::new();
    let mut value_ids = Vec::new();
    for (type_str, counts) in freq {
        let mut values = Vec::new();
        let mut ids = HashMap::new();
        for (value, count) in counts {
            if count >= 2 {
                let id = values.len() as u32;
                ids.insert(value.clone(), id);
                values.push(value);
            }
        }
        if values.is_empty() {
            continue;
        }
        let t = TblType::parse(&type_str);
        let logical_tag = tag_of_with_structs(t.as_ref(), Some(structs));
        let (tag, block) = encode_normal(t.as_ref(), logical_tag, &values, sep, Some(structs), BinLevel::Compact);
        by_type.insert(type_str.clone(), entries.len());
        entries.push(PoolEntry { type_str, count: values.len() as u32, tag, block });
        value_ids.push(ids);
    }
    BinPool { entries, by_type, value_ids, used: std::cell::RefCell::new(std::collections::HashSet::new()) }
}

fn collect_table_payloads(
    project: &Project,
    filter: &DataFilter,
    pool: Option<&BinPool>,
) -> Vec<(String, Vec<u8>)> {
    let sep = &project.schema.separators;
    let structs: std::collections::HashSet<String> = project
        .groups
        .iter()
        .flat_map(|g| g.structs.iter())
        .filter(|s| !s.deleted)
        .map(|s| s.name.clone())
        .collect();
    let mut entries = Vec::new();
    for group in &project.groups {
        if !filter.matches_group(&group.name) {
            continue;
        }
        for table in &group.tables {
            if table.deleted || !filter.matches_node(&table.name) {
                continue;
            }
            entries.push((table.name.clone(), encode_table_with_structs(table, sep, Some(&structs), filter.bin_side, pool, filter.bin_level)));
        }
        for constant in &group.constants {
            if constant.deleted || !filter.matches_node(&constant.name) {
                continue;
            }
            entries.push((constant.name.clone(), encode_constant_side(constant, sep, filter.bin_side)));
        }
    }
    entries
}

fn bin_parts_dir(project: &Project) -> std::path::PathBuf {
    bin_output_dir(project).join("parts")
}

fn bin_output_dir(project: &Project) -> std::path::PathBuf {
    let data_output = project
        .config
        .export
        .server
        .as_ref()
        .and_then(|s| s.data_output.as_deref())
        .unwrap_or("gen/server/data");
    project.export_root().join(data_output).join("bin")
}

/// 两种类型是否会产生**相同的列编码**（用于 `--bin-side all`）。
///
/// 原生数组和同层 List 的单元格表示、编码器、tag 完全一致，
/// 只有生成代码里的声明不同；因此不能按类型字符串判“异构”。
fn bin_encoding_signature(ty: &str) -> Option<String> {
    let t = TblType::parse(ty)?;
    let leaf = |p: Option<&TypeParam>| p.map(|p| p.type_string()).unwrap_or_default();
    Some(match t.paradigm {
        Paradigm::Array | Paradigm::List => format!("L1:{}", leaf(t.params.first())),
        Paradigm::Array2 | Paradigm::ListList => format!("L2:{}", leaf(t.params.first())),
        Paradigm::Array3 | Paradigm::ListListList => format!("L3:{}", leaf(t.params.first())),
        _ => t.to_type_string(),
    })
}

/// 单文件模式：整项目一个 `<data_output>/bin/config.bytes`。
fn ensure_all_side_supported(project: &Project, filter: &DataFilter) -> Result<()> {
    use crate::type_pair::Side;
    if filter.bin_side != BinSide::All {
        return Ok(());
    }
    for group in &project.groups {
        if !filter.matches_group(&group.name) { continue; }
        for table in &group.tables {
            if table.deleted || !filter.matches_node(&table.name) { continue; }
            for f in &table.schema.fields {
                if f.is_aux() || !f.is_dual() { continue; }
                if let (Some(c), Some(s)) = (f.type_for(Side::Client), f.type_for(Side::Server)) {
                    let same = match (bin_encoding_signature(&c), bin_encoding_signature(&s)) {
                        (Some(a), Some(b)) => a == b,
                        _ => c == s,
                    };
                    if !same {
                        anyhow::bail!("--bin-side all 不支持双端异构字段 {}（client/server 编码不同）；请分别导出 client / server", f.name);
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn export_all_bin(project: &Project, filter: &DataFilter) -> Result<ExportResult> {
    ensure_all_side_supported(project, filter)?;
    let output_dir = bin_output_dir(project);
    let structs: std::collections::HashSet<String> = project
        .groups
        .iter()
        .flat_map(|g| g.structs.iter())
        .filter(|s| !s.deleted)
        .map(|s| s.name.clone())
        .collect();
    let pool = build_bin_pool(project, filter, &structs);
    let entries = collect_table_payloads(project, filter, Some(&pool));
    let bundle = encode_bundle(entries, Some(&pool));
    write_bin_dir(&output_dir, vec![(output_dir.join(BUNDLE_FILE), bundle)])
}

/// 多文件模式：每节点一个 `<Node>.bytes`，内容与 bundle 里的单个 payload 完全一致。
pub fn export_all_bin_parts(project: &Project, filter: &DataFilter) -> Result<ExportResult> {
    ensure_all_side_supported(project, filter)?;
    let output_dir = bin_parts_dir(project);
    let files = collect_table_payloads(project, filter, None)
        .into_iter()
        .map(|(name, payload)| (output_dir.join(format!("{}.bytes", name)), payload))
        .collect();
    write_bin_dir(&output_dir, files)
}

/// 二进制目录同步：写 bundle 并清理不再生成的 `.bytes`（不碰其它扩展名）。
fn write_bin_dir(
    output_dir: &Path,
    files: Vec<(std::path::PathBuf, Vec<u8>)>,
) -> Result<ExportResult> {
    use std::collections::HashSet;

    let mut existing: HashSet<std::path::PathBuf> = HashSet::new();
    if output_dir.exists() {
        for e in std::fs::read_dir(output_dir)? {
            let p = e?.path();
            if p.is_file() && p.extension().map_or(false, |x| x.eq_ignore_ascii_case("bytes")) {
                existing.insert(p);
            }
        }
    }

    let mut result = ExportResult::default();
    for (path, bytes) in files {
        let existed = path.exists();
        std::fs::create_dir_all(path.parent().unwrap_or(output_dir))?;
        existing.remove(&path);
        let status = if existed && std::fs::read(&path).map(|old| old == bytes).unwrap_or(false) {
            FileStatus::Unchanged
        } else {
            std::fs::write(&path, &bytes)?;
            if existed { FileStatus::Modified } else { FileStatus::Added }
        };
        result.files.push(ExportFile { path: super::normalize_path(&path), status });
    }
    for stale in existing {
        if std::fs::remove_file(&stale).is_ok() {
            result.files.push(ExportFile {
                path: super::normalize_path(&stale),
                status: FileStatus::Deleted,
            });
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Export, FieldDef, TableSchema};

    fn table() -> Table {
        let fields = vec![
            FieldDef { name: "id".into(), desc: "ID".into(), tbl_type: "int".into(), export: Export::ClientServer , aux: None, source_col: None},
            FieldDef { name: "name".into(), desc: "名字".into(), tbl_type: "str".into(), export: Export::ClientServer , aux: None, source_col: None},
            FieldDef { name: "hp".into(), desc: "血量".into(), tbl_type: "long".into(), export: Export::ClientServer , aux: None, source_col: None},
            FieldDef { name: "ok".into(), desc: "".into(), tbl_type: "bool".into(), export: Export::ClientServer , aux: None, source_col: None},
            FieldDef { name: "tags".into(), desc: "".into(), tbl_type: "List<int>".into(), export: Export::ClientServer , aux: None, source_col: None},
        ];
        let records = vec![
            vec!["1".into(), "亚瑟".into(), "100".into(), "true".into(), "1;2".into()],
            vec!["2".into(), "".into(), "0".into(), "false".into(), "".into()],
        ];
        Table {
            name: "Hero".into(),
            original_name: "Hero".into(),
            path: Default::default(),
            schema: TableSchema { fields },
            records,
            dirty: false,
            deleted: false,
            original_records: Vec::new(),
            original_fields: Vec::new(),
            saved: true,
            fmt_ver: crate::tbl::DEFAULT_TBL_VERSION,
            display_field: None,
            original_display_field: None,
            rules: Vec::new(),
            original_rules: Vec::new(),
        }
    }

    fn u16_at(b: &[u8], p: &mut usize) -> u16 {
        let v = u16::from_le_bytes([b[*p], b[*p + 1]]);
        *p += 2;
        v
    }
    fn u32_at(b: &[u8], p: &mut usize) -> u32 {
        let v = u32::from_le_bytes(b[*p..*p + 4].try_into().unwrap());
        *p += 4;
        v
    }
    fn u64_at(b: &[u8], p: &mut usize) -> u64 {
        let v = u64::from_le_bytes(b[*p..*p + 8].try_into().unwrap());
        *p += 8;
        v
    }
    fn str_at(b: &[u8], p: &mut usize) -> String {
        let n = u16_at(b, p) as usize;
        let s = String::from_utf8(b[*p..*p + n].to_vec()).unwrap();
        *p += n;
        s
    }

    fn packed_at(b: &[u8], start: usize, width: usize, index: usize) -> i64 {
        let mut v = 0u64;
        for j in 0..width {
            let bit = index * width + j;
            if ((b[start + bit / 8] >> (bit % 8)) & 1) != 0 { v |= 1u64 << j; }
        }
        v as i64
    }

    fn decode_num1(b: &[u8], off: usize, width: usize, rows: usize, row: usize) -> String {
        let base = i64::from_le_bytes(b[off..off + 8].try_into().unwrap());
        let cw = b[off + 13] as usize;
        let counts_start = off + 14;
        let mut counts = Vec::with_capacity(rows);
        for i in 0..rows { counts.push(packed_at(b, counts_start, cw, i) as usize); }
        let packed_start = counts_start + (rows * cw + 7) / 8;
        let leaf: usize = counts[..row].iter().sum();
        (0..counts[row]).map(|i| (base + packed_at(b, packed_start, width, leaf + i)).to_string()).collect::<Vec<_>>().join(";")
    }

    fn decode_row_packed(b: &[u8], off: usize, row: usize) -> String {
        let base = i64::from_le_bytes(b[off..off + 8].try_into().unwrap());
        let width = b[off + 8] as usize;
        (base + packed_at(b, off + 9, width, row) + row as i64).to_string()
    }

    fn rle_values(b: &[u8], off: usize) -> Vec<i64> {
        let run = u32::from_le_bytes(b[off..off + 4].try_into().unwrap()) as usize;
        let vb = i64::from_le_bytes(b[off + 4..off + 12].try_into().unwrap());
        let vw = b[off + 12] as usize;
        let vstart = off + 13;
        let lstart = vstart + (run * vw + 7) / 8;
        let lb = u32::from_le_bytes(b[lstart..lstart + 4].try_into().unwrap());
        let lw = b[lstart + 4] as usize;
        let mut out = Vec::new();
        for i in 0..run {
            let v = vb + packed_at(b, vstart, vw, i);
            let n = lb + packed_at(b, lstart + 5, lw, i) as u32;
            for _ in 0..n { out.push(v); }
        }
        out
    }

    fn decode_row_rle(b: &[u8], off: usize, row: usize) -> String {
        (rle_values(b, off)[row] + row as i64).to_string()
    }

    /// 分层一维：flags | [索引流] | cell_count | dim | count_stream | pos_count | pos...
    fn decode_layered1(b: &[u8], off: usize, rows: usize, row: usize) -> String {
        let mut p = off;
        let flags = b[p]; p += 1;
        let mut cell = row;
        if flags & 1 != 0 {
            if b[p] == 0 {
                let w = b[p + 1] as usize;
                cell = packed_at(b, p + 2, w, row) as usize;
                p += 2 + (rows * w + 7) / 8;
            } else {
                cell = rle_values(b, p + 1)[row] as usize;
                let run = u32::from_le_bytes(b[p + 1..p + 5].try_into().unwrap()) as usize;
                let vw = b[p + 13] as usize;
                let lstart = p + 14 + (run * vw + 7) / 8;
                let lw = b[lstart + 4] as usize;
                p = lstart + 5 + (run * lw + 7) / 8;
            }
        }
        let cell_count = u32::from_le_bytes(b[p..p + 4].try_into().unwrap()) as usize; p += 4;
        assert_eq!(b[p], 1, "测试助手只解一维分层"); p += 1;
        let outer = read_counts(b, &mut p);
        assert_eq!(outer.len(), cell_count);
        assert_eq!(b[p], 1, "一维应只有一个位置流"); p += 1;
        let total: usize = outer.iter().map(|&n| n as usize).sum();
        let start: usize = outer[..cell].iter().map(|&n| n as usize).sum();
        let n = outer[cell] as usize;
        let vals = read_layered_position(b, &mut p, total);
        (0..n).map(|i| vals[start + i].to_string()).collect::<Vec<_>>().join(";")
    }

    fn trunc_shape(k: usize) -> (usize, usize) {
        if k <= 1 { return (0, 0); }
        let l = (usize::BITS - 1 - k.leading_zeros()) as usize;
        (l, (1 << (l + 1)) - k)
    }

    fn read_trunc_seq(b: &[u8], code_start: usize, n: usize, k: usize) -> Vec<usize> {
        let (l, th) = trunc_shape(k);
        let mut out = Vec::with_capacity(n);
        let mut bit = 0usize;
        for _ in 0..n {
            let mut v = 0usize;
            for _ in 0..l {
                v = (v << 1) | ((b[code_start + bit / 8] >> (bit % 8)) & 1) as usize;
                bit += 1;
            }
            if k > 1 && v >= th {
                v = ((v << 1) | ((b[code_start + bit / 8] >> (bit % 8)) & 1) as usize) - th;
                bit += 1;
            }
            out.push(v);
        }
        out
    }

    fn read_counts(b: &[u8], p: &mut usize) -> Vec<u32> {
        let n = u32::from_le_bytes(b[*p..*p + 4].try_into().unwrap()) as usize; *p += 4;
        let mode = b[*p]; *p += 1;
        if mode == 0 {
            let base = i64::from_le_bytes(b[*p..*p + 8].try_into().unwrap()); *p += 8;
            let w = b[*p] as usize; *p += 1;
            let bits = *p;
            let vals = (0..n).map(|i| (base + packed_at(b, bits, w, i)) as u32).collect();
            *p = bits + (n * w + 7) / 8;
            vals
        } else {
            let k = u32::from_le_bytes(b[*p..*p + 4].try_into().unwrap()) as usize; *p += 4;
            let base = i64::from_le_bytes(b[*p..*p + 8].try_into().unwrap()); *p += 8;
            let w = b[*p] as usize; *p += 1;
            let ds = *p;
            *p += (k * w + 7) / 8;
            let cps = (n + 63) / 64;
            *p += cps * 4;
            let code_start = *p;
            let ids = read_trunc_seq(b, code_start, n, k);
            *p = code_start + (read_trunc_bit_len(b, code_start, n, k) + 7) / 8;
            ids.iter().map(|&di| (base + packed_at(b, ds, w, di)) as u32).collect()
        }
    }

    fn read_trunc_bit_len(b: &[u8], code_start: usize, n: usize, k: usize) -> usize {
        let (l, th) = trunc_shape(k);
        let mut bit = 0usize;
        for _ in 0..n {
            let mut v = 0usize;
            for _ in 0..l {
                v = (v << 1) | ((b[code_start + bit / 8] >> (bit % 8)) & 1) as usize;
                bit += 1;
            }
            if k > 1 && v >= th { bit += 1; }
        }
        bit
    }

    fn read_layered_position(b: &[u8], p: &mut usize, total: usize) -> Vec<i64> {
        let mode = b[*p]; *p += 1;
        match mode {
            0 => {
                let base = i64::from_le_bytes(b[*p..*p + 8].try_into().unwrap()); *p += 8;
                let w = b[*p] as usize; *p += 1;
                let bits = *p;
                *p = bits + (total * w + 7) / 8;
                (0..total).map(|i| base + packed_at(b, bits, w, i)).collect()
            }
            1 | 4 => {
                let k = u32::from_le_bytes(b[*p..*p + 4].try_into().unwrap()) as usize; *p += 4;
                let base = i64::from_le_bytes(b[*p..*p + 8].try_into().unwrap()); *p += 8;
                let w = b[*p] as usize; *p += 1;
                let ds = *p;
                *p += (k * w + 7) / 8;
                let ids = if mode == 4 {
                    let iw = b[*p] as usize; *p += 1;
                    let ids = (0..total).map(|i| packed_at(b, *p, iw, i) as usize).collect::<Vec<_>>();
                    *p += (total * iw + 7) / 8;
                    ids
                } else {
                    let cps = (total + 63) / 64;
                    *p += cps * 4;
                    let code_start = *p;
                    let ids = read_trunc_seq(b, code_start, total, k);
                    *p = code_start + (read_trunc_bit_len(b, code_start, total, k) + 7) / 8;
                    ids
                };
                ids.iter().map(|&di| base + packed_at(b, ds, w, di)).collect()
            }
            2 => {
                let first = i64::from_le_bytes(b[*p..*p + 8].try_into().unwrap()); *p += 8;
                let db = i64::from_le_bytes(b[*p..*p + 8].try_into().unwrap()); *p += 8;
                let w = b[*p] as usize; *p += 1;
                let bits = *p;
                let n = total.saturating_sub(1);
                *p = bits + (n * w + 7) / 8;
                let mut vals = Vec::with_capacity(total);
                let mut prev = first;
                vals.push(prev);
                for i in 0..n {
                    let z = db + packed_at(b, bits, w, i);
                    prev += ((z as u64) >> 1) as i64 ^ -((z & 1) as i64);
                    vals.push(prev);
                }
                vals
            }
            _ => {
                let first = i64::from_le_bytes(b[*p..*p + 8].try_into().unwrap()); *p += 8;
                let k = u32::from_le_bytes(b[*p..*p + 4].try_into().unwrap()) as usize; *p += 4;
                let db = i64::from_le_bytes(b[*p..*p + 8].try_into().unwrap()); *p += 8;
                let w = b[*p] as usize; *p += 1;
                let ds = *p;
                *p += (k * w + 7) / 8;
                let n = total.saturating_sub(1);
                let ids = if mode == 5 {
                    let iw = b[*p] as usize; *p += 1;
                    let ids = (0..n).map(|i| packed_at(b, *p, iw, i) as usize).collect::<Vec<_>>();
                    *p += (n * iw + 7) / 8;
                    ids
                } else {
                    let cps = (n + 63) / 64;
                    *p += cps * 4;
                    let code_start = *p;
                    let ids = read_trunc_seq(b, code_start, n, k);
                    *p = code_start + (read_trunc_bit_len(b, code_start, n, k) + 7) / 8;
                    ids
                };
                let mut vals = Vec::with_capacity(total);
                let mut prev = first;
                vals.push(prev);
                for &di in &ids {
                    let z = db + packed_at(b, ds, w, di);
                    prev += ((z as u64) >> 1) as i64 ^ -((z & 1) as i64);
                    vals.push(prev);
                }
                vals
            }
        }
    }

    fn decode_num2(b: &[u8], off: usize, width: usize, rows: usize, row: usize) -> String {
        let base = i64::from_le_bytes(b[off..off + 8].try_into().unwrap());
        let cw = b[off + 13] as usize;
        let counts_start = off + 14;
        let mut ci = 0usize;
        let mut shapes = Vec::with_capacity(rows);
        let mut leaf = 0usize;
        for r in 0..rows {
            let oc = packed_at(b, counts_start, cw, ci) as usize; ci += 1;
            let mut inner = Vec::with_capacity(oc);
            for _ in 0..oc {
                let ic = packed_at(b, counts_start, cw, ci) as usize; ci += 1;
                inner.push(ic);
            }
            if r < row { leaf += inner.iter().sum::<usize>(); }
            shapes.push(inner);
        }
        let packed_start = counts_start + (ci * cw + 7) / 8;
        let mut idx = leaf;
        shapes[row].iter().map(|n| {
            let s = (0..*n).map(|_| { let v = base + packed_at(b, packed_start, width, idx); idx += 1; v.to_string() }).collect::<Vec<_>>().join(",");
            s
        }).collect::<Vec<_>>().join(";")
    }

    /// 解析单节点 payload，返回 (kind, hash, 列名, 原始值)。
    fn decode(payload: &[u8]) -> (u16, u64, Vec<String>, Vec<Vec<String>>) {
        assert_eq!(&payload[0..4], MAGIC);
        let mut p = 4;
        let _ver = u16_at(payload, &mut p);
        let kind = u16_at(payload, &mut p);
        let cols = u16_at(payload, &mut p) as usize;
        let rows = u32_at(payload, &mut p) as usize;
        let hash = u64_at(payload, &mut p);
        let sep_n = u16_at(payload, &mut p) as usize;
        for _ in 0..sep_n {
            let _ = str_at(payload, &mut p);
            let _ = str_at(payload, &mut p);
        }
        let mut names = Vec::new();
        let mut meta = Vec::new();
        for _ in 0..cols {
            let name = str_at(payload, &mut p);
            let _ty = str_at(payload, &mut p);
            let tag = payload[p];
            p += 1;
            let off = u64_at(payload, &mut p) as usize;
            let _len = u64_at(payload, &mut p) as usize;
            names.push(name);
            meta.push((tag, off));
        }
        let mut out = vec![vec![String::new(); cols]; rows];
        for (ci, (tag, off)) in meta.iter().enumerate() {
            let off = *off;
            for r in 0..rows {
                out[r][ci] = match tag {
                    &TAG_I32 => i32::from_le_bytes(payload[off + r * 4..off + r * 4 + 4].try_into().unwrap()).to_string(),
                    &TAG_I64 => i64::from_le_bytes(payload[off + r * 8..off + r * 8 + 8].try_into().unwrap()).to_string(),
                    &TAG_BOOL => (payload[off + r] != 0).to_string(),
                    &TAG_NUM1_I32 | &TAG_NUM1_I64 => decode_num1(payload, off, payload[off + 8] as usize, rows, r),
                    &TAG_NUM2_I32 | &TAG_NUM2_I64 => decode_num2(payload, off, payload[off + 8] as usize, rows, r),
                    &TAG_LAYERED => decode_layered1(payload, off, rows, r),
                    &TAG_I32_ROW_PACKED | &TAG_I64_ROW_PACKED => decode_row_packed(payload, off, r),
                    &TAG_I32_ROW_RLE | &TAG_I64_ROW_RLE => decode_row_rle(payload, off, r),
                    &TAG_MAP_LIST_NUM => {
                        let kb = i64::from_le_bytes(payload[off..off + 8].try_into().unwrap());
                        let kw = payload[off + 8] as usize;
                        let vb = i64::from_le_bytes(payload[off + 9..off + 17].try_into().unwrap());
                        let vw = payload[off + 17] as usize;
                        let mut p = off + 22;
                        let mut key_leaf = 0usize;
                        let mut val_leaf = 0usize;
                        let mut counts = Vec::new();
                        for rr in 0..rows {
                            let ec = u32::from_le_bytes(payload[p..p + 4].try_into().unwrap()) as usize; p += 4;
                            let mut row_counts = Vec::with_capacity(ec);
                            for _ in 0..ec {
                                let ic = u32::from_le_bytes(payload[p..p + 4].try_into().unwrap()) as usize; p += 4;
                                row_counts.push(ic);
                            }
                            if rr < r { key_leaf += ec; val_leaf += row_counts.iter().sum::<usize>(); }
                            else if rr == r { counts = row_counts; }
                        }
                        let key_start = p;
                        let val_start = key_start + (counts.len() * kw + 7) / 8;
                        let mut out = Vec::new();
                        for (e, n) in counts.iter().enumerate() {
                            let k = kb + packed_at(payload, key_start, kw, key_leaf + e);
                            let vals: Vec<String> = (0..*n).map(|i| (vb + packed_at(payload, val_start, vw, val_leaf + i)).to_string()).collect();
                            out.push(format!("{}:{}", k, vals.join(",")));
                            val_leaf += *n;
                        }
                        out.join(";")
                    }
                    &TAG_STR_FRONT => {
                        let pw = payload[off] as usize;
                        let pbits = off + 1;
                        let sstart = pbits + (rows * pw + 7) / 8;
                        let sw = payload[sstart] as usize;
                        let sbits = sstart + 1;
                        let blob = sbits + (rows * sw + 7) / 8;
                        let mut cur = String::new();
                        let mut pos = 0usize;
                        for i in 0..=r {
                            let pre = packed_at(payload, pbits, pw, i) as usize;
                            let slen = packed_at(payload, sbits, sw, i) as usize;
                            let mut bytes = cur.as_bytes()[..pre].to_vec();
                            bytes.extend_from_slice(&payload[blob + pos..blob + pos + slen]);
                            cur = String::from_utf8(bytes).unwrap();
                            pos += slen;
                        }
                        cur
                    }
                    &TAG_STR_PACKED => {
                        let n = u32::from_le_bytes(payload[off..off + 4].try_into().unwrap()) as usize;
                        let width = payload[off + 4] as usize;
                        let bits_start = off + 5;
                        let blob = bits_start + (n * width + 7) / 8;
                        let mut start = 0usize;
                        for i in 0..r {
                            start += packed_at(payload, bits_start, width, i) as usize;
                        }
                        let len = packed_at(payload, bits_start, width, r) as usize;
                        String::from_utf8(payload[blob + start..blob + start + len].to_vec()).unwrap()
                    }
                    &TAG_I32_PACKED | &TAG_I64_PACKED | &TAG_BOOL_PACKED => {
                        let base = i64::from_le_bytes(payload[off..off + 8].try_into().unwrap());
                        let width = payload[off + 8] as usize;
                        let mut v: u64 = 0;
                        for j in 0..width {
                            let b = r * width + j;
                            if ((payload[off + 9 + b / 8] >> (b % 8)) & 1) != 0 { v |= 1u64 << j; }
                        }
                        if *tag == TAG_BOOL_PACKED {
                            (base + v as i64 != 0).to_string()
                        } else {
                            (base + v as i64).to_string()
                        }
                    }
                    _ => {
                        let blob = off + (rows + 1) * 4;
                        let s = u32::from_le_bytes(payload[off + r * 4..off + r * 4 + 4].try_into().unwrap()) as usize;
                        let e = u32::from_le_bytes(payload[off + (r + 1) * 4..off + (r + 1) * 4 + 4].try_into().unwrap()) as usize;
                        String::from_utf8(payload[blob + s..blob + e].to_vec()).unwrap()
                    }
                };
            }
        }
        (kind, hash, names, out)
    }

    /// 只取所有列的数据区（header 里的 type 字符串 / hash 不同不影响比较）。
    fn data_region(payload: &[u8]) -> &[u8] {
        let mut p = 4;
        p += 2 + 2;
        let cols = u16_at(payload, &mut p) as usize;
        let _rows = u32_at(payload, &mut p);
        let _hash = u64_at(payload, &mut p);
        let sep_n = u16_at(payload, &mut p) as usize;
        for _ in 0..sep_n {
            let _ = str_at(payload, &mut p);
            let _ = str_at(payload, &mut p);
        }
        let mut start = usize::MAX;
        let mut end = 0usize;
        for _ in 0..cols {
            let _ = str_at(payload, &mut p);
            let _ = str_at(payload, &mut p);
            p += 1;
            let off = u64_at(payload, &mut p) as usize;
            let len = u64_at(payload, &mut p) as usize;
            start = start.min(off);
            end = end.max(off + len);
        }
        &payload[start..end]
    }

    fn tags(payload: &[u8]) -> Vec<u8> {
        let mut p = 4;
        let _ver = u16_at(payload, &mut p);
        let _kind = u16_at(payload, &mut p);
        let cols = u16_at(payload, &mut p) as usize;
        let _rows = u32_at(payload, &mut p);
        let _hash = u64_at(payload, &mut p);
        let sep_n = u16_at(payload, &mut p) as usize;
        for _ in 0..sep_n {
            let _ = str_at(payload, &mut p);
            let _ = str_at(payload, &mut p);
        }
        let mut out = Vec::new();
        for _ in 0..cols {
            let _ = str_at(payload, &mut p);
            let _ = str_at(payload, &mut p);
            out.push(payload[p]);
            p += 1;
            let _ = u64_at(payload, &mut p);
            let _ = u64_at(payload, &mut p);
        }
        out
    }

    #[test]
    fn bitpacks_small_numeric_columns() {
        let mut t = table();
        t.records = (0..200)
            .map(|i| vec![format!("{}", (i * 7) % 200 + 1), format!("x{}", i), format!("{}", i % 3), (if i % 2 == 0 { "true" } else { "false" }).into(), format!("{}", i + 1)])
            .collect();
        let sep = SeparatorsSection::default();
        let bytes = encode_table(&t, &sep);
        let tags = tags(&bytes);
        assert_eq!(tags[0], TAG_I32_PACKED, "非单调 id 应按位宽打包");
        assert_eq!(tags[2], TAG_I64_PACKED, "hp 应按位宽打包");
        assert_eq!(tags[3], TAG_BOOL_PACKED, "bool 应按位打包");
        assert_eq!(tags[4], TAG_LAYERED, "唯一 tags 走分层编码");
        let (_, _, names, rows) = decode(&bytes);
        assert_eq!(names, vec!["id", "name", "hp", "ok", "tags"]);
        assert_eq!(rows[0], vec!["1", "x0", "0", "true", "1"]);
        assert_eq!(rows[199], vec!["194", "x199", "1", "false", "200"]);
    }

    #[test]
    fn compresses_numeric_composites() {
        let mut t = table();
        let mut push = |name: &str, ty: &str| {
            t.schema.fields.push(crate::model::FieldDef {
                name: name.into(), desc: String::new(), tbl_type: ty.into(),
                export: Export::ClientServer, aux: None, source_col: None,
            });
        };
        push("nums", "List<int>");
        push("matrix", "List<List<int>>");
        push("map_list", "Map<int,List<int>>");
        t.records[0].extend(["1;2;3".into(), "1,2;3,4".into(), "1:1,2;2:3".into()]);
        t.records[1].extend(["4;5".into(), "5,6".into(), "3:7;4:8,9".into()]);
        let sep = SeparatorsSection::default();
        let tags = tags(&encode_table(&t, &sep));
        assert_eq!(tags[5], TAG_NUM1_I32);
        assert_eq!(tags[6], TAG_NUM2_I32);
        assert_eq!(tags[7], TAG_MAP_LIST_NUM);
    }

    #[test]
    fn arrays_share_list_encoding() {
        let mut t = table();
        let mut push = |name: &str, ty: &str| {
            t.schema.fields.push(crate::model::FieldDef {
                name: name.into(), desc: String::new(), tbl_type: ty.into(),
                export: Export::ClientServer, aux: None, source_col: None,
            });
        };
        push("nums", "int[]");
        push("matrix", "int[][]");
        push("cube", "int[][][]");
        t.records[0].extend(["1;2;3".into(), "1,2;3,4".into(), "1,2:3,4;5,6:7,8".into()]);
        t.records[1].extend(["4;5".into(), "5,6".into(), "1,2:3,4".into()]);
        let sep = SeparatorsSection::default();
        let bytes = encode_table(&t, &sep);
        let arr_tags = tags(&bytes);
        // 与同层 List 完全相同的编码/tag。
        assert_eq!(arr_tags[5], TAG_NUM1_I32);
        assert_eq!(arr_tags[6], TAG_NUM2_I32);
        assert!(
            matches!(arr_tags[7], TAG_INT3_I32 | TAG_INT3_SHAPE_POS_I32 | TAG_LAYERED),
            "三维数组应复用整数三层编码，实际 tag={}", arr_tags[7]
        );

        // 同一份数据，数组列与同层 List 列生成**逐字节相同**的 payload。
        let mut listed = t.clone();
        listed.schema.fields[5].tbl_type = "List<int>".into();
        listed.schema.fields[6].tbl_type = "List<List<int>>".into();
        listed.schema.fields[7].tbl_type = "List<List<List<int>>>".into();
        let arr_bytes = encode_table(&t, &sep);
        let list_bytes = encode_table(&listed, &sep);
        assert_eq!(tags(&arr_bytes), tags(&list_bytes), "数组与同层 List 的 tag 必须一致");
        assert_eq!(data_region(&arr_bytes), data_region(&list_bytes), "数组与同层 List 的数据区必须逐字节一致");
    }

    #[test]
    fn bin_encoding_signature_treats_arrays_and_lists_as_equivalent() {
        assert_eq!(bin_encoding_signature("int[]"), bin_encoding_signature("List<int>"));
        assert_eq!(bin_encoding_signature("int[][]"), bin_encoding_signature("List<List<int>>"));
        assert_eq!(bin_encoding_signature("int[][][]"), bin_encoding_signature("List<List<List<int>>>"));
        assert_ne!(bin_encoding_signature("int[]"), bin_encoding_signature("int[][]"));
        assert_ne!(bin_encoding_signature("int[]"), bin_encoding_signature("long[]"));
    }

    #[test]
    fn client_side_omits_server_columns() {
        let mut t = table();
        t.schema.fields[0].export = Export::ClientServer;
        t.schema.fields[1].export = Export::ClientOnly;
        t.schema.fields[2].export = Export::ServerOnly;
        t.schema.fields[3].export = Export::ClientServer;
        t.schema.fields[4].export = Export::None;
        let sep = SeparatorsSection::default();
        let bytes = encode_table_with_structs(&t, &sep, None, BinSide::Client, None, BinLevel::Compact);
        let (_, hash, names, _) = decode(&bytes);
        assert_eq!(names, vec!["id", "name", "ok"]);
        assert_eq!(hash, schema_hash_table_with_structs_side(&t, None, BinSide::Client));
        let server = encode_table_with_structs(&t, &sep, None, BinSide::Server, None, BinLevel::Compact);
        let (_, _, names, _) = decode(&server);
        assert_eq!(names, vec!["id", "hp", "ok"]);
    }

    #[test]
    fn skips_none_export_columns() {
        let mut t = table();
        // table() 的列：id / name / hp / ok / tags
        t.schema.fields[4].export = Export::None;
        let sep = SeparatorsSection::default();
        let bytes = encode_table(&t, &sep);
        let (_, hash, names, rows) = decode(&bytes);
        assert_eq!(names, vec!["id", "name", "hp", "ok"]);
        assert_eq!(hash, schema_hash_table(&t));
        assert_eq!(rows[0], vec!["1", "亚瑟", "100", "true"]);
    }

    #[test]
    fn date_uses_i64_tag() {
        assert_eq!(tag_of(TblType::parse("date").as_ref()), TAG_I64);
    }

    #[test]
    fn encodes_table_payload() {
        let t = table();
        let sep = SeparatorsSection::default();
        let bytes = encode_table(&t, &sep);
        let (kind, hash, names, rows) = decode(&bytes);
        assert_eq!(kind, KIND_TABLE);
        assert_eq!(hash, schema_hash_table(&t));
        assert_eq!(names, vec!["id", "name", "hp", "ok", "tags"]);
        assert_eq!(rows[0], vec!["1", "亚瑟", "100", "true", "1;2"]);
        assert_eq!(rows[1], vec!["2", "", "0", "false", ""]);
    }

    #[test]
    fn bundle_offsets_are_slices_of_payloads() {
        let t = table();
        let sep = SeparatorsSection::default();
        let a = encode_table(&t, &sep);
        let mut t2 = t.clone();
        t2.name = "Other".into();
        let b = encode_table(&t2, &sep);
        let bundle = encode_bundle(vec![("Hero".into(), a.clone()), ("Other".into(), b.clone())], None);
        assert_eq!(&bundle[0..4], MAGIC);
        let mut p = 4;
        assert_eq!(u16_at(&bundle, &mut p), VERSION);
        assert_eq!(u16_at(&bundle, &mut p), KIND_BUNDLE);
        assert_eq!(u32_at(&bundle, &mut p), 0);
        assert_eq!(u16_at(&bundle, &mut p), 2);
        let mut entries = Vec::new();
        for _ in 0..2 {
            let name = str_at(&bundle, &mut p);
            let off = u64_at(&bundle, &mut p) as usize;
            let len = u64_at(&bundle, &mut p) as usize;
            entries.push((name, off, len));
        }
        for (name, off, len) in entries {
            let payload = &bundle[off..off + len];
            let (_, _, _, rows) = decode(payload);
            assert_eq!(rows[0][0], "1");
            assert_eq!(rows[0][1], "亚瑟");
            let _ = name;
        }
    }

    #[test]
    fn encodes_constant_payload() {
        use crate::model::ConstEntry;
        let c = Constant {
            name: "AllTypes".into(),
            original_name: "AllTypes".into(),
            path: Default::default(),
            entries: vec![
                ConstEntry { name: "c_list".into(), tbl_type: "List<int>".into(), value: "1;2".into(), export: Export::ClientServer, desc: "列表".into() },
                ConstEntry { name: "c_map".into(), tbl_type: "Map<str,int>".into(), value: "hp:1".into(), export: Export::ClientServer, desc: "".into() },
            ],
            dirty: false,
            deleted: false,
            original_entries: Vec::new(),
            saved: true,
        };
        let sep = SeparatorsSection::default();
        let bytes = encode_constant(&c, &sep);
        let (kind, hash, names, rows) = decode(&bytes);
        assert_eq!(kind, KIND_CONSTANT);
        assert_eq!(hash, schema_hash_constant(&c));
        assert_eq!(names, CONST_COLS.to_vec());
        assert_eq!(rows[0], vec!["c_list", "List<int>", "1;2", "cs", "列表"]);
        assert_eq!(rows[1][2], "hp:1");
    }

    #[test]
    fn numeric_containers_use_compact_tags() {
        let sep = SeparatorsSection::default();
        let set = TblType::parse("Set<int>").unwrap();
        assert_eq!(encode_num1(&set, &["3;1;2".into()], &sep.set).unwrap().0, TAG_NUM1_I32);
        let lt = TblType::parse("List<Tuple2<int,long>>").unwrap();
        assert_eq!(
            encode_list_tuple(&lt, 2, &["1,2;3,4".into()], &sep.list_tuple2.list, &sep.list_tuple2.tuple).unwrap().0,
            TAG_NUM1_I64
        );
        let tup = TblType::parse("Tuple3<int,int,bool>").unwrap();
        assert_eq!(encode_tuple(&tup, 3, &["1,2,true".into()], &sep.tuple3).unwrap().0, TAG_TUPLE_NUM_I32);
        let map = TblType::parse("Map<int,int>").unwrap();
        assert_eq!(encode_map_num(&map, &["1:10".into()], &sep.map.entry, &sep.map.kv, None).unwrap().0, TAG_MAP_NUM);
        let mt = TblType::parse("Map<int,Tuple2<int,int>>").unwrap();
        assert_eq!(
            encode_map_num(&mt, &["1:10,11".into()], &sep.map_tuple2.entry, &sep.map_tuple2.kv, Some(&sep.map_tuple2.tuple)).unwrap().0,
            TAG_MAP_NUM
        );
        let lm = TblType::parse("List<Map<int,int>>").unwrap();
        assert_eq!(encode_list_map(&lm, &["1:2".into()], &sep.list_map).unwrap().0, TAG_LIST_MAP_NUM);
        let mm = TblType::parse("Map<int,Map<int,int>>").unwrap();
        assert_eq!(encode_map_map(&mm, &["1:2=3".into()], &sep.map_map).unwrap().0, TAG_MAP_MAP_NUM);
    }

    #[test]
    fn future_types_fall_back_to_raw_without_breaking() {
        let sep = SeparatorsSection::default();
        // 未来新增的复合类型如果 TblType 不认识：tag_of 退回 TAG_STR，正常编码退回原文本。
        assert!(TblType::parse("FutureBox<int>").is_none());
        assert_eq!(tag_of(None), TAG_STR);
        let spec = ColSpec::new_typed(
            "future".into(),
            "FutureBox<int>".into(),
            TAG_STR,
            vec!["a|b".into(), "a|b".into(), "c".into()],
            &sep,
            None,
            None,
            BinLevel::Compact,
        );
        assert!(matches!(spec.tag, TAG_STR | TAG_STR_PACKED | TAG_STR_FRONT | TAG_DEDUP), "future type 应走 raw/去重，而不是未知 tag: {}", spec.tag);
        let (tag, block) = encode_normal(None, TAG_STR, &["x".into(), "y".into()], &sep, None, BinLevel::Compact);
        assert!(matches!(tag, TAG_STR | TAG_STR_PACKED | TAG_STR_FRONT), "unknown type 不应 panic");
        assert!(!block.is_empty());
    }

    #[test]
    fn dedup_delta_and_rle_modes() {
        let mut t = table();
        t.records = (0..100)
            .map(|i| {
                let tier = if i < 50 { "1" } else { "2" };
                vec![format!("{}", 1000 + i), tier.into(), "1".into(), "true".into(), "".into()]
            })
            .collect();
        let sep = SeparatorsSection::default();
        let bytes = encode_table(&t, &sep);
        let tags = tags(&bytes);
        assert!(tags[0] == TAG_I32_ROW_RLE || tags[0] == TAG_I32_ROW_PACKED, "连续 id 应走行偏移编码");
        assert_eq!(tags[1], TAG_DEDUP, "重复 name 应走去重");
        assert_eq!(tags[3], TAG_DEDUP, "重复 bool 应走去重");
        assert!(tags[4] == TAG_LAYERED || tags[4] == TAG_NUM1_I32, "全空列表走分层或普通编码");
        assert!(tags[2] == TAG_I64_RLE || tags[2] == TAG_I64_PACKED, "重复 hp 应走 RLE 或 bitpack");
    }
}
