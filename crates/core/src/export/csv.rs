//! CSV 数据导出：与 JSON / XML 同级的通用数据格式，不绑定任何客户端。
//!
//! 每个 table / constant /（可选）enum 一个 `<Node>.csv`，数据行保持原始单元格文本，
//! 复合类型不拆列；默认导出全端（只排除「不导出」），`--csv-side` 只是可选列过滤。
//! table 可选在字段名行后插入一行类型声明；另输出 `_sep.csv`（分隔符）与 `_meta.csv`（节点类型）。

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;

use crate::model::{ConstEntry, Constant, EnumDef, Export, FieldDef, Project, Table};
use crate::type_pair::{self, Side};
use crate::types::{SepKey, TblType};

use super::{BinSide, ExportOptions, LineEnding};

/// CSV 导出选项。
#[derive(Debug, Clone, Copy)]
pub struct CsvOptions {
    /// 列范围：client / server / all（默认 all，与 JSON/XML 一样导出全集）。
    pub side: BinSide,
    /// 是否在表头后插入一行类型声明（按 side；all 用 canonical）。
    pub include_types: bool,
    /// 是否导出 enum（默认否）。
    pub include_enums: bool,
    /// 是否附带 `_meta.csv`（file→kind，默认否）。
    pub include_meta: bool,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self { side: BinSide::All, include_types: false, include_enums: false, include_meta: false }
    }
}

/// RFC 4180：含逗号 / 引号 / 换行的字段加引号，内部引号翻倍。
fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn write_row(s: &mut String, cells: &[String]) {
    for (i, cell) in cells.iter().enumerate() {
        if i > 0 { s.push(','); }
        s.push_str(&csv_field(cell));
    }
    s.push('\n');
}

fn side_includes(export: &Export, side: BinSide) -> bool {
    match side {
        BinSide::Client => matches!(export, Export::ClientServer | Export::ClientOnly),
        BinSide::Server => matches!(export, Export::ClientServer | Export::ServerOnly),
        BinSide::All => !matches!(export, Export::None),
    }
}

fn field_included(f: &FieldDef, side: BinSide) -> bool {
    if f.is_aux() { return false; }
    // 与 JSON/XML 一致：默认只排除「不导出」；--csv-side 只是可选列过滤。
    if f.is_dual() {
        return match side {
            BinSide::Client => f.exported(Side::Client),
            BinSide::Server => f.exported(Side::Server),
            BinSide::All => f.exported(Side::Client) || f.exported(Side::Server),
        };
    }
    side_includes(&f.export, side)
}

fn field_type(f: &FieldDef, side: BinSide) -> String {
    match side {
        BinSide::All => f.canonical_type(),
        BinSide::Client => f.type_for(Side::Client).unwrap_or_else(|| f.canonical_type()),
        BinSide::Server => f.type_for(Side::Server).unwrap_or_else(|| f.canonical_type()),
    }
}

fn entry_included(e: &ConstEntry, side: BinSide) -> bool {
    if e.name.is_empty() { return false; }
    if e.export == Export::Dual {
        if let Ok(p) = type_pair::parse(&e.tbl_type) {
            return match side {
                BinSide::Client => p.client.is_some(),
                BinSide::Server => p.server.is_some(),
                BinSide::All => p.client.is_some() || p.server.is_some(),
            };
        }
        return false;
    }
    side_includes(&e.export, side)
}

fn entry_type(e: &ConstEntry, side: BinSide) -> String {
    if e.export == Export::Dual {
        if let Ok(p) = type_pair::parse(&e.tbl_type) {
            return match side {
                BinSide::Client => p.client.unwrap_or(p.canonical),
                BinSide::Server => p.server.unwrap_or(p.canonical),
                BinSide::All => p.canonical,
            };
        }
    }
    e.tbl_type.clone()
}

fn collect_type_keys(ty: &str, used: &mut BTreeSet<SepKey>) {
    if let Some(tt) = TblType::parse(ty) {
        used.extend(tt.paradigm.sep_keys().iter().copied());
    }
}

fn collect_sep_keys(tables: &[&Table], constants: &[&Constant], side: BinSide, used: &mut BTreeSet<SepKey>) {
    for t in tables {
        for f in &t.schema.fields {
            if !field_included(f, side) { continue; }
            // 通用 CSV 的 all 模式两侧共用一份数据：双端列把两侧分隔符都带上。
            if side == BinSide::All && f.is_dual() {
                if let Some(ty) = f.type_for(Side::Client) { collect_type_keys(&ty, used); }
                if let Some(ty) = f.type_for(Side::Server) { collect_type_keys(&ty, used); }
            } else {
                collect_type_keys(&field_type(f, side), used);
            }
        }
    }
    for c in constants {
        for e in &c.entries {
            if !entry_included(e, side) { continue; }
            if side == BinSide::All && e.export == Export::Dual {
                if let Ok(p) = type_pair::parse(&e.tbl_type) {
                    if let Some(ty) = p.client { collect_type_keys(&ty, used); }
                    if let Some(ty) = p.server { collect_type_keys(&ty, used); }
                }
            } else {
                collect_type_keys(&entry_type(e, side), used);
            }
        }
    }
}

