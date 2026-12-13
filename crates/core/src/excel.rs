//! Excel 桥接：把 .tbl 内容（Table / Constant / Enum）写成 xlsx。
//!
//! 设计要点：
//! - 单文件：一个 .tbl → 单 sheet xlsx（[`export_table_book`] 等）
//! - 整组：一个 Group → 多 sheet xlsx（[`export_group_book`]）
//! - 表头锁定：开 sheet protection，数据区用 `unprotect_range` 整段解锁；允许调整行高列宽、插入行
//! - 不带密码：防手滑而非防恶意
//! - 回读：[`import_xlsx_into_group`] 把策划改完的 xlsx 解析成 [`GroupPatch`]，调用方负责 apply。
//!   sheet 名集合 / Constant / Enum 表头严格校验；Table 4 行表头就是结构真相源，可更新已有节点的字段结构（@docs/02-核心功能.md §20）。
//!
//! 行结构（与 .tbl 文本顺序一致，@01-tbl系统.md / tbl.rs::serialize_table）：
//! - Table：4 行表头（desc / export / type / field），数据从第 5 行开始
//! - Constant：1 行表头（name / type / value / export / desc），数据从第 2 行开始
//! - Enum：1 行表头（id / name / desc），数据从第 2 行开始
//!
//! Export 字段在 xlsx 里用 [`Export::display()`] 的中文形式（"前后端" / "客户端" / "服务器" /
//! "不导出"），便于策划阅读；回读用 [`Export::from_str`] 反解，同时兼容空串 / `cs` 短码。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use calamine::{open_workbook, Data, Range, Reader, Xlsx};
use rust_xlsxwriter::{Format, FormatBorder, ProtectionOptions, Workbook, Worksheet};

use crate::date;
use crate::tbl::{parse_tbl, serialize_constant, serialize_enum, serialize_table, TblFile};
use crate::model::{ConstEntry, Constant, EnumDef, EnumEntry, Export, Group, Table};

const HEADER_BG: &str = "#E0E0E0";
const EXCEL_MAX_ROW: u32 = 1_048_575;

fn header_format() -> Format {
    Format::new()
        .set_bold()
        .set_background_color(HEADER_BG)
        .set_border(FormatBorder::Thin)
}

fn body_format() -> Format {
    Format::new().set_border(FormatBorder::Thin)
}

/// Excel 里的日期显示格式；单元格底层仍是序列值，不是文本。
pub(crate) const DATE_NUM_FORMAT: &str = "yyyy-mm-dd hh:mm:ss";

fn date_format_with_border() -> Format {
    body_format().set_num_format(DATE_NUM_FORMAT)
}

fn plain_date_format() -> Format {
    Format::new().set_num_format(DATE_NUM_FORMAT)
}

/// `date` 字段的存储值（Unix 毫秒）→ Excel 序列值。空值/非法值返回 None，
/// 非法值按文本照写，让校验层给出带位置的错误。
fn date_serial_of(raw: &str) -> Option<f64> {
    let ms = raw.trim().parse::<i64>().ok()?;
    date::epoch_ms_to_excel_serial(ms)
}

fn sheet_protection() -> ProtectionOptions {
    ProtectionOptions {
        format_columns: true,
        format_rows: true,
        insert_rows: true,
        ..ProtectionOptions::default()
    }
}

/// Excel 工作表名约束：≤ 31 字符 + 禁止 `\ / ? * [ ] :`。
fn sanitize_sheet_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | '?' | '*' | '[' | ']' | ':' => '_',
            _ => c,
        })
        .collect();
    if out.chars().count() > 31 {
        out = out.chars().take(31).collect();
    }
    if out.is_empty() {
        out = "Sheet".to_string();
    }
    out
}

// ── 4 行表头布局（xlsx 组读写在 project.rs / ops.rs 共用）──
/// Table sheet 的 4 行表头：desc / export / type / 字段名。
pub(crate) const HDR_DESC: u32 = 1;
pub(crate) const HDR_EXPORT: u32 = 2;
pub(crate) const HDR_TYPE: u32 = 3;
pub(crate) const HDR_NAME: u32 = 4;
/// 数据行起点
pub(crate) const DATA_START: u32 = 5;

/// 用一个内存里的 Group 重新生成整本 xlsx（新项目 / 模板落地 / 测试用）。
/// 正常保存走 `ops` 的增量写回，不会用它。
pub(crate) fn write_fresh_group(path: &Path, group: &Group) -> Result<()> {
    let mut wb = Workbook::new();
    let mut n = 0usize;
    for table in &group.tables {
        if table.deleted { continue; }
        let ws = wb.add_worksheet();
        ws.set_name(sanitize_sheet_name(&table.name))?;
        for (i, f) in table.schema.fields.iter().enumerate() {
            let c = i as u16;
            ws.write_string(HDR_DESC - 1, c, &f.desc)?;
            ws.write_string(HDR_EXPORT - 1, c, f.export.display())?;
            ws.write_string(HDR_TYPE - 1, c, &f.tbl_type)?;
            ws.write_string(HDR_NAME - 1, c, &f.name)?;
        }
        let date_fmt = plain_date_format();
        for (r, row) in table.records.iter().enumerate() {
            for (c, val) in row.iter().enumerate() {
                let is_date = table
                    .schema
                    .fields
                    .get(c)
                    .is_some_and(|f| date::is_date_type(&f.canonical_type()));
                let row_idx = r as u32 + DATA_START - 1;
                if is_date {
                    if let Some(serial) = date_serial_of(val) {
                        ws.write_number_with_format(row_idx, c as u16, serial, &date_fmt)?;
                        continue;
                    }
                }
                ws.write_string(row_idx, c as u16, val)?;
            }
        }
        n += 1;
    }
    for constant in &group.constants {
        if constant.deleted { continue; }
        let ws = wb.add_worksheet();
        ws.set_name(sanitize_sheet_name(&constant.name))?;
        for (i, h) in ["name", "type", "value", "export", "desc"].iter().enumerate() {
            ws.write_string(0, i as u16, *h)?;
        }
        let date_fmt = plain_date_format();
        for (r, e) in constant.entries.iter().enumerate() {
            let row = r as u32 + 1;
            ws.write_string(row, 0, &e.name)?;
            ws.write_string(row, 1, &e.tbl_type)?;
            if date::is_date_type(&e.tbl_type) {
                if let Some(serial) = date_serial_of(&e.value) {
                    ws.write_number_with_format(row, 2, serial, &date_fmt)?;
                } else {
                    ws.write_string(row, 2, &e.value)?;
                }
            } else {
                ws.write_string(row, 2, &e.value)?;
            }
            ws.write_string(row, 3, e.export.display())?;
            ws.write_string(row, 4, &e.desc)?;
        }
        n += 1;
    }
    for enum_def in &group.enums {
        if enum_def.deleted { continue; }
        let ws = wb.add_worksheet();
        ws.set_name(sanitize_sheet_name(&enum_def.name))?;
        for (i, h) in ["id", "name", "desc"].iter().enumerate() {
            ws.write_string(0, i as u16, *h)?;
        }
        for (r, e) in enum_def.entries.iter().enumerate() {
            ws.write_string(r as u32 + 1, 0, &e.id)?;
            ws.write_string(r as u32 + 1, 1, &e.name)?;
            ws.write_string(r as u32 + 1, 2, &e.desc)?;
        }
        n += 1;
    }
    for st in &group.structs {
        if st.deleted { continue; }
        let ws = wb.add_worksheet();
        ws.set_name(sanitize_sheet_name(&st.name))?;
        write_struct(ws, st)?;
        n += 1;
    }
    if n == 0 {
        // xlsx 至少要有一个 sheet；运行时保存也用同一个占位名（ops::save_xlsx_group）。
        let ws = wb.add_worksheet();
        ws.set_name("_empty")?;
    }
    std::fs::write(path, wb.save_to_buffer()?)?;
    Ok(())
}

