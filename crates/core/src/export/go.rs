use std::fmt::Write;
use std::collections::HashSet;
use anyhow::Result;
use crate::model::*;
use crate::types::*;
use super::{to_pascal_case, LineEnding};

const TPL_LOADER: &str = include_str!("../../templates/go/loader.go");
const TPL_PARSER: &str = include_str!("../../templates/go/parser.go");
const TPL_SEP: &str = include_str!("../../templates/go/sep.go");
const TPL_TUPLES: &str = include_str!("../../templates/go/tuples.go");
const TPL_EXAMPLE_GO: &str = include_str!("../../templates/go/example_test.go");

fn is_server_export(export: &Export) -> bool {
    matches!(export, Export::ClientServer | Export::ServerOnly)
}

// 把 .tbl 文件名 / 字段名转换为 Go 文件名（snake_case）
fn to_snake_case(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 { out.push('_'); }
            for lc in c.to_lowercase() { out.push(lc); }
        } else {
            out.push(c);
        }
    }
    out
}

// 字段在 Go 中的导出名（PascalCase）
fn go_field_name(name: &str) -> String {
    to_pascal_case(name)
}

fn go_type_for(tbl_type_str: &str, enum_names: &HashSet<String>) -> String {
    match TblType::parse(tbl_type_str) {
        Some(t) => {
            if t.paradigm == Paradigm::Ref {
                if let Some(name) = &t.ref_name {
                    if enum_names.contains(name) {
                        return format!("{}Enum", name);
                    }
                }
                return "int32".to_string();
            }
            t_go_decl(&t)
        }
        None => "string".to_string(),
    }
}

fn go_type_for_structs(tbl_type_str: &str, enum_names: &HashSet<String>, structs: &HashSet<String>) -> String {
    if let Some(t) = TblType::parse(tbl_type_str) {
        if t.paradigm == Paradigm::Ref {
            if let Some(name) = t.ref_name.as_deref() {
                if structs.contains(name) { return format!("{}Struct", name); }
            }
        }
        if t.paradigm == Paradigm::List {
            if let Some(TypeParam::Ref(name)) = t.params.first() {
                if structs.contains(name) { return format!("[]{}Struct", name); }
            }
        }
    }
    go_type_for(tbl_type_str, enum_names)
}

fn parse_expr_structs(raw: &str, t: &TblType, sep: &str, enum_names: &HashSet<String>, structs: &HashSet<String>, json_structs: &HashSet<String>) -> String {
    if t.paradigm == Paradigm::Ref {
        if let Some(name) = t.ref_name.as_deref() {
            if json_structs.contains(name) { return format!("parse{}StructJson({}, {})", name, raw, sep); }
            if structs.contains(name) { return format!("parse{}Struct({}, {})", name, raw, sep); }
        }
    }
    if t.paradigm == Paradigm::List {
        if let Some(TypeParam::Ref(name)) = t.params.first() {
            if structs.contains(name) {
                return format!("parse{}StructList({}, {})", name, raw, sep);
            }
        }
    }
    parse_expr_for(raw, t, sep, enum_names)
}

// 自定义 go 类型表达：Tuple 用泛型结构体，避免裸数组无法承载混合类型
fn t_go_decl(t: &TblType) -> String {
    let p = &t.params;
    let g = |param: &TypeParam| go_param_type(param);
    match &t.paradigm {
        Paradigm::Base => g(&p[0]),
        Paradigm::Tuple2 => format!("Tuple2[{},{}]", g(&p[0]), g(&p[1])),
        Paradigm::Tuple3 => format!("Tuple3[{},{},{}]", g(&p[0]), g(&p[1]), g(&p[2])),
        Paradigm::Tuple4 => format!("Tuple4[{},{},{},{}]", g(&p[0]), g(&p[1]), g(&p[2]), g(&p[3])),
        Paradigm::Tuple5 | Paradigm::Tuple6 => format!("Tuple{}[{}]", p.len(), go_type_list(p)),
        Paradigm::List => format!("[]{}", g(&p[0])),
        // Go 的 List 与原生数组都是 slice。
        Paradigm::Array => format!("[]{}", g(&p[0])),
        Paradigm::Set => format!("map[{}]struct{{}}", g(&p[0])),
        Paradigm::Map => format!("map[{}]{}", g(&p[0]), g(&p[1])),
        Paradigm::ListTuple2 => format!("[]Tuple2[{},{}]", g(&p[0]), g(&p[1])),
        Paradigm::ListTuple3 => format!("[]Tuple3[{},{},{}]", g(&p[0]), g(&p[1]), g(&p[2])),
        Paradigm::ListTuple4 => format!("[]Tuple4[{},{},{},{}]", g(&p[0]), g(&p[1]), g(&p[2]), g(&p[3])),
        Paradigm::ListTuple5 | Paradigm::ListTuple6 => format!("[]Tuple{}[{}]", p.len(), go_type_list(p)),
        Paradigm::MapTuple2 => format!("map[{}]Tuple2[{},{}]", g(&p[0]), g(&p[1]), g(&p[2])),
        Paradigm::MapTuple3 => format!("map[{}]Tuple3[{},{},{}]", g(&p[0]), g(&p[1]), g(&p[2]), g(&p[3])),
        Paradigm::MapTuple4 => format!("map[{}]Tuple4[{},{},{},{}]", g(&p[0]), g(&p[1]), g(&p[2]), g(&p[3]), g(&p[4])),
        Paradigm::MapTuple5 | Paradigm::MapTuple6 => format!("map[{}]Tuple{}[{}]", g(&p[0]), p.len() - 1, go_type_list(&p[1..])),
        Paradigm::MapList => format!("map[{}][]{}", g(&p[0]), g(&p[1])),
        Paradigm::ListList => format!("[][]{}", g(&p[0])),
        Paradigm::Array2 => format!("[][]{}", g(&p[0])),
        Paradigm::ListListList => format!("[][][]{}", g(&p[0])),
        Paradigm::Array3 => format!("[][][]{}", g(&p[0])),
        Paradigm::ListMap => format!("[]map[{}]{}", g(&p[0]), g(&p[1])),
        Paradigm::MapMap => format!("map[{}]map[{}]{}", g(&p[0]), g(&p[1]), g(&p[2])),
        // 引用类型默认按 table ref 处理，存储 id；enum ref 由调用方根据被引用项 mode 改写
        Paradigm::Ref => "int32".to_string(),
    }
}

