use std::collections::BTreeSet;
use std::fmt::Write;
use anyhow::Result;
use crate::model::*;
use crate::types::{SepKey, SeparatorsSection};
use super::{EmptyStrategy, LineEnding};
use super::sep_meta::{collect_used_sep_keys_constant, collect_used_sep_keys_table};

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn attr_escape(s: &str) -> String {
    xml_escape(s)
}

/// 数据文件是前后端共用的全集：除「不导出」外都写，代码生成再按端过滤。
fn is_exported(export: &Export) -> bool {
    !matches!(export, Export::None)
}

/// 仅按 `used_keys` 输出 sep_* attrs。空集返回空串 —— 根元素不带任何 sep_ attr。
fn sep_attrs(sep: &SeparatorsSection, used_keys: &BTreeSet<SepKey>) -> String {
    let mut s = String::new();
    for k in SepKey::ALL {
        if used_keys.contains(&k) {
            write!(s, " sep_{}=\"{}\"", k.as_export_key(), attr_escape(k.get(sep))).unwrap();
        }
    }
    s
}

pub fn export_table_xml(table: &Table, strategy: &EmptyStrategy, sep: &SeparatorsSection) -> String {
    let fields = &table.schema.fields;
    let export_cols: Vec<(usize, &FieldDef)> = fields.iter().enumerate()
        .filter(|(_, f)| !f.is_aux() && is_exported(&f.export))
        .collect();

    let used = collect_used_sep_keys_table(table);

    let mut s = String::new();
    writeln!(s, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>").unwrap();
    writeln!(s, "<list{}>", sep_attrs(sep, &used)).unwrap();

    for record in &table.records {
        writeln!(s, "  <item>").unwrap();
        for &(col, field) in &export_cols {
            let raw = record.get(col).map(|v| v.as_str()).unwrap_or("");
            // 数据文件 key 直接用 .tbl 源名（@01.8.1）
            let key = field.name.clone();

            if raw.is_empty() {
                match strategy {
                    EmptyStrategy::Omit => continue,
                    _ => { writeln!(s, "    <{}></{}>", key, key).unwrap(); }
                }
            } else {
                writeln!(s, "    <{}>{}</{}>", key, xml_escape(raw), key).unwrap();
            }
        }
        writeln!(s, "  </item>").unwrap();
    }

    writeln!(s, "</list>").unwrap();
    s
}

pub fn export_constant_xml(constant: &Constant, strategy: &EmptyStrategy, sep: &SeparatorsSection) -> String {
    let used = collect_used_sep_keys_constant(constant);

    let mut s = String::new();
    writeln!(s, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>").unwrap();
    writeln!(s, "<const{}>", sep_attrs(sep, &used)).unwrap();

    for entry in &constant.entries {
        if !is_exported(&entry.export) { continue; }
        if entry.name.is_empty() { continue; }

        let key = entry.name.clone();

        if entry.value.is_empty() {
            match strategy {
                EmptyStrategy::Omit => continue,
                _ => { writeln!(s, "  <{}></{}>", key, key).unwrap(); }
            }
        } else {
            writeln!(s, "  <{}>{}</{}>", key, xml_escape(&entry.value), key).unwrap();
        }
    }

    writeln!(s, "</const>").unwrap();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_exports_client_and_server_fields_but_not_none() {
        use super::super::test_fixtures::{field, table};
        let mut t = table("Item", vec![
            field("id", "ID", "int"),
            field("client_only", "客户端", "int"),
            field("server_only", "服务器", "int"),
            field("hidden", "不导出", "int"),
        ]);
        t.schema.fields[1].export = crate::model::Export::ClientOnly;
        t.schema.fields[2].export = crate::model::Export::ServerOnly;
        t.schema.fields[3].export = crate::model::Export::None;
        t.records.push(vec!["1".into(), "10".into(), "20".into(), "30".into()]);

        let out = export_table_xml(&t, &EmptyStrategy::Empty, &SeparatorsSection::default());
        assert!(out.contains("<client_only>10</client_only>"), "{}", out);
        assert!(out.contains("<server_only>20</server_only>"), "{}", out);
        assert!(!out.contains("hidden"), "不导出字段不能进数据: {}", out);
    }

    #[test]
    fn data_key_is_the_source_field_name() {
        // 同 json.rs：XML 的节点名也用 .tbl 源名（@01.8.1）
        use super::super::test_fixtures::{field, table};
        let mut t = table("Item", vec![field("id", "物品 ID", "int"), field("stack_max", "堆叠上限", "int")]);
        t.records.push(vec!["1".to_string(), "99".to_string()]);

        let out = export_table_xml(&t, &EmptyStrategy::Empty, &SeparatorsSection::default());
        assert!(out.contains("<stack_max>99</stack_max>"), "节点名应是源名: {}", out);
        assert!(!out.contains("stackMax"), "不该出现 camelCase: {}", out);
    }
}

pub fn export_all_xml(project: &Project) -> Result<super::ExportResult> {
    super::check_project_node_name_collisions(project)?;
    let export_cfg = &project.config.export;

    let data_output = export_cfg.server.as_ref()
        .and_then(|s| s.data_output.as_deref())
        .unwrap_or("gen/server/data");

    let strategy_str = export_cfg.xml.as_ref()
        .and_then(|x| x.empty_as.map(|e| e.as_str()))
        .unwrap_or("empty");
    let strategy = EmptyStrategy::from_xml_config(strategy_str);

    let line_ending = LineEnding::from_config(
        export_cfg.line_ending.map(|l| l.as_str())
            .unwrap_or("lf")
    );
    let encoding = export_cfg.encoding.map(|e| e.as_str())
        .unwrap_or("utf-8").to_string();
    let opts = super::ExportOptions { line_ending, encoding };

    let sep = &project.schema.separators;
    let output_dir = project.export_root().join(data_output).join("xml");
    let mut collected = Vec::new();

    for group in &project.groups {
        for table in &group.tables {
            if table.deleted { continue; }
            let xml = export_table_xml(table, &strategy, sep);
            let file_path = output_dir.join(format!("{}.xml", &table.name));
            collected.push((file_path, xml.clone()));
        }

        for constant in &group.constants {
            if constant.deleted { continue; }
            let xml = export_constant_xml(constant, &strategy, sep);
            let file_path = output_dir.join(format!("{}.xml", &constant.name));
            collected.push((file_path, xml.clone()));
        }
    }

    super::sync_export_dir(&output_dir, "xml", collected, &opts)
}

pub fn export_xml_filtered(project: &Project, filter: &super::DataFilter) -> Result<super::ExportResult> {
    super::check_project_node_name_collisions(project)?;
    let export_cfg = &project.config.export;

    let data_output = export_cfg.server.as_ref()
        .and_then(|s| s.data_output.as_deref())
        .unwrap_or("gen/server/data");

    let strategy_str = export_cfg.xml.as_ref()
        .and_then(|x| x.empty_as.map(|e| e.as_str()))
        .unwrap_or("empty");
    let strategy = EmptyStrategy::from_xml_config(strategy_str);

    let line_ending = LineEnding::from_config(
        export_cfg.line_ending.map(|l| l.as_str())
            .unwrap_or("lf")
    );
    let encoding = export_cfg.encoding.map(|e| e.as_str())
        .unwrap_or("utf-8").to_string();
    let opts = super::ExportOptions { line_ending, encoding };

    let sep = &project.schema.separators;
    let output_dir = project.export_root().join(data_output).join("xml");
    let mut collected = Vec::new();

    for group in &project.groups {
        if !filter.matches_group(&group.name) { continue; }
        for table in &group.tables {
            if table.deleted { continue; }
            if !filter.matches_node(&table.name) { continue; }
            let xml = export_table_xml(table, &strategy, sep);
            let file_path = output_dir.join(format!("{}.xml", &table.name));
            collected.push((file_path, xml.clone()));
        }

        for constant in &group.constants {
            if constant.deleted { continue; }
            if !filter.matches_node(&constant.name) { continue; }
            let xml = export_constant_xml(constant, &strategy, sep);
            let file_path = output_dir.join(format!("{}.xml", &constant.name));
            collected.push((file_path, xml.clone()));
        }
    }

    super::sync_export_dir(&output_dir, "xml", collected, &opts)
}