/// 把单个 Table 写到 worksheet。表头 4 行（desc / export / type / field）+ 数据。
///
/// 顺序与 .tbl 文本（@tbl.rs::serialize_table）一致。Export 列写入 [`Export::display()`]
/// 中文形式（"前后端" / "客户端" / "服务器" / "不导出"），策划读起来直观。
pub fn write_table(ws: &mut Worksheet, table: &Table) -> Result<()> {
    let header_fmt = header_format();
    let body_fmt = body_format();
    let date_fmt = date_format_with_border();
    let fields = &table.schema.fields;
    let col_count = fields.len() as u16;

    for (i, f) in fields.iter().enumerate() {
        let c = i as u16;
        ws.write_string_with_format(0, c, &f.desc, &header_fmt)?;
        let export_text = f
            .aux
            .as_ref()
            .map(|m| m.raw_export.as_str())
            .unwrap_or_else(|| f.export.display());
        ws.write_string_with_format(1, c, export_text, &header_fmt)?;
        ws.write_string_with_format(2, c, &f.tbl_type, &header_fmt)?;
        ws.write_string_with_format(3, c, f.label(), &header_fmt)?;
    }

    for (r, row) in table.records.iter().enumerate() {
        let row_idx = (r + 4) as u32;
        for (c, cell) in row.iter().enumerate() {
            let is_date = fields.get(c).is_some_and(|f| date::is_date_type(&f.canonical_type()));
            if is_date {
                if let Some(serial) = date_serial_of(cell) {
                    ws.write_number_with_format(row_idx, c as u16, serial, &date_fmt)?;
                    continue;
                }
            }
            ws.write_string_with_format(row_idx, c as u16, cell, &body_fmt)?;
        }
    }

    ws.set_freeze_panes(4, 0)?;
    ws.protect_with_options(&sheet_protection());
    if col_count > 0 {
        ws.unprotect_range(4, 0, EXCEL_MAX_ROW, col_count - 1)?;
    }
    Ok(())
}

/// 把单个 Constant 写到 worksheet。表头：name / type / value / export / desc。
pub fn write_constant(ws: &mut Worksheet, constant: &Constant) -> Result<()> {
    let header_fmt = header_format();
    let body_fmt = body_format();
    let date_fmt = date_format_with_border();
    const HEADERS: [&str; 5] = ["name", "type", "value", "export", "desc"];

    for (i, h) in HEADERS.iter().enumerate() {
        ws.write_string_with_format(0, i as u16, *h, &header_fmt)?;
    }

    for (r, e) in constant.entries.iter().enumerate() {
        let row = (r + 1) as u32;
        ws.write_string_with_format(row, 0, &e.name, &body_fmt)?;
        ws.write_string_with_format(row, 1, &e.tbl_type, &body_fmt)?;
        if date::is_date_type(&e.tbl_type) {
            if let Some(serial) = date_serial_of(&e.value) {
                ws.write_number_with_format(row, 2, serial, &date_fmt)?;
            } else {
                ws.write_string_with_format(row, 2, &e.value, &body_fmt)?;
            }
        } else {
            ws.write_string_with_format(row, 2, &e.value, &body_fmt)?;
        }
        ws.write_string_with_format(row, 3, e.export.display(), &body_fmt)?;
        ws.write_string_with_format(row, 4, &e.desc, &body_fmt)?;
    }

    ws.set_freeze_panes(1, 0)?;
    ws.protect_with_options(&sheet_protection());
    ws.unprotect_range(1, 0, EXCEL_MAX_ROW, 4)?;
    Ok(())
}

/// 把单个 Enum 写到 worksheet。表头：id / name / desc。
pub fn write_enum(ws: &mut Worksheet, enum_def: &EnumDef) -> Result<()> {
    let header_fmt = header_format();
    let body_fmt = body_format();
    const HEADERS: [&str; 3] = ["id", "name", "desc"];

    for (i, h) in HEADERS.iter().enumerate() {
        ws.write_string_with_format(0, i as u16, *h, &header_fmt)?;
    }

    for (r, e) in enum_def.entries.iter().enumerate() {
        let row = (r + 1) as u32;
        ws.write_string_with_format(row, 0, &e.id, &body_fmt)?;
        ws.write_string_with_format(row, 1, &e.name, &body_fmt)?;
        ws.write_string_with_format(row, 2, &e.desc, &body_fmt)?;
    }

    ws.set_freeze_panes(1, 0)?;
    ws.protect_with_options(&sheet_protection());
    ws.unprotect_range(1, 0, EXCEL_MAX_ROW, 2)?;
    Ok(())
}

/// 把单个 Struct 写到 worksheet。
///
/// 布局：A1 `@struct`，B1 `flat`/`json`；第 2 行 `name | type | desc`；第 3 行起字段。
pub fn write_struct(ws: &mut Worksheet, st: &crate::model::StructDef) -> Result<()> {
    let header_fmt = header_format();
    let body_fmt = body_format();
    ws.write_string_with_format(0, 0, "@struct", &header_fmt)?;
    ws.write_string_with_format(0, 1, st.encoding.as_str(), &header_fmt)?;
    for (i, h) in ["name", "type", "desc"].iter().enumerate() {
        ws.write_string_with_format(1, i as u16, *h, &header_fmt)?;
    }
    for (r, f) in st.fields.iter().enumerate() {
        let row = (r + 2) as u32;
        ws.write_string_with_format(row, 0, &f.name, &body_fmt)?;
        ws.write_string_with_format(row, 1, &f.tbl_type, &body_fmt)?;
        ws.write_string_with_format(row, 2, &f.desc, &body_fmt)?;
    }
    ws.set_freeze_panes(2, 0)?;
    ws.protect_with_options(&sheet_protection());
    ws.unprotect_range(2, 0, EXCEL_MAX_ROW, 2)?;
    Ok(())
}

/// 单 Struct → 单 sheet xlsx 字节。
pub fn export_struct_book(st: &crate::model::StructDef) -> Result<Vec<u8>> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name(sanitize_sheet_name(&st.name))?;
    write_struct(ws, st)?;
    Ok(wb.save_to_buffer()?)
}

/// 单 Table → 单 sheet xlsx 字节。
pub fn export_table_book(table: &Table) -> Result<Vec<u8>> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name(sanitize_sheet_name(&table.name))?;
    write_table(ws, table)?;
    Ok(wb.save_to_buffer()?)
}

/// 单 Constant → 单 sheet xlsx 字节。
pub fn export_constant_book(constant: &Constant) -> Result<Vec<u8>> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name(sanitize_sheet_name(&constant.name))?;
    write_constant(ws, constant)?;
    Ok(wb.save_to_buffer()?)
}

/// 单 Enum → 单 sheet xlsx 字节。
pub fn export_enum_book(enum_def: &EnumDef) -> Result<Vec<u8>> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name(sanitize_sheet_name(&enum_def.name))?;
    write_enum(ws, enum_def)?;
    Ok(wb.save_to_buffer()?)
}

