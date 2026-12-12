# Struct 类型

> **状态：普通 / 嵌套 / JSON Struct 定义、校验、代码生成与 Tauri UI 均已实现。创建 Struct 时选择 flat / JSON 编码，创建后不可切换；`@Struct`、`@JsonStruct`、`List<@Struct>`、`List<@JsonStruct>` 的 schema、值校验与 Java/C#/Go/C++/TS/Lua/GDScript 代码生成已落地。**
> 本文先定 `.tbl` / `.tblschema` / xlsx / manifest 的格式与实施顺序，代码按第 7 节分阶段落地。
>
> 路线固定为：
>
> **普通 Struct → `@Struct` → JSON Struct → `@JsonStruct` → `List<@Struct>` / `List<@JsonStruct>`**

## 1. 目标

给配置列增加一种可复用的值对象：

```text
RewardEntry:
  type    @ItemType
  itemId  @Item
  count   int
```

业务代码可以直接使用：

```text
@RewardEntry
List<@RewardEntry>
```

而不是继续写 `List<List<int>>` 或 `List<Tuple2<...>>`。

Struct 不是表，也不是枚举：

- 没有 `id` 主键；
- 没有数据行；
- 不参与 JSON/XML 的独立节点导出；
- 只作为列类型或其它 Struct 的字段类型存在。

## 2. 术语：表列 vs 结构体字段

这两个概念必须分开，后续规则都按这个边界执行。

| 概念 | 所在位置 | 是否有独立单元格 | 是否有自己的根 codec |
|---|---|---|---|
| **表列 / 常量列** | Table / Constant 声明 | 是 | 是，由被引用 Struct 的 `encoding` 决定 |
| **结构体字段** | Struct 声明 | 否 | 否，编码由父级上下文决定 |
| **Struct 声明** | `.tbl` / `.tblschema` / xlsx sheet | — | 声明 `flat` 或 `json` |

“属性列”这个说法不再使用，统一叫“结构体字段”。

## 3. 类型模型

### 3.1 StructDef

```rust
pub enum StructEncoding {
    Flat,
    Json,
}

pub struct StructField {
    pub name: String,
    pub desc: String,
    pub tbl_type: String,
}

pub struct StructDef {
    pub name: String,
    pub original_name: String,
    pub path: PathBuf,
    pub encoding: StructEncoding,
    pub fields: Vec<StructField>,
    pub original_fields: Vec<StructField>,
    pub dirty: bool,
    pub deleted: bool,
    pub saved: bool,
}
```

`StructDef` 不存 export：

- Struct 本身不导出；
- 表列上的 `export` 决定该列是否导出；
- Struct 字段没有独立的导出开关。

### 3.2 节点种类

新增：

```rust
NodeKind::Struct
NodeBody::Struct(StructDef)
```

`Group` 增加 `structs: Vec<StructDef>`；树、剪贴板、撤销、搜索、复制粘贴、删除、还原都按 `NodeKind::Struct` 接入。

### 3.3 类型解析

类型语法不变：

```text
@RewardEntry
List<@RewardEntry>
@RewardBox
List<@RewardBox>
```

`@X` 仍然解析为 `TblType { paradigm: Ref, ref_name: Some(X) }`。  
新增的是**解析目标种类**：

```rust
pub enum RefKind {
    Table,
    Enum,
    Struct(StructEncoding),
    Missing,
}
```

- Table → 数据层 int id；
- Enum → 生成枚举类型，数据层 int id；
- Struct → 生成 Struct 类；
- 引用解析、依赖图、删除保护、代码生成都必须知道 `RefKind`。

不增加 `Json<...>` 类型包装，也不要求 `@jsonXX` 前缀。  
`encoding` 属于 Struct 声明；`@RewardBox` 指向 `encoding=json` 的 Struct 时，它就是 JSON 结构体引用。

## 4. TBL 格式规范

### 4.1 Struct `.tbl`（普通 / flat）

