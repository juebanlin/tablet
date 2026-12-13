//! C++ 服务端导出（分离模式）。
//!
//! 形态：每张表 / 常量 / 枚举一个 `<Name>Tpl.h`（头文件即代码）。
//! 数据复用 json.rs 输出的 `gen/server/data/json/*.json`。
//! 用户在自己的 main.cpp 里：
//!   #define TBL_JSON_LIB_NLOHMANN
//!   #include "all_tpls.h"
//!   game::config::init_json("gen/server/data/json");   // 命名空间默认 game::config，可在配置里改
//!   auto* hero = game::config::HeroBaseTpl::Get(1);
//!
//! 设计要点：
//! - C++17 + nlohmann/json (header-only)
//! - 模板 / `inline` 变量 → 整个生成结果是头文件，避免 .cpp 链接问题
//! - 每个 `<Name>Tpl.h` 通过文件作用域静态对象（`TableRegister` 实例）把自己注册进 registry
//! - Ref 字段：保留 int(id)；@EnumName Ref 改写成对应 `EnumName_Enum`
//! - SeparatorsSection 在运行时从 JSON 的 `_sep` 段读出（而非编译时常量）

use std::collections::HashSet;
use std::fmt::Write;
use anyhow::Result;
use crate::model::*;
use crate::types::*;
use super::{to_camel_case, LineEnding};

const TPL_TBL_H: &str = include_str!("../../templates/cpp/tbl.h");
const TPL_LOADER_H: &str = include_str!("../../templates/cpp/loader.h");
const TPL_EXAMPLE_H: &str = include_str!("../../templates/cpp/Example.h");

fn is_server_export(export: &Export) -> bool {
    matches!(export, Export::ClientServer | Export::ServerOnly)
}

fn cpp_base_type(bt: BaseType) -> &'static str {
    match bt {
        BaseType::Int => "int32_t",
        BaseType::Long | BaseType::Date => "int64_t",
        BaseType::Float => "float",
        BaseType::Double => "double",
        BaseType::Str => "std::string",
        BaseType::Bool => "bool",
        BaseType::Txt => "std::string",
    }
}

fn cpp_base_default(bt: BaseType) -> &'static str {
    match bt {
        BaseType::Int | BaseType::Long | BaseType::Date => "0",
        BaseType::Float | BaseType::Double => "0",
        BaseType::Str => "{}",
        BaseType::Bool => "false",
        BaseType::Txt => "{}",
    }
}

fn cpp_base_parse_fn(bt: BaseType) -> &'static str {
    match bt {
        BaseType::Int => "parse_int32",
        BaseType::Long | BaseType::Date => "parse_int64",
        BaseType::Float => "parse_float",
        BaseType::Double => "parse_double",
        BaseType::Str => "parse_str",
        BaseType::Bool => "parse_bool",
        BaseType::Txt => "parse_str",
    }
}

// 参数位的 C++ 类型：ref 元素退化为 int32_t（id）
fn cpp_param_type(param: &TypeParam) -> String {
    match param {
        TypeParam::Base(bt) => cpp_base_type(*bt).to_string(),
        TypeParam::Ref(_) => "int32_t".to_string(),
    }
}

// 参数位的 string→C++ 解析函数名：ref 元素按 int 解析
fn cpp_param_parse_fn(param: &TypeParam) -> &'static str {
    match param {
        TypeParam::Base(bt) => cpp_base_parse_fn(*bt),
        TypeParam::Ref(_) => cpp_base_parse_fn(BaseType::Int),
    }
}

fn cpp_type_list(params: &[TypeParam]) -> String {
    params.iter().map(cpp_param_type).collect::<Vec<_>>().join(", ")
}

fn cpp_fn_list(params: &[TypeParam]) -> String {
    params.iter().map(cpp_param_parse_fn).collect::<Vec<_>>().join(", ")
}

fn cpp_field_type(tbl_type_str: &str, enum_names: &HashSet<String>) -> String {
    let Some(t) = TblType::parse(tbl_type_str) else { return "std::string".to_string() };
    let p = &t.params;
    match &t.paradigm {
        Paradigm::Base => cpp_param_type(&p[0]).to_string(),
        Paradigm::Tuple2 => format!("Tuple2<{}, {}>", cpp_param_type(&p[0]), cpp_param_type(&p[1])),
        Paradigm::Tuple3 => format!("Tuple3<{}, {}, {}>", cpp_param_type(&p[0]), cpp_param_type(&p[1]), cpp_param_type(&p[2])),
        Paradigm::Tuple4 => format!("Tuple4<{}, {}, {}, {}>", cpp_param_type(&p[0]), cpp_param_type(&p[1]), cpp_param_type(&p[2]), cpp_param_type(&p[3])),
        Paradigm::Tuple5 | Paradigm::Tuple6 => format!("Tuple{}<{}>", p.len(), cpp_type_list(p)),
        Paradigm::List => format!("std::vector<{}>", cpp_param_type(&p[0])),
        Paradigm::Array => format!("std::vector<{}>", cpp_param_type(&p[0])),
        Paradigm::Array2 => format!("std::vector<std::vector<{}>>", cpp_param_type(&p[0])),
        Paradigm::Array3 => format!("std::vector<std::vector<std::vector<{}>>>", cpp_param_type(&p[0])),
        Paradigm::Set => format!("std::unordered_set<{}>", cpp_param_type(&p[0])),
        Paradigm::Map => format!("std::unordered_map<{}, {}>", cpp_param_type(&p[0]), cpp_param_type(&p[1])),
        Paradigm::ListTuple2 => format!("std::vector<Tuple2<{}, {}>>", cpp_param_type(&p[0]), cpp_param_type(&p[1])),
        Paradigm::ListTuple3 => format!("std::vector<Tuple3<{}, {}, {}>>", cpp_param_type(&p[0]), cpp_param_type(&p[1]), cpp_param_type(&p[2])),
        Paradigm::ListTuple4 => format!("std::vector<Tuple4<{}, {}, {}, {}>>", cpp_param_type(&p[0]), cpp_param_type(&p[1]), cpp_param_type(&p[2]), cpp_param_type(&p[3])),
        Paradigm::ListTuple5 | Paradigm::ListTuple6 => format!("std::vector<Tuple{}<{}>>", p.len(), cpp_type_list(p)),
        Paradigm::MapTuple2 => format!("std::unordered_map<{}, Tuple2<{}, {}>>", cpp_param_type(&p[0]), cpp_param_type(&p[1]), cpp_param_type(&p[2])),
        Paradigm::MapTuple3 => format!("std::unordered_map<{}, Tuple3<{}, {}, {}>>", cpp_param_type(&p[0]), cpp_param_type(&p[1]), cpp_param_type(&p[2]), cpp_param_type(&p[3])),
        Paradigm::MapTuple4 => format!("std::unordered_map<{}, Tuple4<{}, {}, {}, {}>>", cpp_param_type(&p[0]), cpp_param_type(&p[1]), cpp_param_type(&p[2]), cpp_param_type(&p[3]), cpp_param_type(&p[4])),
        Paradigm::MapTuple5 | Paradigm::MapTuple6 => format!("std::unordered_map<{}, Tuple{}<{}>>", cpp_param_type(&p[0]), p.len() - 1, cpp_type_list(&p[1..])),
        Paradigm::MapList => format!("std::unordered_map<{}, std::vector<{}>>", cpp_param_type(&p[0]), cpp_param_type(&p[1])),
        Paradigm::ListList => format!("std::vector<std::vector<{}>>", cpp_param_type(&p[0])),
        Paradigm::ListListList => format!("std::vector<std::vector<std::vector<{}>>>", cpp_param_type(&p[0])),
        Paradigm::ListMap => format!("std::vector<std::unordered_map<{}, {}>>", cpp_param_type(&p[0]), cpp_param_type(&p[1])),
        Paradigm::MapMap => format!("std::unordered_map<{}, std::unordered_map<{}, {}>>", cpp_param_type(&p[0]), cpp_param_type(&p[1]), cpp_param_type(&p[2])),
        Paradigm::Ref => {
            if let Some(name) = &t.ref_name {
                if enum_names.contains(name) {
                    return format!("{}Enum", name);
                }
            }
            "int32_t".to_string()
        }
    }
}