/// 整个 Group（或子集）→ 多 sheet xlsx 字节。
///
/// 顺序：tables → constants → enums，每个域内按 group 内**原顺序**。Sheet 名同节点名（经 [`sanitize_sheet_name`]）。
///
/// `include` 语义：
/// - `None`              = 写出 group 内所有 Table / Constant / Enum
/// - `Some(&[name, ...])`= 仅写名字在列表中的节点（按 group 内**原顺序**排列，与 include 列表顺序无关）
/// - `Some(&[])`         = `Err`（语义不明确，强制调用方用 `None` 表示"全部"）
///
/// `include` 列表中存在 group 内不存在的节点名 → `Err`，错误信息列出全部 miss 的名字。
pub fn export_group_book(group: &Group, include: Option<&[&str]>) -> Result<Vec<u8>> {
    // include = Some(&[]) 不允许
    if let Some(xs) = include {
        if xs.is_empty() {
            anyhow::bail!("excel: include 列表不能为空 Some(&[])，要表示\"全部\"请用 None");
        }
    }

    // include = Some(xs) 时先校验全部命中（构 set 一次性检查，错误一次报全）
    let include_set: Option<std::collections::HashSet<&str>> = include.map(|xs| xs.iter().copied().collect());

    if let Some(set) = &include_set {
        let mut existing: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for t in &group.tables { existing.insert(t.name.as_str()); }
        for c in &group.constants { existing.insert(c.name.as_str()); }
        for e in &group.enums { existing.insert(e.name.as_str()); }
        for st in &group.structs { existing.insert(st.name.as_str()); }

        let miss: Vec<&str> = set.iter().copied().filter(|n| !existing.contains(n)).collect();
        if !miss.is_empty() {
            let mut sorted = miss;
            sorted.sort_unstable();
            anyhow::bail!(
                "excel: include 包含不属于分组 '{}' 的节点: {}",
                group.name,
                sorted.join(", ")
            );
        }
    }

    let want = |name: &str| -> bool {
        include_set.as_ref().is_none_or(|s| s.contains(name))
    };

    let mut wb = Workbook::new();
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();

    for t in &group.tables {
        if !want(&t.name) { continue; }
        let ws = wb.add_worksheet();
        ws.set_name(unique_sheet_name(&t.name, &mut used))?;
        write_table(ws, t)?;
    }
    for c in &group.constants {
        if !want(&c.name) { continue; }
        let ws = wb.add_worksheet();
        ws.set_name(unique_sheet_name(&c.name, &mut used))?;
        write_constant(ws, c)?;
    }
    for e in &group.enums {
        if !want(&e.name) { continue; }
        let ws = wb.add_worksheet();
        ws.set_name(unique_sheet_name(&e.name, &mut used))?;
        write_enum(ws, e)?;
    }
    for st in &group.structs {
        if !want(&st.name) { continue; }
        let ws = wb.add_worksheet();
        ws.set_name(unique_sheet_name(&st.name, &mut used))?;
        write_struct(ws, st)?;
    }

    Ok(wb.save_to_buffer()?)
}

/// 把多个组里选中的节点导出成**一本**工作簿。
///
/// `selection` = `[(组名, 选中节点名列表)]`；sheet 名 = 节点名（项目内唯一），
/// 因此跨组节点可以放在同一本工作簿里。组归属不写进文件，导入端按 sheet 名推断。
pub fn export_selected_book(
    project: &crate::model::Project,
    selection: &[(String, Vec<String>)],
) -> Result<Vec<u8>> {
    let mut wb = Workbook::new();
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut wrote = 0usize;

    for (group_name, names) in selection {
        let Some(group) = project
            .groups
            .iter()
            .find(|g| g.name.eq_ignore_ascii_case(group_name))
        else {
            anyhow::bail!("找不到分组: {group_name}");
        };
        let wanted: std::collections::HashSet<&str> =
            names.iter().map(|s| s.as_str()).collect();
        if wanted.is_empty() {
            continue;
        }
        let mut hit = std::collections::HashSet::<&str>::new();
        for t in &group.tables {
            if !wanted.contains(t.name.as_str()) {
                continue;
            }
            let ws = wb.add_worksheet();
            ws.set_name(unique_sheet_name(&t.name, &mut used))?;
            write_table(ws, t)?;
            hit.insert(t.name.as_str());
            wrote += 1;
        }
        for c in &group.constants {
            if !wanted.contains(c.name.as_str()) {
                continue;
            }
            let ws = wb.add_worksheet();
            ws.set_name(unique_sheet_name(&c.name, &mut used))?;
            write_constant(ws, c)?;
            hit.insert(c.name.as_str());
            wrote += 1;
        }
        for e in &group.enums {
            if !wanted.contains(e.name.as_str()) {
                continue;
            }
            let ws = wb.add_worksheet();
            ws.set_name(unique_sheet_name(&e.name, &mut used))?;
            write_enum(ws, e)?;
            hit.insert(e.name.as_str());
            wrote += 1;
        }
        for st in &group.structs {
            if !wanted.contains(st.name.as_str()) {
                continue;
            }
            let ws = wb.add_worksheet();
            ws.set_name(unique_sheet_name(&st.name, &mut used))?;
            write_struct(ws, st)?;
            hit.insert(st.name.as_str());
            wrote += 1;
        }
        let mut missing: Vec<&str> = wanted
            .iter()
            .filter(|n| !hit.contains(*n))
            .copied()
            .collect();
        if !missing.is_empty() {
            missing.sort_unstable();
            anyhow::bail!(
                "分组 '{}' 里找不到选中节点: {}",
                group.name,
                missing.join(", ")
            );
        }
    }
    if wrote == 0 {
        anyhow::bail!("没有选中任何 sheet");
    }
    Ok(wb.save_to_buffer()?)
}

fn unique_sheet_name(raw: &str, used: &mut std::collections::HashSet<String>) -> String {
    let base = sanitize_sheet_name(raw);
    if used.insert(base.clone()) {
        return base;
    }
    for n in 2..1000 {
        let suffix = format!("_{}", n);
        let take = 31usize.saturating_sub(suffix.chars().count());
        let trimmed: String = base.chars().take(take).collect();
        let candidate = format!("{}{}", trimmed, suffix);
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    base
}

// ============================================================================
// 回读：xlsx → GroupPatch（@docs/02-核心功能.md §20 / @docs/06-Excel导出导入.md）
// ============================================================================

/// 单个节点的回写补丁。
#[derive(Debug, Clone)]
pub enum NodePatch {
    /// `fields` 为 Some 时，回写会连同表头结构一起替换（Univer / Excel 里新增列、改表头）。
    Table { name: String, fields: Option<Vec<crate::model::FieldDef>>, records: Vec<Vec<String>> },
    Constant { name: String, entries: Vec<ConstEntry> },
    Enum { name: String, entries: Vec<EnumEntry> },
    Struct { name: String, fields: Vec<crate::model::StructField>, encoding: crate::model::StructEncoding },
}

/// 整组回写补丁。GUI / CLI 拿到后逐项 apply 到内存 group。
#[derive(Debug, Clone, Default)]
pub struct GroupPatch {
    pub patches: Vec<NodePatch>,
}

/// 把 [`GroupPatch`] 应用到内存 group：替换 records / entries 并重算 dirty。
///
/// 只改内存，不落盘；是否保存由调用方（GUI 的「保存」/ CLI 的 save）决定。
/// 节点按名字匹配；patch 里不存在的节点保持不变。
pub fn apply_group_patch(group: &mut Group, patch: &GroupPatch) {
    for np in &patch.patches {
        match np {
            NodePatch::Table { name, fields, records } => {
                if let Some(t) = group.tables.iter_mut().find(|t| &t.name == name) {
                    if let Some(fields) = fields {
                        t.schema.fields = fields.clone();
                    }
                    t.records = records.clone();
                    t.update_dirty();
                }
            }
            NodePatch::Constant { name, entries } => {
                if let Some(c) = group.constants.iter_mut().find(|c| &c.name == name) {
                    c.entries = entries.clone();
                    c.update_dirty();
                }
            }
            NodePatch::Enum { name, entries } => {
                if let Some(e) = group.enums.iter_mut().find(|e| &e.name == name) {
                    e.entries = entries.clone();
                    e.update_dirty();
                }
            }
            NodePatch::Struct { name, fields, encoding } => {
                if let Some(st) = group.structs.iter_mut().find(|s| &s.name == name) {
                    st.fields = fields.clone();
                    st.encoding = *encoding;
                    st.update_dirty();
                }
            }
        }
    }
}

/// 解析 xlsx → GroupPatch。
///
/// 严格结构校验失败 → `Err`，**不返回部分 patch**（整次回写要么全成要么全拒）。
///
/// 校验项（@docs/02-核心功能.md §20）：
/// - sheet 名集合必须 = group 内节点名集合（多 / 缺均拒）
/// - Table sheet：列数 = schema 字段数；4 行表头每格 = (desc / export / type / field) 与 schema 一致
/// - Constant sheet：列数 = 5；表头 = ["name","type","value","export","desc"]
/// - Enum sheet：列数 = 3；表头 = ["id","name","desc"]
///
/// 数据宽容度：
/// - 尾部全空行自动忽略
/// - 单元格空 → 保留空字符串
/// - 单元格 Float / Int / Bool → 全部转字符串（保持 .tbl 文本格式）
pub fn import_xlsx_into_group(path: &Path, group: &Group) -> Result<GroupPatch> {
    let mut wb: Xlsx<_> = open_workbook(path)
        .with_context(|| format!("打开 xlsx 失败: {}", path.display()))?;

    validate_sheets_match_group(&wb, group)?;

    let mut patches: Vec<NodePatch> = Vec::new();
    for t in &group.tables {
        let range = wb
            .worksheet_range(&t.name)
            .with_context(|| format!("读取 sheet '{}' 失败", t.name))?;
        let (fields, records) = parse_table_sheet(&range, t)?;
        patches.push(NodePatch::Table {
            name: t.name.clone(),
            fields: Some(fields),
            records,
        });
    }
    for c in &group.constants {
        let range = wb
            .worksheet_range(&c.name)
            .with_context(|| format!("读取 sheet '{}' 失败", c.name))?;
        let entries = parse_constant_sheet(&range, c)?;
        patches.push(NodePatch::Constant { name: c.name.clone(), entries });
    }
    for e in &group.enums {
        let range = wb
            .worksheet_range(&e.name)
            .with_context(|| format!("读取 sheet '{}' 失败", e.name))?;
        let entries = parse_enum_sheet(&range, e)?;
        patches.push(NodePatch::Enum { name: e.name.clone(), entries });
    }
    for st in &group.structs {
        let range = wb
            .worksheet_range(&st.name)
            .with_context(|| format!("读取 sheet '{}' 失败", st.name))?;
        let (fields, encoding) = parse_struct_sheet(&range, st)?;
        patches.push(NodePatch::Struct { name: st.name.clone(), fields, encoding });
    }

    Ok(GroupPatch { patches })
}

fn validate_sheets_match_group<R: std::io::Read + std::io::Seek>(
    wb: &Xlsx<R>,
    group: &Group,
) -> Result<()> {
    use std::collections::HashSet;

    let mut node_names: HashSet<&str> = HashSet::new();
    for t in &group.tables { node_names.insert(t.name.as_str()); }
    for c in &group.constants { node_names.insert(c.name.as_str()); }
    for e in &group.enums { node_names.insert(e.name.as_str()); }
    for st in &group.structs { node_names.insert(st.name.as_str()); }

    let sheet_names: Vec<String> = wb.sheet_names();
    let sheet_set: HashSet<&str> = sheet_names.iter().map(|s| s.as_str()).collect();

    let mut unknown: Vec<&str> = sheet_set
        .iter()
        .filter(|n| !node_names.contains(*n))
        .copied()
        .collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        anyhow::bail!(
            "xlsx 含未匹配 sheet（不属于分组 '{}' 的任何节点）: {}",
            group.name,
            unknown.join(", "),
        );
    }

    let mut missing: Vec<&str> = node_names
        .iter()
        .filter(|n| !sheet_set.contains(*n))
        .copied()
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        anyhow::bail!(
            "xlsx 缺少分组 '{}' 内节点对应的 sheet: {}",
            group.name,
            missing.join(", "),
        );
    }

    Ok(())
}