```text
#!tbl v3
#mode struct
#encoding flat
---
@field type
  desc:奖励类型
  type:@ItemType
@field itemId
  desc:道具 ID
  type:@Item
@field count
  desc:数量
  type:int
```

规则：

- 只允许 v3；v2 不支持 Struct；
- `#encoding` 可省略，缺省 `flat`；
- 字段块沿用 `@field`，只认 `desc` / `type`；
- 不认 `export` / `name` / `@aux`；
- 没有 `[id]` 数据块；
- Struct 名 = 文件名，PascalCase；
- 允许的字段类型：
  - `int` / `long` / `date` / `float` / `double` / `bool`
  - `str`（值不能包含当前 flat 字段 / 元素分隔符）
  - `@Enum`
  - `@Table`
- 普通 Struct 不支持 `txt`（需要自由文本请用 JSON Struct）；
- 禁止 `List` / `Map` / `Tuple` / `@Struct` 字段；
- 字段名与 Table 列名 / Constant 属性名同规则：小写字母开头，只含小写字母、数字、下划线，且不能是 Java / Go / Lua 关键字；
- 字段名在 Struct 内唯一；
- 不要求 `id` 字段；
- `encoding` 在创建 Struct 时确定（UI：右键 → 新建 → `Struct（flat）` / `Struct（JSON）`），之后不允许切换。

示例：

```text
#!tbl v3
#mode struct
#encoding flat
---
@field type
  desc:奖励类型
  type:@ItemType
@field itemId
  desc:道具 ID
  type:@Item
@field count
  desc:数量
  type:int
```

### 4.2 Struct `.tbl`（JSON）

```text
#!tbl v3
#mode struct
#encoding json
---
@field entries
  desc:奖励条目
  type:List<@RewardEntry>
@field weight
  desc:权重
  type:int
```

规则：

- `encoding=json` 时字段可以是：
  - 标量 / `@Enum` / `@Table`
  - `@FlatStruct`
  - `@JsonStruct`
  - `List<@FlatStruct>` / `List<@JsonStruct>`
  - `Map<K,@FlatStruct>` / `Map<K,@JsonStruct>`
- `json` Struct 可以包含 flat Struct 字段；flat Struct 不能包含 json Struct 字段；
- `json` Struct 字段支持 `str` / `txt`（由 JSON 编码处理）；
- 禁止递归引用（`A → B → A`）；
- 嵌套深度上限为 3；
- JSON Struct 内的 flat Struct 字段在数据里编码为 JSON 对象，不编码成 flat 字符串。

### 4.3 Table / Constant 引用

Table 的 `@field` 仍使用现有格式，只扩类型：

```text
@field rewards
  desc:奖励
  export:cs
  type:List<@RewardEntry>
```

允许的表列形态：

| 表列类型 | 说明 |
|---|---|
| `@FlatStruct` | flat 对象 |
| `List<@FlatStruct>` | flat 列表 |
| `@JsonStruct` | JSON 对象 |
| `List<@JsonStruct>` | JSON 数组 |

表列不允许：

```text
Map<int,@Struct>
Tuple2<@Struct,...>
List<List<@Struct>>
```

表列的结构体种类由 Struct 声明的 `encoding` 决定，不需要在列上再写 codec。

Constant 字段同样允许 `@Struct` / `List<@Struct>`，但 Constant 的 `value` 是一个独立单元格，使用同一套根编码规则。

### 4.4 `.tblschema`

Struct 段：

```text
[hero/RewardEntry] struct flat
type   | @ItemType | 奖励类型
itemId | @Item     | 道具 ID
count  | int       | 数量
```

或：

```text
[hero/RewardBox] struct json
entries | List<@RewardEntry> | 奖励条目
weight  | int                | 权重
```

规则：

- section 头为 `[group/Name] struct flat` 或 `[group/Name] struct json`；
- 字段行格式为 `name | type | desc`，没有 export 列；
- 模板实例化时写入 `StructDef.fields`；
- 不带 `# @preset`；
- 同一组内 Struct 与 Table / Constant / Enum 共用节点命名空间。