// 基础类型的 string→Go 解析函数名
fn base_parse_fn(bt: BaseType) -> &'static str {
    match bt {
        BaseType::Int => "parseInt32",
        BaseType::Long | BaseType::Date => "parseInt64",
        BaseType::Float => "parseFloat32",
        BaseType::Double => "parseFloat64",
        BaseType::Str => "parseStr",
        BaseType::Bool => "parseBool",
        BaseType::Txt => "parseStr",
    }
}

// 参数位的 Go 类型：ref 元素退化为 int32（id）
fn go_param_type(param: &TypeParam) -> String {
    match param {
        TypeParam::Base(bt) => bt.go_type().to_string(),
        TypeParam::Ref(_) => BaseType::Int.go_type().to_string(),
    }
}

// 参数位的 string→Go 解析函数名：ref 元素按 int 解析
fn param_parse_fn(param: &TypeParam) -> &'static str {
    match param {
        TypeParam::Base(bt) => base_parse_fn(*bt),
        TypeParam::Ref(_) => base_parse_fn(BaseType::Int),
    }
}

fn go_type_list(params: &[TypeParam]) -> String {
    params.iter().map(go_param_type).collect::<Vec<_>>().join(",")
}

fn go_fn_list(params: &[TypeParam]) -> String {
    params.iter().map(param_parse_fn).collect::<Vec<_>>().join(", ")
}

