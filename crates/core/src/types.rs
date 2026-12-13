#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BaseType {
    Int,
    Long,
    /// Unix 毫秒时间戳（UTC 时间轴上的瞬时值）。
    /// 存储与 long 完全一致；额外提供 UI 日期展示 / 编辑与 Excel 日期互转语义。
    /// 仅允许独立列（Paradigm::Base），不可嵌套在复合类型中。
    Date,
    Float,
    Double,
    Str,
    Bool,
    /// 自由文本（描述、文案、JSON/HTML/XML 等复杂内容）。
    /// 仅允许独立列（Paradigm::Base），不可嵌套在复合类型中。
    /// 存储时走 encode/decode 转义；代码生成映射到 string。
    Txt,
}

impl BaseType {
    pub fn all() -> &'static [BaseType] {
        &[BaseType::Int, BaseType::Long, BaseType::Date, BaseType::Float, BaseType::Double, BaseType::Str, BaseType::Bool, BaseType::Txt]
    }

    /// 可用于嵌套位置的基础类型（不含 `txt` / `date`，二者仅允许独立列）。
    pub fn all_nestable() -> &'static [BaseType] {
        &[BaseType::Int, BaseType::Long, BaseType::Float, BaseType::Double, BaseType::Str, BaseType::Bool]
    }

    pub fn map_key_types() -> &'static [BaseType] {
        &[BaseType::Int, BaseType::Long, BaseType::Float, BaseType::Double, BaseType::Str]
    }

    pub fn name(&self) -> &'static str {
        match self {
            BaseType::Int => "int",
            BaseType::Long => "long",
            BaseType::Date => "date",
            BaseType::Float => "float",
            BaseType::Double => "double",
            BaseType::Str => "str",
            BaseType::Bool => "bool",
            BaseType::Txt => "txt",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "int" => Some(BaseType::Int),
            "long" => Some(BaseType::Long),
            "date" => Some(BaseType::Date),
            "float" => Some(BaseType::Float),
            "double" => Some(BaseType::Double),
            "str" => Some(BaseType::Str),
            "bool" => Some(BaseType::Bool),
            "txt" => Some(BaseType::Txt),
            _ => None,
        }
    }

    /// 类型中文描述，用于 UI 类型选择器提示和日志错误信息中的类型名。
    pub fn desc(&self) -> &'static str {
        match self {
            BaseType::Int => "32 位整数",
            BaseType::Long => "64 位整数",
            BaseType::Date => "日期时间（Unix 毫秒时间戳，底层 long）",
            BaseType::Float => "单精度浮点",
            BaseType::Double => "双精度浮点",
            BaseType::Str => "字符串（支持空格标点，不含 \\ | 换行制表）",
            BaseType::Bool => "布尔值（true/false）",
            BaseType::Txt => "自由文本（支持任意字符，自动转义换行和管道符）",
        }
    }

    pub fn java_type(&self) -> &'static str {
        match self {
            BaseType::Int => "int",
            BaseType::Long | BaseType::Date => "long",
            BaseType::Float => "float",
            BaseType::Double => "double",
            BaseType::Str => "String",
            BaseType::Bool => "boolean",
            BaseType::Txt => "String",
        }
    }

    pub fn java_boxed(&self) -> &'static str {
        match self {
            BaseType::Int => "Integer",
            BaseType::Long | BaseType::Date => "Long",
            BaseType::Float => "Float",
            BaseType::Double => "Double",
            BaseType::Str => "String",
            BaseType::Bool => "Boolean",
            BaseType::Txt => "String",
        }
    }

    pub fn go_type(&self) -> &'static str {
        match self {
            BaseType::Int => "int32",
            BaseType::Long | BaseType::Date => "int64",
            BaseType::Float => "float32",
            BaseType::Double => "float64",
            BaseType::Str => "string",
            BaseType::Bool => "bool",
            BaseType::Txt => "string",
        }
    }

    pub fn lua_type(&self) -> &'static str {
        match self {
            BaseType::Int | BaseType::Long | BaseType::Date | BaseType::Float | BaseType::Double => "number",
            BaseType::Str => "string",
            BaseType::Bool => "boolean",
            BaseType::Txt => "string",
        }
    }

    pub fn example_n(&self, idx: usize) -> &'static str {
        match (self, idx % 3) {
            (BaseType::Int, 0) => "1", (BaseType::Int, 1) => "2", (BaseType::Int, _) => "3",
            (BaseType::Long, 0) => "1000", (BaseType::Long, 1) => "2000", (BaseType::Long, _) => "3000",
            (BaseType::Date, 0) => "1704067200000", (BaseType::Date, 1) => "1717200000000", (BaseType::Date, _) => "1735689600000",
            (BaseType::Float, 0) => "1.5", (BaseType::Float, 1) => "2.5", (BaseType::Float, _) => "3.5",
            (BaseType::Double, 0) => "3.14", (BaseType::Double, 1) => "6.28", (BaseType::Double, _) => "9.42",
            (BaseType::Str, 0) => "fire sword", (BaseType::Str, 1) => "max hp", (BaseType::Str, _) => "hero name",
            (BaseType::Bool, 0) => "true", (BaseType::Bool, _) => "false",
            (BaseType::Txt, 0) => "hello", (BaseType::Txt, 1) => "world", (BaseType::Txt, _) => "text",
        }
    }

    pub fn example_key_n(&self, idx: usize) -> &'static str {
        match (self, idx % 2) {
            (BaseType::Int, 0) => "1", (BaseType::Int, _) => "2",
            (BaseType::Long, 0) => "1000", (BaseType::Long, _) => "2000",
            (BaseType::Date, 0) => "1704067200000", (BaseType::Date, _) => "1717200000000",
            (BaseType::Float, 0) => "1.0", (BaseType::Float, _) => "2.0",
            (BaseType::Double, 0) => "1.0", (BaseType::Double, _) => "2.0",
            (BaseType::Str, 0) => "hp", (BaseType::Str, _) => "mp",
            (BaseType::Txt, 0) => "txt", (BaseType::Txt, _) => "note",
            _ => "?",
        }
    }

    pub fn rand_value(&self) -> String {
        use std::time::SystemTime;
        let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().subsec_nanos();
        match self {
            BaseType::Int => format!("{}", (seed % 100) as i32 + 1),
            BaseType::Long => format!("{}", (seed % 10000) as i64 + 1000),
            BaseType::Date => {
                // 随机示例固定落在一个可读的日期区间内，避免产生超出展示范围的极端值。
                let base = 1_704_067_200_000i64; // 2024-01-01 00:00:00 UTC
                format!("{}", base + (seed as i64 % 31_536_000_000))
            }
            BaseType::Float => format!("{:.1}", (seed % 100) as f32 / 10.0),
            BaseType::Double => format!("{:.2}", (seed % 1000) as f64 / 100.0),
            BaseType::Str => {
                let words = ["fire", "ice", "wind", "earth", "light", "dark"];
                words[(seed as usize) % words.len()].to_string()
            }
            BaseType::Bool => if seed % 2 == 0 { "true".to_string() } else { "false".to_string() },
            BaseType::Txt => {
                let phrases = ["hello world", "lorem ipsum", "some text", "game config"];
                phrases[(seed as usize) % phrases.len()].to_string()
            }
        }
    }

    pub fn rand_key(&self) -> String {
        use std::time::SystemTime;
        let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().subsec_nanos();
        match self {
            BaseType::Int => format!("{}", (seed % 50) as i32 + 1),
            BaseType::Long => format!("{}", (seed % 5000) as i64 + 1000),
            BaseType::Date => "1704067200000".to_string(),
            BaseType::Float => format!("{:.1}", (seed % 20) as f32 + 1.0),
            BaseType::Double => format!("{:.1}", (seed % 20) as f64 + 1.0),
            BaseType::Str => {
                let keys = ["hp", "mp", "atk", "def", "spd", "crit"];
                keys[(seed as usize) % keys.len()].to_string()
            }
            BaseType::Txt => "key".to_string(),
            _ => "?".to_string(),
        }
    }
}

/// 复合类型参数槽位的元素类型：基础类型 或 引用目标。
/// 引用作为「特殊 int」参与复合类型：声明带目标表名（`List<@Hero>`），
/// 数据层值仍是 int id，导出退化为 int（enum 引用按被引用项映射为 XxxEnum）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TypeParam {
    Base(BaseType),
    Ref(String),
}

impl TypeParam {
    /// 参数位的规范文本表示（`int` / `@Hero`）。
    pub fn type_string(&self) -> String {
        match self {
            TypeParam::Base(bt) => bt.name().to_string(),
            TypeParam::Ref(name) => format!("@{}", name),
        }
    }
}

// --- Paradigm ---

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Paradigm {
    Base,
    Tuple2,
    Tuple3,
    Tuple4,
    Tuple5,
    Tuple6,
    List,
    Set,
    Map,
    ListTuple2,
    ListTuple3,
    ListTuple4,
    ListTuple5,
    ListTuple6,
    MapTuple2,
    MapTuple3,
    MapTuple4,
    MapTuple5,
    MapTuple6,
    MapList,
    /// 二维列表 `List<List<T>>`：外层用 List_List.list，内层用 List_List.item。
    ListList,
    /// 三层列表 `List<List<List<T>>>`：固定三层，叶子只能是基础标量。
    ListListList,
    /// 数组对象 `List<Map<K,V>>`：List_Map.list / entry / kv。
    ListMap,
    /// 嵌套字典 `Map<K,Map<K2,V>>`：Map_Map.kv / entry / inner_kv / inner_entry。
    MapMap,
    /// 一维原生数组 `T[]`：数据表示同 `List<T>`，客户端生成原生数组。
    Array,
    /// 二维原生数组 `T[][]`：数据表示同 `List<List<T>>`。
    Array2,
    /// 三维原生数组 `T[][][]`：数据表示同 `List<List<List<T>>>`。
    Array3,
    /// 引用类型 @TableName / @EnumName，可独立一档，也可作为「特殊 int」进入复合类型参数位（@S24），存储为 int(id)
    Ref,
}

impl Paradigm {
    pub fn all() -> &'static [Paradigm] {
        use Paradigm::*;
        // 顺序即 UI 类型选择器的展示顺序：同形状的 List / 原生数组挨着放。
        &[Base, Tuple2, Tuple3, Tuple4, Tuple5, Tuple6,
          List, Array, ListList, Array2, ListListList, Array3, ListMap,
          ListTuple2, ListTuple3, ListTuple4, ListTuple5, ListTuple6,
          Set, Map,
          MapTuple2, MapTuple3, MapTuple4, MapTuple5, MapTuple6, MapList, MapMap,
          Ref]
    }

    /// 仅数据范式（不含 Ref），UI 类型选择器「数据类型」tab 用
    pub fn all_data() -> &'static [Paradigm] {
        use Paradigm::*;
        &[Base, Tuple2, Tuple3, Tuple4, Tuple5, Tuple6,
          List, Array, ListList, Array2, ListListList, Array3, ListMap,
          ListTuple2, ListTuple3, ListTuple4, ListTuple5, ListTuple6,
          Set, Map,
          MapTuple2, MapTuple3, MapTuple4, MapTuple5, MapTuple6, MapList, MapMap]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Paradigm::Base => "基础类型",
            Paradigm::Tuple2 => "Tuple2<_,_>",
            Paradigm::Tuple3 => "Tuple3<_,_,_>",
            Paradigm::Tuple4 => "Tuple4<_,_,_,_>",
            Paradigm::Tuple5 => "Tuple5<_,_,_,_,_>",
            Paradigm::Tuple6 => "Tuple6<_,_,_,_,_,_>",
            Paradigm::List => "List<_>",
            Paradigm::Set => "Set<_>",
            Paradigm::Map => "Map<_,_>",
            Paradigm::ListTuple2 => "List<Tuple2<_,_>>",
            Paradigm::ListTuple3 => "List<Tuple3<_,_,_>>",
            Paradigm::ListTuple4 => "List<Tuple4<_,_,_,_>>",
            Paradigm::ListTuple5 => "List<Tuple5<_,_,_,_,_>>",
            Paradigm::ListTuple6 => "List<Tuple6<_,_,_,_,_,_>>",
            Paradigm::MapTuple2 => "Map<_,Tuple2<_,_>>",
            Paradigm::MapTuple3 => "Map<_,Tuple3<_,_,_>>",
            Paradigm::MapTuple4 => "Map<_,Tuple4<_,_,_,_>>",
            Paradigm::MapTuple5 => "Map<_,Tuple5<_,_,_,_,_>>",
            Paradigm::MapTuple6 => "Map<_,Tuple6<_,_,_,_,_,_>>",
            Paradigm::MapList => "Map<_,List<_>>",
            Paradigm::ListList => "List<List<_>>",
            Paradigm::ListListList => "List<List<List<_>>>",
            Paradigm::ListMap => "List<Map<_,_>>",
            Paradigm::MapMap => "Map<_,Map<_,_>>",
            Paradigm::Array => "_[]",
            Paradigm::Array2 => "_[][]",
            Paradigm::Array3 => "_[][][]",
            Paradigm::Ref => "引用 @Xxx",
        }
    }

    pub fn param_slots(&self) -> Vec<ParamSlot> {
        match self {
            Paradigm::Base => vec![ParamSlot::new("类型", false)],
            Paradigm::Tuple2 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false)],
            Paradigm::Tuple3 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false)],
            Paradigm::Tuple4 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false), ParamSlot::new("P4", false)],
            Paradigm::Tuple5 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false), ParamSlot::new("P4", false), ParamSlot::new("P5", false)],
            Paradigm::Tuple6 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false), ParamSlot::new("P4", false), ParamSlot::new("P5", false), ParamSlot::new("P6", false)],
            Paradigm::List | Paradigm::Set => vec![ParamSlot::new("元素", false)],
            Paradigm::Map => vec![ParamSlot::new("K", true), ParamSlot::new("V", false)],
            Paradigm::ListTuple2 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false)],
            Paradigm::ListTuple3 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false)],
            Paradigm::ListTuple4 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false), ParamSlot::new("P4", false)],
            Paradigm::ListTuple5 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false), ParamSlot::new("P4", false), ParamSlot::new("P5", false)],
            Paradigm::ListTuple6 => vec![ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false), ParamSlot::new("P4", false), ParamSlot::new("P5", false), ParamSlot::new("P6", false)],
            Paradigm::MapTuple2 => vec![ParamSlot::new("K", true), ParamSlot::new("P1", false), ParamSlot::new("P2", false)],
            Paradigm::MapTuple3 => vec![ParamSlot::new("K", true), ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false)],
            Paradigm::MapTuple4 => vec![ParamSlot::new("K", true), ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false), ParamSlot::new("P4", false)],
            Paradigm::MapTuple5 => vec![ParamSlot::new("K", true), ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false), ParamSlot::new("P4", false), ParamSlot::new("P5", false)],
            Paradigm::MapTuple6 => vec![ParamSlot::new("K", true), ParamSlot::new("P1", false), ParamSlot::new("P2", false), ParamSlot::new("P3", false), ParamSlot::new("P4", false), ParamSlot::new("P5", false), ParamSlot::new("P6", false)],
            Paradigm::MapList => vec![ParamSlot::new("K", true), ParamSlot::new("元素", false)],
            Paradigm::ListList | Paradigm::ListListList => vec![ParamSlot::new("元素", false)],
            Paradigm::ListMap => vec![ParamSlot::new("K", true), ParamSlot::new("V", false)],
            Paradigm::MapMap => vec![ParamSlot::new("K", true), ParamSlot::new("K2", true), ParamSlot::new("V", false)],
            Paradigm::Array | Paradigm::Array2 | Paradigm::Array3 => vec![ParamSlot::new("元素", false)],
            Paradigm::Ref => vec![],
        }
    }
}