/// raw 字符串变量名 → C++ 表达式（结果是该字段的目标类型）。`sep` 是 `SepConfig` 变量名。
/// 该字段解析时用不用得到分隔符配置：Base / Ref 直接取值，只有复合范式才要拆串。
fn type_needs_sep(tbl_type: &str) -> bool {
    match TblType::parse(tbl_type) {
        Some(t) => !matches!(t.paradigm, Paradigm::Base | Paradigm::Ref),
        None => false,
    }
}

fn cpp_parse_expr(raw_var: &str, t: &TblType, sep: &str, enum_names: &HashSet<String>) -> String {
    let p = &t.params;
    match &t.paradigm {
        Paradigm::Base => format!("{}({})", cpp_param_parse_fn(&p[0]), raw_var),

        Paradigm::Tuple2 => format!(
            "parse_tuple2<{ta}, {tb}>({raw}, {sep}.tuple2, {fa}, {fb})",
            ta=cpp_param_type(&p[0]), tb=cpp_param_type(&p[1]),
            raw=raw_var, sep=sep,
            fa=cpp_param_parse_fn(&p[0]), fb=cpp_param_parse_fn(&p[1])
        ),
        Paradigm::Tuple3 => format!(
            "parse_tuple3<{ta}, {tb}, {tc}>({raw}, {sep}.tuple3, {fa}, {fb}, {fc})",
            ta=cpp_param_type(&p[0]), tb=cpp_param_type(&p[1]), tc=cpp_param_type(&p[2]),
            raw=raw_var, sep=sep,
            fa=cpp_param_parse_fn(&p[0]), fb=cpp_param_parse_fn(&p[1]), fc=cpp_param_parse_fn(&p[2])
        ),
        Paradigm::Tuple4 => format!(
            "parse_tuple4<{ta}, {tb}, {tc}, {td}>({raw}, {sep}.tuple4, {fa}, {fb}, {fc}, {fd})",
            ta=cpp_param_type(&p[0]), tb=cpp_param_type(&p[1]), tc=cpp_param_type(&p[2]), td=cpp_param_type(&p[3]),
            raw=raw_var, sep=sep,
            fa=cpp_param_parse_fn(&p[0]), fb=cpp_param_parse_fn(&p[1]), fc=cpp_param_parse_fn(&p[2]), fd=cpp_param_parse_fn(&p[3])
        ),
        Paradigm::Tuple5 | Paradigm::Tuple6 => {
            let n = p.len();
            format!("parse_tuple{n}<{types}>({raw}, {sep}.tuple{n}, {fns})",
                types=cpp_type_list(p), raw=raw_var, sep=sep, fns=cpp_fn_list(p))
        }

        Paradigm::List => format!(
            "parse_list<{t}>({raw}, {sep}.list, {f})",
            t=cpp_param_type(&p[0]), raw=raw_var, sep=sep, f=cpp_param_parse_fn(&p[0])
        ),
        // 原生数组在 C++ 里就是 std::vector，解析表达式与 List 家族完全一致。
        Paradigm::Array => format!(
            "parse_list<{t}>({raw}, {sep}.list, {f})",
            t=cpp_param_type(&p[0]), raw=raw_var, sep=sep, f=cpp_param_parse_fn(&p[0])
        ),
        Paradigm::Set => format!(
            "parse_set<{t}>({raw}, {sep}.set, {f})",
            t=cpp_param_type(&p[0]), raw=raw_var, sep=sep, f=cpp_param_parse_fn(&p[0])
        ),
        Paradigm::Map => format!(
            "parse_map<{tk}, {tv}>({raw}, {sep}.map_kv, {sep}.map_entry, {fk}, {fv})",
            tk=cpp_param_type(&p[0]), tv=cpp_param_type(&p[1]),
            raw=raw_var, sep=sep,
            fk=cpp_param_parse_fn(&p[0]), fv=cpp_param_parse_fn(&p[1])
        ),

        Paradigm::ListTuple2 => format!(
            "parse_list<Tuple2<{ta}, {tb}>>({raw}, {sep}.list_tuple2_list, std::function<Tuple2<{ta}, {tb}>(const std::string&)>([&](const std::string& s) {{ return parse_tuple2<{ta}, {tb}>(s, {sep}.list_tuple2_tuple, {fa}, {fb}); }}))",
            ta=cpp_param_type(&p[0]), tb=cpp_param_type(&p[1]),
            raw=raw_var, sep=sep,
            fa=cpp_param_parse_fn(&p[0]), fb=cpp_param_parse_fn(&p[1])
        ),
        Paradigm::ListTuple3 => format!(
            "parse_list<Tuple3<{ta}, {tb}, {tc}>>({raw}, {sep}.list_tuple3_list, std::function<Tuple3<{ta}, {tb}, {tc}>(const std::string&)>([&](const std::string& s) {{ return parse_tuple3<{ta}, {tb}, {tc}>(s, {sep}.list_tuple3_tuple, {fa}, {fb}, {fc}); }}))",
            ta=cpp_param_type(&p[0]), tb=cpp_param_type(&p[1]), tc=cpp_param_type(&p[2]),
            raw=raw_var, sep=sep,
            fa=cpp_param_parse_fn(&p[0]), fb=cpp_param_parse_fn(&p[1]), fc=cpp_param_parse_fn(&p[2])
        ),
        Paradigm::ListTuple4 => format!(
            "parse_list<Tuple4<{ta}, {tb}, {tc}, {td}>>({raw}, {sep}.list_tuple4_list, std::function<Tuple4<{ta}, {tb}, {tc}, {td}>(const std::string&)>([&](const std::string& s) {{ return parse_tuple4<{ta}, {tb}, {tc}, {td}>(s, {sep}.list_tuple4_tuple, {fa}, {fb}, {fc}, {fd}); }}))",
            ta=cpp_param_type(&p[0]), tb=cpp_param_type(&p[1]), tc=cpp_param_type(&p[2]), td=cpp_param_type(&p[3]),
            raw=raw_var, sep=sep,
            fa=cpp_param_parse_fn(&p[0]), fb=cpp_param_parse_fn(&p[1]), fc=cpp_param_parse_fn(&p[2]), fd=cpp_param_parse_fn(&p[3])
        ),
        Paradigm::ListTuple5 | Paradigm::ListTuple6 => {
            let n = p.len();
            let types = cpp_type_list(p);
            format!("parse_list<Tuple{n}<{types}>>({raw}, {sep}.list_tuple{n}_list, std::function<Tuple{n}<{types}>(const std::string&)>([&](const std::string& s) {{ return parse_tuple{n}<{types}>(s, {sep}.list_tuple{n}_tuple, {fns}); }}))",
                raw=raw_var, sep=sep, fns=cpp_fn_list(p))
        }

        Paradigm::MapTuple2 => format!(
            "parse_map<{tk}, Tuple2<{ta}, {tb}>>({raw}, {sep}.map_tuple2_kv, {sep}.map_tuple2_entry, {fk}, std::function<Tuple2<{ta}, {tb}>(const std::string&)>([&](const std::string& s) {{ return parse_tuple2<{ta}, {tb}>(s, {sep}.map_tuple2_tuple, {fa}, {fb}); }}))",
            tk=cpp_param_type(&p[0]), ta=cpp_param_type(&p[1]), tb=cpp_param_type(&p[2]),
            raw=raw_var, sep=sep,
            fk=cpp_param_parse_fn(&p[0]), fa=cpp_param_parse_fn(&p[1]), fb=cpp_param_parse_fn(&p[2])
        ),
        Paradigm::MapTuple3 => format!(
            "parse_map<{tk}, Tuple3<{ta}, {tb}, {tc}>>({raw}, {sep}.map_tuple3_kv, {sep}.map_tuple3_entry, {fk}, std::function<Tuple3<{ta}, {tb}, {tc}>(const std::string&)>([&](const std::string& s) {{ return parse_tuple3<{ta}, {tb}, {tc}>(s, {sep}.map_tuple3_tuple, {fa}, {fb}, {fc}); }}))",
            tk=cpp_param_type(&p[0]), ta=cpp_param_type(&p[1]), tb=cpp_param_type(&p[2]), tc=cpp_param_type(&p[3]),
            raw=raw_var, sep=sep,
            fk=cpp_param_parse_fn(&p[0]), fa=cpp_param_parse_fn(&p[1]), fb=cpp_param_parse_fn(&p[2]), fc=cpp_param_parse_fn(&p[3])
        ),
        Paradigm::MapTuple4 => format!(
            "parse_map<{tk}, Tuple4<{ta}, {tb}, {tc}, {td}>>({raw}, {sep}.map_tuple4_kv, {sep}.map_tuple4_entry, {fk}, std::function<Tuple4<{ta}, {tb}, {tc}, {td}>(const std::string&)>([&](const std::string& s) {{ return parse_tuple4<{ta}, {tb}, {tc}, {td}>(s, {sep}.map_tuple4_tuple, {fa}, {fb}, {fc}, {fd}); }}))",
            tk=cpp_param_type(&p[0]), ta=cpp_param_type(&p[1]), tb=cpp_param_type(&p[2]), tc=cpp_param_type(&p[3]), td=cpp_param_type(&p[4]),
            raw=raw_var, sep=sep,
            fk=cpp_param_parse_fn(&p[0]), fa=cpp_param_parse_fn(&p[1]), fb=cpp_param_parse_fn(&p[2]), fc=cpp_param_parse_fn(&p[3]), fd=cpp_param_parse_fn(&p[4])
        ),
        Paradigm::MapTuple5 | Paradigm::MapTuple6 => {
            let n = p.len() - 1;
            let types = cpp_type_list(&p[1..]);
            format!("parse_map<{tk}, Tuple{n}<{types}>>({raw}, {sep}.map_tuple{n}_kv, {sep}.map_tuple{n}_entry, {fk}, std::function<Tuple{n}<{types}>(const std::string&)>([&](const std::string& s) {{ return parse_tuple{n}<{types}>(s, {sep}.map_tuple{n}_tuple, {fns}); }}))",
                tk=cpp_param_type(&p[0]), raw=raw_var, sep=sep,
                fk=cpp_param_parse_fn(&p[0]), fns=cpp_fn_list(&p[1..]))
        }

        Paradigm::ListList => format!(
            "parse_list<std::vector<{t}>>({raw}, {sep}.list_list_list, std::function<std::vector<{t}>(const std::string&)>([&](const std::string& s) {{ return parse_list<{t}>(s, {sep}.list_list_item, {f}); }}))",
            t=cpp_param_type(&p[0]), raw=raw_var, sep=sep, f=cpp_param_parse_fn(&p[0])
        ),
        Paradigm::Array2 => format!(
            "parse_list<std::vector<{t}>>({raw}, {sep}.list_list_list, std::function<std::vector<{t}>(const std::string&)>([&](const std::string& s) {{ return parse_list<{t}>(s, {sep}.list_list_item, {f}); }}))",
            t=cpp_param_type(&p[0]), raw=raw_var, sep=sep, f=cpp_param_parse_fn(&p[0])
        ),
        Paradigm::ListListList => format!(
            "parse_list<std::vector<std::vector<{t}>>>({raw}, {sep}.list_list_list_outer, std::function<std::vector<std::vector<{t}>>(const std::string&)>([&](const std::string& s) {{ return parse_list<std::vector<{t}>>(s, {sep}.list_list_list_middle, std::function<std::vector<{t}>(const std::string&)>([&](const std::string& s2) {{ return parse_list<{t}>(s2, {sep}.list_list_list_item, {f}); }})); }}))",
            t=cpp_param_type(&p[0]), raw=raw_var, sep=sep, f=cpp_param_parse_fn(&p[0])
        ),
        Paradigm::Array3 => format!(
            "parse_list<std::vector<std::vector<{t}>>>({raw}, {sep}.list_list_list_outer, std::function<std::vector<std::vector<{t}>>(const std::string&)>([&](const std::string& s) {{ return parse_list<std::vector<{t}>>(s, {sep}.list_list_list_middle, std::function<std::vector<{t}>(const std::string&)>([&](const std::string& s2) {{ return parse_list<{t}>(s2, {sep}.list_list_list_item, {f}); }})); }}))",
            t=cpp_param_type(&p[0]), raw=raw_var, sep=sep, f=cpp_param_parse_fn(&p[0])
        ),
        Paradigm::ListMap => format!(
            "parse_list<std::unordered_map<{tk}, {tv}>>({raw}, {sep}.list_map_list, std::function<std::unordered_map<{tk}, {tv}>(const std::string&)>([&](const std::string& s) {{ return parse_map<{tk}, {tv}>(s, {sep}.list_map_kv, {sep}.list_map_entry, {fk}, {fv}); }}))",
            tk=cpp_param_type(&p[0]), tv=cpp_param_type(&p[1]),
            raw=raw_var, sep=sep, fk=cpp_param_parse_fn(&p[0]), fv=cpp_param_parse_fn(&p[1])
        ),
        Paradigm::MapMap => format!(
            "parse_map<{tk}, std::unordered_map<{tik}, {tv}>>({raw}, {sep}.map_map_kv, {sep}.map_map_entry, {fk}, std::function<std::unordered_map<{tik}, {tv}>(const std::string&)>([&](const std::string& s) {{ return parse_map<{tik}, {tv}>(s, {sep}.map_map_inner_kv, {sep}.map_map_inner_entry, {fik}, {fv}); }}))",
            tk=cpp_param_type(&p[0]), tik=cpp_param_type(&p[1]), tv=cpp_param_type(&p[2]),
            raw=raw_var, sep=sep,
            fk=cpp_param_parse_fn(&p[0]), fik=cpp_param_parse_fn(&p[1]), fv=cpp_param_parse_fn(&p[2])
        ),
        Paradigm::MapList => format!(
            "parse_map<{tk}, std::vector<{tv}>>({raw}, {sep}.map_list_kv, {sep}.map_list_entry, {fk}, std::function<std::vector<{tv}>(const std::string&)>([&](const std::string& s) {{ return parse_list<{tv}>(s, {sep}.map_list_item, {fv}); }}))",
            tk=cpp_param_type(&p[0]), tv=cpp_param_type(&p[1]),
            raw=raw_var, sep=sep,
            fk=cpp_param_parse_fn(&p[0]), fv=cpp_param_parse_fn(&p[1])
        ),

        Paradigm::Ref => {
            if let Some(name) = &t.ref_name {
                if enum_names.contains(name) {
                    return format!("static_cast<{}Enum>(parse_int32({}))", name, raw_var);
                }
            }
            format!("parse_int32({})", raw_var)
        }
    }
}