// 生成「raw 字符串 → Go 类型」的表达式
// raw_var 是字符串变量名；sep_var 是 SepConfig 变量名
fn parse_expr(raw_var: &str, t: &TblType, sep_var: &str) -> String {
    let p = &t.params;
    let g = |param: &TypeParam| go_param_type(param);
    let f = |param: &TypeParam| param_parse_fn(param);
    match &t.paradigm {
        Paradigm::Base => format!("{}({})", f(&p[0]), raw_var),

        Paradigm::Tuple2 => format!(
            "ParseTuple2({}, {}.Tuple2, {}, {})",
            raw_var, sep_var, f(&p[0]), f(&p[1])
        ),
        Paradigm::Tuple3 => format!(
            "ParseTuple3({}, {}.Tuple3, {}, {}, {})",
            raw_var, sep_var, f(&p[0]), f(&p[1]), f(&p[2])
        ),
        Paradigm::Tuple4 => format!(
            "ParseTuple4({}, {}.Tuple4, {}, {}, {}, {})",
            raw_var, sep_var, f(&p[0]), f(&p[1]), f(&p[2]), f(&p[3])
        ),
        Paradigm::Tuple5 | Paradigm::Tuple6 => {
            let n = p.len();
            format!("ParseTuple{n}({raw}, {sep}.Tuple{n}, {fns})", raw=raw_var, sep=sep_var, fns=go_fn_list(p))
        }

        // ref 元素退化为 int → parseListInt32；数组与 List 的 slice 解析完全一致。
        Paradigm::List | Paradigm::Array => match &p[0] {
            TypeParam::Base(BaseType::Int) | TypeParam::Ref(_) => format!("parseListInt32({}, {}.List)", raw_var, sep_var),
            TypeParam::Base(BaseType::Long) => format!("parseListInt64({}, {}.List)", raw_var, sep_var),
            TypeParam::Base(BaseType::Float) => format!("parseListFloat32({}, {}.List)", raw_var, sep_var),
            TypeParam::Base(BaseType::Double) => format!("parseListFloat64({}, {}.List)", raw_var, sep_var),
            TypeParam::Base(BaseType::Str) => format!("parseListString({}, {}.List)", raw_var, sep_var),
            TypeParam::Base(BaseType::Bool) => format!("parseListBool({}, {}.List)", raw_var, sep_var),
            TypeParam::Base(BaseType::Txt | BaseType::Date) => unreachable!("txt/date not allowed in List"),
        },
        Paradigm::Set => match &p[0] {
            TypeParam::Base(BaseType::Int) | TypeParam::Ref(_) => format!("parseSetInt32({}, {}.Set)", raw_var, sep_var),
            TypeParam::Base(BaseType::Long) => format!("parseSetInt64({}, {}.Set)", raw_var, sep_var),
            TypeParam::Base(BaseType::Float) => format!("parseSetFloat32({}, {}.Set)", raw_var, sep_var),
            TypeParam::Base(BaseType::Double) => format!("parseSetFloat64({}, {}.Set)", raw_var, sep_var),
            TypeParam::Base(BaseType::Str) => format!("parseSetString({}, {}.Set)", raw_var, sep_var),
            TypeParam::Base(BaseType::Bool) => format!("parseSetBool({}, {}.Set)", raw_var, sep_var),
            TypeParam::Base(BaseType::Txt | BaseType::Date) => unreachable!("txt/date not allowed in Set"),
        },

        Paradigm::Map => format!(
            "ParseMap({}, {}.MapKv, {}.MapEntry, {}, {})",
            raw_var, sep_var, sep_var, f(&p[0]), f(&p[1])
        ),

        Paradigm::ListTuple2 => format!(
            "ParseListItems({raw}, {sep}.ListTuple2List, func(s string) Tuple2[{ta},{tb}] {{ return ParseTuple2(s, {sep}.ListTuple2Tuple, {fa}, {fb}) }})",
            raw=raw_var, sep=sep_var,
            ta=g(&p[0]), tb=g(&p[1]),
            fa=f(&p[0]), fb=f(&p[1])
        ),
        Paradigm::ListTuple3 => format!(
            "ParseListItems({raw}, {sep}.ListTuple3List, func(s string) Tuple3[{ta},{tb},{tc}] {{ return ParseTuple3(s, {sep}.ListTuple3Tuple, {fa}, {fb}, {fc}) }})",
            raw=raw_var, sep=sep_var,
            ta=g(&p[0]), tb=g(&p[1]), tc=g(&p[2]),
            fa=f(&p[0]), fb=f(&p[1]), fc=f(&p[2])
        ),
        Paradigm::ListTuple4 => format!(
            "ParseListItems({raw}, {sep}.ListTuple4List, func(s string) Tuple4[{ta},{tb},{tc},{td}] {{ return ParseTuple4(s, {sep}.ListTuple4Tuple, {fa}, {fb}, {fc}, {fd}) }})",
            raw=raw_var, sep=sep_var,
            ta=g(&p[0]), tb=g(&p[1]), tc=g(&p[2]), td=g(&p[3]),
            fa=f(&p[0]), fb=f(&p[1]), fc=f(&p[2]), fd=f(&p[3])
        ),
        Paradigm::ListTuple5 | Paradigm::ListTuple6 => {
            let n = p.len();
            let types = go_type_list(p);
            format!("ParseListItems({raw}, {sep}.ListTuple{n}List, func(s string) Tuple{n}[{types}] {{ return ParseTuple{n}(s, {sep}.ListTuple{n}Tuple, {fns}) }})",
                raw=raw_var, sep=sep_var, fns=go_fn_list(p))
        }

        Paradigm::MapTuple2 => format!(
            "ParseMap({raw}, {sep}.MapTuple2Kv, {sep}.MapTuple2Entry, {fk}, func(s string) Tuple2[{tb},{tc}] {{ return ParseTuple2(s, {sep}.MapTuple2Tuple, {fb}, {fc}) }})",
            raw=raw_var, sep=sep_var,
            tb=g(&p[1]), tc=g(&p[2]),
            fk=f(&p[0]), fb=f(&p[1]), fc=f(&p[2])
        ),
        Paradigm::MapTuple3 => format!(
            "ParseMap({raw}, {sep}.MapTuple3Kv, {sep}.MapTuple3Entry, {fk}, func(s string) Tuple3[{tb},{tc},{td}] {{ return ParseTuple3(s, {sep}.MapTuple3Tuple, {fb}, {fc}, {fd}) }})",
            raw=raw_var, sep=sep_var,
            tb=g(&p[1]), tc=g(&p[2]), td=g(&p[3]),
            fk=f(&p[0]), fb=f(&p[1]), fc=f(&p[2]), fd=f(&p[3])
        ),
        Paradigm::MapTuple4 => format!(
            "ParseMap({raw}, {sep}.MapTuple4Kv, {sep}.MapTuple4Entry, {fk}, func(s string) Tuple4[{tb},{tc},{td},{te}] {{ return ParseTuple4(s, {sep}.MapTuple4Tuple, {fb}, {fc}, {fd}, {fe}) }})",
            raw=raw_var, sep=sep_var,
            tb=g(&p[1]), tc=g(&p[2]), td=g(&p[3]), te=g(&p[4]),
            fk=f(&p[0]), fb=f(&p[1]), fc=f(&p[2]), fd=f(&p[3]), fe=f(&p[4])
        ),
        Paradigm::MapTuple5 | Paradigm::MapTuple6 => {
            let n = p.len() - 1;
            let types = go_type_list(&p[1..]);
            format!("ParseMap({raw}, {sep}.MapTuple{n}Kv, {sep}.MapTuple{n}Entry, {fk}, func(s string) Tuple{n}[{types}] {{ return ParseTuple{n}(s, {sep}.MapTuple{n}Tuple, {fns}) }})",
                raw=raw_var, sep=sep_var, fk=f(&p[0]), fns=go_fn_list(&p[1..]))
        }

        Paradigm::ListList | Paradigm::Array2 => match &p[0] {
            TypeParam::Base(BaseType::Int) | TypeParam::Ref(_) => format!(
                "ParseListItems({raw}, {sep}.ListListList, func(s string) []int32 {{ return parseListInt32(s, {sep}.ListListItem) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Long) => format!(
                "ParseListItems({raw}, {sep}.ListListList, func(s string) []int64 {{ return parseListInt64(s, {sep}.ListListItem) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Float) => format!(
                "ParseListItems({raw}, {sep}.ListListList, func(s string) []float32 {{ return parseListFloat32(s, {sep}.ListListItem) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Double) => format!(
                "ParseListItems({raw}, {sep}.ListListList, func(s string) []float64 {{ return parseListFloat64(s, {sep}.ListListItem) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Str) => format!(
                "ParseListItems({raw}, {sep}.ListListList, func(s string) []string {{ return parseListString(s, {sep}.ListListItem) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Bool) => format!(
                "ParseListItems({raw}, {sep}.ListListList, func(s string) []bool {{ return parseListBool(s, {sep}.ListListItem) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Txt | BaseType::Date) => unreachable!("txt/date not allowed in ListList"),
        },

        Paradigm::ListListList | Paradigm::Array3 => match &p[0] {
            TypeParam::Base(BaseType::Int) => format!(
                "ParseListItems({raw}, {sep}.ListListListOuter, func(s string) [][]int32 {{ return ParseListItems(s, {sep}.ListListListMiddle, func(s2 string) []int32 {{ return parseListInt32(s2, {sep}.ListListListItem) }}) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Long | BaseType::Date) => format!(
                "ParseListItems({raw}, {sep}.ListListListOuter, func(s string) [][]int64 {{ return ParseListItems(s, {sep}.ListListListMiddle, func(s2 string) []int64 {{ return parseListInt64(s2, {sep}.ListListListItem) }}) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Float) => format!(
                "ParseListItems({raw}, {sep}.ListListListOuter, func(s string) [][]float32 {{ return ParseListItems(s, {sep}.ListListListMiddle, func(s2 string) []float32 {{ return parseListFloat32(s2, {sep}.ListListListItem) }}) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Double) => format!(
                "ParseListItems({raw}, {sep}.ListListListOuter, func(s string) [][]float64 {{ return ParseListItems(s, {sep}.ListListListMiddle, func(s2 string) []float64 {{ return parseListFloat64(s2, {sep}.ListListListItem) }}) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Str) => format!(
                "ParseListItems({raw}, {sep}.ListListListOuter, func(s string) [][]string {{ return ParseListItems(s, {sep}.ListListListMiddle, func(s2 string) []string {{ return parseListString(s2, {sep}.ListListListItem) }}) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Bool) => format!(
                "ParseListItems({raw}, {sep}.ListListListOuter, func(s string) [][]bool {{ return ParseListItems(s, {sep}.ListListListMiddle, func(s2 string) []bool {{ return parseListBool(s2, {sep}.ListListListItem) }}) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Ref(_) => format!(
                "ParseListItems({raw}, {sep}.ListListListOuter, func(s string) [][]int32 {{ return ParseListItems(s, {sep}.ListListListMiddle, func(s2 string) []int32 {{ return parseListInt32(s2, {sep}.ListListListItem) }}) }})",
                raw=raw_var, sep=sep_var
            ),
            TypeParam::Base(BaseType::Txt) => unreachable!("txt not allowed in ListListList"),
        },

        Paradigm::ListMap => format!(
            "ParseListItems({raw}, {sep}.ListMapList, func(s string) map[{tk}]{tv} {{ return ParseMap(s, {sep}.ListMapKv, {sep}.ListMapEntry, {fk}, {fv}) }})",
            tk=g(&p[0]), tv=g(&p[1]), raw=raw_var, sep=sep_var,
            fk=f(&p[0]), fv=f(&p[1])
        ),
        Paradigm::MapMap => format!(
            "ParseMap({raw}, {sep}.MapMapKv, {sep}.MapMapEntry, {fk}, func(s string) map[{tik}]{tv} {{ return ParseMap(s, {sep}.MapMapInnerKv, {sep}.MapMapInnerEntry, {fik}, {fv}) }})",
            tik=g(&p[1]), tv=g(&p[2]), raw=raw_var, sep=sep_var,
            fk=f(&p[0]), fik=f(&p[1]), fv=f(&p[2])
        ),
        Paradigm::MapList => match &p[1] {
            TypeParam::Base(BaseType::Int) | TypeParam::Ref(_) => format!(
                "ParseMap({raw}, {sep}.MapListKv, {sep}.MapListEntry, {fk}, func(s string) []int32 {{ return parseListInt32(s, {sep}.MapListItem) }})",
                raw=raw_var, sep=sep_var, fk=f(&p[0])
            ),
            TypeParam::Base(BaseType::Long) => format!(
                "ParseMap({raw}, {sep}.MapListKv, {sep}.MapListEntry, {fk}, func(s string) []int64 {{ return parseListInt64(s, {sep}.MapListItem) }})",
                raw=raw_var, sep=sep_var, fk=f(&p[0])
            ),
            TypeParam::Base(BaseType::Float) => format!(
                "ParseMap({raw}, {sep}.MapListKv, {sep}.MapListEntry, {fk}, func(s string) []float32 {{ return parseListFloat32(s, {sep}.MapListItem) }})",
                raw=raw_var, sep=sep_var, fk=f(&p[0])
            ),
            TypeParam::Base(BaseType::Double) => format!(
                "ParseMap({raw}, {sep}.MapListKv, {sep}.MapListEntry, {fk}, func(s string) []float64 {{ return parseListFloat64(s, {sep}.MapListItem) }})",
                raw=raw_var, sep=sep_var, fk=f(&p[0])
            ),
            TypeParam::Base(BaseType::Str) => format!(
                "ParseMap({raw}, {sep}.MapListKv, {sep}.MapListEntry, {fk}, func(s string) []string {{ return parseListString(s, {sep}.MapListItem) }})",
                raw=raw_var, sep=sep_var, fk=f(&p[0])
            ),
            TypeParam::Base(BaseType::Bool) => format!(
                "ParseMap({raw}, {sep}.MapListKv, {sep}.MapListEntry, {fk}, func(s string) []bool {{ return parseListBool(s, {sep}.MapListItem) }})",
                raw=raw_var, sep=sep_var, fk=f(&p[0])
            ),
            TypeParam::Base(BaseType::Txt | BaseType::Date) => unreachable!("txt/date not allowed in MapList"),
        },

        // 引用类型默认按 table ref 处理 → int32(id)；enum ref 由调用方在生成时改写
        Paradigm::Ref => format!("parseInt32({})", raw_var),
    }
}

fn parse_expr_for(raw_var: &str, t: &TblType, sep_var: &str, enum_names: &HashSet<String>) -> String {
    if t.paradigm == Paradigm::Ref {
        if let Some(name) = &t.ref_name {
            if enum_names.contains(name) {
                return format!("{}Enum(parseInt32({}))", name, raw_var);
            }
        }
        return format!("parseInt32({})", raw_var);
    }
    parse_expr(raw_var, t, sep_var)
}

// PLACEHOLDER_GO_GEN_TPL

pub fn export_all_go(project: &Project) -> Result<super::ExportResult> {
    // Go 字段名走 PascalCase，先挡掉转换后撞名（见 check_key_collision）
    super::check_project_key_collisions(project)?;
    let export_cfg = &project.config.export;
    let server = export_cfg.server.as_ref();
    let go = server.and_then(|s| s.go.as_ref());

    let code_output = go
        .and_then(|g| g.code_output.as_deref())
        .unwrap_or("gen/server/go");
    let pkg = go
        .and_then(|g| g.package.as_deref())
        .unwrap_or("config");

    let line_ending = LineEnding::from_config(
        export_cfg.line_ending.map(|l| l.as_str())
            .unwrap_or("lf")
    );
    let encoding = export_cfg.encoding.map(|e| e.as_str())
        .unwrap_or("utf-8").to_string();
    let custom_regions = go.and_then(|g| g.custom_regions).unwrap_or(true);
    let opts = super::ExportOptions { line_ending, encoding };

    let output_dir = project.export_root().join(code_output).join(pkg);
    // 收的是未编码的源码：保留区间要在 sync_export_dir 里拼接，到那儿再编码
    let mut collected: Vec<(std::path::PathBuf, String)> = Vec::new();

    let render = |tpl: &str| tpl.replace("{{PACKAGE}}", pkg);
    let mut collect = |dir: &std::path::Path, name: &str, content: &str| {
        let path = dir.join(name);
        collected.push((path, content.to_string()));
    };

    collect(&output_dir, "loader.go", &render(TPL_LOADER));
    collect(&output_dir, "parser.go", &render(TPL_PARSER));
    collect(&output_dir, "parse_str.go", &render(GEN_PARSE_STR));
    collect(&output_dir, "sep.go", &render(TPL_SEP));
    collect(&output_dir, "tuples.go", &render(TPL_TUPLES));
    // 仅当项目有表时才生成示例（引用真实首表名，保证可编译；_test.go 不参与 go build）
    if let Some(first_table) = project.groups.iter()
        .flat_map(|g| g.tables.iter())
        .find(|t| !t.deleted) {
        let content = render(TPL_EXAMPLE_GO).replace("{{FIRST_TABLE}}", &first_table.name);
        collect(&output_dir, "example_test.go", &content);
    }

    let enum_names: HashSet<String> = project.groups.iter()
        .flat_map(|g| g.enums.iter())
        .filter(|e| !e.deleted)
        .map(|e| e.name.clone())
        .collect();
    let structs: HashSet<String> = project.groups.iter()
        .flat_map(|g| g.structs.iter())
        .filter(|s| !s.deleted)
        .map(|s| s.name.clone())
        .collect();
    let json_structs: HashSet<String> = project.groups.iter()
        .flat_map(|g| g.structs.iter())
        .filter(|s| !s.deleted && s.encoding == crate::model::StructEncoding::Json)
        .map(|s| s.name.clone())
        .collect();

    for group in &project.groups {
        for st in &group.structs {
            if st.deleted { continue; }
            let content = gen_struct_file(st, pkg, &enum_names, &structs);
            collect(&output_dir, &format!("{}_struct.go", to_snake_case(&st.name)), &content);
        }
        for table in &group.tables {
            if table.deleted { continue; }
            let eff = table.effective_for(crate::type_pair::Side::Server);
            let content = gen_table_tpl(&eff, pkg, &group.name, &enum_names, &structs, &json_structs, custom_regions);
            let filename = format!("{}_tpl.go", to_snake_case(&table.name));
            collect(&output_dir, &filename, &content);
        }

        for constant in &group.constants {
            if constant.deleted { continue; }
            let content = gen_constant_tpl(constant, pkg, &group.name, &enum_names, &structs, &json_structs, custom_regions);
            let filename = format!("{}_tpl.go", to_snake_case(&constant.name));
            collect(&output_dir, &filename, &content);
        }

        for enum_def in &group.enums {
            if enum_def.deleted { continue; }
            let content = gen_enum_file(enum_def, pkg, custom_regions);
            let filename = format!("{}_enum.go", to_snake_case(&enum_def.name));
            collect(&output_dir, &filename, &content);
        }
    }

    super::sync_export_dir(&output_dir, "go", collected, &opts)
}

const GEN_PARSE_STR: &str = r#"package {{PACKAGE}}

// parseStr 仅是 raw 字符串本身（保留接口对称性以便泛型函数复用）
func parseStr(raw string) string { return raw }
"#;

fn gen_struct_file(st: &StructDef, pkg: &str, enum_names: &HashSet<String>, structs: &HashSet<String>) -> String {
    let mut s = String::new();
    let cls = format!("{}Struct", st.name);
    writeln!(s, "package {}", pkg).unwrap();
    writeln!(s).unwrap();
    writeln!(s, "import (").unwrap();
    writeln!(s, "\t\"encoding/json\"").unwrap();
    if st.encoding == crate::model::StructEncoding::Flat {
        writeln!(s, "\t\"strings\"").unwrap();
    }
    writeln!(s, ")").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "type {} struct {{", cls).unwrap();
    for f in &st.fields {
        writeln!(s, "\t{} {} `json:\"{}\"`", go_field_name(&f.name), go_type_for_structs(&f.tbl_type, enum_names, structs), f.name).unwrap();
    }
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();
    // flat parse：JSON Struct 不走字段串入口，统一委托给 JSON 解析。
    writeln!(s, "func parse{}Struct(raw string, sep SepConfig) {} {{", st.name, cls).unwrap();
    if st.encoding == crate::model::StructEncoding::Json {
        writeln!(s, "\treturn parse{}StructJson(raw, sep)", st.name).unwrap();
    } else {
        writeln!(s, "\treturn parse{}StructWithSep(raw, sep, sep.StructField)", st.name).unwrap();
    }
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "func parse{}StructWithSep(raw string, sep SepConfig, fieldSep string) {} {{", st.name, cls).unwrap();
    if st.encoding == crate::model::StructEncoding::Json {
        writeln!(s, "\t_ = fieldSep").unwrap();
        writeln!(s, "\treturn parse{}StructJson(raw, sep)", st.name).unwrap();
    } else {
    writeln!(s, "\tparts := strings.Split(raw, fieldSep)").unwrap();
    writeln!(s, "\tvar o {}", cls).unwrap();
    for (i, f) in st.fields.iter().enumerate() {
        if let Some(t) = TblType::parse(&f.tbl_type) {
            let expr = match &t.paradigm {
                Paradigm::Base => format!("{}(parts[{}])", base_parse_fn(t.params.first().map(|p| match p { TypeParam::Base(bt) => *bt, _ => BaseType::Int }).unwrap_or(BaseType::Int)), i),
                Paradigm::Ref => {
                    if let Some(name) = t.ref_name.as_deref() {
                        if enum_names.contains(name) { format!("{}Enum(parseInt32(parts[{}]))", name, i) }
                        else { format!("parseInt32(parts[{}])", i) }
                    } else { "0".to_string() }
                }
                _ => "nil".to_string(),
            };
            writeln!(s, "\tif len(parts) > {} {{ o.{} = {} }}", i, go_field_name(&f.name), expr).unwrap();
        }
    }
    writeln!(s, "\treturn o").unwrap();
    }
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();
    // json parse
    writeln!(s, "func parse{}StructJson(raw string, sep SepConfig) {} {{", st.name, cls).unwrap();
    writeln!(s, "\tvar o {}", cls).unwrap();
    writeln!(s, "\t_ = json.Unmarshal([]byte(raw), &o)").unwrap();
    writeln!(s, "\treturn o").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();
    // list
    writeln!(s, "func parse{}StructList(raw string, sep SepConfig) []{} {{", st.name, cls).unwrap();
    if st.encoding == crate::model::StructEncoding::Json {
        writeln!(s, "\tvar out []{}", cls).unwrap();
        writeln!(s, "\t_ = json.Unmarshal([]byte(raw), &out)").unwrap();
        writeln!(s, "\treturn out").unwrap();
    } else {
        writeln!(s, "\tvar out []{};", cls).unwrap();
        writeln!(s, "\tif raw == \"\" {{ return out }}").unwrap();
        writeln!(s, "\tfor _, item := range strings.Split(raw, sep.ListStructList) {{ out = append(out, parse{}StructWithSep(item, sep, sep.ListStructField)) }}", st.name).unwrap();
        writeln!(s, "\treturn out").unwrap();
    }
    writeln!(s, "}}").unwrap();
    s
}

