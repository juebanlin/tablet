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
pub const VERSION: u16 = 2;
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

    /// 表列：优先把三层数值数组编码为形状 + bitpack 叶子。
    fn new_typed(
        name: String,
        type_str: String,
        logical_tag: u8,
        values: Vec<String>,
        sep: &SeparatorsSection,
        structs: Option<&std::collections::HashSet<String>>,
    ) -> Self {
        if let Some(t) = TblType::parse(&type_str) {
            if !has_struct_target(&t, structs) {
                let encoded = match t.paradigm {
                    Paradigm::List => encode_num1(&t, &values, &sep.list),
                    Paradigm::Set => encode_num1(&t, &values, &sep.set),
                    Paradigm::Tuple2 => encode_tuple(&t, 2, &values, &sep.tuple2),
                    Paradigm::Tuple3 => encode_tuple(&t, 3, &values, &sep.tuple3),
                    Paradigm::Tuple4 => encode_tuple(&t, 4, &values, &sep.tuple4),
                    Paradigm::ListTuple2 => encode_list_tuple(&t, 2, &values, &sep.list_tuple2.list, &sep.list_tuple2.tuple),
                    Paradigm::ListTuple3 => encode_list_tuple(&t, 3, &values, &sep.list_tuple3.list, &sep.list_tuple3.tuple),
                    Paradigm::ListTuple4 => encode_list_tuple(&t, 4, &values, &sep.list_tuple4.list, &sep.list_tuple4.tuple),
                    Paradigm::ListList => encode_num2(&t, &values, sep),
                    Paradigm::ListListList => encode_int3(&t, &values, sep),
                    Paradigm::Map => encode_map_num(&t, &values, &sep.map.entry, &sep.map.kv, None),
                    Paradigm::MapTuple2 => encode_map_num(&t, &values, &sep.map_tuple2.entry, &sep.map_tuple2.kv, Some(&sep.map_tuple2.tuple)),
                    Paradigm::MapTuple3 => encode_map_num(&t, &values, &sep.map_tuple3.entry, &sep.map_tuple3.kv, Some(&sep.map_tuple3.tuple)),
                    Paradigm::MapTuple4 => encode_map_num(&t, &values, &sep.map_tuple4.entry, &sep.map_tuple4.kv, Some(&sep.map_tuple4.tuple)),
                    Paradigm::MapList => encode_map_list(&t, &values, sep),
                    Paradigm::ListMap => encode_list_map(&t, &values, &sep.list_map),
                    Paradigm::MapMap => encode_map_map(&t, &values, &sep.map_map),
                    _ => None,
                };
                if let Some((tag, block)) = encoded {
                    return Self { name, type_str, tag, block };
                }
            }
        }
        Self::new(name, type_str, logical_tag, values)
    }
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
    let mut out = Vec::new();
    out.extend_from_slice(&ob.to_le_bytes()); out.push(ow);
    out.extend_from_slice(&ib.to_le_bytes()); out.push(iw);
    out.extend_from_slice(&vb.to_le_bytes()); out.push(vw);
    for n in &counts { out.extend_from_slice(&n.to_le_bytes()); }
    out.extend_from_slice(&obits);
    out.extend_from_slice(&ibits);
    out.extend_from_slice(&vbits);
    Some((TAG_MAP_MAP_NUM, out))
}

/// 两列 bitpack 流：keyBase|keyWidth|valBase|valWidth|counts...|keys|vals。
fn pack_two_streams(keys: &[i64], vals: &[i64], counts: &[u32]) -> Vec<u8> {
    let (kb, kw, kbits) = pack_stream(keys);
    let (vb, vw, vbits) = pack_stream(vals);
    let mut out = Vec::new();
    out.extend_from_slice(&kb.to_le_bytes()); out.push(kw);
    out.extend_from_slice(&vb.to_le_bytes()); out.push(vw);
    for n in counts { out.extend_from_slice(&n.to_le_bytes()); }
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
    let mut out = Vec::new();
    out.extend_from_slice(&kb.to_le_bytes());
    out.push(kw);
    out.extend_from_slice(&vb.to_le_bytes());
    out.push(vw);
    out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
    for n in &counts { out.extend_from_slice(&n.to_le_bytes()); }
    out.extend_from_slice(&kbits);
    out.extend_from_slice(&vbits);
    Some((TAG_MAP_LIST_NUM, out))
}