/// xlsx 单元格 → 字符串。Float / Int / Bool / 日期统一转字符串，保持 .tbl 文本格式。
fn cell_to_string(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Float(f) => {
            // 整数化处理：1.0 → "1"，避免 calamine 把整数读成 float 后污染 .tbl
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                f.to_string()
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(d) => d.to_string(),
        Data::DateTimeIso(s) => s.clone(),
        Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#ERR:{:?}", e),
    }
}

/// Excel 日期单元格 → Unix 毫秒。calamine 对带日期格式的数字会直接给出
/// `Data::DateTime`（已处理 1900/1904 日期系统），普通数字则按 1900 序列值解释。
fn cell_to_date_epoch_ms(cell: &Data) -> Option<i64> {
    match cell {
        Data::DateTime(d) => {
            let (y, mo, da, h, mi, s, ms) = d.to_ymd_hms_milli();
            date::local_ymd_hms_milli_to_epoch_ms(y, mo, da, h, mi, s, ms)
        }
        Data::Float(f) => date::excel_number_to_epoch_ms(*f),
        Data::Int(i) => date::excel_number_to_epoch_ms(*i as f64),
        _ => None,
    }
}

/// 按目标字段类型读取单元格：date 字段优先把 Excel 日期/序列值转成 Unix 毫秒；
/// 其它情况保持原有的文本口径（含用户直接填的毫秒数字文本）。
fn cell_to_storage(cell: &Data, is_date: bool) -> String {
    if is_date {
        if let Some(ms) = cell_to_date_epoch_ms(cell) {
            return ms.to_string();
        }
    }
    cell_to_string(cell)
}

fn is_empty_row(row: &[Data]) -> bool {
    row.iter().all(|c| matches!(c, Data::Empty) || cell_to_string(c).is_empty())
}

fn parse_struct_sheet(
    range: &Range<Data>,
    st: &crate::model::StructDef,
) -> Result<(Vec<crate::model::StructField>, crate::model::StructEncoding)> {
    let rows: Vec<&[Data]> = range.rows().collect();
    if rows.len() < 2 {
        anyhow::bail!("struct sheet '{}' 行数不足，缺少 @struct / 编码行", st.name);
    }
    let a1 = rows[0].first().map(cell_to_string).unwrap_or_default();
    if a1.trim() != "@struct" {
        anyhow::bail!("struct sheet '{}' 的 A1 必须是 @struct", st.name);
    }
    let enc_raw = rows[0].get(1).map(cell_to_string).unwrap_or_default();
    let Some(encoding) = crate::model::StructEncoding::parse(&enc_raw) else {
        anyhow::bail!("struct sheet '{}' 的编码 {:?} 不合法（flat / json）", st.name, enc_raw);
    };
    let mut fields = Vec::new();
    for row in rows.iter().skip(2) {
        if is_empty_row(row) { continue; }
        let name = row.first().map(cell_to_string).unwrap_or_default().trim().to_string();
        if name.is_empty() { continue; }
        let tbl_type = row.get(1).map(cell_to_string).unwrap_or_default().trim().to_string();
        let desc = row.get(2).map(cell_to_string).unwrap_or_default();
        fields.push(crate::model::StructField { name, tbl_type, desc });
    }
    if fields.is_empty() {
        anyhow::bail!("struct sheet '{}' 没有字段行", st.name);
    }
    Ok((fields, encoding))
}