fn gen_table_tpl(table: &Table, pkg: &str, _group: &str, enum_names: &HashSet<String>, structs: &HashSet<String>, json_structs: &HashSet<String>, custom_regions: bool) -> String {
    let mut s = String::new();
    let cls = format!("{}Tpl", table.name);
    let key = table.name.clone();

    let fields: Vec<&FieldDef> = table.schema.fields.iter()
        .filter(|f| !f.is_aux() && is_server_export(&f.export))
        .collect();

    writeln!(s, "package {}", pkg).unwrap();
    writeln!(s).unwrap();

    // struct
    writeln!(s, "type {} struct {{", cls).unwrap();
    for f in &fields {
        writeln!(s, "\t{} {} // {}", go_field_name(&f.name), go_type_for_structs(&f.tbl_type, enum_names, structs),
            super::field_comment(&f.desc, &f.tbl_type)).unwrap();
    }
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    // store
    writeln!(s, "var {}_data = map[int32]*{}{{}}", table.name, cls).unwrap();
    writeln!(s).unwrap();

    // parse function
    writeln!(s, "func parse{}(row map[string]string, sep SepConfig) *{} {{", table.name, cls).unwrap();
    writeln!(s, "\tobj := &{}{{}}", cls).unwrap();
    for f in &fields {
        let key_name = &f.name;
        let go_field = go_field_name(&f.name);
        match TblType::parse(&f.tbl_type) {
            Some(t) => {
                writeln!(s, "\tif raw, ok := row[\"{}\"]; ok && raw != \"\" {{", key_name).unwrap();
                writeln!(s, "\t\tobj.{} = {}", go_field, parse_expr_structs("raw", &t, "sep", enum_names, structs, json_structs)).unwrap();
                writeln!(s, "\t}}").unwrap();
            }
            None => {
                writeln!(s, "\tobj.{} = row[\"{}\"]", go_field, key_name).unwrap();
            }
        }
    }
    writeln!(s, "\treturn obj").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    // init register
    writeln!(s, "func init() {{").unwrap();
    writeln!(s, "\tregisterTable(\"{}\", func(rows []map[string]string, sep SepConfig) {{", key).unwrap();
    writeln!(s, "\t\tm := map[int32]*{}{{}}", cls).unwrap();
    writeln!(s, "\t\tfor _, row := range rows {{").unwrap();
    writeln!(s, "\t\t\tobj := parse{}(row, sep)", table.name).unwrap();
    writeln!(s, "\t\t\tm[obj.Id] = obj").unwrap();
    writeln!(s, "\t\t}}").unwrap();
    writeln!(s, "\t\t{}_data = m", table.name).unwrap();
    writeln!(s, "\t}})").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    // accessor functions
    writeln!(s, "func Get{}(id int32) *{} {{ return {}_data[id] }}", table.name, cls, table.name).unwrap();
    writeln!(s).unwrap();
    writeln!(s, "func GetAll{}() map[int32]*{} {{ return {}_data }}", table.name, cls, table.name).unwrap();

    // 保留区间落在**文件末尾**而不是 struct 体里：Go 的方法必须是文件作用域的
    // `func (x *ItemTpl) ...`，塞进 struct 体只能放字段，业务扩展函数就没地方写了
    if custom_regions {
        writeln!(s).unwrap();
        writeln!(s, "{}", super::custom_region("")).unwrap();
    }
    s
}