#[derive(Clone, Debug)]
pub struct ParamSlot {
    pub label: &'static str,
    pub is_map_key: bool,
}

impl ParamSlot {
    fn new(label: &'static str, is_map_key: bool) -> Self {
        Self { label, is_map_key }
    }
}

// --- TblType: a fully resolved type ---

#[derive(Clone, Debug, PartialEq)]
pub struct TblType {
    pub paradigm: Paradigm,
    /// 复合类型的参数位元素类型。顶层 ref 用 `ref_name`，嵌套 ref 以 `TypeParam::Ref` 出现在此。
    pub params: Vec<TypeParam>,
    /// 仅 Paradigm::Ref 使用，存储被引用的配置项名称（@HeroBase / @HeroType 中的 HeroBase / HeroType）
    pub ref_name: Option<String>,
}

impl TblType {
    /// 构造引用类型
    pub fn new_ref(name: impl Into<String>) -> Self {
        TblType { paradigm: Paradigm::Ref, params: Vec::new(), ref_name: Some(name.into()) }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let tt = Self::parse_inner(s)?;
        // txt 仅允许独立列；date 只额外允许作为三层复合的叶子（底层按 long 处理）。
        if tt.paradigm != Paradigm::Base && tt.paradigm != Paradigm::Ref {
            let bad = tt.params.iter().any(|p| match p {
                TypeParam::Base(BaseType::Txt) => true,
                TypeParam::Base(BaseType::Date) => !matches!(tt.paradigm, Paradigm::ListListList | Paradigm::Array3),
                _ => false,
            });
            if bad { return None; }
        }
        Some(tt)
    }
    fn parse_inner(s: &str) -> Option<Self> {
        let s = s.trim();
        // 原生数组 `T[]` / `T[][]` / `T[][][]`：最多三层，叶子只能是基础标量或 @Ref。
        // 必须放在最前面，否则 `@Hero[]` / `str[]` 会被其它分支吞掉或直接判非法。
        if let Some((base, dims)) = split_array_suffix(s) {
            let param = parse_type_param(base)?;
            let paradigm = match dims {
                1 => Paradigm::Array,
                2 => Paradigm::Array2,
                3 => Paradigm::Array3,
                _ => return None,
            };
            return Some(TblType { paradigm, params: vec![param], ref_name: None });
        }
        // 引用类型：@Xxx
        if let Some(name) = parse_ref_name(s) {
            return Some(TblType::new_ref(name));
        }
        if let Some(bt) = BaseType::from_str(s) {
            return Some(TblType { paradigm: Paradigm::Base, params: vec![TypeParam::Base(bt)], ref_name: None });
        }
        if let Some(inner) = strip_wrapper(s, "Tuple2<", ">") {
            let params = parse_type_params(inner)?;
            if params.len() == 2 { return Some(TblType { paradigm: Paradigm::Tuple2, params, ref_name: None }); }
        }
        if let Some(inner) = strip_wrapper(s, "Tuple3<", ">") {
            let params = parse_type_params(inner)?;
            if params.len() == 3 { return Some(TblType { paradigm: Paradigm::Tuple3, params, ref_name: None }); }
        }
        if let Some(inner) = strip_wrapper(s, "Tuple4<", ">") {
            let params = parse_type_params(inner)?;
            if params.len() == 4 { return Some(TblType { paradigm: Paradigm::Tuple4, params, ref_name: None }); }
        }
        if let Some(inner) = strip_wrapper(s, "Tuple5<", ">") {
            let params = parse_type_params(inner)?;
            if params.len() == 5 { return Some(TblType { paradigm: Paradigm::Tuple5, params, ref_name: None }); }
        }
        if let Some(inner) = strip_wrapper(s, "Tuple6<", ">") {
            let params = parse_type_params(inner)?;
            if params.len() == 6 { return Some(TblType { paradigm: Paradigm::Tuple6, params, ref_name: None }); }
        }
        if let Some(inner) = strip_wrapper(s, "Set<", ">") {
            let param = parse_type_param(inner)?;
            return Some(TblType { paradigm: Paradigm::Set, params: vec![param], ref_name: None });
        }
        if let Some(inner) = strip_wrapper(s, "List<Tuple2<", ">>") {
            let params = parse_type_params(inner)?;
            if params.len() == 2 { return Some(TblType { paradigm: Paradigm::ListTuple2, params, ref_name: None }); }
        }
        if let Some(inner) = strip_wrapper(s, "List<Tuple3<", ">>") {
            let params = parse_type_params(inner)?;
            if params.len() == 3 { return Some(TblType { paradigm: Paradigm::ListTuple3, params, ref_name: None }); }
        }
        if let Some(inner) = strip_wrapper(s, "List<Tuple4<", ">>") {
            let params = parse_type_params(inner)?;
            if params.len() == 4 { return Some(TblType { paradigm: Paradigm::ListTuple4, params, ref_name: None }); }
        }
        if let Some(inner) = strip_wrapper(s, "List<Tuple5<", ">>") {
            let params = parse_type_params(inner)?;
            if params.len() == 5 { return Some(TblType { paradigm: Paradigm::ListTuple5, params, ref_name: None }); }
        }
        if let Some(inner) = strip_wrapper(s, "List<Tuple6<", ">>") {
            let params = parse_type_params(inner)?;
            if params.len() == 6 { return Some(TblType { paradigm: Paradigm::ListTuple6, params, ref_name: None }); }
        }
        // 三层列表必须放在二维与通用 List<> 之前；叶子只允许基础标量。
        if let Some(inner) = strip_wrapper(s, "List<List<List<", ">>>") {
            let param = parse_scalar_param(inner)?;
            return Some(TblType { paradigm: Paradigm::ListListList, params: vec![param], ref_name: None });
        }
        // 二维列表必须放在 List<...> 之前：List<List<int>> 也会命中通用 List<>。
        if let Some(inner) = strip_wrapper(s, "List<List<", ">>") {
            let param = parse_type_param(inner)?;
            return Some(TblType { paradigm: Paradigm::ListList, params: vec![param], ref_name: None });
        }
        // 数组对象：List<Map<K,V>>；也必须排在通用 List<> 之前。
        if let Some(inner) = strip_wrapper(s, "List<Map<", ">>") {
            let parts = split_params(inner);
            if parts.len() == 2 {
                let key = parse_type_param(&parts[0])?;
                let val = parse_type_param(&parts[1])?;
                return Some(TblType { paradigm: Paradigm::ListMap, params: vec![key, val], ref_name: None });
            }
            return None;
        }
        if let Some(inner) = strip_wrapper(s, "List<", ">") {
            let param = parse_type_param(inner)?;
            return Some(TblType { paradigm: Paradigm::List, params: vec![param], ref_name: None });
        }
        if let Some(inner) = strip_wrapper(s, "Map<", ">") {
            let raw_parts = split_params(inner);
            if raw_parts.len() >= 2 {
                let key = parse_type_param(&raw_parts[0])?;
                let val_str = raw_parts[1..].join(",");
                if let Some(t_inner) = strip_wrapper(&val_str, "Tuple2<", ">") {
                    let mut params = vec![key.clone()];
                    params.extend(parse_type_params(t_inner)?);
                    if params.len() == 3 { return Some(TblType { paradigm: Paradigm::MapTuple2, params, ref_name: None }); }
                }
                if let Some(t_inner) = strip_wrapper(&val_str, "Tuple3<", ">") {
                    let mut params = vec![key.clone()];
                    params.extend(parse_type_params(t_inner)?);
                    if params.len() == 4 { return Some(TblType { paradigm: Paradigm::MapTuple3, params, ref_name: None }); }
                }
                if let Some(t_inner) = strip_wrapper(&val_str, "Tuple4<", ">") {
                    let mut params = vec![key.clone()];
                    params.extend(parse_type_params(t_inner)?);
                    if params.len() == 5 { return Some(TblType { paradigm: Paradigm::MapTuple4, params, ref_name: None }); }
                }
                if let Some(t_inner) = strip_wrapper(&val_str, "Tuple5<", ">") {
                    let mut params = vec![key.clone()];
                    params.extend(parse_type_params(t_inner)?);
                    if params.len() == 6 { return Some(TblType { paradigm: Paradigm::MapTuple5, params, ref_name: None }); }
                }
                if let Some(t_inner) = strip_wrapper(&val_str, "Tuple6<", ">") {
                    let mut params = vec![key.clone()];
                    params.extend(parse_type_params(t_inner)?);
                    if params.len() == 7 { return Some(TblType { paradigm: Paradigm::MapTuple6, params, ref_name: None }); }
                }
                if let Some(l_inner) = strip_wrapper(&val_str, "List<", ">") {
                    let elem = parse_type_param(l_inner)?;
                    return Some(TblType { paradigm: Paradigm::MapList, params: vec![key.clone(), elem], ref_name: None });
                }
                // 嵌套字典：Map<K,Map<K2,V>>（只允许两层）。
                if let Some(m_inner) = strip_wrapper(&val_str, "Map<", ">") {
                    let parts = split_params(m_inner);
                    if parts.len() == 2 {
                        let inner_key = parse_type_param(&parts[0])?;
                        let val = parse_type_param(&parts[1])?;
                        return Some(TblType { paradigm: Paradigm::MapMap, params: vec![key.clone(), inner_key, val], ref_name: None });
                    }
                    return None;
                }
                if raw_parts.len() == 2 {
                    let val = parse_type_param(&raw_parts[1])?;
                    return Some(TblType { paradigm: Paradigm::Map, params: vec![key, val], ref_name: None });
                }
            }
        }
        None
    }

    /// 是否可作为「被引用展示列」（@10）：`str` / `int` / `txt` 的独立叶子列。
    /// 排除引用（`@X`）、复合类型（`List` / `Set` / `Map` / `Tuple`）及 `long` / `float` / `double` / `bool`。
    pub fn is_displayable(&self) -> bool {
        self.paradigm == Paradigm::Base
            && matches!(
                self.params.first(),
                Some(TypeParam::Base(BaseType::Str | BaseType::Int | BaseType::Txt))
            )
    }

    pub fn to_type_string(&self) -> String {
        let p: Vec<String> = self.params.iter().map(|b| b.type_string()).collect();
        match &self.paradigm {
            Paradigm::Base => p[0].to_string(),
            Paradigm::Tuple2 => format!("Tuple2<{},{}>", p[0], p[1]),
            Paradigm::Tuple3 => format!("Tuple3<{},{},{}>", p[0], p[1], p[2]),
            Paradigm::Tuple4 => format!("Tuple4<{},{},{},{}>", p[0], p[1], p[2], p[3]),
            Paradigm::Tuple5 => format!("Tuple5<{},{},{},{},{}>", p[0], p[1], p[2], p[3], p[4]),
            Paradigm::Tuple6 => format!("Tuple6<{},{},{},{},{},{}>", p[0], p[1], p[2], p[3], p[4], p[5]),
            Paradigm::List => format!("List<{}>", p[0]),
            Paradigm::Set => format!("Set<{}>", p[0]),
            Paradigm::Map => format!("Map<{},{}>", p[0], p[1]),
            Paradigm::ListTuple2 => format!("List<Tuple2<{},{}>>", p[0], p[1]),
            Paradigm::ListTuple3 => format!("List<Tuple3<{},{},{}>>", p[0], p[1], p[2]),
            Paradigm::ListTuple4 => format!("List<Tuple4<{},{},{},{}>>", p[0], p[1], p[2], p[3]),
            Paradigm::ListTuple5 => format!("List<Tuple5<{},{},{},{},{}>>", p[0], p[1], p[2], p[3], p[4]),
            Paradigm::ListTuple6 => format!("List<Tuple6<{},{},{},{},{},{}>>", p[0], p[1], p[2], p[3], p[4], p[5]),
            Paradigm::MapTuple2 => format!("Map<{},Tuple2<{},{}>>", p[0], p[1], p[2]),
            Paradigm::MapTuple3 => format!("Map<{},Tuple3<{},{},{}>>", p[0], p[1], p[2], p[3]),
            Paradigm::MapTuple4 => format!("Map<{},Tuple4<{},{},{},{}>>", p[0], p[1], p[2], p[3], p[4]),
            Paradigm::MapTuple5 => format!("Map<{},Tuple5<{},{},{},{},{}>>", p[0], p[1], p[2], p[3], p[4], p[5]),
            Paradigm::MapTuple6 => format!("Map<{},Tuple6<{},{},{},{},{},{}>>", p[0], p[1], p[2], p[3], p[4], p[5], p[6]),
            Paradigm::MapList => format!("Map<{},List<{}>>", p[0], p[1]),
            Paradigm::ListList => format!("List<List<{}>>", p[0]),
            Paradigm::ListListList => format!("List<List<List<{}>>>", p[0]),
            Paradigm::ListMap => format!("List<Map<{},{}>>", p[0], p[1]),
            Paradigm::MapMap => format!("Map<{},Map<{},{}>>", p[0], p[1], p[2]),
            Paradigm::Array => format!("{}[]", p[0]),
            Paradigm::Array2 => format!("{}[][]", p[0]),
            Paradigm::Array3 => format!("{}[][][]", p[0]),
            Paradigm::Ref => format!("@{}", self.ref_name.as_deref().unwrap_or("")),
        }
    }