fn pack_flat_leaves(leaves: &[i64], counts: &[u32]) -> Vec<u8> {
    let (base, width, bits) = pack_stream(leaves);
    let mut out = Vec::new();
    out.extend_from_slice(&base.to_le_bytes());
    out.push(width);
    out.extend_from_slice(&(leaves.len() as u32).to_le_bytes());
    for n in counts { out.extend_from_slice(&n.to_le_bytes()); }
    out.extend_from_slice(&bits);
    out
}

fn pack_stream(values: &[i64]) -> (i64, u8, Vec<u8>) {
    let min = values.iter().copied().min().unwrap_or(0);
    let max = values.iter().copied().max().unwrap_or(0);
    let width = bits_needed((max as i128) - (min as i128));
    let deltas: Vec<u64> = values.iter().map(|v| (v - min) as u64).collect();
    (min, width, pack_bits(&deltas, width))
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
    let mut out = Vec::new();
    out.extend_from_slice(&min.to_le_bytes());
    out.push(width);
    out.extend_from_slice(&(leaves.len() as u32).to_le_bytes());
    for n in shape { out.extend_from_slice(&n.to_le_bytes()); }
    let deltas: Vec<u64> = leaves.iter().map(|v| (v - min) as u64).collect();
    out.extend_from_slice(&pack_bits(&deltas, width));
    Some((leaf_tag, out))
}

/// 尝试 bitpack；只有实际更省字节时采用。格式：base i64 + bit_width u8 + packed。
fn encode_column(tag: u8, values: &[String]) -> (u8, Vec<u8>) {
    match tag {
        TAG_I32 => {
            if let Some(block) = pack_int(values, 32, 4) {
                return (TAG_I32_PACKED, block);
            }
        }
        TAG_I64 => {
            if let Some(block) = pack_int(values, 64, 8) {
                return (TAG_I64_PACKED, block);
            }
        }
        TAG_BOOL => {
            let packed = pack_bool(values);
            if packed.len() < values.len() {
                return (TAG_BOOL_PACKED, packed);
            }
        }
        _ => {}
    }
    (tag, raw_block(tag, values))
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
    out.extend_from_slice(&pack_bits(&nums.iter().map(|n| (n - min) as u64).collect::<Vec<_>>(), width));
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
        push_str(&mut buf, &f.tbl_type);
        // schema hash 用逻辑 tag；bitpack 只是存储编码，不改变 schema。
        buf.push(tag_of_with_structs(TblType::parse(&f.tbl_type).as_ref(), structs));
    }
    fnv1a64(&buf)
}

/// BIN 是否包含该表列。id 是客户端字典 key，即使标了 s 也要保留。
fn include_field(f: &crate::model::FieldDef, side: BinSide) -> bool {
    if f.is_aux() { return false; }
    if f.name == "id" { return true; }
    side.includes(&f.export)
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
        let Some(t) = TblType::parse(&f.tbl_type) else { continue };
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
    encode_table_with_structs(table, sep, None, BinSide::All)
}

fn encode_table_with_structs(
    table: &Table,
    sep: &SeparatorsSection,
    structs: Option<&std::collections::HashSet<String>>,
    side: BinSide,
) -> Vec<u8> {
    let cols: Vec<ColSpec> = table
        .schema
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| include_field(f, side))
        .map(|(ci, f)| ColSpec::new_typed(
            f.name.clone(),
            f.tbl_type.clone(),
            tag_of_with_structs(TblType::parse(&f.tbl_type).as_ref(), structs),
            table.records.iter().map(|r| r.get(ci).cloned().unwrap_or_default()).collect(),
            sep,
            structs,
        ))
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
pub fn encode_bundle(mut entries: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let header = |offsets: &[(u64, u64)]| -> Vec<u8> {
        let mut h = Vec::new();
        h.extend_from_slice(MAGIC);
        push_u16(&mut h, VERSION);
        push_u16(&mut h, KIND_BUNDLE);
        push_u16(&mut h, entries.len() as u16);
        for (i, (name, _)) in entries.iter().enumerate() {
            push_str(&mut h, name);
            push_u64(&mut h, offsets[i].0);
            push_u64(&mut h, offsets[i].1);
        }
        h
    };
    let zeros: Vec<(u64, u64)> = vec![(0, 0); entries.len()];
    let mut cur = header(&zeros).len() as u64;
    let mut offsets = Vec::with_capacity(entries.len());
    for (_, payload) in &entries {
        offsets.push((cur, payload.len() as u64));
        cur += payload.len() as u64;
    }
    let mut out = header(&offsets);
    for (_, payload) in entries {
        out.extend_from_slice(&payload);
    }
    out
}