fn cpp_field_type_structs(tbl_type_str: &str, enum_names: &HashSet<String>, structs: &HashSet<String>) -> String {
    if let Some(t) = TblType::parse(tbl_type_str) {
        if t.paradigm == Paradigm::Ref {
            if let Some(name) = t.ref_name.as_deref() {
                if structs.contains(name) { return format!("{}Struct", name); }
            }
        }
        if t.paradigm == Paradigm::List {
            if let Some(TypeParam::Ref(name)) = t.params.first() {
                if structs.contains(name) { return format!("std::vector<{}Struct>", name); }
            }
        }
    }
    cpp_field_type(tbl_type_str, enum_names)
}

fn cpp_parse_expr_structs(raw: &str, t: &TblType, sep: &str, enum_names: &HashSet<String>, structs: &HashSet<String>, json_structs: &HashSet<String>) -> String {
    if t.paradigm == Paradigm::Ref {
        if let Some(name) = t.ref_name.as_deref() {
            if json_structs.contains(name) { return format!("parse_{}StructJson({}, {})", name, raw, sep); }
            if structs.contains(name) { return format!("parse_{}Struct({}, {})", name, raw, sep); }
        }
    }
    if t.paradigm == Paradigm::List {
        if let Some(TypeParam::Ref(name)) = t.params.first() {
            if json_structs.contains(name) {
                return format!("parse_{}StructJsonList({}, {})", name, raw, sep);
            }
            if structs.contains(name) {
                return format!(
                    "parse_list<{}Struct>({}, {}.list_struct_list, std::function<{}Struct(const std::string&)>([&](const std::string& s) {{ return parse_{}StructWithSep(s, {}, {}.list_struct_field); }}))",
                    name, raw, sep, name, name, sep, sep
                );
            }
        }
    }
    cpp_parse_expr(raw, t, sep, enum_names)
}