### 4.5 `project.tblmanifest`

Struct 只登记节点索引与编码，不登记字段：

```text
[hero/RewardEntry] struct flat
[hero/RewardBox] struct json
```

- manifest 不写 Struct 字段行（与 Table / Constant / Enum 一致，结构由数据文件 / 工作簿提供）；
- `# @display` / `# @rule` 不适用于 Struct，解析阶段遇到直接报错；
- 同组 storage 一致性校验同样覆盖 Struct。

### 4.6 xlsx 组

Struct 在 xlsx 组里是一张 sheet，结构真相源是 sheet 表头。

建议布局：

```text
A1: @struct
B1: flat 或 json

第 2 行：name | type | desc
第 3 行起：字段定义（name | type | desc）
```

示例：

| A | B | C |
|---|---|---|
| `@struct` | `flat` | |
| `name` | `type` | `desc` |
| `kind_type` | `@ItemType` | 奖励类型 |
| `item_id` | `@Item` | 道具 ID |
| `count` | `int` | 数量 |

规则：

- `A1 == "@struct"` 时识别为 Struct sheet；
- `B1` 为 `flat` / `json`，缺省/空 = `flat`；
- 第 2 行固定 `name | type | desc`，字段从第 3 行开始；
- 表头文本只用于展示，解析按列位置；
- 不写数据行；
- `excel export` 要写出 Struct sheet；
- `excel import` 对已有 Struct 只更新字段结构，不新增 / 删除 Struct 节点；
- 私有 sheet 与现有规则一致：认不出的 sheet 原样保留。

## 5. 数据编码

### 5.1 根编码选择

Struct 声明决定根 codec：

| 列类型 | 编码 |
|---|---|
| `@FlatStruct` | flat：字段用 `Struct.field` 分隔 |
| `List<@FlatStruct>` | flat：元素用 `List_Struct.list`，字段用 `List_Struct.field` |
| `@JsonStruct` | JSON object |
| `List<@JsonStruct>` | JSON array |

JSON codec 下，`List` 始终映射为 JSON array，不使用 flat 分隔符；flat codec 下才使用对应的 `List_Struct.*` / `Struct.field`。

### 5.2 Flat 值

直接值：

```text
1,1001,100
```

列表：

```text
1,1001,100;2,1002,50
```

含 `str` 字段时（`Entry { id:int, label:str }`）：

```text
1,aaa;2,bbb
```

规则：

- 字段按 Struct 定义顺序位置编码；
- 每个元素字段数必须精确匹配；
- 数值字段空值非法；
- `str` 字段可以正常使用，例如 `1,aaa;2,bbb`；但值本身不能包含 `Struct.field` / `List_Struct.list` / `List_Struct.field`，否则会破坏字段 / 元素拆分；
- 普通 Struct 不支持 `txt`；需要自由文本（含分隔符 / 换行）请用 JSON Struct；
- 直接 `@FlatStruct` 与 `List<@FlatStruct>` 都允许数值 / `str` / 枚举 / 表引用字段；
- 数组元素不能为空。

### 5.3 JSON 值

直接值：

```json
{"type":1,"itemId":1001,"count":100}
```

列表：

```json
[
  {"type":1,"itemId":1001,"count":100},
  {"type":2,"itemId":1002,"count":50}
]
```

规则：

- 使用标准 JSON，不使用 `{k:v,{k:v}}` 或 `{},{}` 这类自定义语法；
- 字段名必须与 Struct 字段完全一致；
- 缺字段、未知字段、类型错误都报错；
- flat Struct 作为 JSON 字段时编码为 JSON 对象；
- `Map<int,@Struct>` 在 JSON 中编码为 JSON object，key 为字符串，生成代码转回 int；顺序不保证；
- 需要顺序时使用 `List<@Struct>` 或带 key 字段的列表。

## 6. 分隔符与校验

### 6.1 Flat List 的硬性约束

`List<@FlatStruct>` 使用独立分隔符键：

