//! C# 导出器（分离模式）。
//!
//! 三个 runtime（dotnet / unity / godot）共享 schema 类（`<Name>Tpl.cs` / `<Name>Enum.cs`），
//! 只在 `Loader.cs` 上分三套——加载入口 / JSON 库不同。
//!
//! 配置：
//!   [export.server.csharp_dotnet]   namespace, code_output → 走 dotnet runtime
//!   [export.client.csharp_unity]    同上 → unity runtime
//!   [export.client.csharp_godot]    同上 → godot runtime
//!
//! 通过 [`CSharpRuntime`] 选择使用哪个 Loader 模板与 Privacy。
//! - dotnet : 服务端 → `Export::ClientServer | Export::ServerOnly` 字段可见
//! - unity / godot : 客户端 → `Export::ClientServer | Export::ClientOnly` 字段可见
//!
//! 数据复用 json.rs 输出（`{_sep, data}` wrapper）。

use std::collections::HashSet;
use std::fmt::Write;
use anyhow::Result;
use crate::model::*;
use crate::types::*;
use super::{to_pascal_case, LineEnding};

const TPL_TBL: &str = include_str!("../../templates/csharp/Tbl.cs");
const TPL_TBL_BIN: &str = include_str!("../../templates/csharp/TblBin.cs");
const TPL_BIN_EXAMPLE_UNITY: &str = include_str!("../../templates/csharp/BinExample.unity.cs");
const TPL_LOADER_DOTNET: &str = include_str!("../../templates/csharp/Loader.dotnet.cs");
const TPL_LOADER_UNITY: &str = include_str!("../../templates/csharp/Loader.unity.cs");
const TPL_LOADER_GODOT: &str = include_str!("../../templates/csharp/Loader.godot.cs");
const TPL_EXAMPLE_CS: &str = include_str!("../../templates/csharp/Example.cs");

/// C# 三 runtime 的拆分点：决定 Loader.cs 模板与字段可见性。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CSharpRuntime {
    Dotnet,
    Unity,
    Godot,
}

impl CSharpRuntime {
    fn is_server(self) -> bool { matches!(self, CSharpRuntime::Dotnet) }

    /// 生成的 `TblBin.cs` 是否使用 BinaryPrimitives + MemoryMarshal。
    ///
    /// Unity 2021 的 .NET Standard 2.0/2.1 运行时缺 `BinaryPrimitives.ReadSingleLittleEndian`
    /// 等 API；Unity 目标一律走 BitConverter，避免让使用者记得加 `TBLBIN_NO_SPAN`。
    /// .NET（服务端）与 Godot 4（.NET 6）默认支持 Span。
    fn default_uses_span(self) -> bool { !matches!(self, CSharpRuntime::Unity) }
    fn side(self) -> crate::type_pair::Side {
        match self {
            CSharpRuntime::Dotnet => crate::type_pair::Side::Server,
            _ => crate::type_pair::Side::Client,
        }
    }

    fn loader_tpl(self) -> &'static str {
        match self {
            CSharpRuntime::Dotnet => TPL_LOADER_DOTNET,
            CSharpRuntime::Unity => TPL_LOADER_UNITY,
            CSharpRuntime::Godot => TPL_LOADER_GODOT,
        }
    }
    fn default_namespace(self) -> &'static str {
        match self {
            CSharpRuntime::Dotnet => "Game.Config.Server",
            CSharpRuntime::Unity => "Game.Config.Client",
            CSharpRuntime::Godot => "Game.Config.Client",
        }
    }
    fn default_code_output(self) -> &'static str {
        match self {
            CSharpRuntime::Dotnet => "gen/server/csharp",
            CSharpRuntime::Unity => "gen/client/csharp_unity",
            CSharpRuntime::Godot => "gen/client/csharp_godot",
        }
    }
}

fn export_visible(export: &Export, runtime: CSharpRuntime) -> bool {
    if runtime.is_server() {
        matches!(export, Export::ClientServer | Export::ServerOnly)
    } else {
        matches!(export, Export::ClientServer | Export::ClientOnly)
    }
}

fn field_export_visible(f: &crate::model::FieldDef, runtime: CSharpRuntime) -> bool {
    f.exported(runtime.side())
}

fn cs_base_type(bt: BaseType) -> &'static str {
    match bt {
        BaseType::Int => "int",
        BaseType::Long | BaseType::Date => "long",
        BaseType::Float => "float",
        BaseType::Double => "double",
        BaseType::Str => "string",
        BaseType::Bool => "bool",
        BaseType::Txt => "string",
    }
}

fn cs_base_default(bt: BaseType) -> &'static str {
    match bt {
        BaseType::Int | BaseType::Long | BaseType::Date => "0",
        BaseType::Float => "0f",
        BaseType::Double => "0d",
        BaseType::Str => "\"\"",
        BaseType::Bool => "false",
        BaseType::Txt => "\"\"",
    }
}

fn cs_base_parse_fn(bt: BaseType) -> &'static str {
    match bt {
        BaseType::Int => "TblParse.ParseInt32",
        BaseType::Long | BaseType::Date => "TblParse.ParseInt64",
        BaseType::Float => "TblParse.ParseFloat",
        BaseType::Double => "TblParse.ParseDouble",
        BaseType::Str => "TblParse.ParseStr",
        BaseType::Bool => "TblParse.ParseBool",
        BaseType::Txt => "TblParse.ParseStr",
    }
}

// 参数位的 C# 类型：ref 元素退化为 int（id）
fn cs_param_type(param: &TypeParam) -> String {
    match param {
        TypeParam::Base(bt) => cs_base_type(*bt).to_string(),
        TypeParam::Ref(_) => "int".to_string(),
    }
}

// 参数位的 string→C# 解析函数名：ref 元素按 int 解析
fn cs_param_parse_fn(param: &TypeParam) -> &'static str {
    match param {
        TypeParam::Base(bt) => cs_base_parse_fn(*bt),
        TypeParam::Ref(_) => cs_base_parse_fn(BaseType::Int),
    }
}

/// 泛型实参列表（Tuple5/6 家族共用）。
fn cs_type_list(params: &[TypeParam]) -> String {
    params.iter().map(cs_param_type).collect::<Vec<_>>().join(", ")
}

/// 解析函数实参列表（Tuple5/6 家族共用）。
fn cs_parse_fn_list(params: &[TypeParam]) -> String {
    params.iter().map(cs_param_parse_fn).collect::<Vec<_>>().join(", ")
}

fn cs_field_type(tbl_type_str: &str, enum_names: &HashSet<String>) -> String {
    let Some(t) = TblType::parse(tbl_type_str) else { return "string".to_string() };
    let p = &t.params;
    match &t.paradigm {
        Paradigm::Base => cs_param_type(&p[0]).to_string(),
        Paradigm::Tuple2 => format!("Tuple2<{}, {}>", cs_param_type(&p[0]), cs_param_type(&p[1])),
        Paradigm::Tuple3 => format!("Tuple3<{}, {}, {}>", cs_param_type(&p[0]), cs_param_type(&p[1]), cs_param_type(&p[2])),
        Paradigm::Tuple4 => format!("Tuple4<{}, {}, {}, {}>", cs_param_type(&p[0]), cs_param_type(&p[1]), cs_param_type(&p[2]), cs_param_type(&p[3])),
        Paradigm::Tuple5 | Paradigm::Tuple6 => format!("Tuple{}<{}>", p.len(), cs_type_list(p)),
        Paradigm::List => format!("List<{}>", cs_param_type(&p[0])),
        Paradigm::Array => format!("{}[]", cs_param_type(&p[0])),
        Paradigm::Array2 => format!("{}[][]", cs_param_type(&p[0])),
        Paradigm::Array3 => format!("{}[][][]", cs_param_type(&p[0])),
        Paradigm::Set => format!("HashSet<{}>", cs_param_type(&p[0])),
        Paradigm::Map => format!("Dictionary<{}, {}>", cs_param_type(&p[0]), cs_param_type(&p[1])),
        Paradigm::ListTuple2 => format!("List<Tuple2<{}, {}>>", cs_param_type(&p[0]), cs_param_type(&p[1])),
        Paradigm::ListTuple3 => format!("List<Tuple3<{}, {}, {}>>", cs_param_type(&p[0]), cs_param_type(&p[1]), cs_param_type(&p[2])),
        Paradigm::ListTuple4 => format!("List<Tuple4<{}, {}, {}, {}>>", cs_param_type(&p[0]), cs_param_type(&p[1]), cs_param_type(&p[2]), cs_param_type(&p[3])),
        Paradigm::ListTuple5 | Paradigm::ListTuple6 => format!("List<Tuple{}<{}>>", p.len(), cs_type_list(p)),
        Paradigm::MapTuple2 => format!("Dictionary<{}, Tuple2<{}, {}>>", cs_param_type(&p[0]), cs_param_type(&p[1]), cs_param_type(&p[2])),
        Paradigm::MapTuple3 => format!("Dictionary<{}, Tuple3<{}, {}, {}>>", cs_param_type(&p[0]), cs_param_type(&p[1]), cs_param_type(&p[2]), cs_param_type(&p[3])),
        Paradigm::MapTuple4 => format!("Dictionary<{}, Tuple4<{}, {}, {}, {}>>", cs_param_type(&p[0]), cs_param_type(&p[1]), cs_param_type(&p[2]), cs_param_type(&p[3]), cs_param_type(&p[4])),
        Paradigm::MapTuple5 | Paradigm::MapTuple6 => format!("Dictionary<{}, Tuple{}<{}>>", cs_param_type(&p[0]), p.len() - 1, cs_type_list(&p[1..])),
        Paradigm::MapList => format!("Dictionary<{}, List<{}>>", cs_param_type(&p[0]), cs_param_type(&p[1])),
        Paradigm::ListList => format!("List<List<{}>>", cs_param_type(&p[0])),
        Paradigm::ListListList => format!("List<List<List<{}>>>", cs_param_type(&p[0])),
        Paradigm::ListMap => format!("List<Dictionary<{}, {}>>", cs_param_type(&p[0]), cs_param_type(&p[1])),
        Paradigm::MapMap => format!("Dictionary<{}, Dictionary<{}, {}>>", cs_param_type(&p[0]), cs_param_type(&p[1]), cs_param_type(&p[2])),
        Paradigm::Ref => {
            if let Some(name) = &t.ref_name {
                if enum_names.contains(name) {
                    return format!("{}Enum", name);
                }
            }
            "int".to_string()
        }
    }
}

/// 原生数组的零长默认值。jagged 数组的内层类型也要写进 `Array.Empty<T>()`。
fn cs_array_default(level: usize, leaf: &str) -> String {
    match level {
        1 => format!("System.Array.Empty<{leaf}>()"),
        2 => format!("System.Array.Empty<{leaf}[]>()"),
        _ => format!("System.Array.Empty<{leaf}[][]>()"),
    }
}

fn cs_field_default(tbl_type_str: &str, enum_names: &HashSet<String>) -> String {
    match TblType::parse(tbl_type_str) {
        Some(t) if t.paradigm == Paradigm::Base => match &t.params[0] {
            TypeParam::Base(bt) => cs_base_default(*bt).to_string(),
            TypeParam::Ref(_) => "0".to_string(),
        },
        Some(t) if t.paradigm == Paradigm::Ref => {
            if let Some(rn) = &t.ref_name {
                if enum_names.contains(rn) {
                    return "default".to_string();
                }
            }
            "0".to_string()
        }
        // 数组不能落到 `new()`（目标类型推断对 jagged 数组不成立）。
        Some(t) if matches!(t.paradigm, Paradigm::Array | Paradigm::Array2 | Paradigm::Array3) => {
            let level = match t.paradigm {
                Paradigm::Array => 1,
                Paradigm::Array2 => 2,
                _ => 3,
            };
            cs_array_default(level, &cs_param_type(&t.params[0]))
        }
        Some(_) => "new()".to_string(),
        None => "\"\"".to_string(),
    }
}

/// raw 字符串变量名 → C# 表达式（结果是该字段的目标类型）。`sep` 是 `SepConfig` 变量名。
fn is_struct_name(name: &str, structs: &HashSet<String>) -> bool {
    structs.contains(name)
}

fn cs_param_type_structs(param: &TypeParam, structs: &HashSet<String>) -> String {
    match param {
        TypeParam::Base(bt) => cs_base_type(*bt).to_string(),
        TypeParam::Ref(name) => {
            if is_struct_name(name, structs) { format!("{}Struct", name) }
            else { "int".to_string() }
        }
    }
}

fn cs_field_type_structs(tbl_type_str: &str, enum_names: &HashSet<String>, structs: &HashSet<String>, _json_structs: &HashSet<String>) -> String {
    let Some(t) = TblType::parse(tbl_type_str) else { return "string".to_string() };
    let p = &t.params;
    match &t.paradigm {
        Paradigm::Ref => {
            if let Some(name) = &t.ref_name {
                if is_struct_name(name, structs) { return format!("{}Struct", name); }
                if enum_names.contains(name) { return format!("{}Enum", name); }
            }
            "int".to_string()
        }
        Paradigm::List => {
            if let Some(TypeParam::Ref(name)) = p.first() {
                if is_struct_name(name, structs) { return format!("List<{}Struct>", name); }
            }
            format!("List<{}>", cs_param_type_structs(&p[0], structs))
        }
        _ => cs_field_type(tbl_type_str, enum_names),
    }
}