fn gen_struct_header(st: &StructDef, ns: &str, enum_names: &HashSet<String>, structs: &HashSet<String>, _json_structs: &HashSet<String>) -> String {
    let mut s = String::new();
    let cls = format!("{}Struct", st.name);
    writeln!(s, "// Auto-generated by tablet. Do not edit.").unwrap();
    writeln!(s, "#pragma once").unwrap();
    writeln!(s, "#include \"tbl.h\"").unwrap();
    writeln!(s, "#ifdef TBL_JSON_LIB_NLOHMANN").unwrap();
    writeln!(s, "#include <nlohmann/json.hpp>").unwrap();
    writeln!(s, "#endif").unwrap();
    let mut deps = std::collections::BTreeSet::new();
    let mut enum_deps = std::collections::BTreeSet::new();
    for f in &st.fields {
        if let Some(t) = TblType::parse(&f.tbl_type) {
            for target in t.ref_targets() {
                if target != st.name && structs.contains(target) { deps.insert(target.to_string()); }
                if enum_names.contains(target) { enum_deps.insert(target.to_string()); }
            }
        }
    }
    for dep in deps { writeln!(s, "#include \"{}Struct.h\"", dep).unwrap(); }
    for dep in enum_deps { writeln!(s, "#include \"{}Enum.h\"", dep).unwrap(); }
    writeln!(s, "namespace {} {{", ns).unwrap();
    writeln!(s, "struct {} {{", cls).unwrap();
    for f in &st.fields {
        writeln!(s, "    {} {} = {{}};", cpp_field_type_structs(&f.tbl_type, enum_names, structs), to_camel_case(&f.name)).unwrap();
    }
    writeln!(s, "}};").unwrap();
    if st.encoding == crate::model::StructEncoding::Json {
        writeln!(s, "inline {} parse_{}StructJson(const std::string& raw, const SepConfig& sep);", cls, st.name).unwrap();
    }
    writeln!(s, "inline {} parse_{}StructWithSep(const std::string& raw, const SepConfig& sep, const std::string& fieldSep) {{", cls, st.name).unwrap();
    if st.encoding == crate::model::StructEncoding::Json {
        writeln!(s, "    (void)fieldSep;").unwrap();
        writeln!(s, "    return parse_{}StructJson(raw, sep);", st.name).unwrap();
    } else {
    writeln!(s, "    auto p = tbl_splitn(raw, fieldSep, {});", st.fields.len()).unwrap();
    writeln!(s, "    {} o;", cls).unwrap();
    for (i, f) in st.fields.iter().enumerate() {
        if let Some(t) = TblType::parse(&f.tbl_type) {
            let expr = match &t.paradigm {
                Paradigm::Base => format!("{}(p.size() > {} ? p[{}] : \"\")", cpp_param_parse_fn(&t.params[0]), i, i),
                Paradigm::Ref => {
                    if let Some(name) = t.ref_name.as_deref() {
                        if enum_names.contains(name) { format!("static_cast<{}Enum>(parse_int32(p.size() > {} ? p[{}] : \"\"))", name, i, i) }
                        else { format!("parse_int32(p.size() > {} ? p[{}] : \"\")", i, i) }
                    } else { "0".to_string() }
                }
                _ => "{}".to_string(),
            };
            writeln!(s, "    o.{} = {};", to_camel_case(&f.name), expr).unwrap();
        }
    }
    writeln!(s, "    return o;").unwrap();
    }
    writeln!(s, "}}").unwrap();
    if st.encoding == crate::model::StructEncoding::Json {
        writeln!(s, "inline {} parse_{}Struct(const std::string& raw, const SepConfig& sep) {{ return parse_{}StructJson(raw, sep); }}", cls, st.name, st.name).unwrap();
    } else {
        writeln!(s, "inline {} parse_{}Struct(const std::string& raw, const SepConfig& sep) {{ return parse_{}StructWithSep(raw, sep, sep.struct_field); }}", cls, st.name, st.name).unwrap();
    }
    writeln!(s, "inline {} parse_{}StructJson(const std::string& raw, const SepConfig& sep) {{", cls, st.name).unwrap();
    writeln!(s, "#ifdef TBL_JSON_LIB_NLOHMANN").unwrap();
    writeln!(s, "    auto j = nlohmann::json::parse(raw);").unwrap();
    writeln!(s, "    {} o;", cls).unwrap();
    for f in &st.fields {
        let camel = to_camel_case(&f.name);
        let Some(t) = TblType::parse(&f.tbl_type) else { continue };
        match &t.paradigm {
            Paradigm::Base => {
                let expr = match t.params.first() {
                    Some(TypeParam::Base(BaseType::Int)) => format!("j.value(\"{}\", 0)", f.name),
                    Some(TypeParam::Base(BaseType::Long | BaseType::Date)) => format!("j.value(\"{}\", (int64_t)0)", f.name),
                    Some(TypeParam::Base(BaseType::Float)) => format!("j.value(\"{}\", 0.0f)", f.name),
                    Some(TypeParam::Base(BaseType::Double)) => format!("j.value(\"{}\", 0.0)", f.name),
                    Some(TypeParam::Base(BaseType::Bool)) => format!("j.value(\"{}\", false)", f.name),
                    _ => format!("j.value(\"{}\", std::string())", f.name),
                };
                writeln!(s, "    o.{} = {};", camel, expr).unwrap();
            }
            Paradigm::Ref => {
                if let Some(name) = t.ref_name.as_deref() {
                    if structs.contains(name) {
                        writeln!(s, "    if (j.contains(\"{}\")) o.{} = parse_{}StructJson(j.at(\"{}\").dump(), sep);", f.name, camel, name, f.name).unwrap();
                    } else if enum_names.contains(name) {
                        writeln!(s, "    o.{} = static_cast<{}Enum>(j.value(\"{}\", 0));", camel, name, f.name).unwrap();
                    } else {
                        writeln!(s, "    o.{} = j.value(\"{}\", 0);", camel, f.name).unwrap();
                    }
                }
            }
            Paradigm::List => {
                if let Some(TypeParam::Ref(name)) = t.params.first() {
                    if structs.contains(name) {
                        writeln!(s, "    o.{} = parse_{}StructJsonList(j.value(\"{}\", std::string(\"[]\")), sep);", camel, name, f.name).unwrap();
                    }
                }
            }
            _ => {}
        }
    }
    writeln!(s, "    return o;").unwrap();
    writeln!(s, "#else").unwrap();
    writeln!(s, "    (void)raw; (void)sep; return {{}};").unwrap();
    writeln!(s, "#endif").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s, "inline std::vector<{}> parse_{}StructJsonList(const std::string& raw, const SepConfig& sep) {{", cls, st.name).unwrap();
    writeln!(s, "#ifdef TBL_JSON_LIB_NLOHMANN").unwrap();
    writeln!(s, "    auto j = nlohmann::json::parse(raw);").unwrap();
    writeln!(s, "    std::vector<{}> out;", cls).unwrap();
    writeln!(s, "    for (const auto& e : j) out.push_back(parse_{}StructJson(e.dump(), sep));", st.name).unwrap();
    writeln!(s, "    return out;").unwrap();
    writeln!(s, "#else").unwrap();
    writeln!(s, "    (void)raw; (void)sep; return {{}};").unwrap();
    writeln!(s, "#endif").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s, "}}  // namespace {}", ns).unwrap();
    s
}