fn gen_constant_tpl(constant: &Constant, pkg: &str, _group: &str, enum_names: &HashSet<String>, structs: &HashSet<String>, json_structs: &HashSet<String>, custom_regions: bool) -> String {
    let mut s = String::new();
    let cls = format!("{}Tpl", constant.name);
    let key = constant.name.clone();

    let entries: Vec<&ConstEntry> = constant.entries.iter()
        .filter(|e| is_server_export(&e.export) && !e.name.is_empty())
        .collect();

    writeln!(s, "package {}", pkg).unwrap();
    writeln!(s).unwrap();

    // struct
    writeln!(s, "type {} struct {{", cls).unwrap();
    for e in &entries {
        writeln!(s, "\t{} {} // {}", go_field_name(&e.name), go_type_for_structs(&e.tbl_type, enum_names, structs),
            super::field_comment(&e.desc, &e.tbl_type)).unwrap();
    }
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    // store
    writeln!(s, "var {}_data = &{}{{}}", constant.name, cls).unwrap();
    writeln!(s).unwrap();

    // parse function
    writeln!(s, "func parse{}(row map[string]string, sep SepConfig) *{} {{", constant.name, cls).unwrap();
    writeln!(s, "\tobj := &{}{{}}", cls).unwrap();
    for e in &entries {
        let key_name = &e.name;
        let go_field = go_field_name(&e.name);
        match TblType::parse(&e.tbl_type) {
            Some(t) => {
                writeln!(s, "\tif raw, ok := row[\"{}\"]; ok && raw != \"\" {{", key_name).unwrap();
                writeln!(s, "\t\tobj.{} = {}", go_field, parse_expr_structs("raw", &t, "sep", enum_names, structs, json_structs)).unwrap();
                writeln!(s, "\t}}").unwrap();
            }
            None => {
                writeln!(s, "\tobj.{} = row[\"{}\"]", go_field, key_name).unwrap();
            }
        }
    }
    writeln!(s, "\treturn obj").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    // init register
    writeln!(s, "func init() {{").unwrap();
    writeln!(s, "\tregisterConstant(\"{}\", func(row map[string]string, sep SepConfig) {{", key).unwrap();
    writeln!(s, "\t\t{}_data = parse{}(row, sep)", constant.name, constant.name).unwrap();
    writeln!(s, "\t}})").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    // accessor function
    writeln!(s, "func Get{}() *{} {{ return {}_data }}", constant.name, cls, constant.name).unwrap();

    // 保留区间落在**文件末尾**而不是 struct 体里：Go 的方法必须是文件作用域的
    // `func (x *ItemTpl) ...`，塞进 struct 体只能放字段，业务扩展函数就没地方写了
    if custom_regions {
        writeln!(s).unwrap();
        writeln!(s, "{}", super::custom_region("")).unwrap();
    }
    s
}

