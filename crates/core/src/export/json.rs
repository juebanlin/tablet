use anyhow::Result;
use serde_json::{Value, Map, json};
use crate::model::*;
use crate::types::*;
use super::{EmptyStrategy, LineEnding, parse_base_value};
use super::sep_meta::{collect_used_sep_keys_constant, collect_used_sep_keys_table};

fn is_struct_column(tbl_type: &TblType, structs: &std::collections::HashSet<String>) -> bool {
    match tbl_type.paradigm {
        Paradigm::Ref => tbl_type.ref_name.as_deref().is_some_and(|n| structs.contains(n)),
        Paradigm::List => matches!(tbl_type.params.first(), Some(TypeParam::Ref(n)) if structs.contains(n)),
        _ => false,
    }
}

fn value_to_json(raw: &str, tbl_type: &TblType) -> Value {
    match tbl_type.paradigm {
        Paradigm::Base => match &tbl_type.params[0] {
            TypeParam::Base(bt) => parse_base_value(raw, bt),
            TypeParam::Ref(_) => parse_base_value(raw, &BaseType::Int),
        },
        // 引用类型：数据层永远是 int(id)
        Paradigm::Ref => parse_base_value(raw, &BaseType::Int),
        _ => Value::from(raw),
    }
}

/// 数据文件是前后端共用的全集：除「不导出」外都写，代码生成再按端过滤。
fn is_exported(export: &Export) -> bool {
    !matches!(export, Export::None)
}

/// 按 `used_keys` 裁剪输出 _sep 对象。空集返回 None —— 调用方据此决定是否插入 _sep wrapper。
fn build_sep_meta(sep: &SeparatorsSection, used_keys: &std::collections::BTreeSet<SepKey>) -> Option<Value> {
    if used_keys.is_empty() {
        return None;
    }
    let mut obj = Map::new();
    for k in SepKey::ALL {
        if used_keys.contains(&k) {
            obj.insert(k.as_export_key().to_string(), json!(k.get(sep)));
        }
    }
    Some(Value::Object(obj))
}

pub fn export_table(table: &Table, strategy: &EmptyStrategy) -> Value {
    export_table_with_structs(table, strategy, &std::collections::HashSet::new())
}

pub fn export_table_with_structs(
    table: &Table,
    strategy: &EmptyStrategy,
    structs: &std::collections::HashSet<String>,
) -> Value {
    let fields = &table.schema.fields;
    let export_cols: Vec<(usize, &FieldDef)> = fields.iter().enumerate()
        .filter(|(_, f)| !f.is_aux() && (f.exported(crate::type_pair::Side::Client) || f.exported(crate::type_pair::Side::Server)))
        .collect();

    let rows: Vec<Value> = table.records.iter().map(|record| {
        let mut obj = Map::new();
        for &(col, field) in &export_cols {
            let raw = record.get(col).map(|s| s.as_str()).unwrap_or("");
            // 数据文件 key 直接用 .tbl 源名（@01.8.1）：全链路可 grep，且与各后端生成代码里的查表 key 一致
            let key = field.name.clone();
            let tbl_type = TblType::parse(&field.canonical_type());

            if raw.is_empty() {
                match strategy {
                    EmptyStrategy::Omit => continue,
                    EmptyStrategy::Null => { obj.insert(key, Value::Null); }
                    EmptyStrategy::Empty => { obj.insert(key, Value::from("")); }
                }
            } else if let Some(t) = &tbl_type {
                // Struct 列（及列表）先保持原始文本；代码生成阶段再解析。
                if is_struct_column(t, structs) {
                    obj.insert(key, Value::from(raw));
                } else {
                    obj.insert(key, value_to_json(raw, t));
                }
            } else {
                obj.insert(key, Value::from(raw));
            }
        }
        Value::Object(obj)
    }).collect();

    Value::Array(rows)
}

pub fn export_constant(constant: &Constant, strategy: &EmptyStrategy) -> Value {
    export_constant_with_structs(constant, strategy, &std::collections::HashSet::new())
}