    pub fn java_decl(&self) -> String {
        let p = &self.params;
        let j = |param: &TypeParam| -> String {
            match param {
                TypeParam::Base(bt) => bt.java_boxed().to_string(),
                TypeParam::Ref(_) => BaseType::Int.java_boxed().to_string(), // Integer
            }
        };
        // 原生数组用基本类型（int[] 而不是 Integer[]），避免装箱与多一层对象。
        let ja = |param: &TypeParam| -> String {
            match param {
                TypeParam::Base(bt) => bt.java_type().to_string(),
                TypeParam::Ref(_) => BaseType::Int.java_type().to_string(), // int
            }
        };
        match &self.paradigm {
            Paradigm::Base => match &p[0] {
                TypeParam::Base(bt) => bt.java_type().to_string(),
                TypeParam::Ref(_) => "int".to_string(), // 不应发生：Base 范式不进 ref
            },
            Paradigm::Tuple2 => format!("Tuple2<{},{}>", j(&p[0]), j(&p[1])),
            Paradigm::Tuple3 => format!("Tuple3<{},{},{}>", j(&p[0]), j(&p[1]), j(&p[2])),
            Paradigm::Tuple4 => format!("Tuple4<{},{},{},{}>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3])),
            Paradigm::Tuple5 => format!("Tuple5<{},{},{},{},{}>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3]), j(&p[4])),
            Paradigm::Tuple6 => format!("Tuple6<{},{},{},{},{},{}>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3]), j(&p[4]), j(&p[5])),
            Paradigm::List => format!("List<{}>", j(&p[0])),
            Paradigm::Set => format!("Set<{}>", j(&p[0])),
            Paradigm::Map => format!("Map<{},{}>", j(&p[0]), j(&p[1])),
            Paradigm::ListTuple2 => format!("List<Tuple2<{},{}>>", j(&p[0]), j(&p[1])),
            Paradigm::ListTuple3 => format!("List<Tuple3<{},{},{}>>", j(&p[0]), j(&p[1]), j(&p[2])),
            Paradigm::ListTuple4 => format!("List<Tuple4<{},{},{},{}>>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3])),
            Paradigm::ListTuple5 => format!("List<Tuple5<{},{},{},{},{}>>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3]), j(&p[4])),
            Paradigm::ListTuple6 => format!("List<Tuple6<{},{},{},{},{},{}>>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3]), j(&p[4]), j(&p[5])),
            Paradigm::MapTuple2 => format!("Map<{},Tuple2<{},{}>>", j(&p[0]), j(&p[1]), j(&p[2])),
            Paradigm::MapTuple3 => format!("Map<{},Tuple3<{},{},{}>>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3])),
            Paradigm::MapTuple4 => format!("Map<{},Tuple4<{},{},{},{}>>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3]), j(&p[4])),
            Paradigm::MapTuple5 => format!("Map<{},Tuple5<{},{},{},{},{}>>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3]), j(&p[4]), j(&p[5])),
            Paradigm::MapTuple6 => format!("Map<{},Tuple6<{},{},{},{},{},{}>>", j(&p[0]), j(&p[1]), j(&p[2]), j(&p[3]), j(&p[4]), j(&p[5]), j(&p[6])),
            Paradigm::MapList => format!("Map<{},List<{}>>", j(&p[0]), j(&p[1])),
            Paradigm::ListList => format!("List<List<{}>>", j(&p[0])),
            Paradigm::ListListList => format!("List<List<List<{}>>>", j(&p[0])),
            Paradigm::ListMap => format!("List<Map<{},{}>>", j(&p[0]), j(&p[1])),
            Paradigm::MapMap => format!("Map<{},Map<{},{}>>", j(&p[0]), j(&p[1]), j(&p[2])),
            Paradigm::Array => format!("{}[]", ja(&p[0])),
            Paradigm::Array2 => format!("{}[][]", ja(&p[0])),
            Paradigm::Array3 => format!("{}[][][]", ja(&p[0])),
            // 默认按 table ref 处理 → int；enum ref 由导出层根据被引用项 mode 改为 XxxEnum
            Paradigm::Ref => "int".to_string(),
        }
    }

    pub fn go_decl(&self) -> String {
        let p = &self.params;
        let g = |param: &TypeParam| -> String {
            match param {
                TypeParam::Base(bt) => bt.go_type().to_string(),
                TypeParam::Ref(_) => BaseType::Int.go_type().to_string(), // int32
            }
        };
        match &self.paradigm {
            Paradigm::Base => g(&p[0]),
            Paradigm::Tuple2 => format!("[2]{}", g(&p[0])),
            Paradigm::Tuple3 => format!("[3]{}", g(&p[0])),
            Paradigm::Tuple4 => format!("[4]{}", g(&p[0])),
            Paradigm::Tuple5 => format!("[5]{}", g(&p[0])),
            Paradigm::Tuple6 => format!("[6]{}", g(&p[0])),
            Paradigm::List => format!("[]{}", g(&p[0])),
            Paradigm::Set => format!("map[{}]struct{{}}", g(&p[0])),
            Paradigm::Map => format!("map[{}]{}", g(&p[0]), g(&p[1])),
            Paradigm::ListTuple2 => format!("[][2]{}", g(&p[0])),
            Paradigm::ListTuple3 => format!("[][3]{}", g(&p[0])),
            Paradigm::ListTuple4 => format!("[][4]{}", g(&p[0])),
            Paradigm::ListTuple5 => format!("[][5]{}", g(&p[0])),
            Paradigm::ListTuple6 => format!("[][6]{}", g(&p[0])),
            Paradigm::MapTuple2 => format!("map[{}][2]{}", g(&p[0]), g(&p[1])),
            Paradigm::MapTuple3 => format!("map[{}][3]{}", g(&p[0]), g(&p[1])),
            Paradigm::MapTuple4 => format!("map[{}][4]{}", g(&p[0]), g(&p[1])),
            Paradigm::MapTuple5 => format!("map[{}][5]{}", g(&p[0]), g(&p[1])),
            Paradigm::MapTuple6 => format!("map[{}][6]{}", g(&p[0]), g(&p[1])),
            Paradigm::MapList => format!("map[{}][]{}", g(&p[0]), g(&p[1])),
            Paradigm::ListList => format!("[][]{}", g(&p[0])),
            Paradigm::ListListList => format!("[][][]{}", g(&p[0])),
            Paradigm::ListMap => format!("[]map[{}]{}", g(&p[0]), g(&p[1])),
            Paradigm::MapMap => format!("map[{}]map[{}]{}", g(&p[0]), g(&p[1]), g(&p[2])),
            // Go 的 List 与原生数组都是 slice，生成结果一致。
            Paradigm::Array => format!("[]{}", g(&p[0])),
            Paradigm::Array2 => format!("[][]{}", g(&p[0])),
            Paradigm::Array3 => format!("[][][]{}", g(&p[0])),
            Paradigm::Ref => "int32".to_string(),
        }
    }

    pub fn lua_decl(&self) -> String {
        let lua = |param: &TypeParam| -> String {
            match param {
                TypeParam::Base(bt) => bt.lua_type().to_string(),
                TypeParam::Ref(_) => BaseType::Int.lua_type().to_string(), // number
            }
        };
        let p = &self.params;
        match &self.paradigm {
            Paradigm::Base => lua(&p[0]),
            Paradigm::Tuple2 | Paradigm::Tuple3 | Paradigm::Tuple4
            | Paradigm::Tuple5 | Paradigm::Tuple6 => "{p1, p2, ...}".to_string(),
            Paradigm::List | Paradigm::Array => format!("{{{}, ...}}", lua(&p[0])),
            Paradigm::Set => "{[v]=true, ...}".to_string(),
            Paradigm::Map => format!("{{k={}, ...}}", lua(&p[1])),
            Paradigm::ListTuple2 | Paradigm::ListTuple3 | Paradigm::ListTuple4
            | Paradigm::ListTuple5 | Paradigm::ListTuple6 => "{{...}, {...}}".to_string(),
            Paradigm::MapTuple2 | Paradigm::MapTuple3 | Paradigm::MapTuple4
            | Paradigm::MapTuple5 | Paradigm::MapTuple6 => "{k={...}, ...}".to_string(),
            Paradigm::MapList => format!("{{k={{{}, ...}}}}", lua(&p[1])),
            Paradigm::ListList | Paradigm::Array2 => {
                let inner = format!("{{{}, ...}}", lua(&p[0]));
                format!("{{{}, ...}}", inner)
            }
            Paradigm::ListListList | Paradigm::Array3 => {
                let leaf = format!("{{{}, ...}}", lua(&p[0]));
                format!("{{{{{}, ...}}, ...}}", leaf)
            }
            Paradigm::ListMap => {
                let map = format!("{{k={}, ...}}", lua(&p[1]));
                format!("{{{}, ...}}", map)
            }
            Paradigm::MapMap => {
                let inner = format!("{{k={}, ...}}", lua(&p[2]));
                format!("{{k={}, ...}}", inner)
            }
            Paradigm::Ref => "number".to_string(),
        }
    }

    pub fn example(&self) -> String {
        let sep = SeparatorsSection::default();
        self.example_with_sep(&sep)
    }

    pub fn example_with_sep(&self, sep: &SeparatorsSection) -> String {
        self.build_demo(sep, false)
    }

    pub fn random_demo(&self, sep: &SeparatorsSection) -> String {
        self.build_demo(sep, true)
    }

    fn build_demo(&self, sep: &SeparatorsSection, random: bool) -> String {
        let p = &self.params;
        // ref 元素示例值用 int id 占位（数据层 ref 值即 int id）
        let v = |param: &TypeParam, idx: usize| -> String {
            match param {
                TypeParam::Base(bt) => if random { bt.rand_value() } else { bt.example_n(idx).to_string() },
                TypeParam::Ref(_) => if random { BaseType::Int.rand_value() } else { BaseType::Int.example_n(idx).to_string() },
            }
        };
        let k = |param: &TypeParam, idx: usize| -> String {
            match param {
                TypeParam::Base(bt) => if random { bt.rand_key() } else { bt.example_key_n(idx).to_string() },
                TypeParam::Ref(_) => if random { BaseType::Int.rand_key() } else { BaseType::Int.example_key_n(idx).to_string() },
            }
        };
        // 一元组的重复拼接（Tuple5/6 家族用）：offset 让第 2 个元组取不同的示例值。
        let vj = |params: &[TypeParam], sep: &str, offset: usize| -> String {
            params.iter().enumerate()
                .map(|(i, param)| v(param, i + offset))
                .collect::<Vec<_>>()
                .join(sep)
        };
        match &self.paradigm {
            Paradigm::Base => v(&p[0], 0),
            Paradigm::Tuple2 => format!("{}{}{}", v(&p[0], 0), sep.tuple2, v(&p[1], 0)),
            Paradigm::Tuple3 => format!("{}{}{}{}{}", v(&p[0], 0), sep.tuple3, v(&p[1], 0), sep.tuple3, v(&p[2], 0)),
            Paradigm::Tuple4 => format!("{}{}{}{}{}{}{}", v(&p[0], 0), sep.tuple4, v(&p[1], 0), sep.tuple4, v(&p[2], 0), sep.tuple4, v(&p[3], 0)),
            Paradigm::Tuple5 => vj(&p[0..5], &sep.tuple5, 0),
            Paradigm::Tuple6 => vj(&p[0..6], &sep.tuple6, 0),
            Paradigm::List => format!("{}{}{}{}{}", v(&p[0], 0), sep.list, v(&p[0], 1), sep.list, v(&p[0], 2)),
            Paradigm::Array => format!("{}{}{}{}{}", v(&p[0], 0), sep.list, v(&p[0], 1), sep.list, v(&p[0], 2)),
            Paradigm::Set => format!("{}{}{}{}{}", v(&p[0], 0), sep.set, v(&p[0], 1), sep.set, v(&p[0], 2)),
            Paradigm::Map => format!("{}{}{}{}{}{}{}",
                k(&p[0], 0), sep.map.kv, v(&p[1], 0), sep.map.entry,
                k(&p[0], 1), sep.map.kv, v(&p[1], 1)),
            Paradigm::ListTuple2 => format!("{}{}{}{}{}{}{}",
                v(&p[0], 0), sep.list_tuple2.tuple, v(&p[1], 0), sep.list_tuple2.list,
                v(&p[0], 1), sep.list_tuple2.tuple, v(&p[1], 1)),
            Paradigm::ListTuple3 => format!("{}{}{}{}{}{}{}{}{}{}{}",
                v(&p[0], 0), sep.list_tuple3.tuple, v(&p[1], 0), sep.list_tuple3.tuple, v(&p[2], 0), sep.list_tuple3.list,
                v(&p[0], 1), sep.list_tuple3.tuple, v(&p[1], 1), sep.list_tuple3.tuple, v(&p[2], 1)),
            Paradigm::ListTuple4 => format!("{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}",
                v(&p[0], 0), sep.list_tuple4.tuple, v(&p[1], 0), sep.list_tuple4.tuple, v(&p[2], 0), sep.list_tuple4.tuple, v(&p[3], 0), sep.list_tuple4.list,
                v(&p[0], 1), sep.list_tuple4.tuple, v(&p[1], 1), sep.list_tuple4.tuple, v(&p[2], 1), sep.list_tuple4.tuple, v(&p[3], 1)),
            Paradigm::ListTuple5 => format!("{}{}{}",
                vj(&p[0..5], &sep.list_tuple5.tuple, 0), sep.list_tuple5.list,
                vj(&p[0..5], &sep.list_tuple5.tuple, 1)),
            Paradigm::ListTuple6 => format!("{}{}{}",
                vj(&p[0..6], &sep.list_tuple6.tuple, 0), sep.list_tuple6.list,
                vj(&p[0..6], &sep.list_tuple6.tuple, 1)),
            Paradigm::MapTuple2 => format!("{}{}{}{}{}{}{}{}{}{}{}",
                k(&p[0], 0), sep.map_tuple2.kv, v(&p[1], 0), sep.map_tuple2.tuple, v(&p[2], 0), sep.map_tuple2.entry,
                k(&p[0], 1), sep.map_tuple2.kv, v(&p[1], 1), sep.map_tuple2.tuple, v(&p[2], 1)),
            Paradigm::MapTuple3 => format!("{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}",
                k(&p[0], 0), sep.map_tuple3.kv, v(&p[1], 0), sep.map_tuple3.tuple, v(&p[2], 0), sep.map_tuple3.tuple, v(&p[3], 0), sep.map_tuple3.entry,
                k(&p[0], 1), sep.map_tuple3.kv, v(&p[1], 1), sep.map_tuple3.tuple, v(&p[2], 1), sep.map_tuple3.tuple, v(&p[3], 1)),
            Paradigm::MapTuple4 => format!("{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}",
                k(&p[0], 0), sep.map_tuple4.kv, v(&p[1], 0), sep.map_tuple4.tuple, v(&p[2], 0), sep.map_tuple4.tuple, v(&p[3], 0), sep.map_tuple4.tuple, v(&p[4], 0), sep.map_tuple4.entry,
                k(&p[0], 1), sep.map_tuple4.kv, v(&p[1], 1), sep.map_tuple4.tuple, v(&p[2], 1), sep.map_tuple4.tuple, v(&p[3], 1), sep.map_tuple4.tuple, v(&p[4], 1)),
            Paradigm::MapTuple5 => format!("{}{}{}{}{}{}{}",
                k(&p[0], 0), sep.map_tuple5.kv, vj(&p[1..6], &sep.map_tuple5.tuple, 0), sep.map_tuple5.entry,
                k(&p[0], 1), sep.map_tuple5.kv, vj(&p[1..6], &sep.map_tuple5.tuple, 1)),
            Paradigm::MapTuple6 => format!("{}{}{}{}{}{}{}",
                k(&p[0], 0), sep.map_tuple6.kv, vj(&p[1..7], &sep.map_tuple6.tuple, 0), sep.map_tuple6.entry,
                k(&p[0], 1), sep.map_tuple6.kv, vj(&p[1..7], &sep.map_tuple6.tuple, 1)),
            Paradigm::MapList => format!("{}{}{}{}{}{}{}{}{}{}{}",
                k(&p[0], 0), sep.map_list.kv, v(&p[1], 0), sep.map_list.item, v(&p[1], 1), sep.map_list.item, v(&p[1], 2), sep.map_list.entry,
                k(&p[0], 1), sep.map_list.kv, v(&p[1], 0)),
            Paradigm::ListList => format!("{}{}{}{}{}{}{}",
                v(&p[0], 0), sep.list_list.item, v(&p[0], 1), sep.list_list.list,
                v(&p[0], 2), sep.list_list.item, v(&p[0], 3)),
            Paradigm::Array2 => format!("{}{}{}{}{}{}{}",
                v(&p[0], 0), sep.list_list.item, v(&p[0], 1), sep.list_list.list,
                v(&p[0], 2), sep.list_list.item, v(&p[0], 3)),
            Paradigm::ListListList => format!("{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}",
                v(&p[0], 0), sep.list_list_list.item, v(&p[0], 1), sep.list_list_list.middle,
                v(&p[0], 2), sep.list_list_list.item, v(&p[0], 3), sep.list_list_list.list,
                v(&p[0], 4), sep.list_list_list.item, v(&p[0], 5), sep.list_list_list.middle,
                v(&p[0], 6), sep.list_list_list.item, v(&p[0], 7)),
            Paradigm::Array3 => format!("{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}",
                v(&p[0], 0), sep.list_list_list.item, v(&p[0], 1), sep.list_list_list.middle,
                v(&p[0], 2), sep.list_list_list.item, v(&p[0], 3), sep.list_list_list.list,
                v(&p[0], 4), sep.list_list_list.item, v(&p[0], 5), sep.list_list_list.middle,
                v(&p[0], 6), sep.list_list_list.item, v(&p[0], 7)),
            Paradigm::ListMap => format!("{}{}{}{}{}{}{}{}{}{}{}",
                k(&p[0], 0), sep.list_map.kv, v(&p[1], 0), sep.list_map.entry,
                k(&p[0], 1), sep.list_map.kv, v(&p[1], 1), sep.list_map.list,
                k(&p[0], 2), sep.list_map.kv, v(&p[1], 2)),
            Paradigm::MapMap => format!("{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}",
                k(&p[0], 0), sep.map_map.kv,
                k(&p[1], 0), sep.map_map.inner_kv, v(&p[2], 0), sep.map_map.inner_entry,
                k(&p[1], 1), sep.map_map.inner_kv, v(&p[2], 1), sep.map_map.entry,
                k(&p[0], 1), sep.map_map.kv,
                k(&p[1], 0), sep.map_map.inner_kv, v(&p[2], 2)),
            // 引用类型示例值用 id 占位
            Paradigm::Ref => "1001".to_string(),
        }
    }

    /// Validate a cell value against this type. Returns None if valid, Some(error_msg) if invalid.
    pub fn validate_value(&self, value: &str, sep: &SeparatorsSection) -> Option<String> {
        if value.is_empty() { return None; }
        // 中文标点检查：txt / str 放开（自由文本），其余类型拦。
        // 复合类型（List / Tuple / Map）含中文标点大概率是分隔符错位，也拦。
        let bypass_punct = matches!(self.paradigm, Paradigm::Base)
            && matches!(self.params.first(), Some(TypeParam::Base(BaseType::Txt | BaseType::Str)));
        if !bypass_punct {
            if let Some(msg) = check_chinese_punctuation(value) { return Some(msg.to_string()); }
        }
        let p = &self.params;
        let err = match &self.paradigm {
            Paradigm::Base => validate_base_param(value, &p[0]),
            Paradigm::Tuple2 => validate_tuple(value, &p[0..2], &sep.tuple2),
            Paradigm::Tuple3 => validate_tuple(value, &p[0..3], &sep.tuple3),
            Paradigm::Tuple4 => validate_tuple(value, &p[0..4], &sep.tuple4),
            Paradigm::Tuple5 => validate_tuple(value, &p[0..5], &sep.tuple5),
            Paradigm::Tuple6 => validate_tuple(value, &p[0..6], &sep.tuple6),
            Paradigm::List => validate_list(value, &p[0], &sep.list),
            Paradigm::Array => validate_list(value, &p[0], &sep.list),
            Paradigm::Set => validate_list(value, &p[0], &sep.set),
            Paradigm::Map => validate_map(value, &p[0], &p[1], &sep.map.entry, &sep.map.kv),
            Paradigm::ListTuple2 => validate_list_tuple(value, &p[0..2], &sep.list_tuple2.list, &sep.list_tuple2.tuple),
            Paradigm::ListTuple3 => validate_list_tuple(value, &p[0..3], &sep.list_tuple3.list, &sep.list_tuple3.tuple),
            Paradigm::ListTuple4 => validate_list_tuple(value, &p[0..4], &sep.list_tuple4.list, &sep.list_tuple4.tuple),
            Paradigm::ListTuple5 => validate_list_tuple(value, &p[0..5], &sep.list_tuple5.list, &sep.list_tuple5.tuple),
            Paradigm::ListTuple6 => validate_list_tuple(value, &p[0..6], &sep.list_tuple6.list, &sep.list_tuple6.tuple),
            Paradigm::MapTuple2 => validate_map_tuple(value, &p[0], &p[1..3], &sep.map_tuple2.entry, &sep.map_tuple2.kv, &sep.map_tuple2.tuple),
            Paradigm::MapTuple3 => validate_map_tuple(value, &p[0], &p[1..4], &sep.map_tuple3.entry, &sep.map_tuple3.kv, &sep.map_tuple3.tuple),
            Paradigm::MapTuple4 => validate_map_tuple(value, &p[0], &p[1..5], &sep.map_tuple4.entry, &sep.map_tuple4.kv, &sep.map_tuple4.tuple),
            Paradigm::MapTuple5 => validate_map_tuple(value, &p[0], &p[1..6], &sep.map_tuple5.entry, &sep.map_tuple5.kv, &sep.map_tuple5.tuple),
            Paradigm::MapTuple6 => validate_map_tuple(value, &p[0], &p[1..7], &sep.map_tuple6.entry, &sep.map_tuple6.kv, &sep.map_tuple6.tuple),
            Paradigm::MapList => validate_map_list(value, &p[0], &p[1], &sep.map_list.entry, &sep.map_list.kv, &sep.map_list.item),
            Paradigm::ListList => validate_list_list(value, &p[0], &sep.list_list.list, &sep.list_list.item),
            Paradigm::Array2 => validate_list_list(value, &p[0], &sep.list_list.list, &sep.list_list.item),
            Paradigm::ListListList => validate_list_list_list(
                value, &p[0],
                &sep.list_list_list.list, &sep.list_list_list.middle, &sep.list_list_list.item,
            ),
            Paradigm::Array3 => validate_list_list_list(
                value, &p[0],
                &sep.list_list_list.list, &sep.list_list_list.middle, &sep.list_list_list.item,
            ),
            Paradigm::ListMap => validate_list_map(value, &p[0], &p[1], &sep.list_map.list, &sep.list_map.entry, &sep.list_map.kv),
            Paradigm::MapMap => validate_map_map(value, &p[0], &p[1], &p[2],
                &sep.map_map.entry, &sep.map_map.kv, &sep.map_map.inner_entry, &sep.map_map.inner_kv),
            // 引用值在数据层面永远是 int(id)；被引用对象是否存在/id 是否合法由 validate.rs 项目级别检查
            Paradigm::Ref => validate_base(value, BaseType::Int),
        };
        err.map(|msg| format!("{}, 示例: {}", msg, self.example_with_sep(sep)))
    }

    /// 类型中所有引用目标名（顶层 ref_name + 各参数位 TypeParam::Ref）。
    /// schema 层做目标存在性 / 非 constant 校验用。
    pub fn ref_targets(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        if self.paradigm == Paradigm::Ref {
            if let Some(name) = self.ref_name.as_deref() { out.push(name); }
        }
        for p in &self.params {
            if let TypeParam::Ref(name) = p { out.push(name); }
        }
        out
    }

    /// 按结构切分 `value`，提取所有「引用位置」的 (目标名, 原始 id 字符串)。
    /// 供 validate.rs 做项目级存在性校验（RefIndex）。空元素跳过。
    pub fn ref_elements<'a>(&self, value: &'a str, sep: &SeparatorsSection) -> Vec<(String, &'a str)> {
        let p = &self.params;
        let mut out: Vec<(String, &'a str)> = Vec::new();
        match &self.paradigm {
            Paradigm::Ref => {
                if let Some(name) = &self.ref_name {
                    let t = value.trim();
                    if !t.is_empty() { out.push((name.clone(), t)); }
                }
            }
            Paradigm::List | Paradigm::Array => for part in value.split(&sep.list) { push_ref(&mut out, &p[0], part); },
            Paradigm::Set => for part in value.split(&sep.set) { push_ref(&mut out, &p[0], part); },
            Paradigm::Tuple2 | Paradigm::Tuple3 | Paradigm::Tuple4
            | Paradigm::Tuple5 | Paradigm::Tuple6 => {
                let tuple_sep = match &self.paradigm {
                    Paradigm::Tuple2 => &sep.tuple2,
                    Paradigm::Tuple3 => &sep.tuple3,
                    Paradigm::Tuple4 => &sep.tuple4,
                    Paradigm::Tuple5 => &sep.tuple5,
                    _ => &sep.tuple6,
                };
                let parts: Vec<&str> = value.split(tuple_sep).collect();
                for (i, param) in p.iter().enumerate() {
                    if let Some(raw) = parts.get(i) { push_ref(&mut out, param, raw); }
                }
            }
            Paradigm::Map => {
                for entry in value.split(&sep.map.entry) {
                    let kv: Vec<&str> = entry.splitn(2, &sep.map.kv).collect();
                    if kv.len() == 2 {
                        push_ref(&mut out, &p[0], kv[0]);
                        push_ref(&mut out, &p[1], kv[1]);
                    }
                }
            }
            Paradigm::ListTuple2 => ref_elements_tuple_list(value, &p[0..2], &sep.list_tuple2.list, &sep.list_tuple2.tuple, &mut out),
            Paradigm::ListTuple3 => ref_elements_tuple_list(value, &p[0..3], &sep.list_tuple3.list, &sep.list_tuple3.tuple, &mut out),
            Paradigm::ListTuple4 => ref_elements_tuple_list(value, &p[0..4], &sep.list_tuple4.list, &sep.list_tuple4.tuple, &mut out),
            Paradigm::ListTuple5 => ref_elements_tuple_list(value, &p[0..5], &sep.list_tuple5.list, &sep.list_tuple5.tuple, &mut out),
            Paradigm::ListTuple6 => ref_elements_tuple_list(value, &p[0..6], &sep.list_tuple6.list, &sep.list_tuple6.tuple, &mut out),
            Paradigm::MapTuple2 => ref_elements_map_tuple(value, &p[0], &p[1..3], &sep.map_tuple2.entry, &sep.map_tuple2.kv, &sep.map_tuple2.tuple, &mut out),
            Paradigm::MapTuple3 => ref_elements_map_tuple(value, &p[0], &p[1..4], &sep.map_tuple3.entry, &sep.map_tuple3.kv, &sep.map_tuple3.tuple, &mut out),
            Paradigm::MapTuple4 => ref_elements_map_tuple(value, &p[0], &p[1..5], &sep.map_tuple4.entry, &sep.map_tuple4.kv, &sep.map_tuple4.tuple, &mut out),
            Paradigm::MapTuple5 => ref_elements_map_tuple(value, &p[0], &p[1..6], &sep.map_tuple5.entry, &sep.map_tuple5.kv, &sep.map_tuple5.tuple, &mut out),
            Paradigm::MapTuple6 => ref_elements_map_tuple(value, &p[0], &p[1..7], &sep.map_tuple6.entry, &sep.map_tuple6.kv, &sep.map_tuple6.tuple, &mut out),
            Paradigm::ListList | Paradigm::Array2 => {
                for outer in value.split(&sep.list_list.list) {
                    for item in outer.split(&sep.list_list.item) { push_ref(&mut out, &p[0], item); }
                }
            }
            Paradigm::ListListList | Paradigm::Array3 => {
                for block in value.split(&sep.list_list_list.list) {
                    for row in block.split(&sep.list_list_list.middle) {
                        for item in row.split(&sep.list_list_list.item) {
                            push_ref(&mut out, &p[0], item);
                        }
                    }
                }
            }
            Paradigm::ListMap => {
                for item in value.split(&sep.list_map.list) {
                    for entry in item.split(&sep.list_map.entry) {
                        let kv: Vec<&str> = entry.splitn(2, &sep.list_map.kv).collect();
                        if kv.len() == 2 {
                            push_ref(&mut out, &p[0], kv[0]);
                            push_ref(&mut out, &p[1], kv[1]);
                        }
                    }
                }
            }
            Paradigm::MapMap => {
                for entry in value.split(&sep.map_map.entry) {
                    let kv: Vec<&str> = entry.splitn(2, &sep.map_map.kv).collect();
                    if kv.len() == 2 {
                        push_ref(&mut out, &p[0], kv[0]);
                        for inner in kv[1].split(&sep.map_map.inner_entry) {
                            let ikv: Vec<&str> = inner.splitn(2, &sep.map_map.inner_kv).collect();
                            if ikv.len() == 2 {
                                push_ref(&mut out, &p[1], ikv[0]);
                                push_ref(&mut out, &p[2], ikv[1]);
                            }
                        }
                    }
                }
            }
            Paradigm::MapList => {
                for entry in value.split(&sep.map_list.entry) {
                    let kv: Vec<&str> = entry.splitn(2, &sep.map_list.kv).collect();
                    if kv.len() == 2 {
                        push_ref(&mut out, &p[0], kv[0]);
                        for item in kv[1].split(&sep.map_list.item) { push_ref(&mut out, &p[1], item); }
                    }
                }
            }
            _ => {}
        }
        out
    }
}

fn check_chinese_punctuation(value: &str) -> Option<&'static str> {
    for c in value.chars() {
        match c {
            '，' | '；' | '：' | '、' => return Some("含有中文标点符号"),
            _ => {}
        }
    }
    None
}

fn validate_base(value: &str, bt: BaseType) -> Option<&'static str> {
    match bt {
        BaseType::Int => { if value.parse::<i32>().is_err() { Some("不是合法int") } else { None } }
        BaseType::Long => { if value.parse::<i64>().is_err() { Some("不是合法long") } else { None } }
        BaseType::Date => {
            if value.parse::<i64>().is_err() { Some("不是合法date（Unix 毫秒时间戳）") } else { None }
        }
        BaseType::Float => { if value.parse::<f32>().is_err() { Some("不是合法float") } else { None } }
        BaseType::Double => { if value.parse::<f64>().is_err() { Some("不是合法double") } else { None } }
        BaseType::Bool => { if value != "true" && value != "false" { Some("必须是true或false") } else { None } }
        BaseType::Str => validate_str(value),
        BaseType::Txt => None,
    }
}

// ===== str 验证 =====
// str 走 Atom 编码路径，只拦 5 个会破坏 tbl 格式的字符。
// 其余一切放行：空格、中文标点、结构字符等。

/// 验证 str 值。只拦 5 个 tbl 格式元字符（`\` `|` `\n` `\r` `\t`）。
/// 需要更自由的文本（含换行/管道符）请用 txt。
pub fn validate_str(value: &str) -> Option<&'static str> {
    for c in value.chars() {
        match c {
            '\\' | '|' | '\n' | '\r' | '\t' => {
                return Some("str 不能含特殊字符（\\ | 换行 制表），请改用 txt");
            }
            _ => {}
        }
    }
    None
}

/// 基础类型校验（ref 元素退化为 int id 校验）。
fn validate_base_param(value: &str, param: &TypeParam) -> Option<&'static str> {
    match param {
        TypeParam::Base(bt) => validate_base(value, *bt),
        TypeParam::Ref(_) => validate_base(value, BaseType::Int),
    }
}

/// 验证复合类型中单个子元素：trim + 空值 + 类型验证（ref 元素按 int id 验证）。
fn validate_elem(value: &str, param: &TypeParam) -> Option<&'static str> {
    let trimmed = value.trim();
    if trimmed.is_empty() { return Some("含有空元素"); }
    validate_base_param(trimmed, param)
}

fn validate_tuple(value: &str, types: &[TypeParam], sep: &str) -> Option<&'static str> {
    let parts: Vec<&str> = value.split(sep).collect();
    if parts.len() != types.len() { return Some("元素数量不匹配"); }
    for (part, param) in parts.iter().zip(types.iter()) {
        if let Some(err) = validate_elem(part, param) { return Some(err); }
    }
    None
}

fn validate_list(value: &str, elem: &TypeParam, sep: &str) -> Option<&'static str> {
    for part in value.split(sep) {
        if let Some(err) = validate_elem(part, elem) { return Some(err); }
    }
    None
}

fn validate_map(value: &str, key: &TypeParam, val: &TypeParam, entry_sep: &str, kv_sep: &str) -> Option<&'static str> {
    for entry in value.split(entry_sep) {
        let entry = entry.trim();
        if entry.is_empty() { return Some("含有空条目"); }
        let kv: Vec<&str> = entry.splitn(2, kv_sep).collect();
        if kv.len() != 2 { return Some("缺少kv分隔符"); }
        let k = kv[0].trim();
        let v = kv[1].trim();
        if k.is_empty() { return Some("key为空"); }
        if v.is_empty() { return Some("value为空"); }
        if let Some(err) = validate_elem(k, key) { return Some(err); }
        if let Some(err) = validate_elem(v, val) { return Some(err); }
    }
    None
}

fn validate_list_tuple(value: &str, types: &[TypeParam], list_sep: &str, tuple_sep: &str) -> Option<&'static str> {
    for item in value.split(list_sep) {
        let item = item.trim();
        if item.is_empty() { return Some("含有空元素"); }
        if validate_tuple(item, types, tuple_sep).is_some() { return Some("列表元素格式错误"); }
    }
    None
}