fn gen_table_header(table: &Table, ns: &str, enum_names: &HashSet<String>, structs: &HashSet<String>, json_structs: &HashSet<String>, custom_regions: bool) -> String {
    let mut s = String::new();
    let cls = format!("{}Tpl", table.name);

    let fields: Vec<&FieldDef> = table.schema.fields.iter()
        .filter(|f| !f.is_aux() && is_server_export(&f.export))
        .collect();

    writeln!(s, "// Auto-generated by tablet. Do not edit.").unwrap();
    writeln!(s, "#pragma once").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "#include \"loader.h\"").unwrap();
    for name in structs { writeln!(s, "#include \"{}Struct.h\"", name).unwrap(); }
    // 包含本项目所有 enum 头（简化引用——避免按字段精确包含）
    writeln!(s).unwrap();
    writeln!(s, "namespace {} {{", ns).unwrap();
    writeln!(s).unwrap();

    writeln!(s, "struct {} {{", cls).unwrap();
    for f in &fields {
        let typ = cpp_field_type_structs(&f.tbl_type, enum_names, structs);
        let name = to_camel_case(&f.name);
        // 给 base 类型加默认值，复合类型用 {} 兜底
        let default = match TblType::parse(&f.tbl_type) {
            Some(t) if t.paradigm == Paradigm::Base => match &t.params[0] {
                TypeParam::Base(bt) => cpp_base_default(*bt).to_string(),
                TypeParam::Ref(_) => "0".to_string(),
            },
            Some(t) if t.paradigm == Paradigm::Ref => {
                if let Some(rn) = &t.ref_name {
                    if structs.contains(rn) || enum_names.contains(rn) { "{}".to_string() } else { "0".to_string() }
                } else { "0".to_string() }
            }
            _ => "{}".to_string(),
        };
        writeln!(s, "    {} {} = {};  // {}", typ, name, default,
            super::field_comment(&f.desc, &f.tbl_type)).unwrap();
    }
    writeln!(s).unwrap();
    writeln!(s, "    static const {}* Get(int32_t id);", cls).unwrap();
    writeln!(s, "    static const std::unordered_map<int32_t, {}>& All();", cls).unwrap();
    if custom_regions {
        writeln!(s).unwrap();
        writeln!(s, "{}", super::custom_region("    ")).unwrap();
    }
    writeln!(s, "}};").unwrap();
    writeln!(s).unwrap();

    // 注册 + 存储（inline 变量需 C++17）
    writeln!(s, "inline std::unordered_map<int32_t, {}>& {}_data() {{", cls, table.name).unwrap();
    writeln!(s, "    static std::unordered_map<int32_t, {}> m; return m;", cls).unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    writeln!(s, "inline const {}* {}::Get(int32_t id) {{", cls, cls).unwrap();
    writeln!(s, "    auto& m = {}_data();", table.name).unwrap();
    writeln!(s, "    auto it = m.find(id);").unwrap();
    writeln!(s, "    return it == m.end() ? nullptr : &it->second;").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s, "inline const std::unordered_map<int32_t, {}>& {}::All() {{ return {}_data(); }}", cls, cls, table.name).unwrap();
    writeln!(s).unwrap();

    // 解析单行函数
    writeln!(s, "inline {} parse_{}(const std::unordered_map<std::string, std::string>& row, const SepConfig& sep) {{", cls, table.name).unwrap();
    writeln!(s, "    {} obj;", cls).unwrap();
    writeln!(s, "    auto get = [&](const char* k) -> std::string {{ auto it = row.find(k); return it == row.end() ? std::string() : it->second; }};").unwrap();
    // 表里没有需要拆串的字段时 sep 一次都用不上，显式吃掉它，否则 -Wunused-parameter 会报
    if !fields.iter().any(|f| type_needs_sep(&f.tbl_type)) {
        writeln!(s, "    (void)sep;  // 本表无复合类型字段，用不到分隔符").unwrap();
    }
    for f in &fields {
        let camel = to_camel_case(&f.name);
        // 数据文件 key 用源名（数据导出同规则）
        let key = f.name.clone();
        match TblType::parse(&f.tbl_type) {
            Some(t) => {
                writeln!(s, "    {{ auto raw = get(\"{}\"); if (!raw.empty()) obj.{} = {}; }}",
                    key, camel, cpp_parse_expr_structs("raw", &t, "sep", enum_names, structs, json_structs)).unwrap();
            }
            None => {
                writeln!(s, "    obj.{} = get(\"{}\");", camel, key).unwrap();
            }
        }
    }
    writeln!(s, "    return obj;").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    // 静态注册：加载时把 rows 解析成 map<id, obj>
    writeln!(s, "namespace {{ struct {}Reg {{ {}Reg() {{", table.name, table.name).unwrap();
    writeln!(s, "    table_registry()[\"{}\"] = [](const std::vector<std::unordered_map<std::string, std::string>>& rows, const SepConfig& sep) {{",
        table.name).unwrap();
    writeln!(s, "        auto& m = {}_data(); m.clear();", table.name).unwrap();
    writeln!(s, "        for (const auto& r : rows) {{").unwrap();
    writeln!(s, "            auto obj = parse_{}(r, sep);", table.name).unwrap();
    writeln!(s, "            m.emplace(obj.id, std::move(obj));").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s, "    }};").unwrap();
    writeln!(s, "}} }}; inline {}Reg {}_reg_instance; }}", table.name, table.name).unwrap();
    writeln!(s).unwrap();

    writeln!(s, "}}  // namespace {}", ns).unwrap();
    s
}