fn cs_field_default_structs(tbl_type_str: &str, enum_names: &HashSet<String>, structs: &HashSet<String>, _json_structs: &HashSet<String>) -> String {
    if let Some(t) = TblType::parse(tbl_type_str) {
        if t.paradigm == Paradigm::Ref {
            if let Some(name) = t.ref_name.as_deref() {
                if is_struct_name(name, structs) { return format!("new {}Struct()", name); }
            }
        }
        if t.paradigm == Paradigm::List {
            if let Some(TypeParam::Ref(name)) = t.params.first() {
                if is_struct_name(name, structs) { return format!("new List<{}Struct>()", name); }
            }
        }
    }
    cs_field_default(tbl_type_str, enum_names)
}

fn cs_parse_expr_structs(
    raw_var: &str,
    t: &TblType,
    sep: &str,
    enum_names: &HashSet<String>,
    structs: &HashSet<String>,
    json_structs: &HashSet<String>,
) -> String {
    if t.paradigm == Paradigm::Ref {
        if let Some(name) = t.ref_name.as_deref() {
            if is_struct_name(name, structs) {
                return format!("{}Struct.{}({}, {})", name, tool_name("Parse"), raw_var, sep);
            }
        }
    }
    if t.paradigm == Paradigm::List {
        if let Some(TypeParam::Ref(name)) = t.params.first() {
            if json_structs.contains(name) {
                return format!(
                    "TblJson.ParseList<{}Struct>({}, o => {}Struct.{}((Dictionary<string,object>)o, {}))",
                    name, raw_var, name, tool_name("ParseJson"), sep
                );
            }
            if is_struct_name(name, structs) {
                return format!(
                    "TblParse.ParseList<{}Struct>({}, {}.ListStructList, s => {}Struct.{}(s, {}, {}.ListStructField))",
                    name, raw_var, sep, name, tool_name("ParseWithSep"), sep, sep
                );
            }
        }
    }
    cs_parse_expr(raw_var, t, sep, enum_names)
}

/// BIN 数值压缩列：叶子类型 + C# 值转换。返回 None 表示必须按原文本解析。
fn cs_numeric_bin(param: &TypeParam) -> Option<(String, String)> {
    match param {
        TypeParam::Base(BaseType::Int) => Some(("int".into(), "(int)v".into())),
        TypeParam::Base(BaseType::Long | BaseType::Date) => Some(("long".into(), "v".into())),
        TypeParam::Base(BaseType::Bool) => Some(("bool".into(), "v != 0".into())),
        TypeParam::Ref(_) => Some(("int".into(), "(int)v".into())),
        _ => None,
    }
}

/// 全部参数都能走 BIN 数值压缩时，返回泛型实参和 `v =>` 转换表达式。
fn cs_numeric_bin_checked(param: &TypeParam, structs: &HashSet<String>) -> Option<(String, String)> {
    if let TypeParam::Ref(name) = param {
        if structs.contains(name) {
            return None;
        }
    }
    cs_numeric_bin(param)
}

fn cs_numeric_args_checked(params: &[TypeParam], structs: &HashSet<String>) -> Option<(Vec<String>, Vec<String>)> {
    let mut types = Vec::with_capacity(params.len());
    let mut convs = Vec::with_capacity(params.len());
    for p in params {
        let (t, c) = cs_numeric_bin_checked(p, structs)?;
        types.push(t);
        convs.push(c);
    }
    Some((types, convs))
}

fn cs_numeric_args(params: &[TypeParam]) -> Option<(Vec<String>, Vec<String>)> {
    let mut types = Vec::with_capacity(params.len());
    let mut convs = Vec::with_capacity(params.len());
    for p in params {
        let (t, c) = cs_numeric_bin(p)?;
        types.push(t);
        convs.push(c);
    }
    Some((types, convs))
}

fn cs_generic(types: &[String]) -> String {
    types.join(", ")
}

fn cs_lambdas(convs: &[String]) -> String {
    convs.iter().map(|c| format!("v => {}", c)).collect::<Vec<_>>().join(", ")
}

fn cs_param_parse_fn_t(param: &TypeParam) -> &'static str {
    match param {
        TypeParam::Base(bt) => cs_base_parse_fn(*bt),
        TypeParam::Ref(_) => cs_base_parse_fn(BaseType::Int),
    }
}

fn gen_struct_class(st: &StructDef, ns: &str, enum_names: &HashSet<String>, structs: &HashSet<String>, json_structs: &HashSet<String>) -> String {
    let mut s = String::new();
    let cls = format!("{}Struct", st.name);
    // Struct 字段属性同样可能撞上 Parse 系列静态方法，统一用 Tbl_ 前缀规避。
    let props: HashSet<String> = st.fields.iter().map(|f| to_pascal_case(&f.name)).collect();
    let parse = tool_name("Parse");
    let parse_with_sep = tool_name("ParseWithSep");
    let parse_json = tool_name("ParseJson");
    writeln!(s, "// Auto-generated by tablet. Do not edit.").unwrap();
    writeln!(s, "using System;").unwrap();
    writeln!(s, "using System.Collections.Generic;").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "namespace {}", ns).unwrap();
    writeln!(s, "{{").unwrap();
    writeln!(s, "    public sealed class {}", cls).unwrap();
    writeln!(s, "    {{").unwrap();
    for f in &st.fields {
        let typ = cs_field_type_structs(&f.tbl_type, enum_names, structs, json_structs);
        let name = to_pascal_case(&f.name);
        let default = cs_field_default_structs(&f.tbl_type, enum_names, structs, json_structs);
        writeln!(s, "        public {} {} = {};", typ, name, default).unwrap();
    }
    if st.encoding == crate::model::StructEncoding::Json {
        writeln!(s, "        public static {} {}(string raw, SepConfig sep) => {}(TblJson.ParseObject(raw), sep);", cls, parse, parse_json).unwrap();
    } else {
        writeln!(s, "        public static {} {}(string raw, SepConfig sep) => {}(raw, sep, sep.StructField);", cls, parse, parse_with_sep).unwrap();
    }
    if !props.contains("Parse") {
        writeln!(s, "        public static {} Parse(string raw, SepConfig sep) => {}(raw, sep);", cls, parse).unwrap();
    }
    writeln!(s, "        public static {} {}(string raw, SepConfig sep, string fieldSep) {{", cls, parse_with_sep).unwrap();
    if st.encoding == crate::model::StructEncoding::Json {
        writeln!(s, "            return {}(TblJson.ParseObject(raw), sep);", parse_json).unwrap();
        writeln!(s, "        }}").unwrap();
    } else {
    writeln!(s, "            var p = TblParse.SplitN(raw, fieldSep, {});", st.fields.len()).unwrap();
    writeln!(s, "            var o = new {}();", cls).unwrap();
    for (i, f) in st.fields.iter().enumerate() {
        let pascal = to_pascal_case(&f.name);
        let Some(t) = TblType::parse(&f.tbl_type) else { continue };
        let expr = match &t.paradigm {
            Paradigm::Base => format!("{} (p.Count > {} ? p[{}] : \"\")", cs_param_parse_fn_t(&t.params[0]), i, i),
            Paradigm::Ref => {
                if let Some(name) = t.ref_name.as_deref() {
                    if enum_names.contains(name) {
                        format!("({}Enum)TblParse.ParseInt32(p.Count > {} ? p[{}] : \"\")", name, i, i)
                    } else {
                        format!("TblParse.ParseInt32(p.Count > {} ? p[{}] : \"\")", i, i)
                    }
                } else { "0".to_string() }
            }
            _ => "default".to_string(),
        };
        writeln!(s, "            o.{} = {};", pascal, expr).unwrap();
    }
    writeln!(s, "            return o;").unwrap();
    writeln!(s, "        }}").unwrap();
    }
    if !props.contains("ParseWithSep") {
        writeln!(s, "        public static {} ParseWithSep(string raw, SepConfig sep, string fieldSep) => {}(raw, sep, fieldSep);", cls, parse_with_sep).unwrap();
    }
    writeln!(s, "        public static {} {}(Dictionary<string, object> m, SepConfig sep) {{", cls, parse_json).unwrap();
    writeln!(s, "            var o = new {}();", cls).unwrap();
    for f in &st.fields {
        let pascal = to_pascal_case(&f.name);
        let Some(t) = TblType::parse(&f.tbl_type) else { continue };
        match &t.paradigm {
            Paradigm::Base => {
                let expr = match t.params.first() {
                    Some(TypeParam::Base(BaseType::Int)) => format!("TblParse.ParseInt32(Convert.ToString(m[\"{}\"]))", f.name),
                    Some(TypeParam::Base(BaseType::Long | BaseType::Date)) => format!("TblParse.ParseInt64(Convert.ToString(m[\"{}\"]))", f.name),
                    Some(TypeParam::Base(BaseType::Float)) => format!("TblParse.ParseFloat(Convert.ToString(m[\"{}\"]))", f.name),
                    Some(TypeParam::Base(BaseType::Double)) => format!("TblParse.ParseDouble(Convert.ToString(m[\"{}\"]))", f.name),
                    Some(TypeParam::Base(BaseType::Bool)) => format!("TblParse.ParseBool(Convert.ToString(m[\"{}\"]))", f.name),
                    _ => format!("Convert.ToString(m[\"{}\"])", f.name),
                };
                writeln!(s, "            o.{} = {};", pascal, expr).unwrap();
            }
            Paradigm::Ref => {
                if let Some(name) = t.ref_name.as_deref() {
                    if is_struct_name(name, structs) {
                        writeln!(s, "            o.{} = {}Struct.{}((Dictionary<string,object>)m[\"{}\"], sep);", pascal, name, tool_name("ParseJson"), f.name).unwrap();
                    } else if enum_names.contains(name) {
                        writeln!(s, "            o.{} = ({}Enum)TblParse.ParseInt32(Convert.ToString(m[\"{}\"]));", pascal, name, f.name).unwrap();
                    } else {
                        writeln!(s, "            o.{} = TblParse.ParseInt32(Convert.ToString(m[\"{}\"]));", pascal, f.name).unwrap();
                    }
                }
            }
            Paradigm::List => {
                if let Some(TypeParam::Ref(name)) = t.params.first() {
                    if is_struct_name(name, structs) {
                        writeln!(s, "            o.{} = TblJson.ParseList<{}Struct>((List<object>)m[\"{}\"], x => {}Struct.{}((Dictionary<string,object>)x, sep));", pascal, name, f.name, name, tool_name("ParseJson")).unwrap();
                    }
                }
            }
            _ => {}
        }
    }
    writeln!(s, "            return o;").unwrap();
    writeln!(s, "        }}").unwrap();
    if !props.contains("ParseJson") {
        writeln!(s, "        public static {} ParseJson(Dictionary<string, object> m, SepConfig sep) => {}(m, sep);", cls, parse_json).unwrap();
    }
    writeln!(s, "    }}").unwrap();
    writeln!(s, "}}").unwrap();
    s
}