fn validate_map_tuple(value: &str, key: &TypeParam, val_types: &[TypeParam], entry_sep: &str, kv_sep: &str, tuple_sep: &str) -> Option<&'static str> {
    for entry in value.split(entry_sep) {
        let entry = entry.trim();
        if entry.is_empty() { return Some("含有空条目"); }
        let kv: Vec<&str> = entry.splitn(2, kv_sep).collect();
        if kv.len() != 2 { return Some("缺少kv分隔符"); }
        let k = kv[0].trim();
        if k.is_empty() { return Some("key为空"); }
        if let Some(err) = validate_elem(k, key) { return Some(err); }
        if validate_tuple(kv[1].trim(), val_types, tuple_sep).is_some() { return Some("value格式错误"); }
    }
    None
}

/// `List<List<T>>`：外层按 `list_sep` 切分，内层按 `item_sep` 切分，元素不能为空。
fn validate_list_list(value: &str, elem: &TypeParam, list_sep: &str, item_sep: &str) -> Option<&'static str> {
    for outer in value.split(list_sep) {
        let outer = outer.trim();
        if outer.is_empty() { return Some("含有空列表"); }
        for item in outer.split(item_sep) {
            if let Some(err) = validate_elem(item, elem) { return Some(err); }
        }
    }
    None
}