fn gen_constant_header(constant: &Constant, ns: &str, enum_names: &HashSet<String>, custom_regions: bool) -> String {
    let mut s = String::new();
    let cls = format!("{}Tpl", constant.name);

    let entries: Vec<&ConstEntry> = constant.entries.iter()
        .filter(|e| is_server_export(&e.export) && !e.name.is_empty())
        .collect();

    writeln!(s, "// Auto-generated by tablet. Do not edit.").unwrap();
    writeln!(s, "#pragma once").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "#include \"loader.h\"").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "namespace {} {{", ns).unwrap();
    writeln!(s).unwrap();

    writeln!(s, "struct {} {{", cls).unwrap();
    for e in &entries {
        let typ = cpp_field_type(&e.tbl_type, enum_names);
        let name = to_camel_case(&e.name);
        let default = match TblType::parse(&e.tbl_type) {
            Some(t) if t.paradigm == Paradigm::Base => match &t.params[0] {
                TypeParam::Base(bt) => cpp_base_default(*bt).to_string(),
                TypeParam::Ref(_) => "0".to_string(),
            },
            Some(t) if t.paradigm == Paradigm::Ref => {
                if let Some(rn) = &t.ref_name {
                    if enum_names.contains(rn) { "{}".to_string() } else { "0".to_string() }
                } else { "0".to_string() }
            }
            _ => "{}".to_string(),
        };
        writeln!(s, "    {} {} = {};  // {}", typ, name, default,
            super::field_comment(&e.desc, &e.tbl_type)).unwrap();
    }
    writeln!(s).unwrap();
    writeln!(s, "    static const {}& Get();", cls).unwrap();
    if custom_regions {
        writeln!(s).unwrap();
        writeln!(s, "{}", super::custom_region("    ")).unwrap();
    }
    writeln!(s, "}};").unwrap();
    writeln!(s).unwrap();

    writeln!(s, "inline {}& {}_data() {{ static {} v; return v; }}", cls, constant.name, cls).unwrap();
    writeln!(s, "inline const {}& {}::Get() {{ return {}_data(); }}", cls, cls, constant.name).unwrap();
    writeln!(s).unwrap();

    writeln!(s, "inline {} parse_{}(const std::unordered_map<std::string, std::string>& row, const SepConfig& sep) {{", cls, constant.name).unwrap();
    writeln!(s, "    {} obj;", cls).unwrap();
    writeln!(s, "    auto get = [&](const char* k) -> std::string {{ auto it = row.find(k); return it == row.end() ? std::string() : it->second; }};").unwrap();
    // 常量集同理：没有复合类型字段就把 sep 显式吃掉
    if !entries.iter().any(|e| type_needs_sep(&e.tbl_type)) {
        writeln!(s, "    (void)sep;  // 本常量集无复合类型字段，用不到分隔符").unwrap();
    }
    for e in &entries {
        let camel = to_camel_case(&e.name);
        // 数据文件 key 用源名（数据导出同规则）
        let key = e.name.clone();
        match TblType::parse(&e.tbl_type) {
            Some(t) => {
                writeln!(s, "    {{ auto raw = get(\"{}\"); if (!raw.empty()) obj.{} = {}; }}",
                    key, camel, cpp_parse_expr("raw", &t, "sep", enum_names)).unwrap();
            }
            None => {
                writeln!(s, "    obj.{} = get(\"{}\");", camel, key).unwrap();
            }
        }
    }
    writeln!(s, "    return obj;").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    writeln!(s, "namespace {{ struct {}Reg {{ {}Reg() {{", constant.name, constant.name).unwrap();
    writeln!(s, "    constant_registry()[\"{}\"] = [](const std::unordered_map<std::string, std::string>& row, const SepConfig& sep) {{",
        constant.name).unwrap();
    writeln!(s, "        {}_data() = parse_{}(row, sep);", constant.name, constant.name).unwrap();
    writeln!(s, "    }};").unwrap();
    writeln!(s, "}} }}; inline {}Reg {}_reg_instance; }}", constant.name, constant.name).unwrap();
    writeln!(s).unwrap();

    writeln!(s, "}}  // namespace {}", ns).unwrap();
    s
}

fn gen_enum_header(enum_def: &EnumDef, ns: &str, custom_regions: bool) -> String {
    let mut s = String::new();
    let type_name = format!("{}Enum", enum_def.name);

    let valid: Vec<&EnumEntry> = enum_def.entries.iter()
        .filter(|e| !e.id.is_empty() && !e.name.is_empty())
        .collect();

    writeln!(s, "// Auto-generated by tablet. Do not edit.").unwrap();
    writeln!(s, "#pragma once").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "#include \"tbl.h\"").unwrap();
    writeln!(s, "#include <optional>").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "namespace {} {{", ns).unwrap();
    writeln!(s).unwrap();

    writeln!(s, "enum class {} : int32_t {{", type_name).unwrap();
    for e in &valid {
        let id = e.id.parse::<i64>().unwrap_or(0);
        writeln!(s, "    {} = {},  // {}", e.name, id, super::comment_line(&e.desc)).unwrap();
    }
    writeln!(s, "}};").unwrap();
    writeln!(s).unwrap();

    writeln!(s, "inline const char* {}_desc({} v) {{", type_name, type_name).unwrap();
    writeln!(s, "    switch (v) {{").unwrap();
    for e in &valid {
        writeln!(s, "        case {}::{}: return \"{}\";", type_name, e.name, escape_cpp(&e.desc)).unwrap();
    }
    writeln!(s, "    }}").unwrap();
    writeln!(s, "    return \"\";").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    // enum class 没有反射，值→名 / 名→值 都得查表；对齐 Go 的 String() / ParseXxx
    writeln!(s, "inline const char* {}_name({} v) {{", type_name, type_name).unwrap();
    writeln!(s, "    switch (v) {{").unwrap();
    for e in &valid {
        writeln!(s, "        case {}::{}: return \"{}\";", type_name, e.name, e.name).unwrap();
    }
    writeln!(s, "    }}").unwrap();
    writeln!(s, "    return \"\";").unwrap();
    writeln!(s, "}}").unwrap();
    writeln!(s).unwrap();

    writeln!(s, "inline std::optional<{}> Parse{}(std::string_view name) {{", type_name, type_name).unwrap();
    for e in &valid {
        writeln!(s, "    if (name == \"{}\") return {}::{};", e.name, type_name, e.name).unwrap();
    }
    writeln!(s, "    return std::nullopt;").unwrap();
    writeln!(s, "}}").unwrap();

    // enum class 的体里只能放枚举项，装不了方法，所以业务判断函数（IsDefenseBuilding()
    // 之类）只能作为自由 inline 函数放在这儿——它的落点是 namespace 内、文件末尾，
    // 不是类型体内
    if custom_regions {
        writeln!(s).unwrap();
        writeln!(s, "{}", super::custom_region("")).unwrap();
    }
    writeln!(s).unwrap();

    writeln!(s, "}}  // namespace {}", ns).unwrap();
    s
}