pub fn export_table_csv(table: &Table, side: BinSide, include_types: bool) -> String {
    let cols: Vec<(usize, &FieldDef)> = table.schema.fields.iter().enumerate()
        .filter(|(_, f)| field_included(f, side))
        .collect();
    let mut s = String::new();
    write_row(&mut s, &cols.iter().map(|(_, f)| f.name.clone()).collect::<Vec<_>>());
    if include_types {
        write_row(&mut s, &cols.iter().map(|(_, f)| field_type(f, side)).collect::<Vec<_>>());
    }
    for record in &table.records {
        let mut row = Vec::with_capacity(cols.len());
        for &(col, _) in &cols {
            row.push(record.get(col).cloned().unwrap_or_default());
        }
        write_row(&mut s, &row);
    }
    s
}

pub fn export_constant_csv(constant: &Constant, side: BinSide) -> String {
    let mut s = String::new();
    write_row(&mut s, &["name".into(), "type".into(), "value".into()]);
    for e in constant.entries.iter().filter(|e| entry_included(e, side)) {
        write_row(&mut s, &[e.name.clone(), entry_type(e, side), e.value.clone()]);
    }
    s
}

pub fn export_enum_csv(enum_def: &EnumDef) -> String {
    let mut s = String::new();
    write_row(&mut s, &["id".into(), "name".into(), "desc".into()]);
    for e in &enum_def.entries {
        if e.id.is_empty() && e.name.is_empty() { continue; }
        write_row(&mut s, &[e.id.clone(), e.name.clone(), e.desc.clone()]);
    }
    s
}

fn export_seps_csv(keys: &BTreeSet<SepKey>, sep: &crate::types::SeparatorsSection) -> String {
    let mut s = String::new();
    write_row(&mut s, &["key".into(), "value".into()]);
    for k in SepKey::ALL {
        if keys.contains(&k) {
            write_row(&mut s, &[k.as_export_key().to_string(), k.get(sep).to_string()]);
        }
    }
    s
}

/// 节点 kind：table / constant / enum / struct。
fn node_kind_of(project: &Project) -> HashMap<String, &'static str> {
    let mut kinds = HashMap::new();
    for g in &project.groups {
        for t in &g.tables {
            if !t.deleted { kinds.insert(t.name.clone(), "table"); }
        }
        for c in &g.constants {
            if !c.deleted { kinds.entry(c.name.clone()).or_insert("constant"); }
        }
        for e in &g.enums {
            if !e.deleted { kinds.entry(e.name.clone()).or_insert("enum"); }
        }
        for st in &g.structs {
            if !st.deleted { kinds.entry(st.name.clone()).or_insert("struct"); }
        }
    }
    kinds
}