/// `List<List<List<T>>>`：外层 list_sep，中层 middle_sep，内层 item_sep；每层都不能为空。
fn validate_list_list_list(
    value: &str,
    elem: &TypeParam,
    list_sep: &str,
    middle_sep: &str,
    item_sep: &str,
) -> Option<&'static str> {
    for block in value.split(list_sep) {
        let block = block.trim();
        if block.is_empty() { return Some("含有空列表"); }
        for row in block.split(middle_sep) {
            let row = row.trim();
            if row.is_empty() { return Some("含有空列表"); }
            for item in row.split(item_sep) {
                if let Some(err) = validate_elem(item, elem) { return Some(err); }
            }
        }
    }
    None
}

/// `List<Map<K,V>>`：外层 list_sep，条目 entry_sep，kv kv_sep；每段都不能为空。
fn validate_list_map(value: &str, key: &TypeParam, val: &TypeParam, list_sep: &str, entry_sep: &str, kv_sep: &str) -> Option<&'static str> {
    for item in value.split(list_sep) {
        let item = item.trim();
        if item.is_empty() { return Some("含有空 Map"); }
        for entry in item.split(entry_sep) {
            let entry = entry.trim();
            if entry.is_empty() { return Some("含有空条目"); }
            let kv: Vec<&str> = entry.splitn(2, kv_sep).collect();
            if kv.len() != 2 { return Some("缺少kv分隔符"); }
            let k = kv[0].trim();
            let v = kv[1].trim();
            if k.is_empty() { return Some("key为空"); }
            if v.is_empty() { return Some("value为空"); }
            if let Some(err) = validate_elem(k, key) { return Some(err); }
            if let Some(err) = validate_elem(v, val) { return Some(err); }
        }
    }
    None
}

/// `Map<K,Map<K2,V>>`：外层 entry/kv，内层 inner_entry/inner_kv。
fn validate_map_map(value: &str, key: &TypeParam, inner_key: &TypeParam, val: &TypeParam,
                    entry_sep: &str, kv_sep: &str, inner_entry_sep: &str, inner_kv_sep: &str) -> Option<&'static str> {
    for entry in value.split(entry_sep) {
        let entry = entry.trim();
        if entry.is_empty() { return Some("含有空条目"); }
        let kv: Vec<&str> = entry.splitn(2, kv_sep).collect();
        if kv.len() != 2 { return Some("缺少kv分隔符"); }
        let k = kv[0].trim();
        if k.is_empty() { return Some("key为空"); }
        if let Some(err) = validate_elem(k, key) { return Some(err); }
        let inner = kv[1].trim();
        if inner.is_empty() { return Some("value为空"); }
        for sub in inner.split(inner_entry_sep) {
            let sub = sub.trim();
            if sub.is_empty() { return Some("含有空条目"); }
            let ikv: Vec<&str> = sub.splitn(2, inner_kv_sep).collect();
            if ikv.len() != 2 { return Some("缺少内层kv分隔符"); }
            let ik = ikv[0].trim();
            let iv = ikv[1].trim();
            if ik.is_empty() { return Some("内层key为空"); }
            if iv.is_empty() { return Some("内层value为空"); }
            if let Some(err) = validate_elem(ik, inner_key) { return Some(err); }
            if let Some(err) = validate_elem(iv, val) { return Some(err); }
        }
    }
    None
}

fn validate_map_list(value: &str, key: &TypeParam, elem: &TypeParam, entry_sep: &str, kv_sep: &str, item_sep: &str) -> Option<&'static str> {
    for entry in value.split(entry_sep) {
        let entry = entry.trim();
        if entry.is_empty() { return Some("含有空条目"); }
        let kv: Vec<&str> = entry.splitn(2, kv_sep).collect();
        if kv.len() != 2 { return Some("缺少kv分隔符"); }
        let k = kv[0].trim();
        if k.is_empty() { return Some("key为空"); }
        if validate_base_param(k, key).is_some() { return Some("key类型不匹配"); }
        for item in kv[1].split(item_sep) {
            let item = item.trim();
            if item.is_empty() { return Some("含有空元素"); }
            if validate_base_param(item, elem).is_some() { return Some("value列表元素类型不匹配"); }
        }
    }
    None
}

// ===== ref 元素切分（ref_elements 的支撑） =====

fn push_ref<'a>(out: &mut Vec<(String, &'a str)>, param: &TypeParam, raw: &'a str) {
    if let TypeParam::Ref(name) = param {
        let t = raw.trim();
        if !t.is_empty() { out.push((name.clone(), t)); }
    }
}

/// 遍历 `List<TupleN<...>>` 的每个元组，按位置提取 ref 元素。
fn ref_elements_tuple_list<'a>(value: &'a str, types: &[TypeParam], list_sep: &str, tuple_sep: &str, out: &mut Vec<(String, &'a str)>) {
    for item in value.split(list_sep) {
        let parts: Vec<&str> = item.split(tuple_sep).collect();
        for (i, param) in types.iter().enumerate() {
            if let Some(raw) = parts.get(i) { push_ref(out, param, raw); }
        }
    }
}

/// 遍历 `Map<K,TupleN<...>>` 的每个条目，key + 元组内按位置提取 ref 元素。
fn ref_elements_map_tuple<'a>(value: &'a str, key: &TypeParam, val_types: &[TypeParam], entry_sep: &str, kv_sep: &str, tuple_sep: &str, out: &mut Vec<(String, &'a str)>) {
    for entry in value.split(entry_sep) {
        let kv: Vec<&str> = entry.splitn(2, kv_sep).collect();
        if kv.len() == 2 {
            push_ref(out, key, kv[0]);
            let parts: Vec<&str> = kv[1].split(tuple_sep).collect();
            for (i, param) in val_types.iter().enumerate() {
                if let Some(raw) = parts.get(i) { push_ref(out, param, raw); }
            }
        }
    }
}