fn collect_table_payloads(
    project: &Project,
    filter: &DataFilter,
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
            entries.push((table.name.clone(), encode_table_with_structs(table, sep, Some(&structs), filter.bin_side)));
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

/// 单文件模式：整项目一个 `<data_output>/bin/config.bytes`。
pub fn export_all_bin(project: &Project, filter: &DataFilter) -> Result<ExportResult> {
    let output_dir = bin_output_dir(project);
    let bundle = encode_bundle(collect_table_payloads(project, filter));
    write_bin_dir(&output_dir, vec![(output_dir.join(BUNDLE_FILE), bundle)])
}

/// 多文件模式：每节点一个 `<Node>.bytes`，内容与 bundle 里的单个 payload 完全一致。
pub fn export_all_bin_parts(project: &Project, filter: &DataFilter) -> Result<ExportResult> {
    let output_dir = bin_parts_dir(project);
    let files = collect_table_payloads(project, filter)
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
        let mut p = off + 13;
        let mut counts = Vec::with_capacity(rows);
        for _ in 0..rows { counts.push(u32::from_le_bytes(b[p..p + 4].try_into().unwrap()) as usize); p += 4; }
        let leaf: usize = counts[..row].iter().sum();
        (0..counts[row]).map(|i| (base + packed_at(b, p, width, leaf + i)).to_string()).collect::<Vec<_>>().join(";")
    }

    fn decode_num2(b: &[u8], off: usize, width: usize, rows: usize, row: usize) -> String {
        let base = i64::from_le_bytes(b[off..off + 8].try_into().unwrap());
        let mut p = off + 13;
        let mut shapes = Vec::with_capacity(rows);
        let mut leaf = 0usize;
        for r in 0..rows {
            let oc = u32::from_le_bytes(b[p..p + 4].try_into().unwrap()) as usize; p += 4;
            let mut inner = Vec::with_capacity(oc);
            for _ in 0..oc {
                let ic = u32::from_le_bytes(b[p..p + 4].try_into().unwrap()) as usize; p += 4;
                inner.push(ic);
            }
            if r < row { leaf += inner.iter().sum::<usize>(); }
            shapes.push(inner);
        }
        let mut idx = leaf;
        shapes[row].iter().map(|n| {
            let s = (0..*n).map(|_| { let v = base + packed_at(b, p, width, idx); idx += 1; v.to_string() }).collect::<Vec<_>>().join(",");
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
            .map(|i| vec![format!("{}", i + 1), "x".into(), format!("{}", i % 3), "true".into(), "".into()])
            .collect();
        let sep = SeparatorsSection::default();
        let bytes = encode_table(&t, &sep);
        let tags = tags(&bytes);
        assert_eq!(tags[0], TAG_I32_PACKED, "id 应按位宽打包");
        assert_eq!(tags[2], TAG_I64_PACKED, "hp 应按位宽打包");
        assert_eq!(tags[3], TAG_BOOL_PACKED, "bool 应按位打包");
        let (_, _, names, rows) = decode(&bytes);
        assert_eq!(names, vec!["id", "name", "hp", "ok", "tags"]);
        assert_eq!(rows[0], vec!["1", "x", "0", "true", ""]);
        assert_eq!(rows[199], vec!["200", "x", "1", "true", ""]);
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
    fn client_side_omits_server_columns() {
        let mut t = table();
        t.schema.fields[0].export = Export::ClientServer;
        t.schema.fields[1].export = Export::ClientOnly;
        t.schema.fields[2].export = Export::ServerOnly;
        t.schema.fields[3].export = Export::ClientServer;
        t.schema.fields[4].export = Export::None;
        let sep = SeparatorsSection::default();
        let bytes = encode_table_with_structs(&t, &sep, None, BinSide::Client);
        let (_, hash, names, _) = decode(&bytes);
        assert_eq!(names, vec!["id", "name", "ok"]);
        assert_eq!(hash, schema_hash_table_with_structs_side(&t, None, BinSide::Client));
        let server = encode_table_with_structs(&t, &sep, None, BinSide::Server);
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
        let bundle = encode_bundle(vec![("Hero".into(), a.clone()), ("Other".into(), b.clone())]);
        assert_eq!(&bundle[0..4], MAGIC);
        let mut p = 4;
        assert_eq!(u16_at(&bundle, &mut p), VERSION);
        assert_eq!(u16_at(&bundle, &mut p), KIND_BUNDLE);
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
}