fn parse_table_sheet(
    range: &Range<Data>,
    table: &Table,
) -> Result<(Vec<crate::model::FieldDef>, Vec<Vec<String>>)> {
    use crate::model::{AuxMeta, Export, FieldDef};

    let total_rows = range.height();
    let total_cols = range.width();
    if total_rows < 4 {
        anyhow::bail!(
            "table sheet '{}' 行数 {} < 4，缺表头",
            table.name, total_rows,
        );
    }
    let rows: Vec<&[Data]> = range.rows().collect();
    let last_col = (0..total_cols)
        .rev()
        .find(|&c| !cell_to_string(&rows[3][c]).trim().is_empty())
        .map(|c| c + 1)
        .unwrap_or(0);
    if last_col == 0 {
        anyhow::bail!("table sheet '{}' 没有字段列", table.name);
    }

    let parse_export = |raw: &str| -> Option<Export> {
        if let Some(e) = Export::parse_code(raw.trim()) {
            return Some(e);
        }
        match raw.trim() {
            "前后端" => Some(Export::ClientServer),
            "客户端" => Some(Export::ClientOnly),
            "服务器" => Some(Export::ServerOnly),
            "不导出" => Some(Export::None),
            "双端异构" => Some(Export::Dual),
            _ => None,
        }
    };

    let mut fields: Vec<FieldDef> = Vec::new();
    let mut col_index: Vec<usize> = Vec::new();
    let mut used = std::collections::HashSet::new();
    let mut aux_seq = 0usize;
    for c in 0..last_col {
        let label = cell_to_string(&rows[3][c]).trim().to_string();
        if label.is_empty() {
            continue;
        }
        let desc = cell_to_string(&rows[0][c]);
        let export_raw = cell_to_string(&rows[1][c]);
        let export = parse_export(&export_raw);
        let ty = cell_to_string(&rows[2][c]).trim().to_string();
        let name_ok = crate::validate::validate_field_name(&label).is_none();
        let type_ok = crate::types::TblType::parse(&ty).is_some();
        let dup = !used.insert(label.to_lowercase());
        if name_ok && type_ok && export.is_some() && !dup {
            fields.push(FieldDef {
                name: label,
                desc,
                tbl_type: ty,
                export: export.unwrap(),
                aux: None,
                source_col: Some(c as u32 + 1),
            });
        } else {
            aux_seq += 1;
            let mut key = format!("aux_{}", aux_seq);
            while fields.iter().any(|f| f.name == key) {
                aux_seq += 1;
                key = format!("aux_{}", aux_seq);
            }
            fields.push(FieldDef {
                name: key,
                desc,
                tbl_type: ty,
                export: export.unwrap_or(Export::ClientServer),
                aux: Some(AuxMeta { label, raw_export: export_raw }),
                source_col: Some(c as u32 + 1),
            });
        }
        col_index.push(c);
    }
    if let Some(pos) = fields.iter().position(|f| !f.is_aux() && f.name == "id") {
        if pos > 0 {
            let f = fields.remove(pos);
            let c = col_index.remove(pos);
            fields.insert(0, f);
            col_index.insert(0, c);
        }
    }

    let date_cols: Vec<bool> = fields.iter().map(|f| date::is_date_type(&f.canonical_type())).collect();
    let mut records: Vec<Vec<String>> = Vec::new();
    for row in rows.iter().skip(4) {
        if is_empty_row(row) {
            continue;
        }
        records.push(
            col_index
                .iter()
                .enumerate()
                .map(|(i, &c)| cell_to_storage(&row[c], date_cols[i]))
                .collect(),
        );
    }
    Ok((fields, records))
}

fn parse_constant_sheet(range: &Range<Data>, constant: &Constant) -> Result<Vec<ConstEntry>> {
    let total_rows = range.height();
    let total_cols = range.width();

    if total_rows < 1 {
        anyhow::bail!("constant sheet '{}' 缺表头行", constant.name);
    }
    if total_cols != 5 {
        anyhow::bail!(
            "constant sheet '{}' 列数 {} ≠ 5（name/type/value/export/desc）",
            constant.name, total_cols,
        );
    }

    let rows: Vec<&[Data]> = range.rows().collect();
    const EXPECTED: [&str; 5] = ["name", "type", "value", "export", "desc"];
    for (i, exp) in EXPECTED.iter().enumerate() {
        let actual = cell_to_string(&rows[0][i]);
        if actual != *exp {
            anyhow::bail!(
                "constant sheet '{}' 表头第 {} 列 '{}' ≠ '{}'",
                constant.name, i, actual, exp,
            );
        }
    }

    let mut entries: Vec<ConstEntry> = Vec::new();
    for row in rows.iter().skip(1) {
        if is_empty_row(row) {
            continue;
        }
        let tbl_type = cell_to_string(&row[1]);
        entries.push(ConstEntry {
            name: cell_to_string(&row[0]),
            value: cell_to_storage(&row[2], date::is_date_type(&tbl_type)),
            tbl_type,
            export: Export::from_input(&cell_to_string(&row[3])),
            desc: cell_to_string(&row[4]),
        });
    }
    Ok(entries)
}

fn parse_enum_sheet(range: &Range<Data>, enum_def: &EnumDef) -> Result<Vec<EnumEntry>> {
    let total_rows = range.height();
    let total_cols = range.width();

    if total_rows < 1 {
        anyhow::bail!("enum sheet '{}' 缺表头行", enum_def.name);
    }
    if total_cols != 3 {
        anyhow::bail!(
            "enum sheet '{}' 列数 {} ≠ 3（id/name/desc）",
            enum_def.name, total_cols,
        );
    }

    let rows: Vec<&[Data]> = range.rows().collect();
    const EXPECTED: [&str; 3] = ["id", "name", "desc"];
    for (i, exp) in EXPECTED.iter().enumerate() {
        let actual = cell_to_string(&rows[0][i]);
        if actual != *exp {
            anyhow::bail!(
                "enum sheet '{}' 表头第 {} 列 '{}' ≠ '{}'",
                enum_def.name, i, actual, exp,
            );
        }
    }

    let mut entries: Vec<EnumEntry> = Vec::new();
    for row in rows.iter().skip(1) {
        if is_empty_row(row) {
            continue;
        }
        entries.push(EnumEntry {
            id: cell_to_string(&row[0]),
            name: cell_to_string(&row[1]),
            desc: cell_to_string(&row[2]),
        });
    }
    Ok(entries)
}

/// xlsx 组的文本镜像导出结果。
#[derive(Debug)]
pub struct TblExportSummary {
    pub output: PathBuf,
    pub nodes: Vec<String>,
}

/// 把 xlsx 组的节点导出成 `.tbl` 文本镜像。
///
/// 只导出非私有字段；私有列 / 私有 sheet 留在工作簿里，由导入时的写回逻辑原样保留。
/// 本函数不写工作簿，只是把内存中的组投影成文本。
pub fn export_group_tbl(
    group: &Group,
    output_dir: &Path,
    include: &[String],
) -> Result<TblExportSummary> {
    if !group.is_xlsx() {
        anyhow::bail!("分组 '{}' 不是 xlsx 组，不能导出文本镜像", group.name);
    }
    let include_set: Option<std::collections::HashSet<&str>> =
        if include.is_empty() { None } else { Some(include.iter().map(String::as_str).collect()) };
    if let Some(set) = &include_set {
        let mut existing: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for t in &group.tables { existing.insert(t.name.as_str()); }
        for c in &group.constants { existing.insert(c.name.as_str()); }
        for e in &group.enums { existing.insert(e.name.as_str()); }
        for st in &group.structs { existing.insert(st.name.as_str()); }
        let mut missing: Vec<&str> = set.iter().copied().filter(|n| !existing.contains(n)).collect();
        if !missing.is_empty() {
            missing.sort_unstable();
            anyhow::bail!(
                "分组 '{}' 不包含这些节点: {}",
                group.name,
                missing.join(", ")
            );
        }
    }
    let want = |name: &str| include_set.as_ref().is_none_or(|s| s.contains(name));

    fs::create_dir_all(output_dir)
        .with_context(|| format!("创建输出目录失败: {}", output_dir.display()))?;
    let mut nodes = Vec::new();
    for t in &group.tables {
        if t.deleted || !want(&t.name) { continue; }
        let mirror = table_without_aux(t);
        if mirror.schema.fields.is_empty() {
            anyhow::bail!("表 '{}' 没有非私有字段，无法导出文本镜像", t.name);
        }
        fs::write(output_dir.join(format!("{}.tbl", t.name)), serialize_table(&mirror))?;
        nodes.push(t.name.clone());
    }
    for c in &group.constants {
        if c.deleted || !want(&c.name) { continue; }
        fs::write(output_dir.join(format!("{}.tbl", c.name)), serialize_constant(c))?;
        nodes.push(c.name.clone());
    }
    for e in &group.enums {
        if e.deleted || !want(&e.name) { continue; }
        fs::write(output_dir.join(format!("{}.tbl", e.name)), serialize_enum(e))?;
        nodes.push(e.name.clone());
    }
    for st in &group.structs {
        if st.deleted || !want(&st.name) { continue; }
        fs::write(output_dir.join(format!("{}.tbl", st.name)), crate::tbl::serialize_struct(st))?;
        nodes.push(st.name.clone());
    }
    Ok(TblExportSummary { output: output_dir.to_path_buf(), nodes })
}

fn table_without_aux(table: &Table) -> Table {
    let keep: Vec<usize> = table
        .schema
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| !f.is_aux())
        .map(|(i, _)| i)
        .collect();
    let mut mirror = table.clone();
    mirror.schema.fields = keep
        .iter()
        .map(|&i| table.schema.fields[i].clone())
        .collect();
    mirror.records = table
        .records
        .iter()
        .map(|row| {
            keep.iter()
                .map(|&i| row.get(i).cloned().unwrap_or_default())
                .collect()
        })
        .collect();
    mirror
}