fn cs_parse_expr(raw_var: &str, t: &TblType, sep: &str, enum_names: &HashSet<String>) -> String {
    let p = &t.params;
    match &t.paradigm {
        Paradigm::Base => format!("{}({})", cs_param_parse_fn(&p[0]), raw_var),

        Paradigm::Tuple2 => format!(
            "TblParse.ParseTuple2<{ta}, {tb}>({raw}, {sep}.Tuple2, {fa}, {fb})",
            ta=cs_param_type(&p[0]), tb=cs_param_type(&p[1]), raw=raw_var, sep=sep,
            fa=cs_param_parse_fn(&p[0]), fb=cs_param_parse_fn(&p[1])
        ),
        Paradigm::Tuple3 => format!(
            "TblParse.ParseTuple3<{ta}, {tb}, {tc}>({raw}, {sep}.Tuple3, {fa}, {fb}, {fc})",
            ta=cs_param_type(&p[0]), tb=cs_param_type(&p[1]), tc=cs_param_type(&p[2]),
            raw=raw_var, sep=sep,
            fa=cs_param_parse_fn(&p[0]), fb=cs_param_parse_fn(&p[1]), fc=cs_param_parse_fn(&p[2])
        ),
        Paradigm::Tuple4 => format!(
            "TblParse.ParseTuple4<{ta}, {tb}, {tc}, {td}>({raw}, {sep}.Tuple4, {fa}, {fb}, {fc}, {fd})",
            ta=cs_param_type(&p[0]), tb=cs_param_type(&p[1]), tc=cs_param_type(&p[2]), td=cs_param_type(&p[3]),
            raw=raw_var, sep=sep,
            fa=cs_param_parse_fn(&p[0]), fb=cs_param_parse_fn(&p[1]), fc=cs_param_parse_fn(&p[2]), fd=cs_param_parse_fn(&p[3])
        ),
        Paradigm::Tuple5 | Paradigm::Tuple6 => {
            let n = p.len();
            format!(
                "TblParse.ParseTuple{n}<{types}>({raw}, {sep}.Tuple{n}, {fns})",
                types=cs_type_list(p), raw=raw_var, sep=sep, fns=cs_parse_fn_list(p)
            )
        }

        Paradigm::List => format!(
            "TblParse.ParseList<{t}>({raw}, {sep}.List, {f})",
            t=cs_param_type(&p[0]), raw=raw_var, sep=sep, f=cs_param_parse_fn(&p[0])
        ),
        // 原生数组：直接分配精确数组，客户端拿到 int[] / int[][] / int[][][]。
        Paradigm::Array => format!(
            "TblParse.ParseArray<{t}>({raw}, {sep}.List, {f})",
            t=cs_param_type(&p[0]), raw=raw_var, sep=sep, f=cs_param_parse_fn(&p[0])
        ),
        Paradigm::Array2 => format!(
            "TblParse.ParseArray2<{t}>({raw}, {sep}.ListListList, {sep}.ListListItem, {f})",
            t=cs_param_type(&p[0]), raw=raw_var, sep=sep, f=cs_param_parse_fn(&p[0])
        ),
        Paradigm::Array3 => format!(
            "TblParse.ParseArray3<{t}>({raw}, {sep}.ListListListOuter, {sep}.ListListListMiddle, {sep}.ListListListItem, {f})",
            t=cs_param_type(&p[0]), raw=raw_var, sep=sep, f=cs_param_parse_fn(&p[0])
        ),
        Paradigm::Set => format!(
            "TblParse.ParseSet<{t}>({raw}, {sep}.Set, {f})",
            t=cs_param_type(&p[0]), raw=raw_var, sep=sep, f=cs_param_parse_fn(&p[0])
        ),
        Paradigm::Map => format!(
            "TblParse.ParseMap<{tk}, {tv}>({raw}, {sep}.MapKv, {sep}.MapEntry, {fk}, {fv})",
            tk=cs_param_type(&p[0]), tv=cs_param_type(&p[1]),
            raw=raw_var, sep=sep,
            fk=cs_param_parse_fn(&p[0]), fv=cs_param_parse_fn(&p[1])
        ),

        Paradigm::ListTuple2 => format!(
            "TblParse.ParseList<Tuple2<{ta}, {tb}>>({raw}, {sep}.ListTuple2List, s => TblParse.ParseTuple2<{ta}, {tb}>(s, {sep}.ListTuple2Tuple, {fa}, {fb}))",
            ta=cs_param_type(&p[0]), tb=cs_param_type(&p[1]),
            raw=raw_var, sep=sep,
            fa=cs_param_parse_fn(&p[0]), fb=cs_param_parse_fn(&p[1])
        ),
        Paradigm::ListTuple3 => format!(
            "TblParse.ParseList<Tuple3<{ta}, {tb}, {tc}>>({raw}, {sep}.ListTuple3List, s => TblParse.ParseTuple3<{ta}, {tb}, {tc}>(s, {sep}.ListTuple3Tuple, {fa}, {fb}, {fc}))",
            ta=cs_param_type(&p[0]), tb=cs_param_type(&p[1]), tc=cs_param_type(&p[2]),
            raw=raw_var, sep=sep,
            fa=cs_param_parse_fn(&p[0]), fb=cs_param_parse_fn(&p[1]), fc=cs_param_parse_fn(&p[2])
        ),
        Paradigm::ListTuple4 => format!(
            "TblParse.ParseList<Tuple4<{ta}, {tb}, {tc}, {td}>>({raw}, {sep}.ListTuple4List, s => TblParse.ParseTuple4<{ta}, {tb}, {tc}, {td}>(s, {sep}.ListTuple4Tuple, {fa}, {fb}, {fc}, {fd}))",
            ta=cs_param_type(&p[0]), tb=cs_param_type(&p[1]), tc=cs_param_type(&p[2]), td=cs_param_type(&p[3]),
            raw=raw_var, sep=sep,
            fa=cs_param_parse_fn(&p[0]), fb=cs_param_parse_fn(&p[1]), fc=cs_param_parse_fn(&p[2]), fd=cs_param_parse_fn(&p[3])
        ),
        Paradigm::ListTuple5 | Paradigm::ListTuple6 => {
            let n = p.len();
            format!(
                "TblParse.ParseList<Tuple{n}<{types}>>({raw}, {sep}.ListTuple{n}List, s => TblParse.ParseTuple{n}<{types}>(s, {sep}.ListTuple{n}Tuple, {fns}))",
                types=cs_type_list(p), raw=raw_var, sep=sep, fns=cs_parse_fn_list(p)
            )
        }

        Paradigm::MapTuple2 => format!(
            "TblParse.ParseMap<{tk}, Tuple2<{ta}, {tb}>>({raw}, {sep}.MapTuple2Kv, {sep}.MapTuple2Entry, {fk}, s => TblParse.ParseTuple2<{ta}, {tb}>(s, {sep}.MapTuple2Tuple, {fa}, {fb}))",
            tk=cs_param_type(&p[0]), ta=cs_param_type(&p[1]), tb=cs_param_type(&p[2]),
            raw=raw_var, sep=sep,
            fk=cs_param_parse_fn(&p[0]), fa=cs_param_parse_fn(&p[1]), fb=cs_param_parse_fn(&p[2])
        ),
        Paradigm::MapTuple3 => format!(
            "TblParse.ParseMap<{tk}, Tuple3<{ta}, {tb}, {tc}>>({raw}, {sep}.MapTuple3Kv, {sep}.MapTuple3Entry, {fk}, s => TblParse.ParseTuple3<{ta}, {tb}, {tc}>(s, {sep}.MapTuple3Tuple, {fa}, {fb}, {fc}))",
            tk=cs_param_type(&p[0]), ta=cs_param_type(&p[1]), tb=cs_param_type(&p[2]), tc=cs_param_type(&p[3]),
            raw=raw_var, sep=sep,
            fk=cs_param_parse_fn(&p[0]), fa=cs_param_parse_fn(&p[1]), fb=cs_param_parse_fn(&p[2]), fc=cs_param_parse_fn(&p[3])
        ),
        Paradigm::MapTuple4 => format!(
            "TblParse.ParseMap<{tk}, Tuple4<{ta}, {tb}, {tc}, {td}>>({raw}, {sep}.MapTuple4Kv, {sep}.MapTuple4Entry, {fk}, s => TblParse.ParseTuple4<{ta}, {tb}, {tc}, {td}>(s, {sep}.MapTuple4Tuple, {fa}, {fb}, {fc}, {fd}))",
            tk=cs_param_type(&p[0]), ta=cs_param_type(&p[1]), tb=cs_param_type(&p[2]), tc=cs_param_type(&p[3]), td=cs_param_type(&p[4]),
            raw=raw_var, sep=sep,
            fk=cs_param_parse_fn(&p[0]), fa=cs_param_parse_fn(&p[1]), fb=cs_param_parse_fn(&p[2]), fc=cs_param_parse_fn(&p[3]), fd=cs_param_parse_fn(&p[4])
        ),
        Paradigm::MapTuple5 | Paradigm::MapTuple6 => {
            let n = p.len() - 1;
            let val_types = cs_type_list(&p[1..]);
            let val_fns = cs_parse_fn_list(&p[1..]);
            format!(
                "TblParse.ParseMap<{tk}, Tuple{n}<{val_types}>>({raw}, {sep}.MapTuple{n}Kv, {sep}.MapTuple{n}Entry, {fk}, s => TblParse.ParseTuple{n}<{val_types}>(s, {sep}.MapTuple{n}Tuple, {val_fns}))",
                tk=cs_param_type(&p[0]), raw=raw_var, sep=sep, fk=cs_param_parse_fn(&p[0])
            )
        }

        Paradigm::ListList => format!(
            "TblParse.ParseList<List<{t}>>({raw}, {sep}.ListListList, s => TblParse.ParseList<{t}>(s, {sep}.ListListItem, {f}))",
            t=cs_param_type(&p[0]), raw=raw_var, sep=sep, f=cs_param_parse_fn(&p[0])
        ),
        Paradigm::ListListList => format!(
            "TblParse.ParseList<List<List<{t}>>>({raw}, {sep}.ListListListOuter, s => TblParse.ParseList<List<{t}>>(s, {sep}.ListListListMiddle, s2 => TblParse.ParseList<{t}>(s2, {sep}.ListListListItem, {f})))",
            t=cs_param_type(&p[0]), raw=raw_var, sep=sep, f=cs_param_parse_fn(&p[0])
        ),
        Paradigm::ListMap => format!(
            "TblParse.ParseList<Dictionary<{tk}, {tv}>>({raw}, {sep}.ListMapList, s => TblParse.ParseMap<{tk}, {tv}>(s, {sep}.ListMapKv, {sep}.ListMapEntry, {fk}, {fv}))",
            tk=cs_param_type(&p[0]), tv=cs_param_type(&p[1]),
            raw=raw_var, sep=sep, fk=cs_param_parse_fn(&p[0]), fv=cs_param_parse_fn(&p[1])
        ),
        Paradigm::MapMap => format!(
            "TblParse.ParseMap<{tk}, Dictionary<{tik}, {tv}>>({raw}, {sep}.MapMapKv, {sep}.MapMapEntry, {fk}, s => TblParse.ParseMap<{tik}, {tv}>(s, {sep}.MapMapInnerKv, {sep}.MapMapInnerEntry, {fik}, {fv}))",
            tk=cs_param_type(&p[0]), tik=cs_param_type(&p[1]), tv=cs_param_type(&p[2]),
            raw=raw_var, sep=sep,
            fk=cs_param_parse_fn(&p[0]), fik=cs_param_parse_fn(&p[1]), fv=cs_param_parse_fn(&p[2])
        ),
        Paradigm::MapList => format!(
            "TblParse.ParseMap<{tk}, List<{tv}>>({raw}, {sep}.MapListKv, {sep}.MapListEntry, {fk}, s => TblParse.ParseList<{tv}>(s, {sep}.MapListItem, {fv}))",
            tk=cs_param_type(&p[0]), tv=cs_param_type(&p[1]),
            raw=raw_var, sep=sep,
            fk=cs_param_parse_fn(&p[0]), fv=cs_param_parse_fn(&p[1])
        ),

        Paradigm::Ref => {
            if let Some(name) = &t.ref_name {
                if enum_names.contains(name) {
                    return format!("({}Enum)TblParse.ParseInt32({})", name, raw_var);
                }
            }
            format!("TblParse.ParseInt32({})", raw_var)
        }
    }
}

/// 这个表在当前 runtime 下有没有至少一个可见字段。
///
/// 服务端表（字段全是「服务器」）导出到 Unity 客户端时一个字段都看不见；
/// 再给它生成 `Tpl` 类，Loader 里的 `_data[obj.Id]` 就会编译失败（CS1061），
/// 而且客户端本来就不该加载这张表。因此这类表在客户端产物里整体跳过。
fn table_has_visible_fields(table: &Table, runtime: CSharpRuntime) -> bool {
    table.schema.fields.iter()
        .any(|f| !f.is_aux() && field_export_visible(f, runtime))
}

/// 表类里实际生成属性的字段（id 即使「不导出」也要保留为字典 key）。
fn table_class_fields(table: &Table, runtime: CSharpRuntime) -> Vec<&crate::model::FieldDef> {
    table.schema.fields.iter()
        .filter(|f| !f.is_aux() && (f.name == "id" || export_visible(&f.export, runtime)))
        .collect()
}

/// 生成类里的工具成员命名。
///
/// 字段属性名由 `to_pascal_case` 生成，**不可能包含 `_`**；工具成员统一用
/// `Tbl_` 前缀，因此不会和任何字段属性重名。旧名（`Get` / `Count` / `Scan` …）
/// 只在不撞字段或其它生成成员时作为兼容别名输出，已有调用点可以继续使用。
struct CsToolNames {
    get: String,
    all: String,
    load_bin: String,
    try_load_all: String,
    load_all: String,
    load_lazy: String,
    try_load_lazy: String,
    lazy_load: String,
    contains: String,
    count: String,
    materialize_all: String,
    scan: String,
    scan_raw: String,
    row: String,
    row_visitor: String,
    row_index: String,
    aliases: Vec<(String, String)>,
    /// 每列 `Scan<Field>`：(字段名, 规范名, 兼容别名)
    scan_fields: Vec<(String, String, Option<String>)>,
}

fn tool_name(base: &str) -> String {
    format!("Tbl_{base}")
}

fn push_alias(used: &mut HashSet<String>, aliases: &mut Vec<(String, String)>, base: &str, canonical: &str) {
    if !used.contains(base) {
        used.insert(base.to_string());
        aliases.push((base.to_string(), canonical.to_string()));
    }
}

impl CsToolNames {
    fn new(fields: &[&crate::model::FieldDef]) -> Self {
        let props: Vec<String> = fields.iter().map(|f| to_pascal_case(&f.name)).collect();
        let mut used: HashSet<String> = props.iter().cloned().collect();
        let mut aliases = Vec::new();

        let get = tool_name("Get");
        push_alias(&mut used, &mut aliases, "Get", &get);
        let all = tool_name("All");
        push_alias(&mut used, &mut aliases, "All", &all);
        let load_bin = tool_name("LoadBin");
        push_alias(&mut used, &mut aliases, "LoadBin", &load_bin);
        let try_load_all = tool_name("TryLoadAll");
        push_alias(&mut used, &mut aliases, "TryLoadAll", &try_load_all);
        let load_all = tool_name("LoadAll");
        push_alias(&mut used, &mut aliases, "LoadAll", &load_all);
        let load_lazy = tool_name("LoadLazy");
        push_alias(&mut used, &mut aliases, "LoadLazy", &load_lazy);
        let try_load_lazy = tool_name("TryLoadLazy");
        push_alias(&mut used, &mut aliases, "TryLoadLazy", &try_load_lazy);
        let lazy_load = tool_name("LazyLoad");
        push_alias(&mut used, &mut aliases, "LazyLoad", &lazy_load);
        let contains = tool_name("Contains");
        push_alias(&mut used, &mut aliases, "Contains", &contains);
        let count = tool_name("Count");
        push_alias(&mut used, &mut aliases, "Count", &count);
        let materialize_all = tool_name("MaterializeAll");
        push_alias(&mut used, &mut aliases, "MaterializeAll", &materialize_all);
        let scan = tool_name("Scan");
        push_alias(&mut used, &mut aliases, "Scan", &scan);
        let scan_raw = tool_name("ScanRaw");
        push_alias(&mut used, &mut aliases, "ScanRaw", &scan_raw);

        // 嵌套类型：旧名没冲突就保留 `Row` / `RowVisitor`，否则用带下划线的规范名。
        let row = if used.insert("Row".to_string()) { "Row".to_string() } else { tool_name("Row") };
        let row_visitor = if used.insert("RowVisitor".to_string()) {
            "RowVisitor".to_string()
        } else {
            tool_name("RowVisitor")
        };
        // Row 结构内部的 RowIndex 也要避开同名列。
        let row_index = if props.iter().any(|p| p == "RowIndex") {
            tool_name("RowIndex")
        } else {
            "RowIndex".to_string()
        };

        let mut scan_fields = Vec::new();
        for (f, p) in fields.iter().zip(props.iter()) {
            let canonical = tool_name(&format!("Scan{p}"));
            let alias_name = format!("Scan{p}");
            let alias = if used.insert(alias_name.clone()) {
                Some(alias_name)
            } else {
                None
            };
            scan_fields.push((f.name.clone(), canonical, alias));
        }

        Self {
            get, all, load_bin, try_load_all, load_all, load_lazy, try_load_lazy, lazy_load,
            contains, count, materialize_all, scan, scan_raw, row, row_visitor, row_index,
            aliases, scan_fields,
        }
    }