pub fn export_constant_with_structs(
    constant: &Constant,
    strategy: &EmptyStrategy,
    structs: &std::collections::HashSet<String>,
) -> Value {
    let mut obj = Map::new();
    for entry in &constant.entries {
        if !is_exported(&entry.export) { continue; }
        if entry.name.is_empty() { continue; }

        let key = entry.name.clone();
        let tbl_type = TblType::parse(&entry.tbl_type);

        if entry.value.is_empty() {
            match strategy {
                EmptyStrategy::Omit => continue,
                EmptyStrategy::Null => { obj.insert(key, Value::Null); }
                EmptyStrategy::Empty => { obj.insert(key, Value::from("")); }
            }
        } else if let Some(t) = &tbl_type {
            if is_struct_column(t, structs) {
                obj.insert(key, Value::from(entry.value.as_str()));
            } else {
                obj.insert(key, value_to_json(&entry.value, t));
            }
        } else {
            obj.insert(key, Value::from(entry.value.as_str()));
        }
    }
    Value::Object(obj)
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

        let v = export_table(&t, &EmptyStrategy::Null);
        let row = &v[0];
        assert!(row.get("id").is_some());
        assert!(row.get("client_only").is_some(), "数据全集要含客户端字段: {}", v);
        assert!(row.get("server_only").is_some(), "数据全集要含服务器字段: {}", v);
        assert!(row.get("hidden").is_none(), "不导出字段不能进数据: {}", v);
    }

    #[test]
    fn auxiliary_columns_are_not_exported() {
        use super::super::test_fixtures::{field, table};
        let mut t = table("Item", vec![field("id", "ID", "int"), field("name", "名字", "str")]);
        t.schema.fields.push(crate::model::FieldDef {
            name: "aux_1".into(), desc: "策划备注".into(), tbl_type: "任意".into(),
            export: crate::model::Export::ClientServer,
            aux: Some(crate::model::AuxMeta { label: "备注".into(), raw_export: "随便".into() }),
         source_col: None,});
        t.records.push(vec!["1".into(), "亚瑟".into(), "内部备注".into()]);
        let v = export_table(&t, &EmptyStrategy::Null);
        let row = &v[0];
        assert!(row.get("id").is_some());
        assert!(row.get("name").is_some());
        assert!(row.get("aux_1").is_none(), "辅助列不能导出: {}", v);
        assert!(row.get("备注").is_none(), "辅助列原始表头也不能导出: {}", v);
    }

    #[test]
    fn data_key_is_the_source_field_name() {
        // 数据文件的 key 直接用 .tbl 源名（snake_case），不再转 camelCase——
        // 这样 .tbl / 数据文件 / 各后端 gen 出来的查表 key 全链路同名（@01.8.1）
        use super::super::test_fixtures::{field, table};
        let mut t = table("Item", vec![field("id", "物品 ID", "int"), field("stack_max", "堆叠上限", "int")]);
        t.records.push(vec!["1".to_string(), "99".to_string()]);

        let v = export_table(&t, &EmptyStrategy::Null);
        let row = &v[0];
        assert!(row.get("stack_max").is_some(), "key 应是源名: {}", v);
        assert!(row.get("stackMax").is_none(), "不该出现 camelCase key: {}", v);
    }
}

fn struct_names(project: &Project) -> std::collections::HashSet<String> {
    project
        .groups
        .iter()
        .flat_map(|g| g.structs.iter())
        .filter(|s| !s.deleted)
        .map(|s| s.name.clone())
        .collect()
}