```text
Struct.field      = ","   # 直接 @Struct 的字段分隔符
List_Struct.list  = ";"   # List<@Struct> 的元素分隔符
List_Struct.field = ","   # List<@Struct> 元素内的字段分隔符
```

对应 `SepKey`：

```text
StructField       / struct_field
ListStructList    / list_struct_list
ListStructField   / list_struct_field
```

必须满足：

- `List_Struct.list != List_Struct.field`；
- 两个分隔符不能互为前缀 / 包含关系；
- 字段可以是数值 / `str` / 枚举 / 表引用（`txt` 不支持）；
- `List_Struct.list` / `List_Struct.field` 不能出现在 `str` 值里（数值天然满足）。

冲突时报 schema 错误：

```text
List<@RewardEntry> 的元素分隔符 ',' 与列表内结构体字段分隔符 ',' 冲突，
无法区分元素边界；请修改 List_Struct.list 或 List_Struct.field，或改用 JSON Struct。
```

不自动切换 codec，不自动改分隔符。

### 6.2 引用检查

- `@X` 解析时区分 Table / Enum / Struct；
- Table 列不能引用 Constant；Struct 字段引用 Table / Enum 时正常计入依赖；
- 删除被 Struct 字段引用的 Table / Enum / Struct 时要报错；
- 依赖图要增加 Struct 节点与 `@Struct` 边；
- `RefIndex` 的引用存在性校验覆盖 Struct 字段里的 `@Table` / `@Enum`。

### 6.3 方向规则

```text
JSON Struct 可以包含 Flat Struct
Flat Struct 不能包含 JSON Struct
JSON Struct 可以包含 JSON Struct，但禁止递归
Flat Struct 只能包含标量 / 枚举 / 表引用
```

### 6.4 GUI 创建、编辑与保存

- Group 右键 → 新建：
  - `Struct（flat）`
  - `Struct（JSON）`
- `encoding` 只在这里确定；创建后没有切换入口，`set_struct` 也会拒绝修改 encoding。
- Struct 选中后使用网格编辑：`name` / `type` / `desc` 三列，类型列打开类型选择器。
- flat Struct 的类型选择器只展示：
  - 基础类型：`int` / `long` / `date` / `float` / `double` / `str` / `bool`；
  - 引用类型：Table / Enum；
  - 不展示 `txt`、Tuple / List / Map / Set、Struct 引用。
- JSON Struct 的类型选择器不额外限制（含 `str` / `txt`、复合类型与 Struct 引用）。
- Struct 字段名按 Table 列 / Constant 属性名规则校验；错误会标在网格对应格并阻断保存。
- 表列 `@Struct` / `@JsonStruct` / `List<@Struct>` / `List<@JsonStruct>` 的值是结构体原文，不是 int id；GUI 中按原始文本编辑，不打开引用选择器。
- 保存前全量重校验覆盖 Struct；非法字段类型或关键字字段名会进入问题面板，保存返回失败。

## 7. 实施路线

### Phase 1：普通 Struct 定义

- `StructDef` / `StructField` / `StructEncoding` / `NodeKind::Struct` / `NodeBody::Struct`
- `Group.structs`
- `.tbl` `#mode struct` + `#encoding flat`
- `TblFile::Struct` 解析 / 序列化
- `project.tblmanifest` 节点登记
- `.tblschema` Struct 段
- xlsx Struct sheet 读写
- 项目加载 / 保存 / 脏状态 / 删除 / 还原
- 树、CLI `schema add-struct` / `delete-node`、复制粘贴
- Struct 字段校验

### Phase 2：`@Struct`

- `RefKind` / Struct 索引
- Table / Constant 列引用 `@Struct`
- flat 数据编解码 `@Struct`
- 校验、依赖图、引用存在性
- JSON / XML / BIN 导出：Struct 值先按原始字符串输出
- 代码生成：Java / C# 接入；再补 Go / C++ / TS / Lua / GDScript
- UI 类型选择器、引用选择器、Struct 列展示