    fn alias_of(&self, canonical: &str) -> Option<&str> {
        self.aliases.iter().find(|(_, c)| c == canonical).map(|(a, _)| a.as_str())
    }

    fn scan_field(&self, name: &str) -> &(String, String, Option<String>) {
        self.scan_fields.iter().find(|(n, _, _)| n == name)
            .unwrap_or_else(|| panic!("missing scan names for field {name}"))
    }
}

fn gen_table_class(table: &Table, ns: &str, runtime: CSharpRuntime, enum_names: &HashSet<String>, structs: &HashSet<String>, json_structs: &HashSet<String>, custom_regions: bool) -> String {
    let mut s = String::new();
    let cls = format!("{}Tpl", table.name);

    // id 是字典 key：即使导出标记是「服务器 / 不导出」，客户端类也必须保留，
    // 否则 Loader 的 `_data[obj.Id]` 会编译失败（CS1061）。
    let fields = table_class_fields(table, runtime);
    let names = CsToolNames::new(&fields);

    writeln!(s, "// Auto-generated by tablet. Do not edit.").unwrap();
    writeln!(s, "using System;").unwrap();
    writeln!(s, "using System.Collections.Generic;").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "namespace {}", ns).unwrap();
    writeln!(s, "{{").unwrap();
    writeln!(s, "    public sealed class {}", cls).unwrap();
    writeln!(s, "    {{").unwrap();
    for f in &fields {
        let typ = cs_field_type_structs(&f.tbl_type, enum_names, structs, json_structs);
        let name = to_pascal_case(&f.name);
        let default = cs_field_default_structs(&f.tbl_type, enum_names, structs, json_structs);
        if !f.desc.is_empty() {
            writeln!(s, "        /// <summary>{}</summary>", escape_xml(&super::comment_line(&f.desc))).unwrap();
        }
        writeln!(s, "        public {} {} = {};", typ, name, default).unwrap();
    }
    writeln!(s).unwrap();
    writeln!(s, "        static readonly Dictionary<int, {}> _data = new();", cls).unwrap();
    writeln!(s, "        public static {} {}(int id) => _data.TryGetValue(id, out var v) ? v : _LoadLazyRow(id);", cls, names.get).unwrap();
    if let Some(alias) = names.alias_of(&names.get) {
        writeln!(s, "        public static {} {}(int id) => {}(id);", cls, alias, names.get).unwrap();
    }
    writeln!(s, "        public static IReadOnlyDictionary<int, {}> {} => _data;", cls, names.all).unwrap();
    if let Some(alias) = names.alias_of(&names.all) {
        writeln!(s, "        public static IReadOnlyDictionary<int, {}> {} => {};", cls, alias, names.all).unwrap();
    }
    writeln!(s).unwrap();
    writeln!(s, "        static {}() {{", cls).unwrap();
    writeln!(s, "            TblRegistry.BinTables[\"{}\"] = {};", table.name, names.load_bin).unwrap();
    writeln!(s, "            TblRegistry.LazyTables[\"{}\"] = {};", table.name, names.load_lazy).unwrap();
    writeln!(s, "            TblRegistry.Tables[\"{}\"] = (rows, sep) => {{", table.name).unwrap();
    writeln!(s, "                _data.Clear();").unwrap();
    writeln!(s, "                foreach (var r in rows) {{").unwrap();
    writeln!(s, "                    var obj = _Parse(r, sep);").unwrap();
    writeln!(s, "                    _data[obj.Id] = obj;").unwrap();
    writeln!(s, "                }}").unwrap();
    writeln!(s, "            }};").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "        static {} _Parse(Dictionary<string, string> row, SepConfig sep) {{", cls).unwrap();
    writeln!(s, "            var obj = new {}();", cls).unwrap();
    writeln!(s, "            string Get(string k) => row.TryGetValue(k, out var v) ? v : string.Empty;").unwrap();
    for f in &fields {
        // 数据文件 key 用源名；C# 属性名仍走 PascalCase
        let key = f.name.clone();
        let pascal = to_pascal_case(&f.name);
        match TblType::parse(&f.tbl_type) {
            Some(t) => {
                writeln!(s, "            {{ var raw = Get(\"{}\"); if (!string.IsNullOrEmpty(raw)) obj.{} = {}; }}",
                    key, pascal, cs_parse_expr_structs("raw", &t, "sep", enum_names, structs, json_structs)).unwrap();
            }
            None => {
                writeln!(s, "            obj.{} = Get(\"{}\");", pascal, key).unwrap();
            }
        }
    }
    writeln!(s, "            return obj;").unwrap();
    writeln!(s, "        }}").unwrap();
    gen_table_load_bin(&mut s, table, &cls, runtime, enum_names, structs, json_structs);
    if custom_regions {
        writeln!(s).unwrap();
        writeln!(s, "{}", super::custom_region("        ")).unwrap();
    }
    writeln!(s, "    }}").unwrap();
    writeln!(s, "}}").unwrap();
    s
}