// --- Separator Config ---

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct SeparatorsSection {
    #[serde(default = "default_comma")]
    pub tuple2: String,
    #[serde(default = "default_comma")]
    pub tuple3: String,
    #[serde(default = "default_comma")]
    pub tuple4: String,
    #[serde(default = "default_comma")]
    pub tuple5: String,
    #[serde(default = "default_comma")]
    pub tuple6: String,
    #[serde(default = "default_semicolon")]
    pub list: String,
    #[serde(default = "default_semicolon")]
    pub set: String,
    /// 直接 `@Struct` 单元格的字段分隔符（默认 `,`）。
    #[serde(default = "default_comma", rename = "Struct")]
    pub struct_field: String,
    #[serde(default, rename = "List_Struct")]
    pub list_struct: ListStructSep,
    #[serde(default)]
    pub map: MapSep,
    #[serde(default, rename = "List_Tuple2")]
    pub list_tuple2: ListTupleSep,
    #[serde(default, rename = "List_Tuple3")]
    pub list_tuple3: ListTupleSep,
    #[serde(default, rename = "List_Tuple4")]
    pub list_tuple4: ListTupleSep,
    #[serde(default, rename = "List_Tuple5")]
    pub list_tuple5: ListTupleSep,
    #[serde(default, rename = "List_Tuple6")]
    pub list_tuple6: ListTupleSep,
    #[serde(default, rename = "Map_Tuple2")]
    pub map_tuple2: MapTupleSep,
    #[serde(default, rename = "Map_Tuple3")]
    pub map_tuple3: MapTupleSep,
    #[serde(default, rename = "Map_Tuple4")]
    pub map_tuple4: MapTupleSep,
    #[serde(default, rename = "Map_Tuple5")]
    pub map_tuple5: MapTupleSep,
    #[serde(default, rename = "Map_Tuple6")]
    pub map_tuple6: MapTupleSep,
    #[serde(default, rename = "Map_List")]
    pub map_list: MapListSep,
    #[serde(default, rename = "List_List")]
    pub list_list: ListListSep,
    #[serde(default, rename = "List_List_List")]
    pub list_list_list: List3Sep,
    #[serde(default, rename = "List_Map")]
    pub list_map: ListMapSep,
    #[serde(default, rename = "Map_Map")]
    pub map_map: MapMapSep,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MapSep {
    #[serde(default = "default_colon")]
    pub kv: String,
    #[serde(default = "default_semicolon")]
    pub entry: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ListTupleSep {
    #[serde(default = "default_comma")]
    pub tuple: String,
    #[serde(default = "default_semicolon")]
    pub list: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MapTupleSep {
    #[serde(default = "default_colon")]
    pub kv: String,
    #[serde(default = "default_comma")]
    pub tuple: String,
    #[serde(default = "default_semicolon")]
    pub entry: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ListStructSep {
    #[serde(default = "default_semicolon")]
    pub list: String,
    #[serde(default = "default_comma")]
    pub field: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ListListSep {
    /// 外层列表元素之间的分隔符（如 `1,2;3,4` 的 `;`）
    #[serde(default = "default_semicolon")]
    pub list: String,
    /// 内层列表元素之间的分隔符（如 `1,2;3,4` 的 `,`）
    #[serde(default = "default_comma")]
    pub item: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct List3Sep {
    /// 最外层列表元素之间的分隔符（如 `1,2:3,4;5,6:7,8` 的 `;`）
    #[serde(default = "default_semicolon")]
    pub list: String,
    /// 中层列表元素之间的分隔符（`:`）
    #[serde(default = "default_colon")]
    pub middle: String,
    /// 最内层列表元素之间的分隔符（`,`）
    #[serde(default = "default_comma")]
    pub item: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ListMapSep {
    /// 外层列表元素之间的分隔符（如 `atk:10,hp:50;def:5` 的 `;`）
    #[serde(default = "default_semicolon")]
    pub list: String,
    /// 一个 Map 内条目的分隔符（`, `）
    #[serde(default = "default_comma")]
    pub entry: String,
    /// Map 的 key / value 分隔符（`:`）
    #[serde(default = "default_colon")]
    pub kv: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MapMapSep {
    /// 外层 Map 的 key / value 分隔符（`:`）
    #[serde(default = "default_colon")]
    pub kv: String,
    /// 外层 Map 的条目分隔符（`;`）
    #[serde(default = "default_semicolon")]
    pub entry: String,
    /// 内层 Map 的条目分隔符（`,`）
    #[serde(default = "default_comma")]
    pub inner_entry: String,
    /// 内层 Map 的 key / value 分隔符（`=`，避免与外层 `:` 冲突）
    #[serde(default = "default_eq")]
    pub inner_kv: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MapListSep {
    #[serde(default = "default_colon")]
    pub kv: String,
    #[serde(default = "default_comma")]
    pub item: String,
    #[serde(default = "default_semicolon")]
    pub entry: String,
}

fn default_comma() -> String { ",".to_string() }
fn default_semicolon() -> String { ";".to_string() }
fn default_colon() -> String { ":".to_string() }
fn default_eq() -> String { "=".to_string() }

impl Default for MapSep { fn default() -> Self { Self { kv: default_colon(), entry: default_semicolon() } } }
impl Default for ListTupleSep { fn default() -> Self { Self { tuple: default_comma(), list: default_semicolon() } } }
impl Default for MapTupleSep { fn default() -> Self { Self { kv: default_colon(), tuple: default_comma(), entry: default_semicolon() } } }
impl Default for MapListSep { fn default() -> Self { Self { kv: default_colon(), item: default_comma(), entry: default_semicolon() } } }
impl Default for ListStructSep { fn default() -> Self { Self { list: default_semicolon(), field: default_comma() } } }
impl Default for ListListSep { fn default() -> Self { Self { list: default_semicolon(), item: default_comma() } } }
impl Default for List3Sep { fn default() -> Self { Self { list: default_semicolon(), middle: default_colon(), item: default_comma() } } }
impl Default for ListMapSep { fn default() -> Self { Self { list: default_semicolon(), entry: default_comma(), kv: default_colon() } } }
impl Default for MapMapSep { fn default() -> Self { Self { kv: default_colon(), entry: default_semicolon(), inner_entry: default_comma(), inner_kv: default_eq() } } }

impl Default for SeparatorsSection {
    fn default() -> Self {
        Self {
            tuple2: default_comma(), tuple3: default_comma(), tuple4: default_comma(),
            tuple5: default_comma(), tuple6: default_comma(),
            list: default_semicolon(), set: default_semicolon(),
            struct_field: default_comma(),
            list_struct: ListStructSep::default(),
            map: MapSep::default(),
            list_tuple2: ListTupleSep::default(), list_tuple3: ListTupleSep::default(),
            list_tuple4: ListTupleSep::default(), list_tuple5: ListTupleSep::default(),
            list_tuple6: ListTupleSep::default(),
            map_tuple2: MapTupleSep::default(), map_tuple3: MapTupleSep::default(),
            map_tuple4: MapTupleSep::default(), map_tuple5: MapTupleSep::default(),
            map_tuple6: MapTupleSep::default(),
            map_list: MapListSep::default(),
            list_list: ListListSep::default(),
            list_list_list: List3Sep::default(),
            list_map: ListMapSep::default(),
            map_map: MapMapSep::default(),
        }
    }
}

// --- SepKey ---

/// 52 项分隔符 leaf 的强类型枚举。新增 / 删除分隔符 = 改这一处 + 全部 match 编译期报错。
///
/// 两套 wire 格式：
/// - `as_directive_key()` —— PascalCase 点路径（`Tuple2` / `Map.kv` / `List_Tuple2.tuple`），用于 `.tblschema` 的 `# @sep` 行
/// - `as_export_key()` —— snake_case（`tuple2` / `map_kv` / `list_tuple2_tuple`），用于 JSON `_sep` 键 / XML `sep_*` attr
///
/// 二者都是磁盘格式，**不能改**。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SepKey {
    Tuple2, Tuple3, Tuple4, Tuple5, Tuple6,
    List, Set, StructField, ListStructList, ListStructField,
    MapKv, MapEntry,
    ListTuple2Tuple, ListTuple2List,
    ListTuple3Tuple, ListTuple3List,
    ListTuple4Tuple, ListTuple4List,
    ListTuple5Tuple, ListTuple5List,
    ListTuple6Tuple, ListTuple6List,
    MapTuple2Kv, MapTuple2Tuple, MapTuple2Entry,
    MapTuple3Kv, MapTuple3Tuple, MapTuple3Entry,
    MapTuple4Kv, MapTuple4Tuple, MapTuple4Entry,
    MapTuple5Kv, MapTuple5Tuple, MapTuple5Entry,
    MapTuple6Kv, MapTuple6Tuple, MapTuple6Entry,
    MapListKv, MapListItem, MapListEntry,
    ListListList, ListListItem,
    List3Outer, List3Middle, List3Item,
    ListMapList, ListMapEntry, ListMapKv,
    MapMapKv, MapMapEntry, MapMapInnerKv, MapMapInnerEntry,
}

impl SepKey {
    /// 全部 52 项；JSON / XML 输出按本顺序遍历。
    pub const ALL: [SepKey; 52] = [
        SepKey::List, SepKey::Set, SepKey::StructField, SepKey::ListStructList, SepKey::ListStructField,
        SepKey::Tuple2, SepKey::Tuple3, SepKey::Tuple4, SepKey::Tuple5, SepKey::Tuple6,
        SepKey::MapKv, SepKey::MapEntry,
        SepKey::ListTuple2Tuple, SepKey::ListTuple2List,
        SepKey::ListTuple3Tuple, SepKey::ListTuple3List,
        SepKey::ListTuple4Tuple, SepKey::ListTuple4List,
        SepKey::ListTuple5Tuple, SepKey::ListTuple5List,
        SepKey::ListTuple6Tuple, SepKey::ListTuple6List,
        SepKey::MapTuple2Kv, SepKey::MapTuple2Tuple, SepKey::MapTuple2Entry,
        SepKey::MapTuple3Kv, SepKey::MapTuple3Tuple, SepKey::MapTuple3Entry,
        SepKey::MapTuple4Kv, SepKey::MapTuple4Tuple, SepKey::MapTuple4Entry,
        SepKey::MapTuple5Kv, SepKey::MapTuple5Tuple, SepKey::MapTuple5Entry,
        SepKey::MapTuple6Kv, SepKey::MapTuple6Tuple, SepKey::MapTuple6Entry,
        SepKey::MapListKv, SepKey::MapListItem, SepKey::MapListEntry,
        SepKey::ListListList, SepKey::ListListItem,
        SepKey::List3Outer, SepKey::List3Middle, SepKey::List3Item,
        SepKey::ListMapList, SepKey::ListMapEntry, SepKey::ListMapKv,
        SepKey::MapMapKv, SepKey::MapMapEntry, SepKey::MapMapInnerKv, SepKey::MapMapInnerEntry,
    ];

    /// PascalCase 点路径，对应 `.tblschema` 的 `# @sep <key> = <value>` 行 key。
    pub fn as_directive_key(self) -> &'static str {
        match self {
            SepKey::Tuple2 => "Tuple2",
            SepKey::Tuple3 => "Tuple3",
            SepKey::Tuple4 => "Tuple4",
            SepKey::Tuple5 => "Tuple5",
            SepKey::Tuple6 => "Tuple6",
            SepKey::List => "List",
            SepKey::Set => "Set",
            SepKey::StructField => "Struct.field",
            SepKey::ListStructList => "List_Struct.list",
            SepKey::ListStructField => "List_Struct.field",
            SepKey::MapKv => "Map.kv",
            SepKey::MapEntry => "Map.entry",
            SepKey::ListTuple2Tuple => "List_Tuple2.tuple",
            SepKey::ListTuple2List => "List_Tuple2.list",
            SepKey::ListTuple3Tuple => "List_Tuple3.tuple",
            SepKey::ListTuple3List => "List_Tuple3.list",
            SepKey::ListTuple4Tuple => "List_Tuple4.tuple",
            SepKey::ListTuple4List => "List_Tuple4.list",
            SepKey::ListTuple5Tuple => "List_Tuple5.tuple",
            SepKey::ListTuple5List => "List_Tuple5.list",
            SepKey::ListTuple6Tuple => "List_Tuple6.tuple",
            SepKey::ListTuple6List => "List_Tuple6.list",
            SepKey::MapTuple2Kv => "Map_Tuple2.kv",
            SepKey::MapTuple2Tuple => "Map_Tuple2.tuple",
            SepKey::MapTuple2Entry => "Map_Tuple2.entry",
            SepKey::MapTuple3Kv => "Map_Tuple3.kv",
            SepKey::MapTuple3Tuple => "Map_Tuple3.tuple",
            SepKey::MapTuple3Entry => "Map_Tuple3.entry",
            SepKey::MapTuple4Kv => "Map_Tuple4.kv",
            SepKey::MapTuple4Tuple => "Map_Tuple4.tuple",
            SepKey::MapTuple4Entry => "Map_Tuple4.entry",
            SepKey::MapTuple5Kv => "Map_Tuple5.kv",
            SepKey::MapTuple5Tuple => "Map_Tuple5.tuple",
            SepKey::MapTuple5Entry => "Map_Tuple5.entry",
            SepKey::MapTuple6Kv => "Map_Tuple6.kv",
            SepKey::MapTuple6Tuple => "Map_Tuple6.tuple",
            SepKey::MapTuple6Entry => "Map_Tuple6.entry",
            SepKey::MapListKv => "Map_List.kv",
            SepKey::MapListItem => "Map_List.item",
            SepKey::MapListEntry => "Map_List.entry",
            SepKey::ListListList => "List_List.list",
            SepKey::ListListItem => "List_List.item",
            SepKey::List3Outer => "List_List_List.list",
            SepKey::List3Middle => "List_List_List.middle",
            SepKey::List3Item => "List_List_List.item",
            SepKey::ListMapList => "List_Map.list",
            SepKey::ListMapEntry => "List_Map.entry",
            SepKey::ListMapKv => "List_Map.kv",
            SepKey::MapMapKv => "Map_Map.kv",
            SepKey::MapMapEntry => "Map_Map.entry",
            SepKey::MapMapInnerKv => "Map_Map.inner_kv",
            SepKey::MapMapInnerEntry => "Map_Map.inner_entry",
        }
    }

    /// snake_case，对应 JSON `_sep` 键 / XML `sep_*` attr 后缀。
    pub fn as_export_key(self) -> &'static str {
        match self {
            SepKey::Tuple2 => "tuple2",
            SepKey::Tuple3 => "tuple3",
            SepKey::Tuple4 => "tuple4",
            SepKey::Tuple5 => "tuple5",
            SepKey::Tuple6 => "tuple6",
            SepKey::List => "list",
            SepKey::Set => "set",
            SepKey::StructField => "struct_field",
            SepKey::ListStructList => "list_struct_list",
            SepKey::ListStructField => "list_struct_field",
            SepKey::MapKv => "map_kv",
            SepKey::MapEntry => "map_entry",
            SepKey::ListTuple2Tuple => "list_tuple2_tuple",
            SepKey::ListTuple2List => "list_tuple2_list",
            SepKey::ListTuple3Tuple => "list_tuple3_tuple",
            SepKey::ListTuple3List => "list_tuple3_list",
            SepKey::ListTuple4Tuple => "list_tuple4_tuple",
            SepKey::ListTuple4List => "list_tuple4_list",
            SepKey::ListTuple5Tuple => "list_tuple5_tuple",
            SepKey::ListTuple5List => "list_tuple5_list",
            SepKey::ListTuple6Tuple => "list_tuple6_tuple",
            SepKey::ListTuple6List => "list_tuple6_list",
            SepKey::MapTuple2Kv => "map_tuple2_kv",
            SepKey::MapTuple2Tuple => "map_tuple2_tuple",
            SepKey::MapTuple2Entry => "map_tuple2_entry",
            SepKey::MapTuple3Kv => "map_tuple3_kv",
            SepKey::MapTuple3Tuple => "map_tuple3_tuple",
            SepKey::MapTuple3Entry => "map_tuple3_entry",
            SepKey::MapTuple4Kv => "map_tuple4_kv",
            SepKey::MapTuple4Tuple => "map_tuple4_tuple",
            SepKey::MapTuple4Entry => "map_tuple4_entry",
            SepKey::MapTuple5Kv => "map_tuple5_kv",
            SepKey::MapTuple5Tuple => "map_tuple5_tuple",
            SepKey::MapTuple5Entry => "map_tuple5_entry",
            SepKey::MapTuple6Kv => "map_tuple6_kv",
            SepKey::MapTuple6Tuple => "map_tuple6_tuple",
            SepKey::MapTuple6Entry => "map_tuple6_entry",
            SepKey::MapListKv => "map_list_kv",
            SepKey::MapListItem => "map_list_item",
            SepKey::MapListEntry => "map_list_entry",
            SepKey::ListListList => "list_list_list",
            SepKey::ListListItem => "list_list_item",
            SepKey::List3Outer => "list_list_list_outer",
            SepKey::List3Middle => "list_list_list_middle",
            SepKey::List3Item => "list_list_list_item",
            SepKey::ListMapList => "list_map_list",
            SepKey::ListMapEntry => "list_map_entry",
            SepKey::ListMapKv => "list_map_kv",
            SepKey::MapMapKv => "map_map_kv",
            SepKey::MapMapEntry => "map_map_entry",
            SepKey::MapMapInnerKv => "map_map_inner_kv",
            SepKey::MapMapInnerEntry => "map_map_inner_entry",
        }
    }

    /// 从 directive key（PascalCase）反查 SepKey；未知 key = None。
    pub fn from_directive_key(s: &str) -> Option<SepKey> {
        SepKey::ALL.iter().copied().find(|k| k.as_directive_key() == s)
    }

    /// 从 SeparatorsSection 取该 leaf 的当前值。
    pub fn get<'a>(self, sep: &'a SeparatorsSection) -> &'a str {
        match self {
            SepKey::Tuple2 => &sep.tuple2,
            SepKey::Tuple3 => &sep.tuple3,
            SepKey::Tuple4 => &sep.tuple4,
            SepKey::Tuple5 => &sep.tuple5,
            SepKey::Tuple6 => &sep.tuple6,
            SepKey::List => &sep.list,
            SepKey::Set => &sep.set,
            SepKey::StructField => &sep.struct_field,
            SepKey::ListStructList => &sep.list_struct.list,
            SepKey::ListStructField => &sep.list_struct.field,
            SepKey::MapKv => &sep.map.kv,
            SepKey::MapEntry => &sep.map.entry,
            SepKey::ListTuple2Tuple => &sep.list_tuple2.tuple,
            SepKey::ListTuple2List => &sep.list_tuple2.list,
            SepKey::ListTuple3Tuple => &sep.list_tuple3.tuple,
            SepKey::ListTuple3List => &sep.list_tuple3.list,
            SepKey::ListTuple4Tuple => &sep.list_tuple4.tuple,
            SepKey::ListTuple4List => &sep.list_tuple4.list,
            SepKey::ListTuple5Tuple => &sep.list_tuple5.tuple,
            SepKey::ListTuple5List => &sep.list_tuple5.list,
            SepKey::ListTuple6Tuple => &sep.list_tuple6.tuple,
            SepKey::ListTuple6List => &sep.list_tuple6.list,
            SepKey::MapTuple2Kv => &sep.map_tuple2.kv,
            SepKey::MapTuple2Tuple => &sep.map_tuple2.tuple,
            SepKey::MapTuple2Entry => &sep.map_tuple2.entry,
            SepKey::MapTuple3Kv => &sep.map_tuple3.kv,
            SepKey::MapTuple3Tuple => &sep.map_tuple3.tuple,
            SepKey::MapTuple3Entry => &sep.map_tuple3.entry,
            SepKey::MapTuple4Kv => &sep.map_tuple4.kv,
            SepKey::MapTuple4Tuple => &sep.map_tuple4.tuple,
            SepKey::MapTuple4Entry => &sep.map_tuple4.entry,
            SepKey::MapTuple5Kv => &sep.map_tuple5.kv,
            SepKey::MapTuple5Tuple => &sep.map_tuple5.tuple,
            SepKey::MapTuple5Entry => &sep.map_tuple5.entry,
            SepKey::MapTuple6Kv => &sep.map_tuple6.kv,
            SepKey::MapTuple6Tuple => &sep.map_tuple6.tuple,
            SepKey::MapTuple6Entry => &sep.map_tuple6.entry,
            SepKey::MapListKv => &sep.map_list.kv,
            SepKey::MapListItem => &sep.map_list.item,
            SepKey::MapListEntry => &sep.map_list.entry,
            SepKey::ListListList => &sep.list_list.list,
            SepKey::ListListItem => &sep.list_list.item,
            SepKey::List3Outer => &sep.list_list_list.list,
            SepKey::List3Middle => &sep.list_list_list.middle,
            SepKey::List3Item => &sep.list_list_list.item,
            SepKey::ListMapList => &sep.list_map.list,
            SepKey::ListMapEntry => &sep.list_map.entry,
            SepKey::ListMapKv => &sep.list_map.kv,
            SepKey::MapMapKv => &sep.map_map.kv,
            SepKey::MapMapEntry => &sep.map_map.entry,
            SepKey::MapMapInnerKv => &sep.map_map.inner_kv,
            SepKey::MapMapInnerEntry => &sep.map_map.inner_entry,
        }
    }

    /// 写入 SeparatorsSection 的对应 leaf。
    pub fn set(self, sep: &mut SeparatorsSection, v: String) {
        match self {
            SepKey::Tuple2 => sep.tuple2 = v,
            SepKey::Tuple3 => sep.tuple3 = v,
            SepKey::Tuple4 => sep.tuple4 = v,
            SepKey::Tuple5 => sep.tuple5 = v,
            SepKey::Tuple6 => sep.tuple6 = v,
            SepKey::List => sep.list = v,
            SepKey::Set => sep.set = v,
            SepKey::StructField => sep.struct_field = v,
            SepKey::ListStructList => sep.list_struct.list = v,
            SepKey::ListStructField => sep.list_struct.field = v,
            SepKey::MapKv => sep.map.kv = v,
            SepKey::MapEntry => sep.map.entry = v,
            SepKey::ListTuple2Tuple => sep.list_tuple2.tuple = v,
            SepKey::ListTuple2List => sep.list_tuple2.list = v,
            SepKey::ListTuple3Tuple => sep.list_tuple3.tuple = v,
            SepKey::ListTuple3List => sep.list_tuple3.list = v,
            SepKey::ListTuple4Tuple => sep.list_tuple4.tuple = v,
            SepKey::ListTuple4List => sep.list_tuple4.list = v,
            SepKey::ListTuple5Tuple => sep.list_tuple5.tuple = v,
            SepKey::ListTuple5List => sep.list_tuple5.list = v,
            SepKey::ListTuple6Tuple => sep.list_tuple6.tuple = v,
            SepKey::ListTuple6List => sep.list_tuple6.list = v,
            SepKey::MapTuple2Kv => sep.map_tuple2.kv = v,
            SepKey::MapTuple2Tuple => sep.map_tuple2.tuple = v,
            SepKey::MapTuple2Entry => sep.map_tuple2.entry = v,
            SepKey::MapTuple3Kv => sep.map_tuple3.kv = v,
            SepKey::MapTuple3Tuple => sep.map_tuple3.tuple = v,
            SepKey::MapTuple3Entry => sep.map_tuple3.entry = v,
            SepKey::MapTuple4Kv => sep.map_tuple4.kv = v,
            SepKey::MapTuple4Tuple => sep.map_tuple4.tuple = v,
            SepKey::MapTuple4Entry => sep.map_tuple4.entry = v,
            SepKey::MapTuple5Kv => sep.map_tuple5.kv = v,
            SepKey::MapTuple5Tuple => sep.map_tuple5.tuple = v,
            SepKey::MapTuple5Entry => sep.map_tuple5.entry = v,
            SepKey::MapTuple6Kv => sep.map_tuple6.kv = v,
            SepKey::MapTuple6Tuple => sep.map_tuple6.tuple = v,
            SepKey::MapTuple6Entry => sep.map_tuple6.entry = v,
            SepKey::MapListKv => sep.map_list.kv = v,
            SepKey::MapListItem => sep.map_list.item = v,
            SepKey::MapListEntry => sep.map_list.entry = v,
            SepKey::ListListList => sep.list_list.list = v,
            SepKey::ListListItem => sep.list_list.item = v,
            SepKey::List3Outer => sep.list_list_list.list = v,
            SepKey::List3Middle => sep.list_list_list.middle = v,
            SepKey::List3Item => sep.list_list_list.item = v,
            SepKey::ListMapList => sep.list_map.list = v,
            SepKey::ListMapEntry => sep.list_map.entry = v,
            SepKey::ListMapKv => sep.list_map.kv = v,
            SepKey::MapMapKv => sep.map_map.kv = v,
            SepKey::MapMapEntry => sep.map_map.entry = v,
            SepKey::MapMapInnerKv => sep.map_map.inner_kv = v,
            SepKey::MapMapInnerEntry => sep.map_map.inner_entry = v,
        }
    }
}

impl Paradigm {
    /// 该范式实际用到的分隔符清单。Base / Ref 不需要分隔符。
    pub fn sep_keys(&self) -> &'static [SepKey] {
        use SepKey::*;
        match self {
            Paradigm::Base | Paradigm::Ref => &[],
            Paradigm::Tuple2 => &[Tuple2],
            Paradigm::Tuple3 => &[Tuple3],
            Paradigm::Tuple4 => &[Tuple4],
            Paradigm::Tuple5 => &[Tuple5],
            Paradigm::Tuple6 => &[Tuple6],
            Paradigm::List => &[List],
            // 数组与同层 List 共用单元格表示，因此也共用分隔符 key。
            Paradigm::Array => &[List],
            Paradigm::Set => &[Set],
            Paradigm::Map => &[MapKv, MapEntry],
            Paradigm::ListTuple2 => &[ListTuple2Tuple, ListTuple2List],
            Paradigm::ListTuple3 => &[ListTuple3Tuple, ListTuple3List],
            Paradigm::ListTuple4 => &[ListTuple4Tuple, ListTuple4List],
            Paradigm::ListTuple5 => &[ListTuple5Tuple, ListTuple5List],
            Paradigm::ListTuple6 => &[ListTuple6Tuple, ListTuple6List],
            Paradigm::MapTuple2 => &[MapTuple2Kv, MapTuple2Tuple, MapTuple2Entry],
            Paradigm::MapTuple3 => &[MapTuple3Kv, MapTuple3Tuple, MapTuple3Entry],
            Paradigm::MapTuple4 => &[MapTuple4Kv, MapTuple4Tuple, MapTuple4Entry],
            Paradigm::MapTuple5 => &[MapTuple5Kv, MapTuple5Tuple, MapTuple5Entry],
            Paradigm::MapTuple6 => &[MapTuple6Kv, MapTuple6Tuple, MapTuple6Entry],
            Paradigm::MapList => &[MapListKv, MapListItem, MapListEntry],
            Paradigm::ListList => &[ListListList, ListListItem],
            Paradigm::Array2 => &[ListListList, ListListItem],
            Paradigm::ListListList => &[List3Outer, List3Middle, List3Item],
            Paradigm::Array3 => &[List3Outer, List3Middle, List3Item],
            Paradigm::ListMap => &[ListMapList, ListMapEntry, ListMapKv],
            Paradigm::MapMap => &[MapMapKv, MapMapEntry, MapMapInnerKv, MapMapInnerEntry],
        }
    }
}

fn strip_wrapper<'a>(s: &'a str, prefix: &str, suffix: &str) -> Option<&'a str> {
    s.strip_prefix(prefix)?.strip_suffix(suffix)
}

fn split_params(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(s[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(s[start..].trim().to_string());
    parts
}

/// 解析 `@Xxx` 引用名：限定为 Java 类名风格（大写字母开头 + 字母数字下划线）。
fn parse_ref_name(s: &str) -> Option<String> {
    let name = s.trim().strip_prefix('@')?;
    let name = name.trim();
    if name.is_empty() { return None; }
    let mut chars = name.chars();
    let first = chars.next().unwrap();
    if !first.is_ascii_uppercase() { return None; }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') { return None; }
    Some(name.to_string())
}

/// 解析单个参数位：`@Xxx` → Ref，基础类型名 → Base。
fn parse_type_param(s: &str) -> Option<TypeParam> {
    if s.trim().starts_with('@') {
        parse_ref_name(s).map(TypeParam::Ref)
    } else {
        BaseType::from_str(s.trim()).map(TypeParam::Base)
    }
}

/// 三层列表的叶子：基础标量或 @Table / @Enum 引用（Struct 引用由 schema 校验拒绝）。
fn parse_scalar_param(s: &str) -> Option<TypeParam> {
    parse_type_param(s)
}

/// 剥离结尾的 `[]`：返回（去掉后缀的叶子表达式, 层数）。
/// 没有 `[]` 返回 None；超过三层也原样返回层数，由调用方判非法。
fn split_array_suffix(s: &str) -> Option<(&str, usize)> {
    let mut base = s.trim_end();
    let mut dims = 0usize;
    while let Some(stripped) = base.strip_suffix("[]") {
        dims += 1;
        base = stripped.trim_end();
        if dims > 3 { break; }
    }
    if dims == 0 { None } else { Some((base, dims)) }
}

fn parse_type_params(s: &str) -> Option<Vec<TypeParam>> {
    split_params(s).iter().map(|p| parse_type_param(p.trim())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ref_table_or_enum() {
        let t = TblType::parse("@HeroBase").unwrap();
        assert_eq!(t.paradigm, Paradigm::Ref);
        assert_eq!(t.ref_name.as_deref(), Some("HeroBase"));
        assert_eq!(t.to_type_string(), "@HeroBase");

        let t = TblType::parse("@HeroType").unwrap();
        assert_eq!(t.paradigm, Paradigm::Ref);
        assert_eq!(t.ref_name.as_deref(), Some("HeroType"));
    }

    #[test]
    fn date_is_top_level_only_and_maps_to_long() {
        let t = TblType::parse("date").unwrap();
        assert_eq!(t.to_type_string(), "date");
        assert_eq!(t.java_decl(), "long");
        assert_eq!(t.go_decl(), "int64");
        assert_eq!(t.lua_decl(), "number");
        assert!(t.validate_value("1704067200000", &SeparatorsSection::default()).is_none());
        assert!(t.validate_value("2024-01-01 00:00:00", &SeparatorsSection::default()).is_some());

        // 仅允许独立列，不能嵌套进 List / Tuple / Map 参数位。
        assert!(TblType::parse("List<date>").is_none());
        assert!(TblType::parse("Tuple2<int,date>").is_none());
        assert!(TblType::parse("Map<str,date>").is_none());
        assert!(BaseType::all().contains(&BaseType::Date));
        assert!(!BaseType::all_nestable().contains(&BaseType::Date));
    }

    #[test]
    fn ref_must_be_pascal_case() {
        assert!(TblType::parse("@hero").is_none());          // 小写开头
        assert!(TblType::parse("@_Hero").is_none());         // 下划线开头
        assert!(TblType::parse("@1Hero").is_none());         // 数字开头
        assert!(TblType::parse("@Hero-Base").is_none());     // 含非法字符
        assert!(TblType::parse("@").is_none());              // 空名称
    }

    #[test]
    fn ref_nests_in_collections() {
        // S24：引用作为特殊 int 可进入复合类型参数位
        let cases = [
            "List<@Hero>",
            "Set<@Hero>",
            "Map<int,@Hero>",
            "Map<@A,@B>",
            "Tuple2<@Hero,int>",
            "Tuple3<int,@Hero,bool>",
            "Tuple4<@A,@B,@C,@D>",
            "List<Tuple2<int,@Hero>>",
            "List<Tuple3<@A,int,@B>>",
            "Map<int,List<@Hero>>",
            "Map<int,Tuple2<@A,@B>>",
            "Map<@A,List<int>>",
        ];
        for c in cases {
            let t = TblType::parse(c).expect(c);
            assert_eq!(t.to_type_string(), *c, "round-trip {c}");
        }
        // ref 元素出现在 params 中
        let t = TblType::parse("List<@Hero>").unwrap();
        assert_eq!(t.params, vec![TypeParam::Ref("Hero".into())]);
        let t = TblType::parse("Map<int,@Skill>").unwrap();
        assert_eq!(t.params, vec![TypeParam::Base(BaseType::Int), TypeParam::Ref("Skill".into())]);
        // 引用名仍需 PascalCase
        assert!(TblType::parse("List<@hero>").is_none());
        assert!(TblType::parse("Map<int,@Hero-Base>").is_none());
        // 纯 base 复合类型不受影响
        assert_eq!(TblType::parse("Map<str,int>").unwrap().to_type_string(), "Map<str,int>");
    }

    #[test]
    fn ref_collection_value_validates_as_int_list() {
        // List<@Hero> 值 = int id 序列
        let sep = SeparatorsSection::default();
        let t = TblType::parse("List<@Hero>").unwrap();
        assert!(t.validate_value("1001;1002", &sep).is_none());
        assert!(t.validate_value("abc;1002", &sep).is_some());
        assert!(t.validate_value("", &sep).is_none());
        // Map<int,@Hero>：value 位置是 ref id
        let t = TblType::parse("Map<int,@Hero>").unwrap();
        assert!(t.validate_value("1:1001;2:1002", &sep).is_none());
        assert!(t.validate_value("1:abc", &sep).is_some());
        // Tuple2<@Hero,int>：第一元素是 ref id
        let t = TblType::parse("Tuple2<@Hero,int>").unwrap();
        assert!(t.validate_value("1001,3", &sep).is_none());
        assert!(t.validate_value("abc,3", &sep).is_some());
    }

    #[test]
    fn ref_collection_ref_targets_and_elements() {
        let sep = SeparatorsSection::default();
        let t = TblType::parse("Map<int,@Hero>").unwrap();
        assert_eq!(t.ref_targets(), vec!["Hero"]);
        let elems = t.ref_elements("1:1001;2:1002", &sep);
        assert_eq!(elems, vec![("Hero".to_string(), "1001"), ("Hero".to_string(), "1002")]);
        // 顶层 ref
        let t = TblType::parse("@Hero").unwrap();
        assert_eq!(t.ref_targets(), vec!["Hero"]);
        let elems = t.ref_elements("1001", &sep);
        assert_eq!(elems, vec![("Hero".to_string(), "1001")]);
        // List<Tuple2<int,@Hero>> 位置提取
        let t = TblType::parse("List<Tuple2<int,@Hero>>").unwrap();
        assert_eq!(t.ref_targets(), vec!["Hero"]);
        let elems = t.ref_elements("1,1001;2,1002", &sep);
        assert_eq!(elems, vec![("Hero".to_string(), "1001"), ("Hero".to_string(), "1002")]);
    }

    #[test]
    fn ref_value_validates_as_int() {
        let sep = SeparatorsSection::default();
        let t = TblType::parse("@HeroBase").unwrap();
        assert!(t.validate_value("1001", &sep).is_none());
        assert!(t.validate_value("", &sep).is_none()); // 空值合法（视为未引用）
        assert!(t.validate_value("abc", &sep).is_some()); // 非整数非法
    }

    #[test]
    fn txt_value_allows_chinese_punctuation() {
        // txt 列（desc / 文案）= 自由文本，必须允许中文标点 + 全角空格
        let sep = SeparatorsSection::default();
        let t = TblType::parse("txt").unwrap();
        assert!(t.validate_value("步兵基础兵种，克制骑兵", &sep).is_none());
        assert!(t.validate_value("M1：[步兵]", &sep).is_none());
        assert!(t.validate_value("名称、说明、备注", &sep).is_none());
        assert!(t.validate_value("含全角  空格也行", &sep).is_none());
    }

    #[test]
    fn str_allows_most_characters() {
        // str 只拦 5 个 tbl 元字符，其余全放行
        let sep = SeparatorsSection::default();
        let t = TblType::parse("str").unwrap();
        // 空格
        assert!(t.validate_value("fire sword", &sep).is_none());
        assert!(t.validate_value("max hp", &sep).is_none());
        // 中文标点
        assert!(t.validate_value("步兵基础兵种，克制骑兵", &sep).is_none());
        assert!(t.validate_value("名称、说明、备注", &sep).is_none());
        // 结构/特殊字符
        assert!(t.validate_value(r#"{"title":"test"}"#, &sep).is_none());
        assert!(t.validate_value("[1,2,3]", &sep).is_none());
        assert!(t.validate_value("<div>", &sep).is_none());
        assert!(t.validate_value("(key)", &sep).is_none());
        assert!(t.validate_value("@name", &sep).is_none());
        // 分隔符字符
        assert!(t.validate_value("a,b", &sep).is_none());
        assert!(t.validate_value("a;b", &sep).is_none());
        assert!(t.validate_value("a:b", &sep).is_none());
        // 常规 ASCII / 中文
        assert!(t.validate_value("hello_world", &sep).is_none());
        assert!(t.validate_value("v1.2.3", &sep).is_none());
        assert!(t.validate_value("阿尔托利亚", &sep).is_none());
        assert!(t.validate_value("曹操", &sep).is_none());
    }

    #[test]
    fn str_rejects_tbl_metachars() {
        // str 只拦这 5 个 tbl 格式元字符
        let sep = SeparatorsSection::default();
        let t = TblType::parse("str").unwrap();
        assert!(t.validate_value("a\\b", &sep).is_some());
        assert!(t.validate_value("a|b", &sep).is_some());
        assert!(t.validate_value("a\nb", &sep).is_some());
        assert!(t.validate_value("a\rb", &sep).is_some());
        assert!(t.validate_value("a\tb", &sep).is_some());
    }

    #[test]
    fn nested_str_elements_split_naturally() {
        // 嵌套 str 经 split(sep) 拆分后，每个 piece 单独做 5 字符检查。
        // Map<str,int>：key = str
        let sep = SeparatorsSection::default();
        let t = TblType::parse("Map<str,int>").unwrap();
        // 正确：key 不含元字符
        assert!(t.validate_value("hp:100;atk:200", &sep).is_none());
        assert!(t.validate_value("战士:100;法师:200", &sep).is_none());
        // 错误：key 含 |
        assert!(t.validate_value("a|b:100", &sep).is_some());
    }

    #[test]
    fn int_value_still_rejects_chinese_punctuation() {
        let sep = SeparatorsSection::default();
        let t = TblType::parse("int").unwrap();
        assert!(t.validate_value("100", &sep).is_none());
        assert!(t.validate_value("１００", &sep).is_some()); // 全角数字非法（含中文标点检查路径外，由 parse::<i64> 兜底）
    }

    // ---- List<List<T>> ----

    #[test]
    fn list_list_parses_and_roundtrips() {
        let t = TblType::parse("List<List<int>>").unwrap();
        assert_eq!(t.paradigm, Paradigm::ListList);
        assert_eq!(t.params.len(), 1);
        assert!(matches!(t.params[0], TypeParam::Base(BaseType::Int)));
        assert_eq!(t.to_type_string(), "List<List<int>>");

        let r = TblType::parse("List<List<@Hero>>").unwrap();
        assert_eq!(r.paradigm, Paradigm::ListList);
        assert!(matches!(r.params[0], TypeParam::Ref(ref n) if n == "Hero"));
        assert_eq!(r.ref_targets(), vec!["Hero"]);
        assert_eq!(r.to_type_string(), "List<List<@Hero>>");
    }

    #[test]
    fn list_list_rejects_deeper_or_txt() {
        let sep = SeparatorsSection::default();
        assert!(TblType::parse("List<List<txt>>").is_none(), "txt 不能嵌套");
        assert!(TblType::parse("List<List<Tuple2<int,int>>>").is_none(), "暂不支持 List<List<Tuple>>");

        let three = TblType::parse("List<List<List<int>>>").unwrap();
        assert_eq!(three.paradigm, Paradigm::ListListList);
        assert_eq!(three.to_type_string(), "List<List<List<int>>>");
        assert_eq!(three.go_decl(), "[][][]int32");
        assert!(TblType::parse("List<List<List<date>>>").is_some(), "date 可作为三层叶子");
        assert!(TblType::parse("List<List<List<txt>>>").is_none(), "txt 不能作为三层叶子");
        assert!(TblType::parse("List<List<List<@Hero>>>").is_some(), "三层叶子允许 @Table/@Enum 引用");
        assert!(TblType::parse("List<List<List<List<int>>>>").is_none(), "只支持三层");
        assert!(three.validate_value("1,2:3,4;5,6:7,8", &sep).is_none());
        assert!(three.validate_value("1,2:;5,6:7,8", &sep).is_some(), "中层空列表应报错");

        // 单层 List 不能被误解析成 ListList
        let one = TblType::parse("List<int>").unwrap();
        assert_eq!(one.paradigm, Paradigm::List);
    }

    #[test]
    fn list_list_value_validation() {
        let sep = SeparatorsSection::default();
        let t = TblType::parse("List<List<int>>").unwrap();
        // 外层 ;，内层 ,
        assert!(t.validate_value("1,2;3,4", &sep).is_none());
        assert!(t.validate_value("1", &sep).is_none());
        assert!(t.validate_value("1,2;", &sep).is_some(), "空列表");
        assert!(t.validate_value("1,,2", &sep).is_some(), "空元素");
        assert!(t.validate_value("a,b", &sep).is_some(), "元素类型不匹配");

        // 自定义分隔符
        let mut custom = SeparatorsSection::default();
        custom.list_list.list = "|".into();
        custom.list_list.item = ";".into();
        assert!(t.validate_value("1;2|3;4", &custom).is_none());
        assert!(t.validate_value("1,2;3,4", &custom).is_some(), "仍按 , 拆会得到非 int");
    }

    #[test]
    fn list_list_ref_elements() {
        let sep = SeparatorsSection::default();
        let t = TblType::parse("List<List<@Hero>>").unwrap();
        let got = t.ref_elements("1001,1002;2001", &sep);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], ("Hero".to_string(), "1001"));
        assert_eq!(got[2], ("Hero".to_string(), "2001"));
    }

    #[test]
    fn list_list_sep_keys_roundtrip() {
        assert_eq!(SepKey::from_directive_key("List_List.list"), Some(SepKey::ListListList));
        assert_eq!(SepKey::from_directive_key("List_List.item"), Some(SepKey::ListListItem));
        assert_eq!(SepKey::ListListList.as_export_key(), "list_list_list");
        assert_eq!(SepKey::ListListItem.as_export_key(), "list_list_item");
        let mut sep = SeparatorsSection::default();
        assert_eq!(SepKey::ListListList.get(&sep), ";");
        assert_eq!(SepKey::ListListItem.get(&sep), ",");
        SepKey::ListListItem.set(&mut sep, "|".into());
        assert_eq!(sep.list_list.item, "|");
    }

    // ---- List<Map<K,V>> / Map<K,Map<K2,V>> ----

    #[test]
    fn list_map_parses_roundtrips_and_validates() {
        let t = TblType::parse("List<Map<int,str>>").unwrap();
        assert_eq!(t.paradigm, Paradigm::ListMap);
        assert_eq!(t.to_type_string(), "List<Map<int,str>>");
        let sep = SeparatorsSection::default();
        assert!(t.validate_value("1:a,2:b;3:c", &sep).is_none());
        assert!(t.validate_value("1:a;", &sep).is_some(), "空 Map");
        assert!(t.validate_value("1;2", &sep).is_some(), "缺 kv");
        assert!(t.validate_value("x:a", &sep).is_some(), "key 类型不匹配");
        // 自定义分隔符
        let mut custom = SeparatorsSection::default();
        custom.list_map.list = "|".into();
        custom.list_map.entry = ";".into();
        assert!(t.validate_value("1:a;2:b|3:c", &custom).is_none());
        // ref 元素
        let r = TblType::parse("List<Map<@Hero,int>>").unwrap();
        let refs = r.ref_elements("1001:1,1002:2;2001:3", &sep);
        assert_eq!(refs.len(), 3);
        assert_eq!(refs[2], ("Hero".to_string(), "2001"));
    }

    #[test]
    fn map_map_parses_roundtrips_and_validates() {
        let t = TblType::parse("Map<int,Map<str,int>>").unwrap();
        assert_eq!(t.paradigm, Paradigm::MapMap);
        assert_eq!(t.to_type_string(), "Map<int,Map<str,int>>");
        let sep = SeparatorsSection::default();
        assert!(t.validate_value("1:gold=100,exp=10;2:gold=200", &sep).is_none());
        assert!(t.validate_value("1:gold=100;", &sep).is_some(), "空条目");
        assert!(t.validate_value("1:gold", &sep).is_some(), "缺内层 kv");
        assert!(t.validate_value("x:gold=1", &sep).is_some(), "外层 key 类型不匹配");
        let r = TblType::parse("Map<int,Map<str,@Hero>>").unwrap();
        let refs = r.ref_elements("1:a=1001,b=1002;2:c=2001", &sep);
        assert_eq!(refs.len(), 3);
    }

    #[test]
    fn list_map_and_map_map_reject_deeper_nesting() {
        assert!(TblType::parse("List<Map<int,Map<int,int>>>").is_none());
        assert!(TblType::parse("Map<int,Map<int,List<int>>>").is_none());
        assert!(TblType::parse("List<Map<txt,int>>").is_none(), "txt 不能嵌套");
    }

    /// 穷举所有"参数位类型"组合：解析 → 规范化文本 → 示例值 → 值校验。
    #[test]
    fn arrays_parse_decl_and_validate() {
        let sep = SeparatorsSection::default();
        for (src, java, go) in [
            ("int[]", "int[]", "[]int32"),
            ("int[][]", "int[][]", "[][]int32"),
            ("int[][][]", "int[][][]", "[][][]int32"),
            ("str[]", "String[]", "[]string"),
            ("@Hero[]", "int[]", "[]int32"),
        ] {
            let t = TblType::parse(src).unwrap_or_else(|| panic!("parse failed: {src}"));
            assert_eq!(t.to_type_string(), src);
            assert_eq!(t.java_decl(), java, "{src} java");
            assert_eq!(t.go_decl(), go, "{src} go");
            let example = t.example_with_sep(&sep);
            assert!(t.validate_value(&example, &sep).is_none(), "{src} 示例 {example:?} 校验失败");
        }
        // 单元格表示与同层 List 完全一致（示例值逐字相同）。
        for (arr, list) in [
            ("int[]", "List<int>"),
            ("int[][]", "List<List<int>>"),
            ("int[][][]", "List<List<List<int>>>"),
        ] {
            assert_eq!(
                TblType::parse(arr).unwrap().example_with_sep(&sep),
                TblType::parse(list).unwrap().example_with_sep(&sep),
                "{arr} 应复用 {list} 的单元格表示"
            );
        }
        // 分隔符与 List 家族共用。
        assert_eq!(TblType::parse("int[]").unwrap().paradigm.sep_keys(), &[SepKey::List][..]);
        assert_eq!(TblType::parse("int[][]").unwrap().paradigm.sep_keys(), &[SepKey::ListListList, SepKey::ListListItem][..]);
        assert_eq!(TblType::parse("int[][][]").unwrap().paradigm.sep_keys(), &[SepKey::List3Outer, SepKey::List3Middle, SepKey::List3Item][..]);
        // 数组里的引用参与项目级校验。
        let refs = TblType::parse("@Hero[][]").unwrap().ref_elements("1,2;3,4", &sep);
        assert_eq!(refs.len(), 4);
        assert!(refs.iter().all(|(name, _)| name == "Hero"));
        // 拒绝：嵌套容器做叶子、四层、txt；date 只允许三层。
        assert!(TblType::parse("List<int>[]").is_none());
        assert!(TblType::parse("int[][][][]").is_none());
        assert!(TblType::parse("txt[]").is_none());
        assert!(TblType::parse("date[]").is_none());
        assert!(TblType::parse("date[][]").is_none());
        assert!(TblType::parse("date[][][]").is_some());
    }

    #[test]
    fn tuple5_and_tuple6_families_roundtrip() {
        let sep = SeparatorsSection::default();
        for ty in [
            "Tuple5<int,int,int,int,int>",
            "Tuple6<int,int,int,int,int,int>",
            "List<Tuple5<int,int,int,int,int>>",
            "List<Tuple6<int,int,int,int,int,int>>",
            "Map<str,Tuple5<int,int,int,int,int>>",
            "Map<str,Tuple6<int,int,int,int,int,int>>",
        ] {
            let t = TblType::parse(ty).unwrap_or_else(|| panic!("parse failed: {ty}"));
            assert_eq!(t.to_type_string(), ty);
            let example = t.example_with_sep(&sep);
            assert!(t.validate_value(&example, &sep).is_none(), "{ty} 示例 {example:?} 校验失败");
        }
        // 参数个数错误必须拒绝。
        assert!(TblType::parse("Tuple5<int,int,int,int>").is_none());
        assert!(TblType::parse("Tuple6<int,int,int,int,int>").is_none());
    }

    /// 覆盖 List/Set/List<List>/List<Tuple>/Map<List>/List<Map>/Map<Map> 的
    /// 每个参数位（含基础类型与 @Ref、各种 Map key），防止新增范式时漏组合。
    #[test]
    fn all_container_combinations_roundtrip() {
        let sep = SeparatorsSection::default();
        let elems = ["int", "long", "float", "double", "str", "bool", "@E"];
        let keys = ["int", "long", "float", "double", "str"];
        let mut types: Vec<String> = Vec::new();
        for e in elems {
            types.push(format!("List<{e}>"));
            types.push(format!("Set<{e}>"));
            types.push(format!("List<List<{e}>>"));
            types.push(format!("List<Tuple2<{e},{e}>>"));
            types.push(format!("Map<str,List<{e}>>"));
            types.push(format!("List<Map<str,{e}>>"));
            types.push(format!("Map<int,Map<str,{e}>>"));
            // 原生数组：数据表示与同层 List 一致，必须同样能 roundtrip / 校验。
            types.push(format!("{e}[]"));
            types.push(format!("{e}[][]"));
            types.push(format!("{e}[][][]"));
        }
        for k in keys {
            for e in elems {
                types.push(format!("List<Map<{k},{e}>>"));
            }
            for k2 in keys {
                for e in elems {
                    types.push(format!("Map<{k},Map<{k2},{e}>>"));
                }
            }
        }
        types.push("Tuple2<@E,int>".into());
        types.push("Tuple3<int,@E,str>".into());
        types.push("Tuple4<long,float,@E,bool>".into());
        types.push("Tuple5<int,long,float,double,@E>".into());
        types.push("Tuple6<int,long,float,double,str,@E>".into());
        types.push("List<Tuple5<int,int,int,int,int>>".into());
        types.push("List<Tuple6<int,int,int,int,int,int>>".into());
        types.push("Map<str,Tuple5<int,int,int,int,int>>".into());
        types.push("Map<str,Tuple6<int,int,int,int,int,int>>".into());
        types.push("Map<@E,int>".into());
        types.push("Map<int,List<@E>>".into());
        types.push("Map<long,List<bool>>".into());
        types.push("@E[]".into());
        types.push("@E[][]".into());
        types.push("@E[][][]".into());
        // date 沿用“只允许三层复合叶子”的规则。
        types.push("date[][][]".into());

        for ty in types {
            let t = TblType::parse(&ty).unwrap_or_else(|| panic!("parse failed: {ty}"));
            assert_eq!(t.to_type_string(), ty, "roundtrip mismatch");
            let example = t.example_with_sep(&sep);
            assert!(
                t.validate_value(&example, &sep).is_none(),
                "{} 的示例值 {:?} 校验失败: {:?}",
                ty,
                example,
                t.validate_value(&example, &sep)
            );
        }
    }
}