/// 把 `.tbl` 文本镜像回写到 xlsx 组（只更新已有节点，不新增/删除节点）。
///
/// 文本里没有私有列；导入时保留工作簿里原有的私有列和私有 sheet，值按原行号对齐。
/// 返回实际更新的节点名。
pub fn import_group_tbl(
    group: &mut Group,
    dir: &Path,
    only: Option<&str>,
) -> Result<Vec<String>> {
    if !group.is_xlsx() {
        anyhow::bail!("分组 '{}' 不是 xlsx 组，不能导入文本镜像", group.name);
    }
    if !dir.is_dir() {
        anyhow::bail!("文本镜像目录不存在: {}", dir.display());
    }
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("读取目录失败: {}", dir.display()))? {
        let path = entry?.path();
        if !path.is_file() {
            continue;
        }
        let is_tbl = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tbl"));
        if !is_tbl {
            continue;
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        if only.is_some_and(|want| want != name) {
            continue;
        }
        files.push((name, path));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if files.is_empty() {
        anyhow::bail!("目录里没有可导入的 .tbl: {}", dir.display());
    }

    let mut updated = Vec::new();
    for (name, path) in files {
        let parsed = parse_tbl(&path)?;
        match parsed {
            TblFile::Table(parsed) => {
                let Some(pos) = group.tables.iter().position(|t| t.name == name) else {
                    if group.constants.iter().any(|c| c.name == name) || group.enums.iter().any(|e| e.name == name) || group.structs.iter().any(|s| s.name == name) {
                        anyhow::bail!("节点 '{}' 在分组 '{}' 里不是 Table，类型不匹配", name, group.name);
                    }
                    anyhow::bail!("分组 '{}' 不包含节点 '{}'（只允许更新已有节点）", group.name, name);
                };
                let merged = merge_table_tbl(&group.tables[pos], parsed)?;
                group.tables[pos] = merged;
            }
            TblFile::Constant(parsed) => {
                let Some(pos) = group.constants.iter().position(|c| c.name == name) else {
                    if group.tables.iter().any(|t| t.name == name) || group.enums.iter().any(|e| e.name == name) || group.structs.iter().any(|s| s.name == name) {
                        anyhow::bail!("节点 '{}' 在分组 '{}' 里不是 Constant，类型不匹配", name, group.name);
                    }
                    anyhow::bail!("分组 '{}' 不包含节点 '{}'（只允许更新已有节点）", group.name, name);
                };
                let mut c = group.constants[pos].clone();
                c.entries = parsed.entries;
                c.update_dirty();
                group.constants[pos] = c;
            }
            TblFile::Struct(parsed) => {
                let Some(pos) = group.structs.iter().position(|s| s.name == name) else {
                    if group.tables.iter().any(|t| t.name == name)
                        || group.constants.iter().any(|c| c.name == name)
                        || group.enums.iter().any(|e| e.name == name)
                    {
                        anyhow::bail!("节点 '{}' 在分组 '{}' 里不是 Struct，类型不匹配", name, group.name);
                    }
                    anyhow::bail!("分组 '{}' 不包含节点 '{}'（只允许更新已有节点）", group.name, name);
                };
                let mut st = group.structs[pos].clone();
                st.fields = parsed.fields;
                st.encoding = parsed.encoding;
                st.update_dirty();
                group.structs[pos] = st;
            }
            TblFile::Enum(parsed) => {
                let Some(pos) = group.enums.iter().position(|e| e.name == name) else {
                    if group.tables.iter().any(|t| t.name == name) || group.constants.iter().any(|c| c.name == name) || group.structs.iter().any(|s| s.name == name) {
                        anyhow::bail!("节点 '{}' 在分组 '{}' 里不是 Enum，类型不匹配", name, group.name);
                    }
                    anyhow::bail!("分组 '{}' 不包含节点 '{}'（只允许更新已有节点）", group.name, name);
                };
                let mut e = group.enums[pos].clone();
                e.entries = parsed.entries;
                e.update_dirty();
                group.enums[pos] = e;
            }
        }
        updated.push(name);
    }
    Ok(updated)
}

fn merge_table_tbl(old: &Table, parsed: Table) -> Result<Table> {
    if parsed.schema.fields.iter().any(|f| f.is_aux()) {
        anyhow::bail!(
            "表 '{}' 的文本镜像包含 @aux；私有列不参与文本往返，请用 Excel/Univer 编辑",
            old.name
        );
    }
    let parsed_len = parsed.schema.fields.len();
    let old_non_aux: Vec<&crate::model::FieldDef> = old
        .schema
        .fields
        .iter()
        .filter(|f| !f.is_aux())
        .collect();
    let old_names: std::collections::HashSet<String> =
        old_non_aux.iter().map(|f| f.name.clone()).collect();
    let new_names: std::collections::HashSet<String> = parsed
        .schema
        .fields
        .iter()
        .map(|f| f.name.clone())
        .collect();
    let mut fields = Vec::with_capacity(parsed_len);
    for (index, mut field) in parsed.schema.fields.into_iter().enumerate() {
        // 按字段名继承工作簿里的源列号。
        if let Some(existing) = old_non_aux.iter().find(|f| f.name == field.name) {
            field.source_col = existing.source_col;
        } else if let Some(existing) = old_non_aux.get(index) {
            // 同一位置改名：旧名不在新字段集、新名不在旧字段集时，视为原地改名，
            // 继承源列号以保留 Excel 列样式；插入/删除导致的位移不会命中这条。
            if !new_names.contains(&existing.name) && !old_names.contains(&field.name) {
                field.source_col = existing.source_col;
            }
        }
        fields.push(field);
    }
    let aux_cols: Vec<usize> = old
        .schema
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| f.is_aux())
        .map(|(i, _)| i)
        .collect();
    let aux_fields: Vec<_> = old
        .schema
        .fields
        .iter()
        .filter(|f| f.is_aux())
        .cloned()
        .collect();
    let mut records = Vec::with_capacity(parsed.records.len());
    for (row_index, mut row) in parsed.records.into_iter().enumerate() {
        row.resize(parsed_len, String::new());
        // 私有列按原行号保留；新增行没有旧值，填空。
        for &col in &aux_cols {
            row.push(
                old.records
                    .get(row_index)
                    .and_then(|r| r.get(col))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        records.push(row);
    }
    fields.extend(aux_fields);

    let mut out = old.clone();
    out.schema.fields = fields;
    out.records = records;
    out.update_dirty();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FieldDef, TableSchema};
    use crate::tbl::DEFAULT_TBL_VERSION;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn t(name: &str) -> Table {
        let fields = vec![
            FieldDef { name: "id".into(), desc: "编号".into(), tbl_type: "int".into(), export: Export::ClientServer , aux: None, source_col: None},
            FieldDef { name: "name".into(), desc: "名字".into(), tbl_type: "str".into(), export: Export::ClientServer , aux: None, source_col: None},
        ];
        Table {
            name: name.to_string(),
            original_name: name.to_string(),
            path: PathBuf::from(format!("{}.tbl", name)),
            schema: TableSchema { fields: fields.clone() },
            records: vec![vec!["1".into(), "alice".into()]],
            dirty: false, deleted: false,
            original_records: vec![vec!["1".into(), "alice".into()]],
            original_fields: fields,
            saved: false,
            fmt_ver: DEFAULT_TBL_VERSION,
            display_field: None,
            original_display_field: None,

            rules: Vec::new(),
            original_rules: Vec::new(),
        }
    }

    fn c(name: &str) -> Constant {
        let snap = vec![ConstEntry {
            name: "FOO".into(), tbl_type: "int".into(), value: "42".into(),
            export: Export::ClientServer, desc: "示例常量".into(),
        }];
        Constant {
            name: name.into(),
            original_name: name.into(),
            path: PathBuf::from(format!("{}.tbl", name)),
            entries: snap.clone(),
            dirty: false, deleted: false, original_entries: snap, saved: false,
        }
    }

    fn e(name: &str) -> EnumDef {
        EnumDef {
            name: name.into(),
            original_name: name.into(),
            path: PathBuf::from(format!("{}.tbl", name)),
            entries: vec![
                EnumEntry { id: "1".into(), name: "RED".into(), desc: "红".into() },
            ],
            dirty: false, deleted: false, original_entries: vec![EnumEntry { id: "1".into(), name: "RED".into(), desc: "红".into() }], saved: false,
            display_field: None,
            original_display_field: None,

            rules: Vec::new(),
            original_rules: Vec::new(),
        }
    }

    fn g(name: &str, table_names: &[&str]) -> Group {
        Group {
            name: name.into(),
            original_name: name.into(),
            dir: PathBuf::from(name),
            tables: table_names.iter().map(|n| t(n)).collect(),
            constants: vec![],
            enums: vec![],
            structs: Vec::new(),
            is_new: false,
            storage: crate::model::GroupStorage::Tbl, book_stamp: None,
        }
    }

    fn g_mixed() -> Group {
        Group {
            name: "hero".into(),
            original_name: "hero".into(),
            dir: PathBuf::from("hero"),
            tables: vec![t("t1")],
            constants: vec![c("c1")],
            enums: vec![e("e1")],
            structs: Vec::new(),
            is_new: false,
            storage: crate::model::GroupStorage::Tbl, book_stamp: None,
        }
    }

    fn t_date() -> Table {
        let fields = vec![
            FieldDef { name: "id".into(), desc: "编号".into(), tbl_type: "int".into(), export: Export::ClientServer, aux: None, source_col: None},
            FieldDef { name: "start_at".into(), desc: "开始时间".into(), tbl_type: "date".into(), export: Export::ClientServer, aux: None, source_col: None},
        ];
        Table {
            name: "Timed".into(),
            original_name: "Timed".into(),
            path: PathBuf::from("Timed.tbl"),
            schema: TableSchema { fields: fields.clone() },
            records: vec![
                vec!["1".into(), "1704067200000".into()],
                vec!["2".into(), "1717200000000".into()],
            ],
            dirty: false, deleted: false,
            original_records: vec![
                vec!["1".into(), "1704067200000".into()],
                vec!["2".into(), "1717200000000".into()],
            ],
            original_fields: fields,
            saved: false,
            fmt_ver: DEFAULT_TBL_VERSION,
            display_field: None, original_display_field: None,
            rules: Vec::new(), original_rules: Vec::new(),
        }
    }

    fn c_date() -> Constant {
        Constant {
            name: "TimeConst".into(),
            original_name: "TimeConst".into(),
            path: PathBuf::from("TimeConst.tbl"),
            original_entries: vec![ConstEntry {
                name: "OPEN_AT".into(),
                tbl_type: "date".into(),
                value: "1704067200000".into(),
                export: Export::ClientServer,
                desc: "开服时间".into(),
            }],
            entries: vec![ConstEntry {
                name: "OPEN_AT".into(),
                tbl_type: "date".into(),
                value: "1704067200000".into(),
                export: Export::ClientServer,
                desc: "开服时间".into(),
            }],
            dirty: false, deleted: false, saved: false,
        }
    }

    /// 临时 xlsx 文件包装：drop 时自动删除。
    struct TempXlsx(PathBuf);
    impl TempXlsx {
        fn new(bytes: &[u8]) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir()
                .join(format!("tablet_excel_test_{}_{}.xlsx", std::process::id(), n));
            std::fs::write(&path, bytes).unwrap();
            Self(path)
        }
    }
    impl Drop for TempXlsx {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn xlsx_magic_bytes() {
        let bytes = export_table_book(&t("T")).unwrap();
        assert_eq!(&bytes[..4], b"PK\x03\x04");
    }

    #[test]
    fn sheet_name_sanitize() {
        assert_eq!(sanitize_sheet_name("a/b:c"), "a_b_c");
        assert_eq!(sanitize_sheet_name(""), "Sheet");
        let long = "x".repeat(50);
        assert_eq!(sanitize_sheet_name(&long).chars().count(), 31);
    }

    // ----- export_group_book: filter mode -----

    #[test]
    fn group_book_full_default_ok() {
        let group = g("hero", &["t1", "t2", "t3"]);
        let bytes = export_group_book(&group, None).unwrap();
        assert_eq!(&bytes[..4], b"PK\x03\x04");
    }

    #[test]
    fn group_book_include_subset_smaller_than_full() {
        let group = g("hero", &["t1", "t2", "t3"]);
        let full = export_group_book(&group, None).unwrap();
        let subset = export_group_book(&group, Some(&["t1", "t2"])).unwrap();
        // 子集少一个 sheet，xlsx 字节应严格小于全集
        assert!(
            subset.len() < full.len(),
            "subset bytes {} should be < full bytes {}",
            subset.len(), full.len()
        );
    }

    #[test]
    fn group_book_include_empty_slice_errs() {
        let group = g("hero", &["t1"]);
        let err = export_group_book(&group, Some(&[])).unwrap_err();
        let msg = format!("{}", err);
        assert!(msg.contains("不能为空"), "got: {}", msg);
    }

    #[test]
    fn group_book_include_unknown_errs_with_name() {
        let group = g("hero", &["t1"]);
        let err = export_group_book(&group, Some(&["t1", "ghost"])).unwrap_err();
        let msg = format!("{}", err);
        assert!(msg.contains("ghost"), "错误信息应包含未匹配的名字 'ghost'，got: {}", msg);
        assert!(msg.contains("hero"), "错误信息应包含 group 名 'hero'，got: {}", msg);
    }

    #[test]
    fn group_book_include_order_independent_of_argument_order() {
        // include 列表顺序与 group 内顺序不同时，输出仍按 group 内原顺序，字节应一致
        let group = g("hero", &["alpha", "beta", "gamma"]);
        let a = export_group_book(&group, Some(&["alpha", "beta"])).unwrap();
        let b = export_group_book(&group, Some(&["beta", "alpha"])).unwrap();
        assert_eq!(a.len(), b.len(),
            "include 列表顺序变化不应影响输出，{} vs {}", a.len(), b.len());
    }

    // ----- import_xlsx_into_group: round-trip + 严格校验 -----

    #[test]
    fn import_round_trip_table_only() {
        let group = g("hero", &["t1"]);
        let bytes = export_group_book(&group, None).unwrap();
        let tmp = TempXlsx::new(&bytes);

        let patch = import_xlsx_into_group(&tmp.0, &group).unwrap();
        assert_eq!(patch.patches.len(), 1);
        match &patch.patches[0] {
            NodePatch::Table { name, records, .. } => {
                assert_eq!(name, "t1");
                assert_eq!(records, &group.tables[0].records);
            }
            _ => panic!("expected Table patch, got {:?}", patch.patches[0]),
        }
    }

    #[test]
    fn import_round_trip_mixed_group() {
        let group = g_mixed();
        let bytes = export_group_book(&group, None).unwrap();
        let tmp = TempXlsx::new(&bytes);

        let patch = import_xlsx_into_group(&tmp.0, &group).unwrap();
        assert_eq!(patch.patches.len(), 3);
        // 顺序：tables → constants → enums
        match &patch.patches[0] {
            NodePatch::Table { name, records, .. } => {
                assert_eq!(name, "t1");
                assert_eq!(records, &group.tables[0].records);
            }
            _ => panic!("[0] expected Table"),
        }
        match &patch.patches[1] {
            NodePatch::Constant { name, entries } => {
                assert_eq!(name, "c1");
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].name, "FOO");
                assert_eq!(entries[0].tbl_type, "int");
                assert_eq!(entries[0].value, "42");
                assert_eq!(entries[0].export, Export::ClientServer);
                assert_eq!(entries[0].desc, "示例常量");
            }
            _ => panic!("[1] expected Constant"),
        }
        match &patch.patches[2] {
            NodePatch::Enum { name, entries } => {
                assert_eq!(name, "e1");
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].id, "1");
                assert_eq!(entries[0].name, "RED");
                assert_eq!(entries[0].desc, "红");
            }
            _ => panic!("[2] expected Enum"),
        }
    }

    #[test]
    fn date_round_trip_through_xlsx_export_and_import() {
        let group = Group {
            name: "time".into(),
            original_name: "time".into(),
            dir: PathBuf::from("time"),
            tables: vec![t_date()],
            constants: vec![c_date()],
            enums: vec![],
            structs: Vec::new(),
            is_new: false,
            storage: crate::model::GroupStorage::Tbl,
            book_stamp: None,
        };
        let bytes = export_group_book(&group, None).unwrap();
        let tmp = TempXlsx::new(&bytes);
        let patch = import_xlsx_into_group(&tmp.0, &group).unwrap();
        match &patch.patches[0] {
            NodePatch::Table { records, .. } => assert_eq!(records, &group.tables[0].records),
            _ => panic!("expected Table patch"),
        }
        match &patch.patches[1] {
            NodePatch::Constant { entries, .. } => assert_eq!(entries[0].value, "1704067200000"),
            _ => panic!("expected Constant patch"),
        }
    }

    #[test]
    fn date_round_trip_through_fresh_xlsx_group_loader() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!(
            "tablet_date_group_{}_{}.xlsx",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()
        ));
        let group = Group {
            name: "time".into(),
            original_name: "time".into(),
            dir: dir.clone(),
            tables: vec![t_date()],
            constants: vec![c_date()],
            enums: vec![],
            structs: Vec::new(),
            is_new: false,
            storage: crate::model::GroupStorage::Xlsx,
            book_stamp: None,
        };
        write_fresh_group(&path, &group).unwrap();
        let loaded = crate::project::load_xlsx_group_all_sheets("time", &dir, &path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded.tables[0].records, group.tables[0].records);
        assert_eq!(loaded.constants[0].entries[0].value, "1704067200000");
    }

    #[test]
    fn import_unknown_sheet_errs() {
        // 写出 group_a (含 t1)；用 group_b (含 other) 去 import → t1 是未匹配 sheet
        let group_a = g("hero", &["t1"]);
        let bytes = export_group_book(&group_a, None).unwrap();
        let tmp = TempXlsx::new(&bytes);

        let group_b = g("hero", &["other"]);
        let err = import_xlsx_into_group(&tmp.0, &group_b).unwrap_err();
        let msg = format!("{}", err);
        assert!(msg.contains("t1"), "应提及未匹配的 sheet 't1'，got: {}", msg);
    }

    #[test]
    fn import_missing_sheet_errs() {
        // 写出 group (含 t1+t2) 仅 include t1；用完整 group 去 import → t2 缺失
        let group = g("hero", &["t1", "t2"]);
        let bytes = export_group_book(&group, Some(&["t1"])).unwrap();
        let tmp = TempXlsx::new(&bytes);

        let err = import_xlsx_into_group(&tmp.0, &group).unwrap_err();
        let msg = format!("{}", err);
        assert!(msg.contains("t2"), "应提及缺失的 sheet 't2'，got: {}", msg);
    }

    #[test]
    fn import_header_changes_update_fields() {
        // Univer / Excel 里改了表头：回读要以 workbook 为准（不再报“表头不一致”）。
        let group_a = g("hero", &["t1"]);
        let bytes = export_group_book(&group_a, None).unwrap();
        let tmp = TempXlsx::new(&bytes);

        let mut group_b = g("hero", &["t1"]);
        group_b.tables[0].schema.fields[1].name = "alias".into(); // 内存里是旧名

        let patch = import_xlsx_into_group(&tmp.0, &group_b).expect("表头变化应能回读");
        let NodePatch::Table { fields, records, .. } = &patch.patches[0] else { panic!() };
        let fields = fields.as_ref().expect("应带回字段结构");
        assert_eq!(fields[1].name, "name", "以 workbook 表头为准");
        assert_eq!(records[0][1], "alice");
    }

    #[test]
    fn import_new_invalid_column_becomes_aux() {
        let group = g("hero", &["t1"]);
        let dir = std::env::temp_dir().join(format!(
            "tablet_import_aux_{}_{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hero.xlsx");
        let mut wb = rust_xlsxwriter::Workbook::new();
        let ws = wb.add_worksheet();
        ws.set_name("t1").unwrap();
        for (r, row) in [
            ["编号", "名字", "策划备注"],
            ["cs", "cs", "随便"],
            ["int", "str", "任意类型"],
            ["id", "name", "备注"],
            ["1", "alice", "保留"],
        ].iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                ws.write_string(r as u32, c as u16, *v).unwrap();
            }
        }
        std::fs::write(&path, wb.save_to_buffer().unwrap()).unwrap();

        let patch = import_xlsx_into_group(&path, &group).expect("新增非规范列应回读为辅助列");
        let NodePatch::Table { fields, records, .. } = &patch.patches[0] else { panic!() };
        let fields = fields.as_ref().unwrap();
        assert_eq!(fields.len(), 3);
        assert!(fields[2].is_aux());
        assert_eq!(fields[2].label(), "备注");
        assert_eq!(records[0][2], "保留");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ----- tbl 文本镜像 -----

    fn unique_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tablet_tbl_mirror_{}_{}_{}",
            label,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn mirror_group() -> Group {
        let mut table = t("t1");
        table.schema.fields.push(FieldDef {
            name: "aux_1".into(),
            desc: "策划备注".into(),
            tbl_type: "str".into(),
            export: Export::ClientServer,
            aux: Some(crate::model::AuxMeta {
                label: "备注".into(),
                raw_export: "随便".into(),
            }),
            source_col: Some(3),
        });
        table.records[0].push("private".into());
        let mut group = g("hero", &[]);
        group.storage = crate::model::GroupStorage::Xlsx;
        group.tables = vec![table];
        group
    }

    #[test]
    fn tbl_mirror_round_trip_updates_data_and_keeps_aux() {
        let dir = unique_dir("roundtrip");
        let mut group = mirror_group();
        let summary = export_group_tbl(&group, &dir, &[]).unwrap();
        assert_eq!(summary.nodes, vec!["t1"]);

        let path = dir.join("t1.tbl");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("@aux"), "私有列不进文本镜像:\n{}", text);
        assert!(!text.contains("private"), "私有列数据不进文本镜像:\n{}", text);

        std::fs::write(&path, text.replace("alice", "bob")).unwrap();
        let updated = import_group_tbl(&mut group, &dir, None).unwrap();
        assert_eq!(updated, vec!["t1"]);
        let table = &group.tables[0];
        assert_eq!(table.records[0][1], "bob");
        let aux = table.schema.fields.last().unwrap();
        assert!(aux.is_aux());
        assert_eq!(aux.source_col, Some(3), "私有列要保留原列号");
        assert_eq!(table.records[0][2], "private", "私有列数据不能被导入覆盖");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tbl_mirror_rejects_unknown_nodes() {
        let dir = unique_dir("unknown");
        let mut group = mirror_group();
        std::fs::write(dir.join("Ghost.tbl"), serialize_table(&t("Ghost"))).unwrap();
        let err = import_group_tbl(&mut group, &dir, None).unwrap_err();
        let msg = format!("{}", err);
        assert!(msg.contains("只允许更新已有节点"), "got: {}", msg);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tbl_mirror_export_rejects_unknown_include() {
        let dir = unique_dir("include");
        let group = mirror_group();
        let err = export_group_tbl(&group, &dir, &["Nope".into()]).unwrap_err();
        assert!(format!("{}", err).contains("Nope"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ----- cell_to_string -----

    #[test]
    fn cell_to_string_float_integer_unwrap() {
        // calamine 把整数读成 Float(1.0) 时不应保留 ".0"
        assert_eq!(cell_to_string(&Data::Float(1.0)), "1");
        assert_eq!(cell_to_string(&Data::Float(42.0)), "42");
        assert_eq!(cell_to_string(&Data::Float(1.5)), "1.5");
        assert_eq!(cell_to_string(&Data::Int(42)), "42");
        assert_eq!(cell_to_string(&Data::Bool(true)), "true");
        assert_eq!(cell_to_string(&Data::Empty), "");
        assert_eq!(cell_to_string(&Data::String("hi".into())), "hi");
    }
}