/// 生成 `LoadBin`：标量列直接读，复合列仍用原有 `TblParse` 表达式解析原文本。
/// 生成单字段的 BIN 读取语句；`target` 是要赋值的表达式，调用方负责声明 `t` / `i`。
fn gen_bin_field_assign(
    s: &mut String,
    f: &crate::model::FieldDef,
    target: &str,
    indent: &str,
    enum_names: &HashSet<String>,
    structs: &HashSet<String>,
    json_structs: &HashSet<String>,
) {
    use crate::types::{BaseType, Paradigm, TypeParam};
    let ci = format!("t.ColumnIndex(\"{}\")", f.name);
    match TblType::parse(&f.tbl_type) {
        Some(t) => match &t.paradigm {
            Paradigm::Base => {
                let getter = match t.params.first() {
                    Some(TypeParam::Base(BaseType::Int)) => "GetInt32",
                    Some(TypeParam::Base(BaseType::Long | BaseType::Date)) => "GetInt64",
                    Some(TypeParam::Base(BaseType::Float)) => "GetFloat32",
                    Some(TypeParam::Base(BaseType::Double)) => "GetFloat64",
                    Some(TypeParam::Base(BaseType::Bool)) => "GetBool",
                    _ => "GetString",
                };
                writeln!(s, "{indent}{target} = t.{getter}({ci}, i);").unwrap();
            }
            Paradigm::Ref => {
                if let Some(name) = t.ref_name.as_deref() {
                    if is_struct_name(name, structs) {
                        writeln!(s, "{indent}{target} = {name}Struct.{}(t.GetString({ci}, i), t.Sep);", tool_name("Parse")).unwrap();
                        return;
                    }
                }
                let typ = cs_field_type(&f.tbl_type, enum_names);
                writeln!(s, "{indent}{target} = ({typ})t.GetInt32({ci}, i);").unwrap();
            }
            Paradigm::List => {
                if let Some((ty, conv)) = t.params.first().and_then(|p| cs_numeric_bin_checked(p, structs)) {
                    writeln!(s, "{indent}{target} = t.GetList<{ty}>({ci}, i, v => {conv});").unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::ListList => {
                if let Some((ty, conv)) = t.params.first().and_then(|p| cs_numeric_bin_checked(p, structs)) {
                    writeln!(s, "{indent}{target} = t.GetListList<{ty}>({ci}, i, v => {conv});").unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::ListListList => {
                let getter = match t.params.first() {
                    Some(TypeParam::Ref(name)) if structs.contains(name) => None,
                    Some(TypeParam::Base(BaseType::Int)) | Some(TypeParam::Ref(_)) => Some("GetInt32Nested3"),
                    Some(TypeParam::Base(BaseType::Long | BaseType::Date)) => Some("GetInt64Nested3"),
                    Some(TypeParam::Base(BaseType::Bool)) => Some("GetBoolNested3"),
                    _ => None,
                };
                if let Some(getter) = getter {
                    writeln!(s, "{indent}{target} = t.{getter}({ci}, i);").unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::Array | Paradigm::Array2 | Paradigm::Array3 => {
                let getter = match t.paradigm {
                    Paradigm::Array => "GetArray",
                    Paradigm::Array2 => "GetArray2",
                    _ => "GetArray3",
                };
                if let Some((ty, conv)) = t.params.first().and_then(|p| cs_numeric_bin_checked(p, structs)) {
                    writeln!(s, "{indent}{target} = t.{getter}<{ty}>({ci}, i, v => {conv});").unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::Set => {
                if let Some((ty, conv)) = t.params.first().and_then(|p| cs_numeric_bin_checked(p, structs)) {
                    writeln!(s, "{indent}{target} = t.GetSet<{ty}>({ci}, i, v => {conv});").unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::Tuple2 | Paradigm::Tuple3 | Paradigm::Tuple4
            | Paradigm::Tuple5 | Paradigm::Tuple6 => {
                let n = t.params.len();
                if let Some((types, convs)) = cs_numeric_args_checked(&t.params, structs) {
                    writeln!(s, "{indent}{target} = t.GetTuple{n}<{}>({ci}, i, {});", cs_generic(&types), cs_lambdas(&convs)).unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::ListTuple2 | Paradigm::ListTuple3 | Paradigm::ListTuple4
            | Paradigm::ListTuple5 | Paradigm::ListTuple6 => {
                let n = t.params.len();
                if let Some((types, convs)) = cs_numeric_args_checked(&t.params, structs) {
                    writeln!(s, "{indent}{target} = t.GetListTuple{n}<{}>({ci}, i, {});", cs_generic(&types), cs_lambdas(&convs)).unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::Map => {
                if let Some((types, convs)) = cs_numeric_args_checked(&t.params, structs) {
                    writeln!(s, "{indent}{target} = t.GetMap<{}>({ci}, i, {});", cs_generic(&types), cs_lambdas(&convs)).unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::MapTuple2 | Paradigm::MapTuple3 | Paradigm::MapTuple4
            | Paradigm::MapTuple5 | Paradigm::MapTuple6 => {
                let n = t.params.len() - 1;
                if let Some((types, convs)) = cs_numeric_args_checked(&t.params, structs) {
                    writeln!(s, "{indent}{target} = t.GetMapTuple{n}<{}>({ci}, i, {});", cs_generic(&types), cs_lambdas(&convs)).unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::MapList => {
                let key = t.params.first().and_then(|p| cs_numeric_bin_checked(p, structs));
                let val = t.params.get(1).and_then(|p| cs_numeric_bin_checked(p, structs));
                if let (Some((kt, kc)), Some((vt, vc))) = (key, val) {
                    writeln!(s, "{indent}{target} = t.GetMapList<{kt}, {vt}>({ci}, i, v => {kc}, v => {vc});").unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::ListMap => {
                if let Some((types, convs)) = cs_numeric_args_checked(&t.params, structs) {
                    writeln!(s, "{indent}{target} = t.GetListMap<{}>({ci}, i, {});", cs_generic(&types), cs_lambdas(&convs)).unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
            Paradigm::MapMap => {
                if let Some((types, convs)) = cs_numeric_args_checked(&t.params, structs) {
                    writeln!(s, "{indent}{target} = t.GetMapMap<{}>({ci}, i, {});", cs_generic(&types), cs_lambdas(&convs)).unwrap();
                } else {
                    writeln!(s, "{indent}{{ var raw = t.GetString({ci}, i); if (!string.IsNullOrEmpty(raw)) {target} = {}; }}",
                        cs_parse_expr_structs("raw", &t, "t.Sep", enum_names, structs, json_structs)).unwrap();
                }
            }
        },
        None => {
            writeln!(s, "{indent}{target} = t.GetString({ci}, i);").unwrap();
        }
    }
}

fn bin_field_visible(f: &crate::model::FieldDef, runtime: CSharpRuntime) -> bool {
    !f.is_aux() && !matches!(f.export, Export::None) && (f.name == "id" || export_visible(&f.export, runtime))
}

/// 生成 `LoadBin` / `LoadLazy` / `Scan` 三种入口。
fn gen_table_load_bin(
    s: &mut String,
    table: &Table,
    cls: &str,
    runtime: CSharpRuntime,
    enum_names: &HashSet<String>,
    structs: &HashSet<String>,
    json_structs: &HashSet<String>,
) {
    let full_hash = crate::export::bin::schema_hash_table_with_structs(table, Some(structs));
    let side = if runtime.is_server() {
        crate::export::BinSide::Server
    } else {
        crate::export::BinSide::Client
    };
    let side_hash = crate::export::bin::schema_hash_table_with_structs_side(table, Some(structs), side);
    let validate = format!(
        "t.Validate(\"{}\", 0x{:016x}UL, 0x{:016x}UL);",
        table.name, side_hash, full_hash
    );
    let fields: Vec<&crate::model::FieldDef> = table
        .schema
        .fields
        .iter()
        .filter(|f| bin_field_visible(f, runtime))
        .collect();
    // 名字必须与 gen_table_class 用同一套字段集合算出来。
    let names = CsToolNames::new(&table_class_fields(table, runtime));

    // 单行构造：eager 与 lazy 共用。
    writeln!(s).unwrap();
    writeln!(s, "        static {} _LoadRow(TblBinTable t, int i) {{", cls).unwrap();
    writeln!(s, "            var obj = new {}();", cls).unwrap();
    for f in &fields {
        gen_bin_field_assign(
            s,
            f,
            &format!("obj.{}", to_pascal_case(&f.name)),
            "            ",
            enum_names,
            structs,
            json_structs,
        );
    }
    writeln!(s, "            return obj;").unwrap();
    writeln!(s, "        }}").unwrap();
    // 全量 bundle 与 --bin-split 的单表 payload 都接受；单表时用 payload 里的表名校验 key。
    writeln!(s).unwrap();
    writeln!(s, "        static bool _TryScanTable(string key, byte[] allBytes, out TblBinTable t) {{").unwrap();
    writeln!(s, "            if (TblBinTable.IsBundle(allBytes)) {{").unwrap();
    writeln!(s, "                var bundle = TblBinBundle.LoadFromBytes(allBytes);").unwrap();
    writeln!(s, "                return bundle.TryGetTable(key, out t);").unwrap();
    writeln!(s, "            }}").unwrap();
    writeln!(s, "            // 单表 payload 头里没有表名；按传入的 key 直接解析，后续 Validate 会校验 schema。").unwrap();
    writeln!(s, "            t = TblBinTable.LoadFromBytes(allBytes);").unwrap();
    writeln!(s, "            return true;").unwrap();
    writeln!(s, "        }}").unwrap();

    // 1) 急加载。
    writeln!(s).unwrap();
    writeln!(s, "        /// <summary>从二进制包加载（标量零文本解析；复合类型按原文本解析）。</summary>").unwrap();
    writeln!(s, "        public static void {}(TblBinTable t) {{", names.load_bin).unwrap();
    writeln!(s, "            {validate}").unwrap();
    writeln!(s, "            _ClearLazySources();").unwrap();
    writeln!(s, "            // 多 bin 聚合：同 id 后读到的覆盖先读到的，不清空已有数据。").unwrap();
    writeln!(s, "            for (int i = 0; i < t.RowCount; i++) {{").unwrap();
    writeln!(s, "                var obj = _LoadRow(t, i);").unwrap();
    writeln!(s, "                _data[obj.Id] = obj;").unwrap();
    writeln!(s, "            }}").unwrap();
    writeln!(s, "        }}").unwrap();
    if let Some(alias) = names.alias_of(&names.load_bin) {
        writeln!(s, "        public static void {}(TblBinTable t) => {}(t);", alias, names.load_bin).unwrap();
    }
    writeln!(s).unwrap();
    writeln!(s, "        /// <summary>从全量聚合包按表名加载；找不到返回 false，不抛异常。</summary>").unwrap();
    writeln!(s, "        public static bool {}(string key, byte[] allBytes) {{", names.try_load_all).unwrap();
    writeln!(s, "            if (!_TryScanTable(key, allBytes, out var t)) return false;").unwrap();
    writeln!(s, "            {}(t);", names.load_bin).unwrap();
    writeln!(s, "            return true;").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s, "        public static bool {0}(byte[] allBytes) => {0}(\"{1}\", allBytes);", names.try_load_all, table.name).unwrap();
    writeln!(s, "        public static void {0}(string key, byte[] allBytes) => {1}(key, allBytes);", names.load_all, names.try_load_all).unwrap();
    writeln!(s, "        public static void {0}(byte[] allBytes) => {1}(\"{2}\", allBytes);", names.load_all, names.try_load_all, table.name).unwrap();
    if let Some(alias) = names.alias_of(&names.try_load_all) {
        writeln!(s, "        public static bool {}(string key, byte[] allBytes) => {}(key, allBytes);", alias, names.try_load_all).unwrap();
        writeln!(s, "        public static bool {}(byte[] allBytes) => {}(allBytes);", alias, names.try_load_all).unwrap();
    }
    if let Some(alias) = names.alias_of(&names.load_all) {
        writeln!(s, "        public static void {}(string key, byte[] allBytes) => {}(key, allBytes);", alias, names.try_load_all).unwrap();
        writeln!(s, "        public static void {}(byte[] allBytes) => {}(allBytes);", alias, names.try_load_all).unwrap();
    }

    // 2) 懒加载。
    writeln!(s).unwrap();
    writeln!(s, "        struct _LazyLoc {{ public readonly TblBinTable Table; public readonly int Row; public _LazyLoc(TblBinTable t, int r) {{ Table = t; Row = r; }} }}").unwrap();
    writeln!(s, "        static readonly List<TblBinTable> _lazyTables = new();").unwrap();
    writeln!(s, "        static readonly List<int[]> _lazyIds = new();").unwrap();
    writeln!(s, "        static readonly List<bool> _lazySorted = new();").unwrap();
    writeln!(s, "        static readonly List<Dictionary<int, int>> _lazyMaps = new();").unwrap();
    writeln!(s, "        static int _lazyCount = -1;").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "        /// <summary>只登记表；首次 Get(id) 时才建 key→row 索引并按需物化该行。</summary>").unwrap();
    writeln!(s, "        public static void {}(TblBinTable t) {{", names.load_lazy).unwrap();
    writeln!(s, "            {validate}").unwrap();
    writeln!(s, "            _ClearLazySources();").unwrap();
    writeln!(s, "            _lazyTables.Add(t);").unwrap();
    writeln!(s, "        }}").unwrap();
    if let Some(alias) = names.alias_of(&names.load_lazy) {
        writeln!(s, "        public static void {}(TblBinTable t) => {}(t);", alias, names.load_lazy).unwrap();
    }
    writeln!(s, "        public static bool {}(string key, byte[] allBytes) {{", names.try_load_lazy).unwrap();
    writeln!(s, "            if (!_TryScanTable(key, allBytes, out var t)) return false;").unwrap();
    writeln!(s, "            {}(t);", names.load_lazy).unwrap();
    writeln!(s, "            return true;").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s, "        public static bool {0}(byte[] allBytes) => {0}(\"{1}\", allBytes);", names.try_load_lazy, table.name).unwrap();
    writeln!(s, "        public static void {0}(string key, byte[] allBytes) => {1}(key, allBytes);", names.lazy_load, names.try_load_lazy).unwrap();
    writeln!(s, "        public static void {0}(byte[] allBytes) => {1}(\"{2}\", allBytes);", names.lazy_load, names.try_load_lazy, table.name).unwrap();
    if let Some(alias) = names.alias_of(&names.try_load_lazy) {
        writeln!(s, "        public static bool {}(string key, byte[] allBytes) => {}(key, allBytes);", alias, names.try_load_lazy).unwrap();
        writeln!(s, "        public static bool {}(byte[] allBytes) => {}(allBytes);", alias, names.try_load_lazy).unwrap();
    }
    if let Some(alias) = names.alias_of(&names.lazy_load) {
        writeln!(s, "        public static void {}(string key, byte[] allBytes) => {}(key, allBytes);", alias, names.try_load_lazy).unwrap();
        writeln!(s, "        public static void {}(byte[] allBytes) => {}(allBytes);", alias, names.try_load_lazy).unwrap();
    }
    writeln!(s).unwrap();
    writeln!(s, "        static void _EnsureLazyIndex() {{").unwrap();
    writeln!(s, "            for (int ti = _lazyIds.Count; ti < _lazyTables.Count; ti++) {{").unwrap();
    writeln!(s, "                var t = _lazyTables[ti];").unwrap();
    writeln!(s, "                int idCol = t.ColumnIndex(\"id\");").unwrap();
    writeln!(s, "                var ids = new int[t.RowCount];").unwrap();
    writeln!(s, "                bool sorted = true;").unwrap();
    writeln!(s, "                for (int i = 0; i < ids.Length; i++) {{").unwrap();
    writeln!(s, "                    ids[i] = t.GetInt32(idCol, i);").unwrap();
    writeln!(s, "                    if (i > 0 && ids[i] <= ids[i - 1]) sorted = false;").unwrap();
    writeln!(s, "                }}").unwrap();
    writeln!(s, "                _lazyIds.Add(ids);").unwrap();
    writeln!(s, "                _lazySorted.Add(sorted);").unwrap();
    writeln!(s, "                if (sorted) {{ _lazyMaps.Add(null); }}").unwrap();
    writeln!(s, "                else {{").unwrap();
    writeln!(s, "                    var m = new Dictionary<int, int>(ids.Length);").unwrap();
    writeln!(s, "                    for (int i = 0; i < ids.Length; i++) m[ids[i]] = i;").unwrap();
    writeln!(s, "                    _lazyMaps.Add(m);").unwrap();
    writeln!(s, "                }}").unwrap();
    writeln!(s, "            }}").unwrap();
    writeln!(s, "            _lazyCount = -1;").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s, "        static bool _LazyTryFind(int id, out _LazyLoc loc) {{").unwrap();
    writeln!(s, "            _EnsureLazyIndex();").unwrap();
    writeln!(s, "            for (int ti = _lazyTables.Count - 1; ti >= 0; ti--) {{").unwrap();
    writeln!(s, "                if (_lazySorted[ti]) {{").unwrap();
    writeln!(s, "                    int row = Array.BinarySearch(_lazyIds[ti], id);").unwrap();
    writeln!(s, "                    if (row >= 0) {{ loc = new _LazyLoc(_lazyTables[ti], row); return true; }}").unwrap();
    writeln!(s, "                }} else if (_lazyMaps[ti].TryGetValue(id, out var row)) {{").unwrap();
    writeln!(s, "                    loc = new _LazyLoc(_lazyTables[ti], row); return true;").unwrap();
    writeln!(s, "                }}").unwrap();
    writeln!(s, "            }}").unwrap();
    writeln!(s, "            loc = default; return false;").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s, "        static void _ClearLazySources() {{").unwrap();
    writeln!(s, "            _lazyTables.Clear(); _lazyIds.Clear(); _lazySorted.Clear(); _lazyMaps.Clear(); _lazyCount = -1;").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s, "        static {} _LoadLazyRow(int id) {{", cls).unwrap();
    writeln!(s, "            if (_lazyTables.Count == 0) return null;").unwrap();
    writeln!(s, "            if (!_LazyTryFind(id, out var loc)) return null;").unwrap();
    writeln!(s, "            var obj = _LoadRow(loc.Table, loc.Row);").unwrap();
    writeln!(s, "            _data[id] = obj;").unwrap();
    writeln!(s, "            return obj;").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s, "        public static bool {}(int id) => _data.ContainsKey(id) || (_lazyTables.Count > 0 && _LazyTryFind(id, out _));", names.contains).unwrap();
    if let Some(alias) = names.alias_of(&names.contains) {
        writeln!(s, "        public static bool {}(int id) => {}(id);", alias, names.contains).unwrap();
    }
    writeln!(s, "        public static int {} {{ get {{", names.count).unwrap();
    writeln!(s, "            if (_lazyTables.Count == 0) return _data.Count;").unwrap();
    writeln!(s, "            if (_lazyTables.Count == 1) return _lazyTables[0].RowCount;").unwrap();
    writeln!(s, "            if (_lazyCount < 0) {{ _EnsureLazyIndex(); var set = new HashSet<int>(); foreach (var ids in _lazyIds) foreach (var id in ids) set.Add(id); _lazyCount = set.Count; }}").unwrap();
    writeln!(s, "            return _lazyCount;").unwrap();
    writeln!(s, "        }} }}").unwrap();
    if let Some(alias) = names.alias_of(&names.count) {
        writeln!(s, "        public static int {} => {};", alias, names.count).unwrap();
    }
    writeln!(s, "        /// <summary>把懒加载登记的全部行物化进 _data，并返回完整行表；急加载时直接返回现有数据。</summary>").unwrap();
    writeln!(s, "        public static IReadOnlyDictionary<int, {}> {}() {{", cls, names.materialize_all).unwrap();
    writeln!(s, "            if (_lazyTables.Count > 0) {{").unwrap();
    writeln!(s, "                for (int ti = 0; ti < _lazyTables.Count; ti++) {{").unwrap();
    writeln!(s, "                    var t = _lazyTables[ti];").unwrap();
    writeln!(s, "                    for (int i = 0; i < t.RowCount; i++) {{ var obj = _LoadRow(t, i); _data[obj.Id] = obj; }}").unwrap();
    writeln!(s, "                }}").unwrap();
    writeln!(s, "                _ClearLazySources();").unwrap();
    writeln!(s, "            }}").unwrap();
    writeln!(s, "            return _data;").unwrap();
    writeln!(s, "        }}").unwrap();
    if let Some(alias) = names.alias_of(&names.materialize_all) {
        writeln!(s, "        public static IReadOnlyDictionary<int, {}> {}() => {}();", cls, alias, names.materialize_all).unwrap();
    }

    // 3) 扫描：Row 是结构体，属性按需解码；不创建行对象。
    writeln!(s).unwrap();
    writeln!(s, "        /// <summary>扫描用的行视图；不创建对象，属性访问时才解码对应列。</summary>").unwrap();
    writeln!(s, "        public readonly struct {}", names.row).unwrap();
    writeln!(s, "        {{").unwrap();
    writeln!(s, "            readonly TblBinTable _t;").unwrap();
    writeln!(s, "            readonly int _i;").unwrap();
    writeln!(s, "            internal {}(TblBinTable t, int i) {{ _t = t; _i = i; }}", names.row).unwrap();
    writeln!(s, "            public int {} => _i;", names.row_index).unwrap();
    for f in &fields {
        let pascal = to_pascal_case(&f.name);
        if pascal == "Id" {
            continue;
        }
        let typ = cs_field_type_structs(&f.tbl_type, enum_names, structs, json_structs);
        let default = cs_field_default_structs(&f.tbl_type, enum_names, structs, json_structs);
        writeln!(s, "            public {typ} {pascal} {{ get {{ var t = _t; int i = _i; {typ} value = {default};").unwrap();
        gen_bin_field_assign(s, f, "value", "                ", enum_names, structs, json_structs);
        writeln!(s, "                return value; }} }}").unwrap();
    }
    let id_field = fields.iter().find(|f| f.name == "id");
    if id_field.is_some() {
        writeln!(s, "            public int Id {{ get {{ var t = _t; int i = _i; return t.GetInt32(t.ColumnIndex(\"id\"), i); }} }}").unwrap();
    }
    writeln!(s, "        }}").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "        public delegate void {}(in {} row);", names.row_visitor, names.row).unwrap();
    writeln!(s, "        /// <summary>只扫描、不创建行对象；返回 false 表示 bundle 里没有该表。</summary>").unwrap();
    writeln!(s, "        public static bool {}(string key, byte[] allBytes, {} visit) {{", names.scan, names.row_visitor).unwrap();
    writeln!(s, "            if (!_TryScanTable(key, allBytes, out var t)) return false;").unwrap();
    writeln!(s, "            {validate}").unwrap();
    writeln!(s, "            for (int i = 0; i < t.RowCount; i++) {{ var r = new {}(t, i); visit(in r); }}", names.row).unwrap();
    writeln!(s, "            return true;").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s, "        public static bool {0}(byte[] allBytes, {1} visit) => {0}(\"{2}\", allBytes, visit);", names.scan, names.row_visitor, table.name).unwrap();
    if let Some(alias) = names.alias_of(&names.scan) {
        writeln!(s, "        public static bool {}(string key, byte[] allBytes, {} visit) => {}(key, allBytes, visit);", alias, names.row_visitor, names.scan).unwrap();
        writeln!(s, "        public static bool {}(byte[] allBytes, {} visit) => {}(allBytes, visit);", alias, names.row_visitor, names.scan).unwrap();
    }
    writeln!(s, "        /// <summary>高级扫描：给原始表 + 行号，不创建行对象。</summary>").unwrap();
    writeln!(s, "        public static bool {}(string key, byte[] allBytes, Action<TblBinTable, int> visit) {{", names.scan_raw).unwrap();
    writeln!(s, "            if (!_TryScanTable(key, allBytes, out var t)) return false;").unwrap();
    writeln!(s, "            {validate}").unwrap();
    writeln!(s, "            for (int i = 0; i < t.RowCount; i++) visit(t, i);").unwrap();
    writeln!(s, "            return true;").unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s, "        public static bool {0}(byte[] allBytes, Action<TblBinTable, int> visit) => {0}(\"{1}\", allBytes, visit);", names.scan_raw, table.name).unwrap();
    if let Some(alias) = names.alias_of(&names.scan_raw) {
        writeln!(s, "        public static bool {}(string key, byte[] allBytes, Action<TblBinTable, int> visit) => {}(key, allBytes, visit);", alias, names.scan_raw).unwrap();
        writeln!(s, "        public static bool {}(byte[] allBytes, Action<TblBinTable, int> visit) => {}(allBytes, visit);", alias, names.scan_raw).unwrap();
    }
    // 单列扫描：每字段一个方法，只解码该列 + id，不构造行对象。
    for f in &fields {
        let (canonical, alias) = {
            let (_, c, a) = names.scan_field(&f.name);
            (c.clone(), a.clone())
        };
        let typ = cs_field_type_structs(&f.tbl_type, enum_names, structs, json_structs);
        writeln!(s).unwrap();
        writeln!(s, "        public static bool {}(string key, byte[] allBytes, Action<int, {}> visit) {{", canonical, typ).unwrap();
        writeln!(s, "            if (!_TryScanTable(key, allBytes, out var t)) return false;").unwrap();
        writeln!(s, "            {validate}").unwrap();
        writeln!(s, "            int idCol = t.ColumnIndex(\"id\");").unwrap();
        writeln!(s, "            for (int i = 0; i < t.RowCount; i++) {{").unwrap();
        let default = cs_field_default_structs(&f.tbl_type, enum_names, structs, json_structs);
        writeln!(s, "                {} value = {};", typ, default).unwrap();
        gen_bin_field_assign(s, f, "value", "                ", enum_names, structs, json_structs);
        writeln!(s, "                visit(t.GetInt32(idCol, i), value);").unwrap();
        writeln!(s, "            }}").unwrap();
        writeln!(s, "            return true;").unwrap();
        writeln!(s, "        }}").unwrap();
        writeln!(s, "        public static bool {0}(byte[] allBytes, Action<int, {1}> visit) => {0}(\"{2}\", allBytes, visit);", canonical, typ, table.name).unwrap();
        if let Some(alias) = alias {
            writeln!(s, "        public static bool {}(string key, byte[] allBytes, Action<int, {}> visit) => {}(key, allBytes, visit);", alias, typ, canonical).unwrap();
            writeln!(s, "        public static bool {}(byte[] allBytes, Action<int, {}> visit) => {}(allBytes, visit);", alias, typ, canonical).unwrap();
        }
    }
}

fn gen_constant_class(constant: &Constant, ns: &str, runtime: CSharpRuntime, enum_names: &HashSet<String>, custom_regions: bool) -> String {
    let mut s = String::new();
    let cls = format!("{}Tpl", constant.name);

    let entries: Vec<&ConstEntry> = constant.entries.iter()
        .filter(|e| export_visible(&e.export, runtime) && !e.name.is_empty())
        .collect();

    writeln!(s, "// Auto-generated by tablet. Do not edit.").unwrap();
    writeln!(s, "using System.Collections.Generic;").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "namespace {}", ns).unwrap();
    writeln!(s, "{{").unwrap();
    writeln!(s, "    public sealed class {}", cls).unwrap();
    writeln!(s, "    {{").unwrap();
    for e in &entries {
        let typ = cs_field_type(&e.tbl_type, enum_names);
        let name = to_pascal_case(&e.name);
        let default = cs_field_default(&e.tbl_type, enum_names);
        if !e.desc.is_empty() {
            writeln!(s, "        /// <summary>{}</summary>", escape_xml(&super::comment_line(&e.desc))).unwrap();
        }
        writeln!(s, "        public {} {} = {};", typ, name, default).unwrap();
    }
    let props: HashSet<String> = entries.iter().map(|e| to_pascal_case(&e.name)).collect();
    let get = tool_name("Get");
    let load_bin = tool_name("LoadBin");
    writeln!(s).unwrap();
    writeln!(s, "        static {} _data = new();", cls).unwrap();
    writeln!(s, "        public static {} {}() => _data;", cls, get).unwrap();
    if !props.contains("Get") {
        writeln!(s, "        public static {} Get() => {}();", cls, get).unwrap();
    }
    writeln!(s).unwrap();
    writeln!(s, "        static {}() {{", cls).unwrap();
    writeln!(s, "            TblRegistry.BinTables[\"{}\"] = {};", constant.name, load_bin).unwrap();
    writeln!(s, "            TblRegistry.Constants[\"{}\"] = (row, sep) => {{ _data = _Parse(row, sep); }};", constant.name).unwrap();
    writeln!(s, "        }}").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "        static {} _Parse(Dictionary<string, string> row, SepConfig sep) {{", cls).unwrap();
    writeln!(s, "            var obj = new {}();", cls).unwrap();
    writeln!(s, "            string Get(string k) => row.TryGetValue(k, out var v) ? v : string.Empty;").unwrap();
    for e in &entries {
        let key = e.name.clone();
        let pascal = to_pascal_case(&e.name);
        match TblType::parse(&e.tbl_type) {
            Some(t) => {
                writeln!(s, "            {{ var raw = Get(\"{}\"); if (!string.IsNullOrEmpty(raw)) obj.{} = {}; }}",
                    key, pascal, cs_parse_expr("raw", &t, "sep", enum_names)).unwrap();
            }
            None => {
                writeln!(s, "            obj.{} = Get(\"{}\");", pascal, key).unwrap();
            }
        }
    }
    writeln!(s, "            return obj;").unwrap();
    writeln!(s, "        }}").unwrap();
    gen_constant_load_bin(&mut s, constant, &cls, runtime, enum_names, &entries);
    if custom_regions {
        writeln!(s).unwrap();
        writeln!(s, "{}", super::custom_region("        ")).unwrap();
    }
    writeln!(s, "    }}").unwrap();
    writeln!(s, "}}").unwrap();
    s
}

/// 生成常量的 `LoadBin`：二进制里是 name/type/value/export/desc 五列字符串。
fn gen_constant_load_bin(
    s: &mut String,
    constant: &Constant,
    cls: &str,
    runtime: CSharpRuntime,
    enum_names: &HashSet<String>,
    entries: &[&ConstEntry],
) {
    let _ = runtime;
    let hash = crate::export::bin::schema_hash_constant(constant);
    let props: HashSet<String> = entries.iter().map(|e| to_pascal_case(&e.name)).collect();
    writeln!(s, "        public static void {}(TblBinTable t) {{", tool_name("LoadBin")).unwrap();
    writeln!(s, "            t.Validate(\"{}\", 0x{:016x}UL);", constant.name, hash).unwrap();
    writeln!(s, "            var obj = new {}();", cls).unwrap();
    writeln!(s, "            for (int i = 0; i < t.RowCount; i++) {{").unwrap();
    writeln!(s, "                switch (t.GetString(0, i)) {{").unwrap();
    for e in entries {
        let pascal = to_pascal_case(&e.name);
        match TblType::parse(&e.tbl_type) {
            Some(t) => {
                writeln!(s, "                    case \"{}\": {{ var raw = t.GetString(2, i); if (!string.IsNullOrEmpty(raw)) obj.{} = {}; break; }}",
                    e.name, pascal, cs_parse_expr("raw", &t, "t.Sep", enum_names)).unwrap();
            }
            None => {
                writeln!(s, "                    case \"{}\": obj.{} = t.GetString(2, i); break;", e.name, pascal).unwrap();
            }
        }
    }
    writeln!(s, "                    default: break;").unwrap();
    writeln!(s, "                }}").unwrap();
    writeln!(s, "            }}").unwrap();
    writeln!(s, "            _data = obj;").unwrap();
    writeln!(s, "        }}").unwrap();
    if !props.contains("LoadBin") {
        writeln!(s, "        public static void LoadBin(TblBinTable t) => {}(t);", tool_name("LoadBin")).unwrap();
    }
}

fn gen_enum_file(enum_def: &EnumDef, ns: &str, custom_regions: bool) -> String {
    let mut s = String::new();
    let type_name = format!("{}Enum", enum_def.name);

    let valid: Vec<&EnumEntry> = enum_def.entries.iter()
        .filter(|e| !e.id.is_empty() && !e.name.is_empty())
        .collect();

    writeln!(s, "// Auto-generated by tablet. Do not edit.").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "namespace {}", ns).unwrap();
    writeln!(s, "{{").unwrap();
    writeln!(s, "    public enum {} : int", type_name).unwrap();
    writeln!(s, "    {{").unwrap();
    for e in &valid {
        let id = e.id.parse::<i64>().unwrap_or(0);
        writeln!(s, "        /// <summary>{}</summary>", escape_xml(&super::comment_line(&e.desc))).unwrap();
        writeln!(s, "        {} = {},", e.name, id).unwrap();
    }
    writeln!(s, "    }}").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "    public static class {}Ext", type_name).unwrap();
    writeln!(s, "    {{").unwrap();
    writeln!(s, "        public static string GetDesc(this {} v) => v switch", type_name).unwrap();
    writeln!(s, "        {{").unwrap();
    for e in &valid {
        writeln!(s, "            {}.{} => \"{}\",", type_name, e.name, escape_cs(&e.desc)).unwrap();
    }
    writeln!(s, "            _ => \"\",").unwrap();
    writeln!(s, "        }};").unwrap();
    if custom_regions {
        writeln!(s).unwrap();
        writeln!(s, "{}", super::custom_region("        ")).unwrap();
    }
    writeln!(s, "    }}").unwrap();
    writeln!(s, "}}").unwrap();
    s
}

fn escape_cs(s: &str) -> String {
    // 与 TS/Lua/GD 的转义对齐：desc 会进 GetDesc() 的 switch，裸换行会破坏生成文件
    s.replace('\\', "\\\\").replace('"', "\\\"")
        .replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn export_all_csharp(project: &Project, runtime: CSharpRuntime) -> Result<super::ExportResult> {
    // C# 属性名走 PascalCase，先挡掉转换后撞名（见 check_key_collision）
    super::check_project_key_collisions(project)?;
    let export_cfg = &project.config.export;

    // 配置定位：按 runtime 取对应 section，提取 namespace / code_output / 保留区间开关
    let (code_output, ns, custom_regions, span) = match runtime {
        CSharpRuntime::Dotnet => {
            let cfg = export_cfg.server.as_ref()
                .and_then(|s| s.csharp_dotnet.as_ref());
            let output = cfg.and_then(|c| c.code_output.as_deref()).unwrap_or(runtime.default_code_output());
            let namespace = cfg.and_then(|c| c.namespace.as_deref()).unwrap_or(runtime.default_namespace());
            let span = cfg.and_then(|c| c.span).unwrap_or(runtime.default_uses_span());
            (output, namespace, cfg.and_then(|c| c.custom_regions).unwrap_or(true), span)
        }
        CSharpRuntime::Unity => {
            let cfg = export_cfg.client.as_ref()
                .and_then(|c| c.csharp_unity.as_ref());
            let output = cfg.and_then(|c| c.code_output.as_deref()).unwrap_or(runtime.default_code_output());
            let namespace = cfg.and_then(|c| c.namespace.as_deref()).unwrap_or(runtime.default_namespace());
            let span = cfg.and_then(|c| c.span).unwrap_or(runtime.default_uses_span());
            (output, namespace, cfg.and_then(|c| c.custom_regions).unwrap_or(true), span)
        }
        CSharpRuntime::Godot => {
            let cfg = export_cfg.client.as_ref()
                .and_then(|c| c.csharp_godot.as_ref());
            let output = cfg.and_then(|c| c.code_output.as_deref()).unwrap_or(runtime.default_code_output());
            let namespace = cfg.and_then(|c| c.namespace.as_deref()).unwrap_or(runtime.default_namespace());
            let span = cfg.and_then(|c| c.span).unwrap_or(runtime.default_uses_span());
            (output, namespace, cfg.and_then(|c| c.custom_regions).unwrap_or(true), span)
        }
    };

    let line_ending = LineEnding::from_config(
        export_cfg.line_ending.map(|l| l.as_str())
            .unwrap_or("lf")
    );
    let encoding = export_cfg.encoding.map(|e| e.as_str())
        .unwrap_or("utf-8").to_string();
    let opts = super::ExportOptions { line_ending, encoding };

    let output_dir = project.export_root().join(code_output);
    // 收的是未编码的源码：保留区间要在 sync_export_dir 里拼接，到那儿再编码
    let mut collected: Vec<(std::path::PathBuf, String)> = Vec::new();

    // C# 的静态构造器是惰性的：不碰类型就不会跑，而注册代码正写在各 *Tpl 的静态构造器里。
    // Loader 必须先逐个强制跑一遍，否则 TblRegistry 是空的、静默不加载任何表。
    let mut touch_list = String::new();
    let mut skipped_tables: Vec<&str> = Vec::new();
    for group in &project.groups {
        for table in group.tables.iter().filter(|t| !t.deleted) {
            if !table_has_visible_fields(table, runtime) {
                // 空类本身不报错，但 Loader 的 `obj.Id` 会编译失败；客户端还用不到这张表。
                skipped_tables.push(&table.name);
                continue;
            }
            writeln!(touch_list, "            RuntimeHelpers.RunClassConstructor(typeof({}Tpl).TypeHandle);", table.name).unwrap();
        }
        for name in group.constants.iter().filter(|c| !c.deleted).map(|c| &c.name) {
            writeln!(touch_list, "            RuntimeHelpers.RunClassConstructor(typeof({}Tpl).TypeHandle);", name).unwrap();
        }
    }
    let touch_list = touch_list.trim_end().to_string();

    let span_define = if span { "" } else { "#define TBLBIN_NO_SPAN
" };
    let render = |tpl: &str| tpl
        .replace("{{NAMESPACE}}", ns)
        .replace("{{TOUCH_LIST}}", &touch_list)
        .replace("{{SPAN_DEFINE}}", span_define);
    let mut collect = |dir: &std::path::Path, name: &str, content: &str| {
        collected.push((dir.join(name), content.to_string()));
    };

    collect(&output_dir, "Tbl.cs", &render(TPL_TBL));
    collect(&output_dir, "TblBin.cs", &render(TPL_TBL_BIN));

    // Unity 侧给一个可直接抄的二进制加载示例（dotnet/godot 用现有 Loader 即可）。
    if matches!(runtime, CSharpRuntime::Unity) {
        if let Some(table) = project.groups.iter().flat_map(|g| g.tables.iter())
            .find(|t| !t.deleted && table_has_visible_fields(t, runtime)) {
            let sample_id = table
                .records
                .first()
                .and_then(|r| r.first())
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(1);
            let example = TPL_BIN_EXAMPLE_UNITY
                .replace("{{NAMESPACE}}", ns)
                .replace("{{SPAN_DEFINE}}", span_define)
                .replace("{{SAMPLE_TABLE}}", &table.name)
                .replace("{{SAMPLE_ID}}", &sample_id.to_string());
            collect(&output_dir, "BinExample.cs", &example);
        }
    }
    collect(&output_dir, "Loader.cs", &render(runtime.loader_tpl()));
    collect(&output_dir, "Example.cs", &render(TPL_EXAMPLE_CS));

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
            let content = gen_struct_class(st, ns, &enum_names, &structs, &json_structs);
            collect(&output_dir, &format!("{}Struct.cs", st.name), &content);
        }
        for table in &group.tables {
            if table.deleted || !table_has_visible_fields(table, runtime) { continue; }
            let eff = table.effective_for(runtime.side());
            let content = gen_table_class(&eff, ns, runtime, &enum_names, &structs, &json_structs, custom_regions);
            collect(&output_dir, &format!("{}Tpl.cs", table.name), &content);
        }
        for constant in &group.constants {
            if constant.deleted { continue; }
            let content = gen_constant_class(constant, ns, runtime, &enum_names, custom_regions);
            collect(&output_dir, &format!("{}Tpl.cs", constant.name), &content);
        }
        for enum_def in &group.enums {
            if enum_def.deleted { continue; }
            let content = gen_enum_file(enum_def, ns, custom_regions);
            collect(&output_dir, &format!("{}Enum.cs", enum_def.name), &content);
        }
    }

    let _ = runtime;
    let mut result = super::sync_export_dir(&output_dir, "cs", collected, &opts)?;
    if !skipped_tables.is_empty() {
        result.warnings.push(format!(
            "以下表在当前 C# 目标没有可见字段（导出标记均为服务器/不导出），已跳过：{}",
            skipped_tables.join(", ")
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_enums() -> HashSet<String> { HashSet::new() }

    #[test]
    fn id_is_kept_when_export_flag_hides_it() {
        let mut table = super::super::test_fixtures::table("RewardEntry", vec![
            super::super::test_fixtures::field("id", "ID", "int"),
            super::super::test_fixtures::field("weight", "权重", "int"),
        ]);
        table.schema.fields[0].export = Export::ServerOnly;
        table.schema.fields[1].export = Export::ClientServer;

        assert!(table_has_visible_fields(&table, CSharpRuntime::Unity));
        let out = gen_table_class(&table, "Game.Config.Client", CSharpRuntime::Unity, &no_enums(), &std::collections::HashSet::new(), &std::collections::HashSet::new(), false);
        assert!(out.contains("public int Id = 0;"), "got:
{}", out);
        assert!(out.contains("public int Weight = 0;"), "got:
{}", out);
    }

    #[test]
    fn unity_generates_bitconverter_reader_without_manual_macro() {
        assert!(!CSharpRuntime::Unity.default_uses_span());
        assert!(CSharpRuntime::Dotnet.default_uses_span());
        assert!(CSharpRuntime::Godot.default_uses_span());

        let unity = TPL_TBL_BIN
            .replace("{{NAMESPACE}}", "Game.Config.Client")
            .replace("{{SPAN_DEFINE}}", "#define TBLBIN_NO_SPAN
");
        assert!(unity.contains("
#define TBLBIN_NO_SPAN
using System;"), "got:
{}", unity);

        let dotnet = TPL_TBL_BIN
            .replace("{{NAMESPACE}}", "Game.Config.Server")
            .replace("{{SPAN_DEFINE}}", "");
        assert!(!dotnet.contains("
#define TBLBIN_NO_SPAN
"), "got:
{}", dotnet);
    }

    #[test]
    fn dual_types_generate_per_side() {
        let mut table = super::super::test_fixtures::table("T", vec![
            super::super::test_fixtures::field("id", "ID", "int"),
            super::super::test_fixtures::field("value", "值", "txt::int"),
        ]);
        table.schema.fields[1].export = Export::Dual;
        let client = gen_table_class(
            &table.effective_for(crate::type_pair::Side::Client),
            "Game.Config.Client",
            CSharpRuntime::Unity,
            &no_enums(),
            &std::collections::HashSet::new(),
            &std::collections::HashSet::new(),
            false,
        );
        assert!(client.contains("public string Value"), "got:
{}", client);
        let server = gen_table_class(
            &table.effective_for(crate::type_pair::Side::Server),
            "Game.Config.Server",
            CSharpRuntime::Dotnet,
            &no_enums(),
            &std::collections::HashSet::new(),
            &std::collections::HashSet::new(),
            false,
        );
        assert!(server.contains("public int Value"), "got:
{}", server);
    }

    #[test]
    fn bin_template_is_netstandard20_safe() {
        // Unity 的 .NET Standard 2.0 没有单参数 Array.Clear(array)；
        // 三参数重载在所有目标（Unity / .NET / Godot）都可用，因此不需要按 runtime 分支。
        let src = include_str!("../../templates/csharp/TblBin.cs");
        assert!(!src.contains("Array.Clear(rank);"), "不得使用单参数 Array.Clear");
        assert!(src.contains("Array.Clear(rank, 0, rank.Length);"));
        assert!(src.contains("Array.Clear(rankM, 0, rankM.Length);"));
        assert!(src.contains("Array.Clear(rankL, 0, rankL.Length);"));
    }

    #[test]
    fn scan_accepts_split_table_bytes_and_registers_lazy() {
        let table = super::super::test_fixtures::table("T", vec![
            super::super::test_fixtures::field("id", "ID", "int"),
            super::super::test_fixtures::field("value", "值", "int"),
        ]);
        let mut code = String::new();
        gen_table_load_bin(&mut code, &table, "TTpl", CSharpRuntime::Dotnet, &no_enums(),
            &HashSet::new(), &HashSet::new());
        assert!(code.contains("static bool _TryScanTable(string key, byte[] allBytes, out TblBinTable t)"), "got:\n{code}");
        assert!(code.contains("TblBinTable.IsBundle(allBytes)"), "got:\n{code}");
        assert!(code.contains("TblBinTable.LoadFromBytes(allBytes)"), "got:\n{code}");
        assert!(code.contains("Tbl_MaterializeAll()"), "got:\n{code}");
        // Scan / ScanRaw / 单列 Scan 都走同一入口。
        assert!(code.contains("if (!_TryScanTable(key, allBytes, out var t)) return false;"), "got:\n{code}");

        let class = gen_table_class(&table, "NS", CSharpRuntime::Dotnet, &no_enums(),
            &HashSet::new(), &HashSet::new(), false);
        assert!(class.contains("TblRegistry.LazyTables[\"T\"] = Tbl_LoadLazy;"), "got:\n{class}");
        assert!(class.contains("TblRegistry.BinTables[\"T\"] = Tbl_LoadBin;"), "got:\n{class}");
    }

    #[test]
    fn bin_template_has_composite_value_pool() {
        let src = include_str!("../../templates/csharp/TblBin.cs");
        assert!(src.contains("internal Dictionary<int, object> ValuePool;"));
        assert!(src.contains("bool LayeredShared(LayeredMeta m)"));
        assert!(src.contains("DecodeLayered2Raw"));
        assert!(src.contains("DecodeNum2Raw"));
    }

    #[test]
    fn tool_members_avoid_field_name_collisions() {
        // 字段 count 会生成属性 Count；工具成员改用 Tbl_ 前缀，旧别名自动让位。
        let mut table = super::super::test_fixtures::table("T", vec![
            super::super::test_fixtures::field("id", "ID", "int"),
            super::super::test_fixtures::field("count", "数量", "int"),
            super::super::test_fixtures::field("contains", "包含", "int"),
        ]);
        table.schema.fields[0].export = Export::ClientServer;
        let code = gen_table_class(&table, "NS", CSharpRuntime::Dotnet, &no_enums(),
            &HashSet::new(), &HashSet::new(), false);
        assert!(code.contains("public int Count = 0;"), "got:\n{code}");
        assert!(code.contains("public int Contains = 0;"), "got:\n{code}");
        assert!(code.contains("public static int Tbl_Count"), "got:\n{code}");
        assert!(code.contains("public static bool Tbl_Contains"), "got:\n{code}");
        assert!(!code.contains("public static int Count"), "别名 Count 应让位给字段:\n{code}");
        assert!(!code.contains("public static bool Contains("), "别名 Contains 应让位给字段:\n{code}");

        // 没有冲突的表继续保留旧 API，已有客户端不用改。
        let plain = super::super::test_fixtures::table("T", vec![
            super::super::test_fixtures::field("id", "ID", "int"),
            super::super::test_fixtures::field("value", "值", "int"),
        ]);
        let code = gen_table_class(&plain, "NS", CSharpRuntime::Dotnet, &no_enums(),
            &HashSet::new(), &HashSet::new(), false);
        assert!(code.contains("public static int Count"), "got:\n{code}");
        assert!(code.contains("public static bool Contains(int id)"), "got:\n{code}");
        assert!(code.contains("public static TTpl Get(int id)"), "got:\n{code}");
    }

    #[test]
    fn struct_parse_tools_avoid_field_name_collisions() {
        let st = crate::model::StructDef {
            name: "S".into(),
            original_name: "S".into(),
            path: std::path::PathBuf::new(),
            encoding: crate::model::StructEncoding::Flat,
            original_encoding: crate::model::StructEncoding::Flat,
            fields: vec![
                crate::model::StructField { name: "parse".into(), desc: String::new(), tbl_type: "int".into() },
                crate::model::StructField { name: "parse_with_sep".into(), desc: String::new(), tbl_type: "int".into() },
                crate::model::StructField { name: "parse_json".into(), desc: String::new(), tbl_type: "int".into() },
            ],
            original_fields: Vec::new(),
            dirty: false,
            deleted: false,
            saved: false,
        };
        let code = gen_struct_class(&st, "NS", &no_enums(), &HashSet::new(), &HashSet::new());
        assert!(code.contains("public static SStruct Tbl_Parse(string raw"), "got:\n{code}");
        assert!(code.contains("public static SStruct Tbl_ParseWithSep("), "got:\n{code}");
        assert!(code.contains("public static SStruct Tbl_ParseJson("), "got:\n{code}");
        assert!(!code.contains("public static SStruct Parse(string raw"), "别名应让位给字段:\n{code}");
        assert!(!code.contains("public static SStruct ParseWithSep("), "别名应让位给字段:\n{code}");
        assert!(!code.contains("public static SStruct ParseJson("), "别名应让位给字段:\n{code}");
    }

    #[test]
    fn load_bin_uses_compacted_column_indices() {
        let mut table = super::super::test_fixtures::table("T", vec![
            super::super::test_fixtures::field("id", "ID", "int"),
            super::super::test_fixtures::field("server_only", "服务器", "int"),
            super::super::test_fixtures::field("client_only", "客户端", "int"),
            super::super::test_fixtures::field("hidden", "不导出", "int"),
        ]);
        table.schema.fields[1].export = Export::ServerOnly;
        table.schema.fields[2].export = Export::ClientOnly;
        table.schema.fields[3].export = Export::None;

        let mut client = String::new();
        gen_table_load_bin(&mut client, &table, "TTpl", CSharpRuntime::Unity, &no_enums(), &std::collections::HashSet::new(), &std::collections::HashSet::new());
        // 列按名称定位：BIN 可按 client/server 裁剪，不能再依赖原始列下标。
        assert!(client.contains("obj.Id = t.GetInt32(t.ColumnIndex(\"id\"), i);"), "got:
{}", client);
        assert!(client.contains("obj.ClientOnly = t.GetInt32(t.ColumnIndex(\"client_only\"), i);"), "got:
{}", client);
        assert!(!client.contains("server_only"), "客户端不该读服务器列: {}", client);
        // 三种入口都生成，且扫描同样遵守 client/server 列裁剪。
        assert!(client.contains("public static void LoadLazy(TblBinTable t)"), "got:
{}", client);
        assert!(client.contains("public readonly struct Row"), "got:
{}", client);
        assert!(client.contains("public static bool Scan(string key, byte[] allBytes, RowVisitor visit)"), "got:
{}", client);
        assert!(client.contains("ScanClientOnly"), "got:
{}", client);
        assert!(!client.contains("ScanServerOnly"), "客户端不该扫服务器列: {}", client);

        let mut server = String::new();
        gen_table_load_bin(&mut server, &table, "TTpl", CSharpRuntime::Dotnet, &no_enums(), &std::collections::HashSet::new(), &std::collections::HashSet::new());
        assert!(server.contains("obj.ServerOnly = t.GetInt32(t.ColumnIndex(\"server_only\"), i);"), "got:
{}", server);
        assert!(!server.contains("client_only"), "服务端不该读客户端列: {}", server);
        assert!(server.contains("ScanServerOnly"), "got:
{}", server);
        assert!(!server.contains("ScanClientOnly"), "服务端不该扫客户端列: {}", server);
    }

    #[test]
    fn server_only_table_is_skipped_for_unity() {
        let mut table = super::super::test_fixtures::table("RewardEntry", vec![
            super::super::test_fixtures::field("id", "ID", "int"),
            super::super::test_fixtures::field("weight", "权重", "int"),
        ]);
        for f in &mut table.schema.fields {
            f.export = Export::ServerOnly;
        }
        assert!(!table_has_visible_fields(&table, CSharpRuntime::Unity));
        assert!(table_has_visible_fields(&table, CSharpRuntime::Dotnet));

        // 有一个前后端字段就生成客户端类
        table.schema.fields[0].export = Export::ClientServer;
        assert!(table_has_visible_fields(&table, CSharpRuntime::Unity));
    }

    #[test]
    fn base_types() {
        assert_eq!(cs_base_type(BaseType::Int), "int");
        assert_eq!(cs_base_type(BaseType::Long), "long");
        assert_eq!(cs_base_type(BaseType::Date), "long");
        assert_eq!(cs_base_parse_fn(BaseType::Date), "TblParse.ParseInt64");
        assert_eq!(cs_base_type(BaseType::Str), "string");
        assert_eq!(cs_base_type(BaseType::Bool), "bool");
    }

    #[test]
    fn field_type_paradigms() {
        let e = no_enums();
        assert_eq!(cs_field_type("int", &e), "int");
        assert_eq!(cs_field_type("str", &e), "string");
        assert_eq!(cs_field_type("Tuple2<int,str>", &e), "Tuple2<int, string>");
        assert_eq!(cs_field_type("List<int>", &e), "List<int>");
        assert_eq!(cs_field_type("Set<int>", &e), "HashSet<int>");
        assert_eq!(cs_field_type("Map<int,str>", &e), "Dictionary<int, string>");
        assert_eq!(cs_field_type("Map<str,List<int>>", &e), "Dictionary<string, List<int>>");
        assert_eq!(cs_field_type("@HeroBase", &e), "int");
        assert_eq!(cs_field_type("int[]", &e), "int[]");
        assert_eq!(cs_field_type("int[][]", &e), "int[][]");
        assert_eq!(cs_field_type("str[]", &e), "string[]");
        assert_eq!(cs_field_type("Tuple5<int,str,int,int,int>", &e), "Tuple5<int, string, int, int, int>");
        assert_eq!(cs_field_type("List<Tuple6<int,int,int,int,int,int>>", &e), "List<Tuple6<int, int, int, int, int, int>>");
    }

    #[test]
    fn array_defaults_use_array_empty() {
        let e = no_enums();
        assert_eq!(cs_field_default("int[]", &e), "System.Array.Empty<int>()");
        assert_eq!(cs_field_default("int[][]", &e), "System.Array.Empty<int[]>()");
        assert_eq!(cs_field_default("int[][][]", &e), "System.Array.Empty<int[][]>()");
        assert_eq!(cs_field_default("str[]", &e), "System.Array.Empty<string>()");
    }

    #[test]
    fn ref_to_enum_uses_enum_type() {
        let mut e = HashSet::new();
        e.insert("HeroType".to_string());
        assert_eq!(cs_field_type("@HeroType", &e), "HeroTypeEnum");
    }

    #[test]
    fn parse_expr_for_base_and_list() {
        let t = TblType::parse("int").unwrap();
        assert_eq!(cs_parse_expr("raw", &t, "sep", &no_enums()), "TblParse.ParseInt32(raw)");

        let t = TblType::parse("List<int>").unwrap();
        let expr = cs_parse_expr("raw", &t, "sep", &no_enums());
        assert!(expr.contains("TblParse.ParseList<int>"));
        assert!(expr.contains("sep.List"));
    }

    #[test]
    fn parse_expr_for_arrays_and_tuples5_6() {
        let e = no_enums();
        let t = TblType::parse("int[][]").unwrap();
        let expr = cs_parse_expr("raw", &t, "sep", &e);
        assert!(expr.contains("TblParse.ParseArray2<int>"), "{expr}");
        assert!(expr.contains("sep.ListListList"), "{expr}");

        let t = TblType::parse("Tuple6<int,int,int,int,int,int>").unwrap();
        let expr = cs_parse_expr("raw", &t, "sep", &e);
        assert!(expr.contains("TblParse.ParseTuple6<int, int, int, int, int, int>"), "{expr}");
        assert!(expr.contains("sep.Tuple6"), "{expr}");

        let t = TblType::parse("Map<str,Tuple5<int,int,int,int,int>>").unwrap();
        let expr = cs_parse_expr("raw", &t, "sep", &e);
        assert!(expr.contains("MapTuple5Kv"), "{expr}");
        assert!(expr.contains("ParseTuple5<int, int, int, int, int>"), "{expr}");
    }

    #[test]
    fn parse_expr_for_map_list() {
        let t = TblType::parse("Map<str,List<int>>").unwrap();
        let expr = cs_parse_expr("raw", &t, "sep", &no_enums());
        assert!(expr.contains("TblParse.ParseMap<string, List<int>>"));
        assert!(expr.contains("sep.MapListKv"));
        assert!(expr.contains("sep.MapListEntry"));
        assert!(expr.contains("sep.MapListItem"));
    }

    #[test]
    fn parse_expr_for_nested_tuple() {
        // 对应 Java 运行时「List<Tuple2<...>> 先命中 List<?>」的 bug：
        // C# 的解析表达式按 TblType 生成，不存在运行时模板匹配，这里钉住产物。
        assert_eq!(
            cs_field_type("List<Tuple2<int,str>>", &no_enums()),
            "List<Tuple2<int, string>>"
        );
        assert_eq!(
            cs_field_type("Map<str,Tuple2<int,int>>", &no_enums()),
            "Dictionary<string, Tuple2<int, int>>"
        );

        let t = TblType::parse("List<Tuple2<int,str>>").unwrap();
        let expr = cs_parse_expr("raw", &t, "sep", &no_enums());
        assert!(expr.contains("TblParse.ParseList<Tuple2<int, string>>"), "got {}", expr);
        assert!(expr.contains("TblParse.ParseTuple2<int, string>"), "got {}", expr);
        assert!(expr.contains("sep.ListTuple2List"), "got {}", expr);
        assert!(expr.contains("sep.ListTuple2Tuple"), "got {}", expr);
    }

    #[test]
    fn ref_enum_parse_uses_cast() {
        let mut e = HashSet::new();
        e.insert("HeroType".to_string());
        let t = TblType::parse("@HeroType").unwrap();
        let expr = cs_parse_expr("raw", &t, "sep", &e);
        assert_eq!(expr, "(HeroTypeEnum)TblParse.ParseInt32(raw)");
    }

    #[test]
    fn nested_ref_maps_to_int_list() {
        // S24：复杂类型内 ref 元素退化为 int
        assert_eq!(cs_field_type("List<@Hero>", &no_enums()), "List<int>");
        assert_eq!(cs_field_type("Map<int,@Hero>", &no_enums()), "Dictionary<int, int>");
        let t = TblType::parse("List<@Hero>").unwrap();
        let expr = cs_parse_expr("raw", &t, "sep", &no_enums());
        assert!(expr.contains("TblParse.ParseList<int>"), "got {}", expr);
    }

    #[test]
    fn table_field_carries_summary_comment() {
        use super::super::test_fixtures::{field, table};
        let t = table("Item", vec![
            field("stack_max", "堆叠上限", "int"),
            field("zero", "", "int"),
        ]);
        let out = gen_table_class(&t, "Game.Config", CSharpRuntime::Dotnet, &no_enums(), &std::collections::HashSet::new(), &std::collections::HashSet::new(), false);
        assert!(out.contains("        /// <summary>堆叠上限</summary>\n        public int StackMax = 0;"),
            "got:\n{}", out);
        // 属性 PascalCase，但查表 key 用 .tbl 源名
        assert!(out.contains(r#"Get("stack_max")"#), "got:\n{}", out);
        assert!(!out.contains(r#"Get("stackMax")"#), "got:\n{}", out);
        // 没 desc 的字段不写空 summary
        assert!(out.contains("        public int Zero = 0;"), "got:\n{}", out);
        assert!(!out.contains("/// <summary></summary>"), "got:\n{}", out);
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
            dirty: false, deleted: false, original_entries: Vec::new(), saved: true,
            display_field: None,
            original_display_field: None,

            rules: Vec::new(),
            original_rules: Vec::new(),
        };
        let out = gen_enum_file(&e, "Game.Config", false);
        assert!(out.contains("namespace Game.Config"));
        assert!(out.contains("public enum HeroTypeEnum : int"));
        assert!(out.contains("Warrior = 1,"));
        assert!(out.contains("Mage = 2,"));
        assert!(out.contains("HeroTypeEnumExt"));
        assert!(out.contains("\"战士\""));
    }

    #[test]
    fn every_loader_template_registers_tables_eagerly() {
        // C# 的静态构造器是惰性的：注册代码写在各 *Tpl 的静态构造器里，Loader 不主动
        // 跑一遍就会拿到空 TblRegistry、静默一张表都不加载（Get 全返回 null）。
        // 三个 runtime 的模板都必须在 LoadAll 里强制注册——新加 runtime 时别忘。
        for (name, tpl) in [
            ("dotnet", TPL_LOADER_DOTNET),
            ("unity", TPL_LOADER_UNITY),
            ("godot", TPL_LOADER_GODOT),
        ] {
            assert!(tpl.contains("EnsureTablesRegistered();"), "{} 的 LoadAll 没调强制注册", name);
            assert!(tpl.contains("{{TOUCH_LIST}}"), "{} 缺 {{{{TOUCH_LIST}}}} 占位", name);
            assert!(tpl.contains("using System.Runtime.CompilerServices;"), "{} 缺 RuntimeHelpers 的 using", name);
        }
    }

    #[test]
    fn runtime_picks_loader_tpl() {
        // 简单 sanity：三个 runtime 各拿到的 loader 内容互不相同
        let d = CSharpRuntime::Dotnet.loader_tpl();
        let u = CSharpRuntime::Unity.loader_tpl();
        let g = CSharpRuntime::Godot.loader_tpl();
        assert!(d != u);
        assert!(u != g);
        assert!(d != g);
        assert!(d.contains("System.Text.Json"));
        assert!(u.contains("UnityEngine"));
        assert!(g.contains("Godot"));
    }
}