fn gen_enum_file(enum_def: &EnumDef, pkg: &str, custom_regions: bool) -> String {
    let mut s = String::new();
    let type_name = format!("{}Enum", enum_def.name);

    let valid: Vec<&EnumEntry> = enum_def.entries.iter()
        .filter(|e| !e.id.is_empty() && !e.name.is_empty())
        .collect();

    writeln!(s, "package {}", pkg).unwrap();
    writeln!(s).unwrap();
    writeln!(s, "type {} int32", type_name).unwrap();
    writeln!(s).unwrap();

    let max_name_len = valid.iter()
        .map(|e| e.name.len())
        .max()
        .unwrap_or(0);

    writeln!(s, "const (").unwrap();
    for e in &valid {
        let pad = " ".repeat(max_name_len - e.name.len());
        writeln!(s, "\t{}_{}{} {} = {} // {}",
            type_name, e.name, pad, type_name, e.id, super::comment_line(&e.desc)).unwrap();
    }
    writeln!(s, ")").unwrap();
    writeln!(s).unwrap();

    let desc_var = format!("{}{}Desc", lowercase_first(&enum_def.name), "Enum");
    let by_name_var = format!("{}{}ByName", lowercase_first(&enum_def.name), "Enum");

    writeln!(s, "var {} = map[{}]string{{", desc_var, type_name).unwrap();
    for e in &valid {
        let pad = " ".repeat(max_name_len - e.name.len());
        writeln!(s, "\t{}_{}:{} \"{}\",", type_name, e.name, pad, escape_go_str(&e.desc)).unwrap();
    }
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    writeln!(s, "var {} = map[string]{}{{", by_name_var, type_name).unwrap();
    for e in &valid {
        let pad = " ".repeat(max_name_len - e.name.len());
        writeln!(s, "\t\"{}\":{} {}_{},", e.name, pad, type_name, e.name).unwrap();
    }
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    writeln!(s, "func (h {}) Desc() string {{ return {}[h] }}", type_name, desc_var).unwrap();
    writeln!(s).unwrap();

    writeln!(s, "func (h {}) String() string {{", type_name).unwrap();
    writeln!(s, "\tfor name, val := range {} {{", by_name_var).unwrap();
    writeln!(s, "\t\tif val == h {{").unwrap();
    writeln!(s, "\t\t\treturn name").unwrap();
    writeln!(s, "\t\t}}").unwrap();
    writeln!(s, "\t}}").unwrap();
    writeln!(s, "\treturn \"\"").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    writeln!(s, "func Parse{}(name string) ({}, bool) {{", type_name, type_name).unwrap();
    writeln!(s, "\tv, ok := {}[name]", by_name_var).unwrap();
    writeln!(s, "\treturn v, ok").unwrap();
    writeln!(s, "}}").unwrap();

    // 保留区间落在**文件末尾**而不是 struct 体里：Go 的方法必须是文件作用域的
    // `func (x *ItemTpl) ...`，塞进 struct 体只能放字段，业务扩展函数就没地方写了
    if custom_regions {
        writeln!(s).unwrap();
        writeln!(s, "{}", super::custom_region("")).unwrap();
    }
    s
}