### Phase 3：JSON Struct 定义

- `#encoding json`
- JSON Struct 字段允许 `@Struct` / `List` / `Map`
- 方向规则与递归检测
- JSON codec 的 schema 校验
- flat / JSON 错误路径

### Phase 4：`@JsonStruct`

- Table / Constant 列引用 `@JsonStruct`
- JSON object 解析 / 校验
- JSON 代码生成 `fromJson`
- 导出管线接入

### Phase 5：列表

- `List<@FlatStruct>`：`List_Struct.list` + `List_Struct.field`，分隔符冲突校验，数值-only 限制
- `List<@JsonStruct>`：标准 JSON array
- 代码生成：flat list 与 JSON array 两条路径
- 表格 / Excel 展示与校验

## 8. 代码触点

| 文件 | 改动 |
|---|---|
| `crates/core/src/model.rs` | `StructDef` / `StructField` / `NodeKind` / `NodeBody` / `Group.structs` |
| `crates/core/src/schema_model.rs` | `SchemaMode::Struct` / `SchemaSection` |
| `crates/core/src/types.rs` | `RefKind`、Struct 引用解析、类型声明上下文 |
| `crates/core/src/tbl.rs` | `TblFile::Struct`、`#mode struct`、`#encoding` |
| `crates/core/src/tblschema.rs` | Struct section / 字段行 / 预设禁止 |
| `crates/core/src/schema_grammar.rs` | section 头 `struct flat|json` |
| `crates/core/src/manifest.rs` | Struct 节点登记、禁止字段行/规则 |
| `crates/core/src/schema_projection.rs` | groups ↔ schema 投影 |
| `crates/core/src/project.rs` | `.tbl` / xlsx 加载与保存 |
| `crates/core/src/excel.rs` | Struct sheet 读写、导出/导入 |
| `crates/core/src/validate.rs` | Struct 字段、引用、列值校验 |
| `crates/core/src/dep_graph.rs` | Struct 依赖边 |
| `crates/core/src/ops.rs` | 新建/删除/复制/粘贴/保存/撤销 |
| `crates/core/src/search.rs` | Struct 节点搜索 |
| `crates/core/src/export/*` | Java/C#/Go/C++/TS/Lua/GDScript 类型与解析 |
| `crates/app-cli` | `schema add-struct`、节点列表/校验 |
| `crates/app-tauri` | 树、编辑器、Ribbon、类型选择器 |

## 9. 测试与验收

至少覆盖：

- `.tbl` flat / JSON Struct 往返；
- `#encoding` 缺省 / 非法值报错；
- `.tblschema` Struct 段往返；
- manifest 节点登记、无字段行；
- xlsx Struct sheet 往返；
- `@FlatStruct` 直接值 / `List<@FlatStruct>`；
- `@JsonStruct` 直接值 / `List<@JsonStruct>`；
- flat list 分隔符冲突报错；
- flat list 中 `str` 值不含分隔符可正常通过；含分隔符或 `txt` 报错；
- JSON Struct 缺字段 / 未知字段 / 类型错误；
- flat 包含 JSON 报错；JSON 包含 flat 合法；
- 递归引用报错；
- 删除被引用节点报错；
- Java / C# 代码生成与解析；
- CLI / GUI 新建、编辑、保存、还原、复制粘贴；
- GUI 创建时选择 flat / JSON，创建后不能切换；
- flat 类型选择器不出现复合类型 / str / txt / Struct 引用；
- flat 字段填复合类型或语言关键字时标红并阻断保存；
- Struct 列宽等视图状态可持久化。

## 10. 暂不做

- `Map<int,@FlatStruct>` 作为表列；
- `Tuple` / 嵌套 List 作为 Struct 表列；
- 自定义 `{k:v,{k:v}}` 或 `{},{}` 语法；
- 根据 Struct 形状自动切换 codec；
- 旧数据兼容 / 自动迁移；
- Struct 的 `# @display` / `# @rule`。