fn ref_name_kind(name: &str, kinds: &HashMap<String, &'static str>) -> &'static str {
    kinds.get(name).copied().unwrap_or("unknown")
}

fn metadata_types(f: &FieldDef, side: BinSide) -> Vec<String> {
    if side == BinSide::All && f.is_dual() {
        let mut out = Vec::new();
        if let Some(ty) = f.type_for(Side::Client) { out.push(ty); }
        if let Some(ty) = f.type_for(Side::Server) { out.push(ty); }
        out
    } else {
        vec![field_type(f, side)]
    }
}

fn metadata_entry_types(e: &ConstEntry, side: BinSide) -> Vec<String> {
    if side == BinSide::All && e.export == Export::Dual {
        if let Ok(p) = type_pair::parse(&e.tbl_type) {
            let mut out = Vec::new();
            if let Some(ty) = p.client { out.push(ty); }
            if let Some(ty) = p.server { out.push(ty); }
            return out;
        }
    }
    vec![entry_type(e, side)]
}

/// `_meta.csv`：file → kind。导出的节点 + 被引用到的节点都列出来；
/// 客户端把类型里的 `@X` 换成 `X.csv`，在这里查 kind。
fn export_meta_csv(exported: &BTreeSet<String>, referenced: &BTreeSet<String>, kinds: &HashMap<String, &'static str>) -> String {
    let mut nodes: BTreeSet<String> = exported.clone();
    nodes.extend(referenced.iter().cloned());
    let mut s = String::new();
    write_row(&mut s, &["file".into(), "kind".into()]);
    for n in nodes {
        write_row(&mut s, &[format!("{}.csv", n), ref_name_kind(&n, kinds).to_string()]);
    }
    s
}

fn data_output(project: &Project) -> String {
    project.config.export.server.as_ref()
        .and_then(|s| s.data_output.as_deref())
        .unwrap_or("gen/server/data")
        .to_string()
}

fn export_options(project: &Project) -> ExportOptions {
    let cfg = &project.config.export;
    ExportOptions {
        line_ending: LineEnding::from_config(cfg.line_ending.map(|l| l.as_str()).unwrap_or("lf")),
        encoding: cfg.encoding.map(|e| e.as_str()).unwrap_or("utf-8").to_string(),
    }
}

pub fn export_csv_filtered(project: &Project, filter: &super::DataFilter, opts: CsvOptions) -> Result<super::ExportResult> {
    super::check_project_node_name_collisions(project)?;
    let output_dir = project.export_root().join(data_output(project)).join("csv");
    let options = export_options(project);
    let mut tables: Vec<&Table> = Vec::new();
    let mut constants: Vec<&Constant> = Vec::new();
    let mut enums: Vec<&EnumDef> = Vec::new();
    for group in &project.groups {
        if !filter.matches_group(&group.name) { continue; }
        for t in &group.tables {
            if t.deleted || !filter.matches_node(&t.name) { continue; }
            tables.push(t);
        }
        for c in &group.constants {
            if c.deleted || !filter.matches_node(&c.name) { continue; }
            constants.push(c);
        }
        if opts.include_enums {
            for e in &group.enums {
                if e.deleted || !filter.matches_node(&e.name) { continue; }
                enums.push(e);
            }
        }
    }

    let mut used = BTreeSet::new();
    collect_sep_keys(&tables, &constants, opts.side, &mut used);

    let mut meta: Option<String> = None;
    if opts.include_meta {
        let kinds = node_kind_of(project);
        let mut referenced: BTreeSet<String> = BTreeSet::new();
        for t in &tables {
            for f in &t.schema.fields {
                if !field_included(f, opts.side) { continue; }
                for ty in metadata_types(f, opts.side) {
                    if let Some(tt) = TblType::parse(&ty) {
                        referenced.extend(tt.ref_targets().into_iter().map(str::to_string));
                    }
                }
            }
        }
        for c in &constants {
            for e in &c.entries {
                if !entry_included(e, opts.side) { continue; }
                for ty in metadata_entry_types(e, opts.side) {
                    if let Some(tt) = TblType::parse(&ty) {
                        referenced.extend(tt.ref_targets().into_iter().map(str::to_string));
                    }
                }
            }
        }
        let mut exported: BTreeSet<String> = BTreeSet::new();
        for t in &tables { exported.insert(t.name.clone()); }
        for c in &constants { exported.insert(c.name.clone()); }
        for e in &enums { exported.insert(e.name.clone()); }
        meta = Some(export_meta_csv(&exported, &referenced, &kinds));
    }

    let mut collected = Vec::new();
    for t in tables {
        collected.push((output_dir.join(format!("{}.csv", t.name)), export_table_csv(t, opts.side, opts.include_types)));
    }
    for c in constants {
        collected.push((output_dir.join(format!("{}.csv", c.name)), export_constant_csv(c, opts.side)));
    }
    for e in enums {
        collected.push((output_dir.join(format!("{}.csv", e.name)), export_enum_csv(e)));
    }
    collected.push((
        output_dir.join("_sep.csv"),
        export_seps_csv(&used, &project.schema.separators),
    ));
    if let Some(meta) = meta {
        collected.push((output_dir.join("_meta.csv"), meta));
    }
    super::sync_export_dir(&output_dir, "csv", collected, &options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_fixtures::{field, table};

    #[test]
    fn escapes_rfc4180_fields() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("a\"b"), "\"a\"\"b\"");
        assert_eq!(csv_field("a\nb"), "\"a\nb\"");
    }

    #[test]
    fn table_csv_side_and_types() {
        let mut t = table("Item", vec![
            field("id", "ID", "int"),
            field("client_only", "客户端", "int"),
            field("server_only", "服务器", "long"),
        ]);
        t.schema.fields[1].export = Export::ClientOnly;
        t.schema.fields[2].export = Export::ServerOnly;
        t.records.push(vec!["1".into(), "10".into(), "20".into()]);

        let client = export_table_csv(&t, BinSide::Client, true);
        assert_eq!(client, "id,client_only\nint,int\n1,10\n");
        let server = export_table_csv(&t, BinSide::Server, false);
        assert_eq!(server, "id,server_only\n1,20\n");
        let all = export_table_csv(&t, BinSide::All, false);
        assert_eq!(all, "id,client_only,server_only\n1,10,20\n");
    }

    #[test]
    fn constant_csv_filters_side() {
        let c = Constant {
            name: "C".into(), original_name: "C".into(), path: std::path::PathBuf::new(),
            entries: vec![
                ConstEntry { name: "a".into(), tbl_type: "int".into(), value: "1".into(), export: Export::ClientServer, desc: String::new() },
                ConstEntry { name: "b".into(), tbl_type: "str".into(), value: "x".into(), export: Export::ClientOnly, desc: String::new() },
                ConstEntry { name: "c".into(), tbl_type: "int".into(), value: "3".into(), export: Export::ServerOnly, desc: String::new() },
            ],
            original_entries: Vec::new(), dirty: false, deleted: false, saved: false,
        };
        assert_eq!(export_constant_csv(&c, BinSide::Client), "name,type,value\na,int,1\nb,str,x\n");
        assert_eq!(export_constant_csv(&c, BinSide::Server), "name,type,value\na,int,1\nc,int,3\n");
    }
}