fn lowercase_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_ascii_lowercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

fn escape_go_str(s: &str) -> String {
    // 换行/制表符也要转义：Go 的 "..." 字面量不容许裸换行（desc 会进枚举 Desc 表）
    s.replace('\\', "\\\\").replace('"', "\\\"")
        .replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_ref_maps_to_int_in_go() {
        // S24：复杂类型内 ref 元素退化为 int32
        let no_enum = HashSet::new();
        assert_eq!(go_type_for("List<@Hero>", &no_enum), "[]int32");
        assert_eq!(go_type_for("Set<@Hero>", &no_enum), "map[int32]struct{}");
        assert_eq!(go_type_for("Map<int,@Hero>", &no_enum), "map[int32]int32");

        // List<@Hero> → parseListInt32
        let t = TblType::parse("List<@Hero>").unwrap();
        assert_eq!(parse_expr("raw", &t, "sep"), "parseListInt32(raw, sep.List)");

        // Map<int,List<@Hero>> → value 是 []int32
        let t = TblType::parse("Map<int,List<@Hero>>").unwrap();
        let expr = parse_expr("raw", &t, "sep");
        assert!(expr.contains("[]int32"), "got {}", expr);
        assert!(expr.contains("parseListInt32"), "got {}", expr);
    }

    #[test]
    fn date_maps_to_int64_parser() {
        let no_enum = HashSet::new();
        assert_eq!(go_type_for("date", &no_enum), "int64");
        let t = TblType::parse("date").unwrap();
        assert_eq!(parse_expr("raw", &t, "sep"), "parseInt64(raw)");
    }

    #[test]
    fn nested_tuple_uses_list_tuple2_paradigm() {
        // 对应 Java 运行时那个「List<Tuple2<...>> 先命中 List<?>」的 bug：
        // Go 的解析表达式按 TblType 生成，不存在运行时模板匹配，这里钉住产物。
        let no_enum = HashSet::new();
        assert_eq!(go_type_for("List<Tuple2<int,str>>", &no_enum), "[]Tuple2[int32,string]");
        assert_eq!(
            go_type_for("Map<str,Tuple2<int,int>>", &no_enum),
            "map[string]Tuple2[int32,int32]"
        );

        let t = TblType::parse("List<Tuple2<int,str>>").unwrap();
        let expr = parse_expr("raw", &t, "sep");
        assert!(expr.contains("ParseListItems"), "got {}", expr);
        assert!(expr.contains("ParseTuple2"), "got {}", expr);
        assert!(expr.contains("sep.ListTuple2List"), "got {}", expr);
        assert!(expr.contains("sep.ListTuple2Tuple"), "got {}", expr);
    }

    #[test]
    fn struct_field_comments_use_desc_then_fall_back_to_type() {
        use super::super::test_fixtures::{field, table};
        let t = table("Item", vec![
            field("stack_max", "堆叠上限", "int"),
            field("items", "", "List<@Item>"),
        ]);
        let out = gen_table_tpl(&t, "config", "item", &HashSet::new(), &HashSet::new(), &HashSet::new(), false);
        assert!(out.contains("StackMax int32 // 堆叠上限"), "got:\n{}", out);
        assert!(out.contains("Items []int32 // List<@Item>"), "got:\n{}", out);
        // 查表 key 用 .tbl 源名，不是 camelCase（数据文件同规则，@01.8.1）
        assert!(out.contains(r#"row["stack_max"]"#), "got:\n{}", out);
        assert!(!out.contains(r#"row["stackMax"]"#), "got:\n{}", out);
    }
}