pub fn export_all_json(project: &Project) -> Result<super::ExportResult> {
    super::check_project_node_name_collisions(project)?;
    let export_cfg = &project.config.export;

    let data_output = export_cfg.server.as_ref()
        .and_then(|s| s.data_output.as_deref())
        .unwrap_or("gen/server/data");

    let strategy_str = export_cfg.json.as_ref()
        .and_then(|j| j.empty_as.map(|e| e.as_str()))
        .unwrap_or("null");
    let strategy = EmptyStrategy::from_json_config(strategy_str);

    let line_ending = LineEnding::from_config(
        export_cfg.line_ending.map(|l| l.as_str())
            .unwrap_or("lf")
    );
    let encoding = export_cfg.encoding.map(|e| e.as_str())
        .unwrap_or("utf-8").to_string();
    let opts = super::ExportOptions { line_ending, encoding };

    let sep = &project.schema.separators;
    let structs = struct_names(project);
    let output_dir = project.export_root().join(data_output).join("json");
    let mut collected = Vec::new();

    for group in &project.groups {
        for table in &group.tables {
            if table.deleted { continue; }
            let data = export_table_with_structs(table, &strategy, &structs);
            let used = collect_used_sep_keys_table(table);
            let mut wrapper = Map::new();
            if let Some(meta) = build_sep_meta(sep, &used) {
                wrapper.insert("_sep".to_string(), meta);
            }
            wrapper.insert("data".to_string(), data);
            let file_path = output_dir.join(format!("{}.json", &table.name));
            let content = serde_json::to_string_pretty(&Value::Object(wrapper))?;
            collected.push((file_path, content.clone()));
        }

        for constant in &group.constants {
            if constant.deleted { continue; }
            let data = export_constant_with_structs(constant, &strategy, &structs);
            let used = collect_used_sep_keys_constant(constant);
            let mut wrapper = Map::new();
            if let Some(meta) = build_sep_meta(sep, &used) {
                wrapper.insert("_sep".to_string(), meta);
            }
            wrapper.insert("data".to_string(), data);
            let file_path = output_dir.join(format!("{}.json", &constant.name));
            let content = serde_json::to_string_pretty(&Value::Object(wrapper))?;
            collected.push((file_path, content.clone()));
        }
    }

    super::sync_export_dir(&output_dir, "json", collected, &opts)
}

pub fn export_json_filtered(project: &Project, filter: &super::DataFilter) -> Result<super::ExportResult> {
    super::check_project_node_name_collisions(project)?;
    let export_cfg = &project.config.export;

    let data_output = export_cfg.server.as_ref()
        .and_then(|s| s.data_output.as_deref())
        .unwrap_or("gen/server/data");

    let strategy_str = export_cfg.json.as_ref()
        .and_then(|j| j.empty_as.map(|e| e.as_str()))
        .unwrap_or("null");
    let strategy = EmptyStrategy::from_json_config(strategy_str);

    let line_ending = LineEnding::from_config(
        export_cfg.line_ending.map(|l| l.as_str())
            .unwrap_or("lf")
    );
    let encoding = export_cfg.encoding.map(|e| e.as_str())
        .unwrap_or("utf-8").to_string();
    let opts = super::ExportOptions { line_ending, encoding };

    let sep = &project.schema.separators;
    let structs = struct_names(project);
    let output_dir = project.export_root().join(data_output).join("json");
    let mut collected = Vec::new();

    for group in &project.groups {
        if !filter.matches_group(&group.name) { continue; }
        for table in &group.tables {
            if table.deleted { continue; }
            if !filter.matches_node(&table.name) { continue; }
            let data = export_table_with_structs(table, &strategy, &structs);
            let used = collect_used_sep_keys_table(table);
            let mut wrapper = Map::new();
            if let Some(meta) = build_sep_meta(sep, &used) {
                wrapper.insert("_sep".to_string(), meta);
            }
            wrapper.insert("data".to_string(), data);
            let file_path = output_dir.join(format!("{}.json", &table.name));
            let content = serde_json::to_string_pretty(&Value::Object(wrapper))?;
            collected.push((file_path, content.clone()));
        }

        for constant in &group.constants {
            if constant.deleted { continue; }
            if !filter.matches_node(&constant.name) { continue; }
            let data = export_constant_with_structs(constant, &strategy, &structs);
            let used = collect_used_sep_keys_constant(constant);
            let mut wrapper = Map::new();
            if let Some(meta) = build_sep_meta(sep, &used) {
                wrapper.insert("_sep".to_string(), meta);
            }
            wrapper.insert("data".to_string(), data);
            let file_path = output_dir.join(format!("{}.json", &constant.name));
            let content = serde_json::to_string_pretty(&Value::Object(wrapper))?;
            collected.push((file_path, content.clone()));
        }
    }

    super::sync_export_dir(&output_dir, "json", collected, &opts)
}