fn escape_cpp(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// `all_tpls.h`：聚合 include —— 用户只需 `#include "all_tpls.h"` 即吃所有模板。
fn gen_all_header(ns: &str, table_names: &[String], constant_names: &[String], enum_names: &[String]) -> String {
    let mut s = String::new();
    writeln!(s, "// Auto-generated by tablet. Do not edit.").unwrap();
    writeln!(s, "#pragma once").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "// 聚合头：包含本项目所有 *Tpl.h / *Enum.h。").unwrap();
    writeln!(s, "#include \"loader.h\"").unwrap();
    for name in enum_names {
        writeln!(s, "#include \"{}Enum.h\"", name).unwrap();
    }
    for name in table_names {
        writeln!(s, "#include \"{}Tpl.h\"", name).unwrap();
    }
    for name in constant_names {
        writeln!(s, "#include \"{}Tpl.h\"", name).unwrap();
    }
    writeln!(s).unwrap();
    writeln!(s, "namespace {} {{}}  // 仅占位让 IDE 知道 ns 存在", ns).unwrap();
    s
}

pub fn export_all_cpp(project: &Project) -> Result<super::ExportResult> {
    // C++ 字段名走 camelCase，先挡掉转换后撞名（见 check_key_collision）
    super::check_project_key_collisions(project)?;
    let export_cfg = &project.config.export;
    let server = export_cfg.server.as_ref();
    let cpp = server.and_then(|s| s.cpp.as_ref());

    // json_lib 接线：当前仅实现 nlohmann/json。选 rapidjson 时显式报错，避免静默产出 nlohmann loader。
    if let Some(cfg) = cpp {
        if matches!(cfg.json_lib, Some(crate::enums::CppJsonLib::RapidJson)) {
            anyhow::bail!("[export.server.cpp] json_lib=rapidjson 尚未实现，当前仅支持 nlohmann（请移除该配置或改回 nlohmann）");
        }
    }

    let code_output = cpp
        .and_then(|c| c.code_output.as_deref())
        .unwrap_or("gen/server/cpp");
    let ns = cpp
        .and_then(|c| c.namespace.as_deref())
        .unwrap_or("game::config");

    let line_ending = LineEnding::from_config(
        export_cfg.line_ending.map(|l| l.as_str())
            .unwrap_or("lf")
    );
    let encoding = export_cfg.encoding.map(|e| e.as_str())
        .unwrap_or("utf-8").to_string();
    let custom_regions = cpp.and_then(|c| c.custom_regions).unwrap_or(true);
    let opts = super::ExportOptions { line_ending, encoding };

    let output_dir = project.export_root().join(code_output);
    // 收的是未编码的源码：保留区间要在 sync_export_dir 里拼接，到那儿再编码
    let mut collected: Vec<(std::path::PathBuf, String)> = Vec::new();

    let render = |tpl: &str| tpl.replace("{{NAMESPACE}}", ns);
    let mut collect = |dir: &std::path::Path, name: &str, content: &str| {
        collected.push((dir.join(name), content.to_string()));
    };

    collect(&output_dir, "tbl.h", &render(TPL_TBL_H));
    collect(&output_dir, "loader.h", &render(TPL_LOADER_H));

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

    let mut all_tables: Vec<String> = Vec::new();
    let mut all_constants: Vec<String> = Vec::new();
    let mut all_enums: Vec<String> = Vec::new();

    for group in &project.groups {
        for st in &group.structs {
            if st.deleted { continue; }
            let content = gen_struct_header(st, ns, &enum_names, &structs, &json_structs);
            collect(&output_dir, &format!("{}Struct.h", st.name), &content);
        }
        for table in &group.tables {
            if table.deleted { continue; }
            let eff = table.effective_for(crate::type_pair::Side::Server);
            let content = gen_table_header(&eff, ns, &enum_names, &structs, &json_structs, custom_regions);
            collect(&output_dir, &format!("{}Tpl.h", table.name), &content);
            all_tables.push(table.name.clone());
        }
        for constant in &group.constants {
            if constant.deleted { continue; }
            let content = gen_constant_header(constant, ns, &enum_names, custom_regions);
            collect(&output_dir, &format!("{}Tpl.h", constant.name), &content);
            all_constants.push(constant.name.clone());
        }
        for enum_def in &group.enums {
            if enum_def.deleted { continue; }
            let content = gen_enum_header(enum_def, ns, custom_regions);
            collect(&output_dir, &format!("{}Enum.h", enum_def.name), &content);
            all_enums.push(enum_def.name.clone());
        }
    }

    let all_h = gen_all_header(ns, &all_tables, &all_constants, &all_enums);
    collect(&output_dir, "all_tpls.h", &all_h);

    // 仅当项目有表时才生成使用示例（引用真实首表名，保证可编译）
    if let Some(first_table) = all_tables.first() {
        let content = render(TPL_EXAMPLE_H).replace("{{FIRST_TABLE}}", first_table);
        collect(&output_dir, "Example.h", &content);
    }

    super::sync_export_dir(&output_dir, "h", collected, &opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn no_enums() -> HashSet<String> { HashSet::new() }

    #[test]
    fn base_types() {
        assert_eq!(cpp_base_type(BaseType::Int), "int32_t");
        assert_eq!(cpp_base_type(BaseType::Long), "int64_t");
        assert_eq!(cpp_base_type(BaseType::Date), "int64_t");
        assert_eq!(cpp_base_parse_fn(BaseType::Date), "parse_int64");
        assert_eq!(cpp_base_type(BaseType::Float), "float");
        assert_eq!(cpp_base_type(BaseType::Str), "std::string");
        assert_eq!(cpp_base_type(BaseType::Bool), "bool");
    }

    #[test]
    fn field_type_paradigms() {
        let e = no_enums();
        assert_eq!(cpp_field_type("int", &e), "int32_t");
        assert_eq!(cpp_field_type("str", &e), "std::string");
        assert_eq!(cpp_field_type("Tuple2<int,str>", &e), "Tuple2<int32_t, std::string>");
        assert_eq!(cpp_field_type("List<int>", &e), "std::vector<int32_t>");
        assert_eq!(cpp_field_type("Set<int>", &e), "std::unordered_set<int32_t>");
        assert_eq!(cpp_field_type("Map<int,str>", &e), "std::unordered_map<int32_t, std::string>");
        assert_eq!(cpp_field_type("Map<str,List<int>>", &e), "std::unordered_map<std::string, std::vector<int32_t>>");
        assert_eq!(cpp_field_type("@HeroBase", &e), "int32_t");
    }

    #[test]
    fn unused_sep_is_explicitly_consumed() {
        use super::super::test_fixtures::{field, table};
        // 只有基础/引用字段 → sep 用不到，要显式 (void) 掉，否则 -Wunused-parameter
        let plain = table("Plain", vec![field("a", "", "int"), field("b", "", "@Hero")]);
        assert!(gen_table_header(&plain, "ns", &no_enums(), &std::collections::HashSet::new(), &std::collections::HashSet::new(), false).contains("(void)sep;"));
        // 有复合类型字段 → sep 真用到了，不能加 (void)
        let complex = table("Cplx", vec![field("a", "", "List<int>")]);
        let out = gen_table_header(&complex, "ns", &no_enums(), &std::collections::HashSet::new(), &std::collections::HashSet::new(), false);
        assert!(!out.contains("(void)sep;"), "got:\n{}", out);
        assert!(out.contains("sep.list"), "got:\n{}", out);
    }

    #[test]
    fn unused_sep_in_constant_is_explicitly_consumed() {
        use super::super::test_fixtures::{constant, entry};
        let c = constant("C", vec![entry("a", "", "int")]);
        assert!(gen_constant_header(&c, "ns", &no_enums(), false).contains("(void)sep;"));
        let c2 = constant("C2", vec![entry("a", "", "List<int>")]);
        assert!(!gen_constant_header(&c2, "ns", &no_enums(), false).contains("(void)sep;"));
    }

    #[test]
    fn struct_field_comments_use_desc_then_fall_back_to_type() {
        use super::super::test_fixtures::{field, table};
        let t = table("Item", vec![
            field("stack_max", "堆叠上限", "int"),
            field("items", "", "List<@Item>"),
        ]);
        let out = gen_table_header(&t, "game::config", &no_enums(), &std::collections::HashSet::new(), &std::collections::HashSet::new(), false);
        assert!(out.contains("int32_t stackMax = 0;  // 堆叠上限"), "got:\n{}", out);
        assert!(out.contains("std::vector<int32_t> items = {};  // List<@Item>"), "got:\n{}", out);
        // 字段名 camelCase，但查表 key 用 .tbl 源名
        assert!(out.contains(r#"get("stack_max")"#), "got:\n{}", out);
        assert!(!out.contains(r#"get("stackMax")"#), "got:\n{}", out);
    }

    #[test]
    fn ref_to_enum_uses_enum_type() {
        let mut e = HashSet::new();
        e.insert("HeroType".to_string());
        assert_eq!(cpp_field_type("@HeroType", &e), "HeroTypeEnum");
    }

    #[test]
    fn nested_ref_maps_to_int_vector() {
        // S24：复杂类型内 ref 元素退化为 int32_t
        assert_eq!(cpp_field_type("List<@Hero>", &no_enums()), "std::vector<int32_t>");
        assert_eq!(cpp_field_type("Map<int,@Hero>", &no_enums()), "std::unordered_map<int32_t, int32_t>");
        let t = TblType::parse("List<@Hero>").unwrap();
        let expr = cpp_parse_expr("raw", &t, "sep", &no_enums());
        assert!(expr.contains("parse_list<int32_t>"), "got {}", expr);
    }

    #[test]
    fn nested_tuple_uses_list_tuple2_paradigm() {
        // 对应 Java 运行时「List<Tuple2<...>> 先命中 List<?>」的 bug：
        // C++ 的解析表达式按 TblType 生成，不存在运行时模板匹配，这里钉住产物。
        assert_eq!(
            cpp_field_type("List<Tuple2<int,str>>", &no_enums()),
            "std::vector<Tuple2<int32_t, std::string>>"
        );
        assert_eq!(
            cpp_field_type("Map<str,Tuple2<int,int>>", &no_enums()),
            "std::unordered_map<std::string, Tuple2<int32_t, int32_t>>"
        );

        let t = TblType::parse("List<Tuple2<int,str>>").unwrap();
        let expr = cpp_parse_expr("raw", &t, "sep", &no_enums());
        assert!(expr.contains("parse_tuple2<int32_t, std::string>"), "got {}", expr);
        assert!(expr.contains("sep.list_tuple2_list"), "got {}", expr);
        assert!(expr.contains("sep.list_tuple2_tuple"), "got {}", expr);
    }

    #[test]
    fn parse_expr_for_base_and_list() {
        let t = TblType::parse("int").unwrap();
        let expr = cpp_parse_expr("raw", &t, "sep", &no_enums());
        assert_eq!(expr, "parse_int32(raw)");

        let t = TblType::parse("List<int>").unwrap();
        let expr = cpp_parse_expr("raw", &t, "sep", &no_enums());
        assert!(expr.contains("parse_list<int32_t>"));
        assert!(expr.contains("sep.list"));
    }

    #[test]
    fn parse_expr_for_map_list() {
        let t = TblType::parse("Map<str,List<int>>").unwrap();
        let expr = cpp_parse_expr("raw", &t, "sep", &no_enums());
        assert!(expr.contains("parse_map<std::string, std::vector<int32_t>>"));
        assert!(expr.contains("sep.map_list_kv"));
        assert!(expr.contains("sep.map_list_entry"));
        assert!(expr.contains("sep.map_list_item"));
    }

    #[test]
    fn enum_gen() {
        let e = EnumDef {
            name: "HeroType".to_string(),
            original_name: "HeroType".to_string(),
            path: std::path::PathBuf::new(),
            entries: vec![
                EnumEntry { id: "1".to_string(), name: "Warrior".to_string(), desc: "战士".to_string() },
                EnumEntry { id: "2".to_string(), name: "Mage".to_string(), desc: "法师".to_string() },
            ],
            dirty: false,
            deleted: false,
            original_entries: Vec::new(), saved: true,
            display_field: None,
            original_display_field: None,

            rules: Vec::new(),
            original_rules: Vec::new(),
        };
        let out = gen_enum_header(&e, "game::config", false);
        assert!(out.contains("namespace game::config"));
        assert!(out.contains("enum class HeroTypeEnum : int32_t"));
        assert!(out.contains("Warrior = 1,"));
        assert!(out.contains("Mage = 2,"));
        assert!(out.contains("HeroTypeEnum_desc"));
        // enum class 无反射：值→名 / 名→值 都要生成查表，对齐 Go 的 String() / ParseXxx
        assert!(out.contains("inline const char* HeroTypeEnum_name(HeroTypeEnum v)"), "got:\n{}", out);
        assert!(out.contains("case HeroTypeEnum::Warrior: return \"Warrior\";"), "got:\n{}", out);
        assert!(out.contains("inline std::optional<HeroTypeEnum> ParseHeroTypeEnum(std::string_view name)"), "got:\n{}", out);
        assert!(out.contains("if (name == \"Mage\") return HeroTypeEnum::Mage;"), "got:\n{}", out);
        assert!(out.contains("return std::nullopt;"), "got:\n{}", out);
        assert!(out.contains("#include <optional>"), "got:\n{}", out);
        assert!(out.contains("return \"战士\""));
    }
}
