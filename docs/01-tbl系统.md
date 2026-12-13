# tbl 系统

本文档定义 .tbl / .tblschema 文件的全部规则：文件结构、表头、类型范式、命名约束、值验证。所有面向 tbl 系统的硬性规则都在这一篇——其它文档不再重复，只做引用。

> 组还有另一种后端：**工作簿组**（一组一个 `.xlsx`，节点 = sheet，结构仍来自 `project.tblmanifest`）。
> 它的数据形态、加载/保存规则见 @02.26.8，本文档只管 `.tbl` / `.tblschema`。

## 1. 设计原则

| 原则 | 说明 |
|------|------|
| 文本化 | 纯文本格式，Git 可 diff/merge |
| 行稳定 | 一行一条记录，增删改只影响对应行 |
| 自描述 | 文件头自带 schema 信息 |
| 类型内置 | 类型范式在工具里固定，配置只管分隔符；升级走工具新版本 |
| 引用平级 | `@Xxx` 与 `int / List<P> / Tuple2<P,P>` 在 schema 层同级；可作独立列，也可作为「特殊 int」进入复合类型参数位（@S24） |
| 跨平台一致 | 同一份 .tbl 同时供 Java / Go / Lua 使用，零运行时分歧 |

## 2. 文件分三类

| 扩展名 | 内容 | 一文件存几张表 | 用途 |
|--------|------|-----------|------|
| `.tbl` | 结构 + 数据 | 一张 | 运行时数据源；策划日常编辑的对象 |
| `.tblschema` | 结构 + 可选预设数据 | 多张 | 模板：新建项目、迁移、合并、生成测试数据 |
| `project.tblmanifest` | 项目身份 + 节点索引 + storage + 规则 / display | 整个项目 | 运行时清单；不承载字段与数据 |

`.tbl` 由 `#mode` 决定具体子类（table / constant / enum，@4 详述）。`.tblschema` 是**模板**，可以带 `# @preset` 数据；项目运行时只保留 `project.tblmanifest` 和各自的数据文件，不保留完整模板（@11）。

## 3. Full .tblschema demo

```
#!tblschema v1

# Table：英雄基础表，主键 id 必须是第一列
[hero/HeroBase] table
id     | int       | cs | 英雄ID
name   | txt       | cs | 名称
hp     | int       | s  | 血量（仅服务端用）
type   | @HeroType | cs | 引用枚举：英雄类型
boss   | @HeroBase | cs | 引用同张表：克星
skills | List<int> | cs | 技能 id 列表
atk_def| Tuple2<int,int> | cs | 攻防双数
buffs  | Map<str,int> | cs | buff 名 → 数值

# Constant：全局常量，每行一个常量
[global/GlobalConst] constant
max_level   | int             | cs | 等级上限
start_pos   | Tuple2<int,int> | cs | 出生坐标
gm_password | txt             | s  | GM 密码（仅服务端）

# Enum：英雄类型枚举，三列固定 id|name|desc
[hero/HeroType] enum
1 | WARRIOR | 战士
2 | MAGE    | 法师
3 | ARCHER  | 弓手
```

读完这份 demo，你已经看过了 tbl 系统几乎所有结构元素：三种 mode、引用类型、嵌套类型、导出标记缩写、固定列约束。下面把每一块拆开来讲。

## 4. 四种 .tbl 模式

### 4.1 Table 模式

```
#!tbl v2
#mode table
#desc 英雄ID|名称|血量|英雄类型|技能组
#export 前后端|前后端|服务器|前后端|前后端
#type int|txt|int|@HeroType|List<int>
#field id|name|hp|type|skills
---
1001|战士|100|1|1;2;3
1002|法师|80|2|4;5
1003|弓手|90|3|6;7;8
```

- 表头四行**必须按顺序** `#desc → #export → #type → #field`（与 UI 表头从上到下一致）
- 第一列字段名固定为 `id`（int），不可改名、不可删除、不可移动
- 数据行从 `---` 之后开始，每行一条记录

### 4.2 Constant 模式

```
#!tbl v2
#mode constant
---
max_level  |int            |100  |   |最大等级
start_pos  |Tuple2<int,int>|5,10 |   |出生坐标
gm_password|str            |xxx  |s  |GM密码
```

- 没有 `#desc / #type / #export / #field` 头——5 列固定为 `name | type | value | export | desc`
- `export` 列留空 = 默认 `cs`（前后端）
- 允许 `@Xxx` 引用类型（默认开启；通过 `[ui] constant_ref_allowed = false` 可全局关闭，关闭后已存在的引用列报 schema 错误）

### 4.3 Enum 模式

```
#!tbl v2
#mode enum
---
1|WARRIOR|战士
2|MAGE|法师
3|ARCHER|弓手
```

- 三列固定 `id | name | desc`，**不需要** `#desc / #type / #export / #field` 头
- 枚举内容**写死在生成代码里**，不参与 JSON/XML 数据导出
- 加载时不需要数据来源——Java 反射用 enum 常量、Go 用 typed int + 包级常量、Lua 用 name→id table

### 4.4 Struct 模式

```text
#!tbl v3
#mode struct
#encoding flat
---
@field kind_type
  desc:奖励类型
  type:@HeroBase
@field count
  desc:数量
  type:int
```

- 只允许 v3；
- `#encoding` 取 `flat` / `json`，缺省 `flat`；
- 只有 `@field` 字段定义，没有数据行；
- Struct 作为独立节点参与 manifest 索引，字段结构由 `.tbl` / xlsx Struct sheet 提供；
- 字段类型与组合规则见 @21。

### 4.5 模式速览对照

| 维度 | Table | Constant | Enum | Struct |
|------|-------|----------|------|--------|
| 表头行 | 4 行（desc/export/type/field） | 0 行（5 列固定语义） | 0 行（3 列固定语义） | 无数据行；`@field` 定义 |
| 主键 | 第一列必须是 `id: int` | 无（每行一个 name） | 第一列 `id: int+`（不为 0） | 无 |
| 引用 `@Xxx` | 允许 | 允许（默认开；`[ui] constant_ref_allowed` 关） | 不适用 | 字段可引用 Table / Enum |
| 数据导出 | JSON / XML | JSON / XML | 不导出（写入代码） | 由使用它的列导出 |
| 跨平台代码 | Tpl 类（一行一实例） | Tpl 类（每行一字段） | enum / typed int / table | Struct 类 |

### 4.6 V3 格式（Table 新默认）

从 v3 起，**Table 模式**使用逐字段 `key:value` 的块式布局，取代 v2 的 CSV 行列式。新建 Table 默认写 v3（`DEFAULT_TBL_VERSION = V3`）；读取时按首行 `#!tbl v2` / `#!tbl v3` 自动选择编解码器，旧 v2 文件完全兼容。

```
#!tbl v3
#mode table
---
@field id
  export:cs
  type:int
@field name
  desc:英雄名
  export:cs
  type:str
@field hp
  desc:血量
  export:s
  type:int

[1001]
  name:战士
  hp:100
[1002]
  name:法师
  hp:80
```

**布局规则**：

| 元素 | 语法 | 说明 |
|------|------|------|
| 版本头 | `#!tbl v3` | 第一行；`#mode table` 保留 |
| 分隔 | `---` | 其后的旧四行表头（`#desc/#export/#type/#field`）被忽略，可省略 |
| 字段定义 | `@field <name>` 起块 | 块内缩进 2 空格属性行：`desc:`（可省略）/ `export:`（必写）/ `type:`（必写） |
| 记录 | `[<id>]` 起块 | 块内缩进 2 空格 `字段名:值`；只写非空单元格，空单元格省略 |
| id 字段 | 缺省自动补 | 若没定义 `@field id`，解析时自动在首位插入 `id | int | cs` |

**优点**：

- **列名寻址**——每个单元格带字段名，列增删/调序不再依赖管道列对齐，diff 更清晰
- **增量可读**——空单元格直接省略，文件更紧凑
- **保留 v2 头**——`#desc/#export/#type/#field` 四行即便存在也会被忽略，v2→v3 迁移无感知

**适用范围**：v3 仅用于 Table 模式。**Constant / Enum 保持 v2 CSV 布局**（`name|type|value|export|desc` / `id|name|desc`），二者不参与 `@field` 块式改造。

## 5. 头部指令与表头规则

### 5.1 指令汇总

| 指令 | 含义 | 出现于 |
|------|------|--------|
| `#!tbl v2` | 格式版本标识（旧 CSV 布局），必须第一行 | 所有 .tbl |
| `#!tbl v3` | 格式版本标识（Table 新默认，块式布局），必须第一行 | 所有 .tbl |
| `#mode` | `table / constant / enum` | 所有 .tbl |
| `#desc` | 字段中文描述（v3 Table 中忽略，见 §4.5） | 仅 table |
| `#export` | 导出标记（v3 Table 中忽略） | 仅 table |
| `#type` | 字段 [TblFieldType](#7-tblfieldtype-类型系统)（v3 Table 中忽略） | 仅 table |
| `#field` | 字段名 snake_case（v3 Table 中忽略） | 仅 table |
| `---` | 头部与数据分隔符 | 所有 .tbl |

### 5.2 主键约束

- **Table**：第一列固定为 `id`（int），不可改名/移动/删除；id 必须是**正整数且不为 0**（0 保留给「未设置」语义，与枚举一致），同表内不能重复，整行为空的占位行除外
- **Constant**：无主键概念，但 name 列在同表内不重复
- **Enum**：第一列 id 必须是**正整数且不为 0**（0 保留给「未设置」语义）；id 在同枚举内不重复。
  **不要求连续**：`1, 2, 3, 10, 11, 22` 是合法的。会增长的枚举建议按号段预留（@8.11 的 `range` 规则可以钉住号段），已废弃的 id 不要复用

### 5.3 导出标记

**磁盘上只写短码。** `.tbl` 与 `.tblschema` 的 `export` 位置一律是这四选一（留空 = `cs`）：

| 短码 | 含义 | UI / Excel 里显示 |
|------|------|------------------|
| `cs`（或留空） | 双端导出（默认） | 前后端 |
| `c` | 仅客户端 | 客户端 |
| `s` | 仅服务端 | 服务器 |
| `-` | 跳过该字段（纯注释） | 不导出 |
| `d` | 双端异构；类型单元格 `client::server`，空侧不导出 | 见 @22 |

读到短码以外的任何值（包括上面那列中文）**报错并指出位置**（行号 / 列 / 字段名），
不静默兜底成默认值——见 CLAUDE.md「数据格式：不做旧数据兼容」。

实现上分成两个入口，**不要合并**：

- `Export::parse_code` —— 严格，只认短码 + 空串。`.tbl` / `.tblschema` 的解析走它。
- `Export::from_input` —— 宽松，短码 + 中文。**只给「人给的输入」**：表头单元格编辑、
  剪贴板粘贴、以及 Excel 同步回读（策划在 Excel 里看到的就是中文）。

### 5.4 文件名与配置项名

`.tbl` 文件名（去扩展名后）即配置项名，**必须遵循 Java 类名规则**（PascalCase，详见 @8.1）。同一项目跨组不能重名（忽略大小写）。

### 5.5 表头与列的可编辑性

UI 中表头单元格的可编辑性，按 mode 与位置严格区分。**只读单元格**渲染时背景置灰、不响应双击/单击编辑。

**Table 模式**

| 行 \\ 列 | id 列（首列） | 其它列 |
|----------|--------------|--------|
| desc | 可编辑 | 可编辑 |
| type | 只读（固定 `int`） | 可编辑 |
| export | 只读（固定 `cs`） | 可编辑 |
| field | 只读（固定 `id`） | 可编辑 |

id 列整列不可删除、不可移动、不可改名（仅 desc 行允许编辑中文描述）。其它列允许左右插入、删除、重命名。

**Constant 模式**

5 列固定表头 `name | type | value | export | desc`，全部只读，不可编辑、不可删除、不可移动。每行的数据（name/type/value/export/desc）才是用户编辑对象。

**Enum 模式**

3 列固定表头 `id | name | desc`，全部只读，不可编辑、不可删除、不可移动。

**视觉规则**

- 只读表头单元格：明显深一档的灰底 + 半灰文字（区别于普通表头的浅灰底 + 黑字）
- 鼠标悬停时不出现 hover 高亮
- 不响应双击/单击编辑
- 右键菜单中"删除列/重命名列"项对只读列禁用

## 6. 数据行规则

| 规则 | v2（CSV） | v3（块式，仅 Table） |
|------|-----------|---------------------|
| 字段分隔 | 总是 `\|` | 每条 `字段名:值` 独占一行，缩进 2 空格 |
| 记录起始 | — | `[<id>]` 起块 |
| 复合类型分隔 | 由 `[separators]` 配置（详见 @7.4） | 同 v2（值内部仍是分隔符语法） |
| 字符串中的竖线 | 转义为 `\|`（列分隔符） | 不转义，原样写（v3 用 `字段名:值`，竖线是普通字符） |
| 字符串中的换行 | 转义为 `\\n` | 同 v2 |
| 空值 | 写空字符串（`a\|\|c`），含义见 @8.4 | **省略该 `字段名:值` 行** |
| 连续分隔符 | **禁止**（`1;;3` 表示有空元素，验证拒绝） | 同 v2（值内部） |
| 中文标点 | 按列类型分流，详见 @8.3.1 | 同 v2 |
| 行尾颜色标记 | 详见 @9 | 同 v2（行尾追加 ` #@c:RRGGBB`） |

### 6.1 普通列 `@aux`（非 tablet 规范列）

xlsx 组里策划新增的列可能不符合 tablet 的字段名 / 类型 / export 规则；这些列以 **普通列**
存在：保留、可展示可编辑、保存时原样写回，但**不参与校验 / 引用 / 导出 / 代码生成**。

`.tbl` 组用 `@aux` 块承载同样的列（放在记录之前，和 `@field` 同级）：

```text
@aux aux_1
  name:策划备注        # 原始表头，可以不是合法字段名
  desc:内部备注
  export:随便          # 原始 export 文本，可以非法
  type:任意类型        # 原始类型文本，可以非法

[1001]
  name:亚瑟
  aux_1:保留 | 原样
```

- `@aux <key>` 的 key 是内部唯一键（Tauri 自动生成 `aux_1` / `aux_2`），记录行用这个 key；
- `name` 是展示 / 写回 Excel 的原始表头；`type`、`export` 原样保存，不校验；
- 普通列**不能**作为 id、引用目标、被引用展示列，也不能被规则引用；
- 普通列的表头四行都按**纯文本**编辑（不弹类型 / 导出选择器）；
- 右键「转为 TBL 列」：**表头名必须合法且不重名**，否则阻断并提示建议名；
  合法值保留；类型不合法或为空 → `str`，export 不合法或为空 → `cs`（前后端），
  随后表头恢复为类型 / 导出选择器，开始参与校验 / 引用 / 导出；
- 把普通列的表头 / 类型 / export 改成合法值后，Tauri 也会自动升级为 TBL 列（`@field`）
  （背景色消失）；反向改坏则降级回 `@aux`；
- 旧数据不需要迁移：没有 `@aux` 块的文件行为不变。

## 7. TblFieldType 类型系统

`FieldDef.tbl_type` / `ConstEntry.tbl_type` 存的字符串都叫 **TblFieldType**，对应 Rust 内部 `tablet_core::types::TblType`：

```
TblFieldType ::= 范式
范式         ::= Base | Tuple2..6 | List | Set | Map
                | ListTuple2..6 | MapTuple2..6 | MapList
                | ListList | ListListList | ListMap | MapMap
                | Array(T[]) | Array2(T[][]) | Array3(T[][][])
                | Ref(@Xxx)
```

UI 类型选择器分 [数据类型] / [引用类型] 两个 tab，但只是用户视角的业务分组——schema 层、序列化、代码生成对所有 variant 一视同仁。

### 7.1 基础类型（8 个）

| 类型 | 说明 | Java | Go | Lua |
|------|------|------|----|-----|
| int | 32 位整数 | int | int32 | number |
| long | 64 位整数 | long | int64 | number |
| date | 日期时间（Unix 毫秒时间戳，底层 long；仅独立列） | long | int64 | number |
| float | 单精度浮点 | float | float32 | number |
| double | 双精度浮点 | double | float64 | number |
| str | 简单标识符（属性名、技能名、枚举值） | String | string | string |
| bool | 布尔 | boolean | bool | boolean |
| txt | 自由文本（描述、文案、JSON、HTML） | String | string | string |

`date` 的值是 **Unix 毫秒时间戳**（如 `1704067200000` = 2024-01-01 00:00:00 UTC），
存储、校验和代码生成都按 `long` 处理；只有 UI 展示 / 编辑与 Excel 导出会把它转成人可读的日期。
`date` 和 `txt` 一样**只能独立成列**，不能进入 `List<>` / `Map<>` / `Tuple*` 的参数位。

**`str` vs `txt`**：

| 维度 | `str` | `txt` |
|------|-------|-------|
| 语义 | 简单标识符（如 property name） | 自由文本（如 desc / 文案 / JSON） |
| 可嵌套 | ✅ `List<str>` `Map<str,_>` `Tuple2<str,_>` 等 | ❌ 仅独立列 |
| 含 `\|` / `\n` / `\t` | ❌ 不允许 | ✅ 自动转义 |
| 含 `;` `,` `:` （分隔符） | ❌ 不允许（会破坏 split） | ✅ 允许（独立列不 split） |
| 含中文标点 | ❌ 拦截 | ✅ 允许 |
| 存储编码 | 不转义（Atom 路径） | 反斜杠转义（Text 路径） |
| 代码生成 | `string` / `String` | `string` / `String`（同 `str`） |

> 设计理由：`str` = 程序标识符（Java 属性名语义），`txt` = 人类可读文本。`List<str>` 的每个元素是标识符，不应含分隔符或换行；`txt` 列存完整文案，走转义保证 `\|` `\n` 等字符安全穿越。

### 7.2 元组与集合

| 范式 | Java | Go | Lua |
|------|------|----|-----|
| Tuple2\<P,P\> | int[]/Tuple2 类 | [2]P | {p1, p2} |
| Tuple3\<P,P,P\> | int[]/Tuple3 类 | [3]P | {p1, p2, p3} |
| Tuple4\<P,P,P,P\> | int[]/Tuple4 类 | [4]P | {p1, p2, p3, p4} |
| Tuple5\<P,P,P,P,P\> | Tuple5 类 | [5]P | {p1..p5} |
| Tuple6\<P,P,P,P,P,P\> | Tuple6 类 | [6]P | {p1..p6} |
| T[] / T[][] / T[][][] | 原生数组 `T[]` | `[]T` | `{...}`（同 List 家族） |
| List\<P\> | List\<P\> | []P | {v1, v2, ...} |
| List\<List\<P\>\> | List\<List\<P\>\> | [][]P | {{v1, v2}, {v3, v4}} |
| List\<Map\<K,V\>\> | List\<Map\<K,V\>\> | []map[K]V | {{k1=v1, k2=v2}, ...} |
| Map\<K,Map\<K2,V\>\> | Map\<K,Map\<K2,V\>\> | map[K]map[K2]V | {k1={k2=v2, ...}, ...} |
| Set\<P\> | Set\<P\> | map[P]struct{} | {[v]=true, ...} |
| Map\<K,V\> | Map\<K,V\> | map[K]V | {k1=v1, k2=v2} |

约束：

- Set 元素必须是基础类型
- Map 的 K 不能是 bool（仅 `int / long / float / double / str`；`date` 也不能作为 key）
- Map 的 V 支持基础类型、元组、`List<P>`

### 7.3 26 种合法范式（按嵌套层数）

| 层级 | 范式 | 示例值 | 用到的分隔符 |
|------|------|--------|-------------|
| 0 | P | `100` / `hello` / `true` | — |
| 1 | Tuple2\<P,P\> | `5,10` | tuple |
| 1 | Tuple3\<P,P,P\> | `1,2,3` | tuple |
| 1 | Tuple4\<P,P,P,P\> | `1,2,3,4` | tuple |
| 1 | Tuple5\<P,P,P,P,P\> | `1,2,3,4,5` | tuple |
| 1 | Tuple6\<P,P,P,P,P,P\> | `1,2,3,4,5,6` | tuple |
| 1 | T[] | `1;2;3` | list（与 List 共用） |
| 1 | List\<P\> | `1;2;3` | list |
| 1 | Set\<P\> | `1;2;3` | set |
| 1 | Map\<P,P\> | `hp:100;mp:50` | kv + entry |
| 2 | List\<Tuple2\<P,P\>\> | `1,2;3,4;5,6` | tuple + list |
| 2 | List\<Tuple3\<P,P,P\>\> | `1,2,3;4,5,6` | tuple + list |
| 2 | List\<Tuple4\<P,P,P,P\>\> | `1,2,3,4;5,6,7,8` | tuple + list |
| 2 | List\<Tuple5\<P,P,P,P,P\>\> | `1,2,3,4,5;6,7,8,9,10` | tuple + list |
| 2 | List\<Tuple6\<P,P,P,P,P,P\>\> | `1,2,3,4,5,6;7,8,9,10,11,12` | tuple + list |
| 2 | Map\<P,Tuple2\<P,P\>\> | `atk:5,10;def:3,8` | kv + tuple + entry |
| 2 | Map\<P,Tuple3\<P,P,P\>\> | `hp:1,2,3;mp:4,5,6` | kv + tuple + entry |
| 2 | Map\<P,Tuple4\<P,P,P,P\>\> | `k:1,2,3,4;j:5,6,7,8` | kv + tuple + entry |
| 2 | Map\<P,Tuple5\<P,P,P,P,P\>\> | `k:1,2,3,4,5` | kv + tuple + entry |
| 2 | Map\<P,Tuple6\<P,P,P,P,P,P\>\> | `k:1,2,3,4,5,6` | kv + tuple + entry |
| 2 | Map\<P,List\<P\>\> | `hp:1,2,3;mp:4,5,6` | kv + item + entry |
| 2 | List\<List\<P\>\> | `1,2;3,4` | List_List.list + List_List.item |
| 2 | T[][] | `1,2;3,4` | 同 List_List |
| 3 | List\<List\<List\<P\>\>\> | `1,2:3,4;5,6:7,8` | List_List_List.list + .middle + .item |
| 3 | T[][][] | `1,2:3,4;5,6:7,8` | 同 List_List_List |
| 2 | List\<Map\<K,V\>\> | `atk:10,hp:50;def:5` | List_Map.list + entry + kv |
| 2 | Map\<K,Map\<K2,V\>\> | `1:gold=100,exp=10;2:gold=200` | Map_Map.kv + entry + inner_kv + inner_entry |
| — | Ref（@Xxx） | `1001`（id） | — |

同一范式内每个 P 位置可独立选择基础类型（如 `Tuple2<int,str>` `Map<str,List<int>>`）。
> 注意：`txt` 不能进入任何复合类型；`date` 只额外允许作为三层复合的叶子
> （`List<List<List<date>>>` / `date[][][]`）。三层列表 / 三层数组的叶子可以是基础标量或
> `@Table` / `@Enum` 引用（存 id），不允许 Struct 引用。嵌套字符串用 `str`。

数组 `T[]` / `T[][]` / `T[][][]` 是一等类型，不是 List 的别名：

- 最多三层；叶子只能是基础标量（含 `str`）或 `@Ref`，不允许 `txt`、内联容器或 `@Struct` 列；
- 单元格数据表示与同层 List **完全一致**，分隔符也复用 `List` / `List_List` / `List_List_List`；
- 客户端生成原生数组（C# `int[]`、Java `int[]`、Go `[]int32`、TS `number[]`），
  不再多包一层 `List`；C++ 仍用 `std::vector`，Lua / GDScript 用数组字面量。

### 7.4 分隔符配置

每种范式有自己的分隔符表，互不影响。**配置以项目自身的 `.tblschema` 为单一来源**：每个项目把自己使用的分隔符以 `# @sep key = value` 行嵌在 schema 头部（详见 @08.3）。加载项目时，schema 里的 `separators` 直接覆盖运行时分隔符；同一仓库不同项目可各自独立设定，互不干扰。

```
# @sep List = ;
# @sep Map.kv = :
# @sep Map.entry = ;
```

GUI 入口：项目右键 →「项目设置...」→「分隔符」tab（含 52 个 leaf）。修改后写回项目 `.tblschema` 并触发该项目全表重校验。

`tablet.toml [separators]` 段降级为「程序级默认值」：仅在「新建空项目」时把当前内存中的默认分隔符**拷贝**到新项目 schema 作为初值，之后该项目不再读取 toml；从模板/文件新建项目则继承 source schema 的 separators。

| 行为 | 数据来源 |
|------|---------|
| 已加载项目运行期 | 该项目 `.tblschema` 的 `# @sep` 行 → `Project.config.separators` |
| 新建空项目 | 启动时从 `tablet.toml [separators]` 读到内存 `engine.default_separators`，新项目拷贝此对象 |
| 从模板/文件新建项目 | source schema 的 `separators` |
| 运行期改分隔符 | 「项目设置 → 分隔符」→ 写回 `.tblschema` → revalidate_all |

序列化策略：`serialize_tblschema` **只输出与默认值不同的 leaf**——一个完全使用默认分隔符的项目，schema 里看不到任何 `# @sep` 行，保持文件干净。

支持的 52 个 leaf 见 @03.4.9（`SeparatorsSection` 字段）。键名规则：

- 顶级键：`Tuple2 / Tuple3 / Tuple4 / Tuple5 / Tuple6 / List / Set`
- 嵌套键：`Map.kv / Map.entry / List_Tuple2.tuple / ... / List_Tuple5/6.* / Map_Tuple2.* / ... / Map_Tuple5/6.* / List_List.* / List_List_List.* / Map_List.entry`
- 原生数组不新增 key：`T[]` 用 `List`，`T[][]` 用 `List_List.*`，`T[][][]` 用 `List_List_List.*`

### 7.5 引用类型 `@Xxx`

```
@TableName     # 引用一张 table
@EnumName      # 引用一个 enum
```

- 名字必须是有效配置项名（PascalCase，详见 @8.1）
- 数据文件层**永远存 id**（int），不存名字
- UI 渲染时可切换引用列展示哪一列（详见 @10 / @04.5.2 功能区「显示引用名称」总闸 + 「被引用展示列」下拉）
- 不能引用 constant（无 id 概念）
- **可进入复合类型**：ref 作为「特殊 int」参与嵌套，`List<@Hero>` / `Map<int,@Skill>` / `Tuple2<@Hero,int>` 均合法（@S24）
  - 声明带目标表名；数据值仍是 int id；导出按 ref 语义退化为 int（enum 复合类型内的 XxxEnum 化暂未排期）
  - 每个嵌套 ref 元素在 schema 层做目标存在性校验，值层逐元素做 id 存在性校验

| 字段类型 | .tbl 存储 | Java 字段 | Go 字段 | Lua 字段 |
|---------|----------|----------|---------|---------|
| `@HeroType`（@enum） | int | `HeroTypeEnum`（fromId 加载） | `HeroTypeEnum`（typed int） | int（业务自查 enum 表） |
| `@HeroBase`（@table） | int | `int` | `int32` | `int` |
| `List<@Hero>` | `1001;1002` | `List<Integer>` | `[]int32` | `{1001, 1002}` |

### 7.6 不支持的组合

| 组合 | 原因 |
|------|------|
| `List<Map<K,Map<..>>>` | 只支持两层 |
| `Map<K,Map<K2,Map<..>>>` | 只支持两层 |
| `Set<Tuple>` | Set 元素只能基础类型 |
| `T[][][][]` | 数组最多三层 |
| `txt[]` | 数组叶子不允许 txt |
| `List<int>[]` / `Map<..>[]` | 数组叶子只能是基础标量或 `@Ref` |
| `@Struct[]` | Struct 列只支持 `@Struct` 或 `List<@Struct>` |

`txt` 不能进入复合类型（仅允许独立列）；`date` 只允许作为三层复合的叶子
（`List<List<List<date>>>` / `date[][][]`）；`ref` 可以进入复合类型（@S24）。

`List<List<List<P>>>` 与 `P[][][]` 固定三层，叶子只能是基础标量（含 `date`）或
`@Table` / `@Enum` 引用（存 id），不能再嵌套，也不允许 `@Struct`。

### 7.7 跨语言值映射详表

| 范式 | .tbl 值 | Java | Go | Lua |
|------|---------|------|----|-----|
| int | `100` | int 100 | int32(100) | 100 |
| str | `hello` | "hello" | "hello" | "hello" |
| Tuple2\<int,int\> | `5,10` | int[]{5,10} | [2]int32{5,10} | {5,10} |
| Tuple2\<int,str\> | `1001,sword` | Tuple2(1001,"sword") | struct{int32,string} | {1001,"sword"} |
| Tuple5\<int,...\> | `1,2,3,4,5` | Tuple5(1,2,3,4,5) | Tuple5[int32,...] | {1,2,3,4,5} |
| List\<int\> | `1;2;3` | List.of(1,2,3) | []int32{1,2,3} | {1,2,3} |
| int[] | `1;2;3` | int[]{1,2,3} | []int32{1,2,3} | {1,2,3} |
| int[][] | `1,2;3,4` | int[][]{{1,2},{3,4}} | [][]int32{{1,2},{3,4}} | {{1,2},{3,4}} |
| str[] | `a;b` | String[]{"a","b"} | []string{"a","b"} | {"a","b"} |
| @Hero[] | `1;2` | int[]{1,2} | []int32{1,2} | {1,2} |
| Set\<int\> | `1;2;3` | Set.of(1,2,3) | map[int32]struct{} | {[1]=true,[2]=true,[3]=true} |
| Map\<str,int\> | `hp:100;mp:50` | Map.of("hp",100,"mp",50) | map[string]int32 | {hp=100,mp=50} |
| List\<Tuple2\<int,int\>\> | `1,2;3,4` | List\<int[]\> | [][2]int32 | {{1,2},{3,4}} |
| Map\<str,Tuple2\<int,int\>\> | `atk:5,10;def:3,8` | Map\<String,int[]\> | map[string][2]int32 | {atk={5,10},def={3,8}} |
| Map\<str,List\<int\>\> | `hp:1,2,3;mp:4,5` | Map\<String,List\<Integer\>\> | map[string][]int32 | {hp={1,2,3},mp={4,5}} |
| List\<Map\<str,int\>\> | `atk:10,hp:50;def:5` | List\<Map\<String,Integer\>\> | []map[string]int32 | {{atk=10,hp=50},{def=5}} |
| Map\<int,Map\<str,int\>\> | `1:gold=100,exp=10;2:gold=200` | Map\<Integer,Map\<String,Integer\>\> | map[int32]map[string]int32 | {1={gold=100,exp=10},2={gold=200}} |

Lua 端全部展开为 table 字面量，不降级为 string。

**语言不兼容时的处理原则**：能补齐就补齐生成物（例如 Go 的 `Set<bool>` 用 `parseSetBool`，
与 `map[bool]struct{}` 声明一致）；如果语言本身没有对应概念，就做**显式降级**并在文档里写清楚
（GDScript 无 Set → 用 Array 表达；TS 数字 Map key 在 JS 对象里会转成字符串 key；
复合类型里的 enum 引用退化为 int）。**解析期不支持的类型直接报错**（如四层容器），
不做“猜一个近似类型”的静默兜底。

### 7.8 代码生成统一不用包装类型

| .tbl 类型 | Java 字段 | Go 字段 |
|-----------|----------|---------|
| int | `int` | `int32` |
| long | `long` | `int64` |
| float | `float` | `float32` |
| double | `double` | `float64` |
| str | `String` | `string` |
| bool | `boolean` | `bool` |
| List\<int\> | `List<Integer>` | `[]int32` |
| Set\<int\> | `Set<Integer>` | `map[int32]struct{}` |
| Map\<str,int\> | `Map<String,Integer>` | `map[string]int32` |
| Tuple2\<int,int\> | `int[]` | `[2]int32` |

不使用 `Integer` / `*int` 等装箱/指针类型——业务代码无需判空。

## 8. 隐含约束与验证规则

所有 schema/数据上的硬性约束都在这一节，按 cell → row → schema → project 四个层级递进。

### 8.1 命名规则

| 标识符 | 规则 | 错误信息 |
|--------|------|----------|
| 字段名（Table 字段 / Constant name） | snake_case，小写字母开头，只含 `[a-z0-9_]`；不能是三语言关键字（@8.6） | "不是合法字段名" / "是语言关键字" |
| 配置项名（Table / Constant / Enum 文件名） | PascalCase（Java 类名规则）；大写字母开头，只允许 `[a-zA-Z0-9_]`；项目内跨组不重名（忽略大小写） | "配置项名必须符合Java类名规则" / "配置项名重复" |
| 组名（目录名） | 允许中英文/数字/下划线 `[a-zA-Z0-9_一-鿿]`；不重名（忽略大小写） | "组名只能包含中英文数字下划线" / "组名重复" |
| 枚举条目名 | UPPER_SNAKE_CASE：大写字母开头，只含 `[A-Z0-9_]`；同枚举内不重名；不能是关键字 | "不是合法枚举条目名" / "枚举条目名重复" / "是语言关键字" |

#### 三种名 → 各后端的写法

源里怎么写是单一真相源，导出时按**目标语言的惯用大小写**转换：

| 源里的名字（规则见上表） | Java | Go | C++ | C# | TypeScript | Lua / GDScript |
|--------------------------|------|----|-----|----|-----------|----------------|
| Table 字段名（snake_case） | camelCase | PascalCase | camelCase | PascalCase | camelCase | 原样 snake_case |
| Constant name（snake_case） | camelCase | PascalCase | camelCase | PascalCase | camelCase | 原样 snake_case |
| Enum 条目名（UPPER_SNAKE_CASE） | 原样 | 原样 | 原样 | 原样 | 原样 | 原样 |

例：`stack_max` → Java `stackMax` / Go `StackMax` / C++ `stackMax` / C# `StackMax` / TS `stackMax` / Lua `stack_max`。

**但「怎么拿到这个字段」仍然用源名。** 数据文件（JSON / XML）的 key 是 `.tbl` 里的源字段名，各后端 gen 出来的查表语句也用它：

```
.tbl          JSON / XML        生成的代码
stack_max  →  stack_max     →   Go:  row["stack_max"]  →  obj.StackMax
                                Java: @TblFieldType(value = "int", name = "stack_max")
```

全链路同名，`stack_max` 在 `.tbl` / 数据文件 / 七个后端的产物里 grep 一次全中。Java 是唯一例外——它走反射、按字段名取不到，所以源名与字段名不一致时要在 `@TblFieldType` 上带 `name`（@02.12）。

- **Constant name 跟字段名同一套规则**，不是 SCREAMING_SNAKE_CASE——它生成出来就是个属性（`GameConst.maxLevel` / `getMaxLevel()` / `GameConst["maxLevel"]`），按属性惯例走。
- **Lua / GDScript 保持源名**，因为 snake_case 正是 Lua 系语言的变量/表键惯例（`string.format`、`table.insert`、Godot 的 `queue_free()`）。
- **枚举条目名全语言原样透传**（Java `HeroTypeEnum.WARRIOR` / Go `HeroTypeEnum_WARRIOR` / C# `HeroTypeEnum.WARRIOR` / Lua `HeroType.WARRIOR`）：它同时是跨端协议词汇，服务端日志里的 `WARRIOR` 要在各端代码里都 grep 得到。代价是 C# 枚举成员不符合 PascalCase 惯例、Go 不符合 MixedCaps 惯例（ReSharper `InconsistentNaming`、staticcheck ST1003 会提示）——这是**有意取舍**，别"顺手修"。

#### 转换后的撞名

字段名规则只约束字符集，**不禁止结尾下划线和连续下划线**（`is_valid_identifier` 只查 `[a-z][a-z0-9_]*`）。而 `to_camel_case` 的规则是「`_` 后的字符变大写、`_` 后的空位吞掉」，于是：

| 源字段名 | 转换后 | 冲突 |
|----------|--------|------|
| `stack` | `stack` | ← 两者撞成同一个键 |
| `stack_` | `stack` | |
| `stack_max` | `stackMax` | ← 两者撞成同一个键 |
| `stack__max` | `stackMax` | |

camelCase 撞名等价于 PascalCase 撞名（源名必以小写字母开头，两者只差首字母大小写），所以**五个做转换的后端（Java / Go / C++ / C# / TypeScript）共用同一条规则**。Lua / GDScript 原样透传，源名在同表内本就要求不重复，不受影响。

这条规则在**两个地方**生效，覆盖编辑期与导出期：

| 位置 | 行为 |
|------|------|
| **验证层**（`ValidationCode::NameCollision`） | 表字段与常量条目都在此检查。**既然是验证错误，就会和其它 schema 错误一样阻止保存**（@02）——策划在 GUI 里改到一半就会看到 |
| **导出层** | 五个做转换的后端在入口再扫一遍全项目；撞了直接报错，该格式一个文件都不生成 |

两层都用 `key_collision_message()` 出同一条文案（「X 和 Y 转换后都是 Z」），避免措辞漂移。导出层保留是因为 CLI / 测试等入口可能不经过验证层。

> ⚠️ **CI 里别指望靠导出报错兜底**：`tablet-cli export` 的退出码恒为 0，单格式失败只 eprintln（@03.8.3）。要卡流水线请用 `tablet-cli validate`（通过 → 0，任一错误 → 1）。
>
> ⚠️ **注意名字不允许「`_` 后接数字」也不是解法**：`stage_1` 这类命名本身完全合法，只在同表内**同时存在** `stage_1` 和 `stage1` 时才会撞。所以这里用的是「有条件的检查」而不是「无条件禁名字」。

> Group 名仅在工具内部使用（树形导航 + 配置目录名），**不出现在生成代码、import 路径、数据文件路径里**——所以允许中文。详见 @02.3「目录扁平化」。

### 8.2 Table 验证

| 层级 | 规则 | 错误信息 |
|------|------|----------|
| cell | id 列必须是整数（非数字由类型检查报） | "不是合法int, 示例: 1" |
| cell | 其它字段值按 [TblFieldType](#7-tblfieldtype-类型系统) 验证（详见 @8.3） | 视类型而定 |
| schema | 字段列表非空 | "表没有定义任何字段" |
| schema | 第一列必须是 `id` | "第一列必须是主键 id" |
| schema | 字段名合法且不重复（同表内） | 见 @8.1 |
| schema | 类型字符串可被解析 | "类型 \"X\" 不合法" |
| schema | 引用类型有效（被引用项存在且非 constant） | 见 @8.5 |

**id 列的约束已全部由内置规则执行**（@8.11）：`column id: unique()`（同表不重复）、`column id: non_empty()`（有数据但 id 为空）、`column id: positive_int()`（> 0）。
报错位置是具体数据格，消息是规则引擎的通用文案（"值 \"1\" 与第 1 行重复" / "该列必填，不能为空" / "值 0 必须是正整数"）。

### 8.3 类型值验证

| 检查项 | 说明 | 错误示例 |
|--------|------|----------|
| 基础类型格式 | int/long/date 必须整数；float/double 必须数字；bool 必须 `true/false`；str 不验证 | `"abc"` 作 int；`"2024-01-01"` 作 date |
| 元组元素数量 | Tuple2 恰好 2 个，Tuple3/4 同理 | `"1,2,3"` 作 Tuple2 |
| 元组元素类型 | 每个位置匹配对应基础类型 | `"1,abc"` 作 Tuple2\<int,int\> |
| 集合元素类型 | List/Set 每元素匹配 | `"1;abc;3"` 作 List\<int\> |
| Map 格式 | 每条目带 kv 分隔符；K/V 类型匹配 | `"hp100"` 缺 `:` |
| 空元素 | 不允许连续分隔符 | `"1;;3"` `"1,,2"` |
| 中文标点 | 按列角色分流，见 @8.3.1 | `"1，2，3"` 作 List\<int\> |

错误信息自动附带示例（用当前配置的分隔符）：

```
[验证] hero/HeroBase D2: "4,5" 列表元素类型不匹配, 示例: 1;2;3
```

#### 8.3.1 中文标点 / 特殊符号拦截规则

中文标点 `，；：、` 等是否拦下来，取决于**该单元格的语义角色**——不一刀切按"是不是字符串"。核心区分：

> **进代码 / 要被分隔符切 → 拦；自由文案 → 放开。**

| 位置 | 拦截 | 原因 |
|------|:---:|------|
| 表头任意行（desc / export / type / field 行） | ✅ | 字段名进代码生成（变量名 / 类型签名）；type 行进 TblType 解析；export 行进枚举字面 |
| Table 数据格 — int / long / date / float / double / bool 类型 | ✅ | 基础类型 parse 错位 |
| Table 数据格 — 复合类型（Tuple / List / Set / Map / List\<Tuple\> 等） | ✅ | 中文逗号 ≠ ASCII 分隔符，会让 split 错位 |
| Table 数据格 — `@TableName` / `@EnumName` 引用 | ✅ | 实际值是 int(id)，按 int 校验 |
| **Table 数据格 — `txt` 类型**（自由文本：desc 列、name 列、文案列、JSON/HTML/XML） | ❌ 放开 | 玩家可见的自由文本，必须允许中文逗号 / 全角空格 / 引号等 |
| Table 数据格 — `str` 类型（独立列或嵌套） | ✅ | `str` = 简单标识符，不能含特殊字符（见 §7.1 str vs txt） |
| Constant value 列 — `txt` 类型 | ❌ 放开 | 自由文本 |
| Constant value 列 — `str` / 非 str 类型 | ✅ | 同数据格规则 |
| Constant name 列 | ✅ | name 生成成代码端属性名（`max_level` → Java `maxLevel` / Go `MaxLevel`，见 @8.1），ASCII identifier 约束 |
| Constant desc 列 | ❌ 不验证 | 注释 / tooltip，不进代码 |
| Constant export 列 | ❌ 不验证 | 取值固定 `cs/c/s/-`，schema 层兜底 |
| Enum id 列 | ✅ | 必须是正整数 |
| Enum name 列 | ✅ | 生成成 enum variant（`enum HeroType { WARRIOR }`），UPPER_SNAKE 严格约束 |
| Enum desc 列 | ❌ 不验证 | 同 Constant desc |

边界示例：

| 场景 | 列类型 | 值 | 结果 |
|------|--------|-----|------|
| Table desc 列填策划文案 | `str` | `步兵基础兵种，克制骑兵` | ✅ 通过 |
| Table desc 列填 M1 编号 | `str` | `M1：[步兵]` | ✅ 通过 |
| Table 日期列填 ISO 文本 | `date` | `2024-01-01 12:00:00` | ❌ 拦（必须是毫秒时间戳） |
| Table 等级列 | `int` | `１００`（全角数字） | ❌ 拦 |
| Table 技能 ID 列表写错分隔符 | `List<int>` | `1，2，3`（中文逗号） | ❌ 拦（分隔符错位） |
| `List<str>` 列写中文逗号 | `List<str>` | `战士，法师，弓手` | ❌ 拦（仍是分隔符错位，应写 `战士;法师;弓手`） |
| Constant value（str 类型） | `str` | `欢迎来到，主城！` | ✅ 通过 |
| Enum name 列 | `str` | `战士`（中文） | ❌ 拦（必须 UPPER_SNAKE，前置规则） |

注意 `List<str>` / `Tuple<str, _>` 等**含 str 的复合类型仍然拦中文逗号**——值会按分隔符 split，写错分隔符是真错误，不是文案。豁免只针对"完整自由文本格"形态：`Paradigm::Base + BaseType::Str`。

实现位置：`tablet_core::types::TblType::validate_value`（`types.rs`）入口处 `is_plain_str` 分流；`# @sep` 行的分隔符配置不影响该规则。

### 8.4 空值规则

| 类型分类 | 允许空值 | 加载时默认值 | JSON 表达 |
|---------|---------|-------------|-----------|
| 基础类型 | ✅ | int=0 / long=0 / date=0 / float=0.0 / double=0.0 / str="" / bool=false | null |
| 集合类型（List/Set/Map/嵌套） | ✅ | 空集合（`[]` / `{}`） | null |
| 元组类型（Tuple2..6） | ❌ | — | — |
| 引用 `@Xxx` | ✅（视作"未引用"） | int=0 | null |

元组**不允许为空**——元组通常表示结构化数据（坐标、奖励），零值可能有业务含义，必须显式填写。

### 8.5 引用 `@Xxx` 验证

| 被引用项状态 | 处理 | 错误信息 |
|-------------|------|----------|
| 不存在 | schema 非法 | "引用的配置项 X 不存在" |
| `mode = enum` | 值必须是该 enum 的某个 id | "引用值 5 不存在于 HeroType" |
| `mode = table` | 值必须是该表存在的 id | "引用值 1099 不存在于 HeroBase" |
| `mode = constant` | schema 非法（constant 没有 id 概念，不可被引用） | "不能引用 constant" |
| Constant 字段使用 `@Xxx` 但 `[ui] constant_ref_allowed = false` | schema 非法 | "Constant 不允许引用类型（已在 [ui] 关闭）" |

引用值为空合法（视作"未引用"）。

被引用对象**重命名**时，工具把同项目内所有 `@旧名` 类型引用**一起改写成 `@新名`**——引用只在本项目内解析（`RefIndex::build` 只看 `project.groups`），扫一遍本项目就是全集；只动类型串，引用值本身是 id、不是名字，数据行一格不用碰。

不这么做的话改名会当场把项目变成非法（`@HeroBase` 找不到目标），而保存有验证闸门，改名就永远落不了盘——`HeroBase` 这种自引用列（`type:@HeroBase`）很常见，等于这类表根本改不了名。

**删除**被引用对象仍然只是给警告、不阻断保存，残留引用由用户自行清理（@02 的验证层会持续报 `RefValueMissing`）。

### 8.6 三语言关键字（合并保留集）

字段名、Constant name、Enum 条目名都不允许使用以下任一关键字：

**Java**：abstract, assert, boolean, break, byte, case, catch, char, class, const, continue, default, do, double, else, enum, extends, final, finally, float, for, goto, if, implements, import, instanceof, int, interface, long, native, new, package, private, protected, public, return, short, static, strictfp, super, switch, synchronized, this, throw, throws, transient, try, void, volatile, while, true, false, null

**Lua**：and, break, do, else, elseif, end, false, for, function, goto, if, in, local, nil, not, or, repeat, return, then, true, until, while

**Go**：break, case, chan, const, continue, default, defer, else, fallthrough, for, func, go, goto, if, import, interface, map, package, range, return, select, struct, switch, type, var

### 8.7 自动修正

| 场景 | 处理 |
|------|------|
| Constant name 编辑/粘贴 | 自动 trim 两端空格、去除中间空格 |

### 8.8 Constant 验证

| 层级 | 规则 |
|------|------|
| cell | name 符合命名规则；value 按类型验证 |
| row | name 已填但 value 为空 → "name已填但value为空" |
| schema | name 不重复；类型可解析；`@Xxx` 引用类型受 `[ui] constant_ref_allowed` 开关控制（默认开启；关闭时报 schema 非法） |

**常量不支持 `# @rule`**：`value` 列每行的类型可以不同，列级规则没有统一的比较口径；它需要的约束（name 唯一、类型可解析、值按类型验证）已经全部由上面的内置校验覆盖。schema 里写了 `# @rule` 会在解析阶段带行号报错。

### 8.9 Enum 验证

| 层级 | 规则 |
|------|------|
| schema | 至少一个条目（`EnumEmpty`）——唯一的结构性检查 |
| cell | name 不能是 Java/Go/Lua 关键字（`FieldNameKeyword`；这不是列值约束） |

**id / name 的列约束已全部由内置规则执行**（@8.11）：

- `column id: unique()` / `non_empty()` / `positive_int()`（正整数、0 与负数都报错、非数字也报错）；
- `column name: unique()` / `non_empty()` / `upper_snake()`。

报错定位从原来的**表头级**改成了具体数据格（`B1` 这种），同一格的关键字错误优先于格式错误，不重复报。

### 8.10 节点级规则验证

`# @rule` 声明的规则（@10.7）在节点级校验里执行，和 id/name 等内置检查并列：

适用于 Table / Enum（常量不参与，见 @8.8）。

| 层级 | 规则 |
|------|------|
| schema | 本地列不存在 → `RuleColumnMissing`；本地列是复合类型 → `RuleTypeIncompatible`；`ref_exists` 的目标节点不存在 / 重名 / 目标列不存在 / 目标列是复合类型 → `RuleTargetMissing` / `RuleTargetAmbiguous` / `RuleTargetColumnMissing` / `RuleTypeIncompatible` |
| row | `unique()` 报重复（指向后出现的那一行，消息带首次行号）；`ref_exists()` 报缺失值 |
| 通用 | 空值一律跳过；级别取规则自己的级别 |

**类型与比较口径**：

- 只有**标量列**参与规则：`int` / `long` / `date` / `float` / `bool` / `str` / `txt` / `@Xxx`。
  `date` 按整数值（Unix 毫秒）参与数值比较，`range()` / `compare()` / `positive_int()` 都可用。
  `List<>` / `Set<>` / `Map<>` / `Tuple*` / `MapList` 等复合并列表不支持（报 `RuleTypeIncompatible`）。
- 值比较：**两端都是整数列**时按数值比较（`01` 与 `1` 相同）；其余按 trim 后原字符串比较。
  `ref_exists` 以目标列的值类为准。

- **跨节点联动**：改了某个节点（数据或规则）后，凡是依赖它的节点都会被连带重算——依赖来源是字段/常量类型里的 `@本节点`，以及规则里的 `ref_exists(本节点.列)`。用固定点迭代，自引用与 A→B→A 的环都能收敛。
- 与系统内置校验重复的规则**不执行**，只报一条警告级的 `RuleRedundant`（例如给 enum 的 `name` 再挂 `unique()`）。
- 级别（`error` / `warn` / `info`）只表达严重程度；**要不要阻断保存由项目级策略决定**（`project.toml` 的 `[validate]`，默认 error=阻断、warn=提示、info=忽略）。完整口径见 @02.21.3。
- 规则只在本项目内解析，不递归展开（`ref_exists` 是值集成员检查）。

### 8.11 系统内置规则

系统对部分列已有硬编码校验。为了让 UI、CLI 与文档共用同一份真相，这些约束同时以**只读规则**的形式暴露（`crates/core/src/model.rs::builtin_rules`）：

| 模式 | 列 | 内置规则 |
|------|----|----------|
| table | `id` | `unique()`、`non_empty()`、`positive_int()` |
| enum | `id` | `unique()`、`non_empty()`、`positive_int()` |
| enum | `name` | `unique()`、`non_empty()`、`upper_snake()` |
| constant | — | 不支持节点级规则（@8.8） |

- 这些规则**不写进** `project.tblmanifest`，**不可编辑、不可删除**；规则面板以「系统」标出，CLI 用 `schema show --rules` 查看。
- `positive_int()` / `upper_snake()` 系统内置仍自动生效；用户显式书写合法，与内置重复时只报一条非阻断的 `RuleRedundant`。
- 与内置规则重复的用户规则**不执行**，只报一条非阻断的 `RuleRedundant`：enum 的 `name` 上再挂 `unique()` / `non_empty()`；enum 的 `id` 上挂 `range(1, )`（只加下限且 ≤1）。
- **内置规则由规则引擎执行**（不再有硬编码的 id/name 检查）：改约束只需要改 `builtin_rules`，
  UI 徽标、CLI 输出、冗余判断、校验行为会一起跟上。

### 8.12 待办（已规划未实现）

- Set 值不重复约束

## 9. 行颜色标记

数据行支持行尾颜色标记，由策划用作过时/测试/临时等状态标注。颜色含义不规定，由项目自行约定。

```
1001|战士|100|1;2;3 #@c:FF0000
1003|弓手|90|6;7;8 #@c:CCCCCC
1010|刺客|85|9;10
```

| 规则 | 说明 |
|------|------|
| 格式 | 数据行尾追加 ` #@c:RRGGBB`（6 位 hex 大写，无 `#` 前缀） |
| 分隔 | 标记与数据之间一个空格 |
| 无标记 | 默认无背景色 |
| 解析 | 按最后一个 ` #@c:` 切分，取后 6 位 |
| 跟随行 | 插入/删除行时自动跟随，无需 ID 关联 |

工作流：
- 行颜色标记当前**未实现**：工具不读写行背景色（原 Slint 方案已随 3.0 移除）
- UI 工具只读展示，不提供标色入口
- 如后续实现，只在 xlsx 组 / Excel 导入回读时考虑；`.tbl` 端保持纯文本

## 10. .tblschema 模板详解

`.tblschema` 是**导入 / 新建用**的完整模板，不是项目的运行时结构文件。运行时文件见 @11。

### 10.1 文件头

```
#!tblschema v1
# @meta id: full
# @meta name: 完整测试模板
# @meta category: test
# @meta version: 1.0.0
# @meta created_at: 2026-06-03T10:30:00Z
# @meta source_template: full
# @meta source_template_version: 1.0.0
# @meta has_preset: true
# @sep List = ;
# @sep Map.entry = ;
```

第一行必须是版本标识。紧随其后的 **directive 行** —— `# @meta` 与 `# @sep` —— 在第一个 `[group/Name]` 之前出现，定义 schema 元数据与项目分隔符配置。

| 字段 | 约束 | 用途 |
|------|------|------|
| id | `[a-z0-9_-]{1,32}` | 程序内唯一标识，文件名约定 `<id>.tblschema` |
| name | 任意文本（含中文） | UI 展示文案 |
| category | 任意文本 | 模板库分类筛选（test / slg / rpg / ...）|
| version | semver | 模板版本，后续模板更新比对用 |
| created_at | ISO-8601（UTC） | 项目创建时间。模板侧通常为空 |
| source_template | 模板 id | 项目从哪个模板新建。手动新建 / 模板自身留空 |
| source_template_version | semver | 来源模板版本（模板更新比对锚点） |
| has_preset | `true` / `false` | 是否含 `# @preset` 数据块（详见 @08.4）。**derive 字段**：序列化时按实际 sections 重算，反序列化也以 section 实际状态为准 |

兼容规则：

- 老 .tblschema 无 `# @meta` 行 → id 走文件名 stem 兜底（`full.tblschema` → `id=full`），name 等于 id
- 重复 key 后者覆盖前者
- key 大小写敏感
- `# @meta` / `# @sep` directive 行必须出现在第一个 `[group/Name]` 之前；之后的 `#` 行视作普通注释（段内的 `# @preset` / `# @display` 例外，见 @01.10.5 / @01.10.6）

UI 上是否展示 id 还是 name 由全局开关 `[ui] show_meta_id` 决定（@04.5.x、@03.4.10），默认 false 显示 name。

### 10.2 Section 声明

```
[group/Name] mode [options]
```

- `group` — 组名
- `Name` — 配置项名（PascalCase）
- `mode` — `table` / `constant` / `enum`
- `xlsx`（可选） — 该组的数据后端是工作簿；缺省 = `tbl`。同一组的所有 section 必须一致
  - 示例：`[building/Building] table xlsx`
  - 导入时按「新建 Excel Group」生成 `config/<group>.xlsx`；模板不携带 Excel 样式

### 10.3 分隔符 directive `# @sep`

格式：`# @sep <key> = <value>`

- key 取自 `SeparatorsSection` 的 52 个 leaf（@7.4）：`Tuple2..6 / List / Set / Struct.field / Map.kv / Map.entry / List_TupleN.tuple / List_TupleN.list（N=2..6） / Map_TupleN.{kv,tuple,entry}（N=2..6） / Map_List.{kv,item,entry} / List_List.{list,item} / List_List_List.{list,middle,item} / List_Map.{list,entry,kv} / Map_Map.{kv,entry,inner_kv,inner_entry}`
- value 等号两侧 trim，**值本身不再 trim 内部空格**（保留原样以支持空白类分隔符）
- 必须出现在第一个 `[group/Name]` 之前；之后的 `# @sep` 视作普通注释（与 `# @meta` 同等约束）
- 未列出 / 未识别的 key 静默忽略，前向兼容
- 序列化时**只输出与 `SeparatorsSection::default()` 不同的 leaf**——默认配置的项目 schema 中不会出现任何 `# @sep` 行

加载链路：每个 Project 用自身 schema 的 separators 覆盖 `Project.config.separators`，运行期校验/导出/示例值生成全部读 config，与 workspace toml 的 `[separators]` 解耦（@7.4 / @03.4.9）。

### 10.4 字段行

```
field_name | type | export | desc
```

| 列 | 说明 | 示例 |
|----|------|------|
| name | 字段名（snake_case） | `max_level` |
| type | [TblFieldType](#7-tblfieldtype-类型系统) | `int` / `List<int>` / `Tuple2<int,str>` / `@HeroType` |
| export | 短码 | `cs` / `c` / `s` / `-` |
| desc | 中文描述 | `最大等级` |

Enum mode 的数据行为 `id | name | desc`，无 type/export 列。

### 10.5 预设数据 directive `# @preset`

格式：在 `[group/Name] mode` 段内、字段行之后插入独立 `# @preset` 行；之后的非 `#` / 非 `[` 行按 `|` 切作为该段的预设数据，直到下一个 `[group/Name]` 或 EOF。

```
[hero/HeroBase] table
id     | int       | cs | 英雄ID
name   | str       | cs | 名称
type   | @HeroType | cs | 引用枚举：英雄类型
skills | List<int> | cs | 技能 id 列表
# @preset
1001 | 战士 | 1 | 1;2;3
1002 | 法师 | 2 | 4;5

[global/GlobalConst] constant
# @preset
max_level | int             | 100  | cs | 最大等级
start_pos | Tuple2<int,int> | 5,10 | cs | 出生坐标

[hero/HeroType] enum
# @preset
1 | WARRIOR | 战士
2 | MAGE    | 法师
3 | ARCHER  | 弓手
```

按 mode 不同，预设行的列含义如下：

| Mode | 预设行格式 |
|------|-----------|
| Table | `<id> | <字段2> | <字段3> | ...`（按 schema 字段顺序） |
| Constant | `<name> | <type> | <value> | <export> | <desc>` |
| Enum | `<id> | <name> | <desc>` |

行为约束：

- 必须出现在 `[group/Name]` 之后，否则解析失败（`# @preset 必须出现在某个 [section] 之后`）
- Constant / Enum 段的字段/条目**只能写在 `# @preset` 块里**——schema 主体不允许直接的数据行
- 加载到项目时，`apply_schema_to_project(with_preset)` 决定是否把预设数据灌入新建 Project 的 .tbl
  - 「新建项目」对话框带 `with_preset` 复选框（仅当 `has_preset = true` 时可见）
  - 「合并 Schema」/「导出 Schema」对话框同样可选是否带 preset
- `# @meta has_preset` 字段是 derive：序列化前按实际 sections 重算，反序列化时也以解析到的 preset 行为准（无论 meta 行写什么都会被覆盖）

预设数据是模板「开箱即用」的核心——例如三国题材模板 `sanguo.tblschema` 把所有英雄 / 兵种 / 建筑数据都打进 preset，新建项目时一键生成。

### 10.6 引用显示 directive `# @display`

格式：在 `[group/Name] mode` 段内、段头行之后插入 `# @display: <列名>`，声明「本节点被 `@本节点名` 引用时展示哪一列」。这是工具内的**视图偏好**（详见 @10），不影响 .tbl 数据与导出。

```
[hero/HeroType] enum
# @display: name

[hero/HeroBase] table
# @display: title
id    | int | cs | 英雄ID
title | str | cs | 标题
```

约束：

- 仅 Table / Enum 段有意义；Constant 段即使写了也被忽略（Constant 不作为引用目标）
- 列名须为目标的**合格列**：枚举 = `name` / `desc`；表 = 类型为 `str` / `int` / `txt` 的字段
- 缺省（不写该行）= 用类型默认（枚举 → `name`，表 → 原始 id）；序列化时默认不输出
- 该信息**只住在 schema**，不写进 .tbl 数据；加载项目时由 schema 段回填到节点（详见 @10.4）

### 10.7 节点级规则 directive `# @rule`

格式（段内，`[group/Name] mode` 段头之后）：

```
# @rule column <列名>: <表达式> [error|warn|info]
# @rule table: <表达式> [error|warn|info]
```

- `column <列名>`：规则挂在列上；列名同时是**错误锚点**和列域函数**省略的主列参数**。
- `table`：规则挂在节点上，可使用逐行多列函数与全表函数；只能用于 Table。
- 只对 **Table / Enum** 有意义：Table 用字段名，Enum 用 `id` / `name` / `desc`。
  Constant 不支持（`value` 列逐行类型不同，没有统一比较口径；见 @8.8），写了会在解析阶段带行号报错。
- 一列 / 一张表可以有多条规则，一行一条；**行序即优先级**（决定报告与展示顺序）。
- 级别缺省 `error`：命中即阻断保存；`warn` 只提示，不阻断；`info` 仅记录。
- 规则**只住在 `project.tblmanifest`**：不写进 `.tbl`、不进 Excel / xlsx sheet。
- 旧格式 `# @rule: <列> = <表达式>` 已废弃，加载时直接报错（@16）。完整函数目录、类型分层与求值语义见 @16。

#### 列域验证器

列级写法省略主列参数（由 `column` 锚点补）；表级写法所有列参数显式。同一个函数只有这一份实现。

| 函数 | 列级 / 表级写法 | 含义 | 适用列 |
|------|----------------|------|--------|
| `unique` | `unique()` / `unique(col)` | 非空值在节点内不重复；整数按数值比较（`01` == `1`） | 全部标量 |
| `non_empty` | `non_empty()` / `non_empty(col)` | 必须有值；整行全空的占位行不算 | 全部标量 |
| `range` | `range(min, max)` / `range(col, min, max)` | 数值区间；留空一侧不限 | 整数 / 浮点 |
| `len` | `len(min, max)` / `len(col, min, max)` | 字符数区间；留空一侧不限 | 文本 |
| `one_of` | `one_of(v...)` / `one_of(col, v...)` | 值属于候选集合；含逗号的值加引号 | 全部标量 |
| `matches` | `matches("正则")` / `matches(col, "正则")` | 正则匹配；整串匹配写 `^...$` | 文本 |
| `ref_exists` | `ref_exists(节点.列)` / `ref_exists(col, 节点.列)` | 值必须存在于目标列 | 全部标量 |
| `compare` | `compare(op, other)` / `compare(col, op, other)` | 与另一列比较；`op` = `< <= > >= == !=` | 整数 / 浮点 |
| `positive_int` | `positive_int()` / `positive_int(col)` | 必须是正整数（不能为 0 或负数） | 整数 |
| `upper_snake` | `upper_snake()` / `upper_snake(col)` | 必须 UPPER_SNAKE_CASE | 文本 |

`positive_int` / `upper_snake` 以前只作为系统内置规则，现在也开放给用户显式书写；系统内置仍然自动生效，
重复书写只会得到一条非阻断的 `RuleRedundant` 警告。

`required_if(条件列, 值)`（表级 `required_if(col, 条件列, 值)`）是**输入糖**，加载时展开为
`when(eq(条件列, 值), non_empty(...))`，不参与序列化。新规则建议直接用 `when` + 条件树。

#### 行级 / 全表验证器（只能 `table:`）

| 函数 | 参数 | 含义 | 粒度 |
|------|------|------|------|
| `all_non_empty(col1, col2, ...)` | ≥ 2 个标量列 | 这些列都必须有值 | 逐行 |
| `at_least_one(col1, col2, ...)` | ≥ 2 个标量列 | 至少一列有值 | 逐行 |
| `exactly_one(col1, col2, ...)` | ≥ 2 个标量列 | 恰好一列有值 | 逐行 |
| `row_count(min, max)` | 非占位行数区间；可空一侧 | 行数在区间内 | 全表 |
| `id_contiguous()` | — | id 集合恰好是 `1..=N`（N = 非占位行数） | 全表 |
| `unique_combination(col1, ...)` | ≥ 2 个标量列 | 列组合不重复；任一分量为空的行跳过 | 全表 |
| `no_empty_rows()` | — | 不允许整行全空的占位行 | 全表（**预留，未实现**） |

#### 组合子

- `when(条件, 规则表达式)`：**行集合过滤器**。条件不成立的行不参与内层验证器；全表函数也只统计命中的行，
  即 `unique` 带条件 = 只在命中行内查重。
- `and(规则...)` / `or(规则...)`：规则级组合；`or` 目前只允许逐行粒度的子表达式。
- 规则级 `not` 不支持；`not` 只用于条件。
- 多条独立规则在节点内天然按 AND 叠加，常见场景不必写规则级 `and`。

#### 条件（`when` 的第一个参数）

| 函数 | 参数 | 说明 |
|------|------|------|
| `eq(a, b)` / `ne(a, b)` | 列引用或字面量 | 等于 / 不等于；按列类型归一化（`01 == 1`） |
| `lt/le/gt/ge(a, b)` | 数值列或数字字面量 | 大小比较 |
| `in(col, v...)` | 第一个必须是列，后面是候选值 | 属于候选集合 |
| `match(col, "正则")` | 第一个必须是列 | 正则匹配（与验证器 `matches` 区分） |
| `and(c...)` / `or(c...)` | ≥ 2 个条件 | 全部 / 任一成立 |
| `not(c)` | 1 个条件 | 取反 |

值表达式：裸标识符 = 本行对应列；引号字符串 = 字面量；裸数字 / `true` / `false` = 字面量；
正则里的反斜杠原样保留（`\d` 与 `\\d` 等价）。条件只读本节点当前行，**不支持跨表条件**。

```
# 列级：type=1 时 value 必须是 "id#count"
# @rule column value: when(eq(type, 1), matches("^\d+#\d+$"))

# type 是 2 或 3 时，value 必须全大写
# @rule column value: when(or(eq(type, 2), eq(type, 3)), matches("^[A-Z_]+$"))

# type 是 1/2 且 quality >= 2 时，value 必填
# @rule column value: when(and(in(type, 1, 2), ge(quality, 2)), non_empty()) [warn]

# 表级：逐行多列 + 全表校验
# @rule table: all_non_empty(value, price)
# @rule table: row_count(1, 100)
# @rule table: unique_combination(type, quality)
```

#### 约束

- `ref_exists` 的目标不能是本列自己（同节点同列）；同表不同列的自引用允许。
- `compare` 引用的列不能是本列自己；两边都必须是数值。
- `range` / `len` 两端都留空 = 没有规则；下限大于上限报错。
- `matches("")` 空正则匹配一切，等于没写，直接报错；`one_of` 至少一个候选。
- 函数必须在当前 scope：列级只能用列域函数；行级 / 全表函数只能出现在 `table:`。
- 列参数必须是标量列；函数对列类型有要求（如 `range` 只接受数值列）。
- 条件列必须存在且是标量；大小比较只接受数值；条件两边都是字面量会被拒绝。
- 系统已保证的约束再挂一遍只会得到一条非阻断的 `RuleRedundant` 警告。
- `# @rule column <列>: script(...)` 是脚本规则的预留语法，当前报「尚未实现」。
- 未知 `#` 行仍按注释忽略（前向兼容）。

### 10.8 注释与空行

`#` 开头行 = 注释（除 `# @meta` / `# @sep` / `# @preset` / `# @display` / `# @rule` 五种 directive）。空行 = 忽略。

### 10.9 多文件合并

| 规则 | 处理 |
|------|------|
| 按 `[group/Name]` 为 key | 合并 |
| 同 key 出现在多个文件 | 报错（结构冲突） |
| 同 section 内字段名重复 | 报错 |
| 不同 section 同字段名 | 允许 |
| metadata / separators | 合并产物清空（多文件无单一来源），调用方按需重填 |

### 10.10 内置测试 schema

工具内置多套 .tblschema 用于回归测试与新建项目模板，位于 `crates/core/schemas/`：

| 文件 | 用途 |
|------|------|
| `standard.tblschema` | 标准范式覆盖：所有类型组合 + Constant/Enum，generate-test 默认源 |
| `sanguo.tblschema` | 三国题材完整 demo：含 10 套枚举 + 8 张 Table + 1 张 Constant，全部带 `# @preset` 数据 |

后续可扩展：文件直接放进 `crates/core/schemas/`，`build.rs` 自动重编。模板加载详见 @02 项目模板章节。

测试流程详见 @10。

## 11. project.tblmanifest

运行时清单。一个 Project 一个文件，固定文件名 `project.tblmanifest`：

```text
#!tblmanifest v1

# @meta id: demo
# @meta name: 演示

[hero/HeroBase] table
# @display: name
# @rule column id: unique()

[building/Building] table xlsx
```

### 11.1 与 `.tblschema` 的分工

| 文件 | 结构来源 | 数据来源 | 生命周期 |
|------|---------|---------|---------|
| `.tblschema` | 自己的字段行 | 自己的 `# @preset`（可选） | 导入时一次性使用 |
| `project.tblmanifest` | 不写字段 | 不写数据 | 项目运行时长期存在 |
| `.tbl` | 自己的 `@field` 表头 | 自己的数据区 | 项目运行时长期存在 |
| `.xlsx` | workbook 的 4 行表头 | sheet 数据区 | 项目运行时长期存在 |

- manifest **不允许字段行 / 数据行 / `# @preset`**，读到直接报错；
- 字段结构来自 `.tbl` 表头或 workbook 表头；
- 规则 / `# @display` / storage / 项目 meta 只住在 manifest；
- 保存时 manifest 不含 preset，字段变化不会写进 manifest。

### 11.2 Section 与 storage

- 语法与模板相同：`[group/Name] mode [xlsx]`；
- 缺省后端 = `tbl`；`xlsx` 表示该组是工作簿组；
- 同组 section 的 storage 必须一致，混写报错；
- 加载：
  - Tbl 组：扫描 `config/<group>/`，结构从每个 `.tbl` 读；
  - Xlsx 组：扫描 `config/<group>.xlsx`，sheet 名对应 section，结构从 4 行表头读；
  - manifest 列了、盘上没有 → 报错；盘上有、manifest 没列 → 不静默收编。

### 11.3 导入与导出

- **模板导入**只接受 `.tblschema`（可带 `# @preset`）：字段与 preset 落成 `.tbl` / workbook，规则 / display / meta 落成 manifest；
- **原生数据导入**另走 `project import-tbl` / `project import-xlsx`（@03.8）：文件本身必须已符合 `.tbl` / 4 行表头规则；
- `table xlsx` 的模板 section 会生成真实工作簿，和「新建 Excel Group」同一套写出逻辑；
- 导出模板从 manifest + 数据文件反推，数据是否打进 `# @preset` 由导出选项决定；
- 模板不保留、也不导出 Excel 样式。

## 附录 A. 验证架构

工具内部以**四层函数**实现验证，所有层都返回统一的 `ValidationError` 结构：

```
validate_*_cell(node, row, col)      → Option<ValidationError>   单元格级
validate_*_row(node, row)            → Vec<ValidationError>      行级（调用 cell + 行逻辑）
validate_*_schema(node)              → Vec<ValidationError>      schema 级（结构完整性，row=SCHEMA_ROW）
validate_*(node, sep, refs?)         → Vec<ValidationError>      整表级（schema + 行 + 跨行唯一性）
revalidate / revalidate_all(...)     → 更新 errors 集合           项目级（遍历所有节点 + 跨表引用）
```

`*` 是 `table` / `constant` / `enum` 之一。

整表层是 **节点级聚合入口**，几乎所有上层（UI、日志、ops）调用它就能拿到一个节点的全部错误。节点级 `revalidate` 只负责把整表层结果写入 `validation_errors` 索引。

| 层 | 触发时机 | 内容 |
|---|---------|------|
| cell | 编辑提交、`[ui] realtime_validate=true` 时键入 | 单值类型/格式/命名 |
| row | 同上 | cell 验证 + 行内一致性（如 name 已填 id 为空） |
| schema | 保存前、导出前 | 字段列表完整性、字段名不重 |
| 整表（节点级） | 同上 | schema + 所有行 + 跨行唯一性（id/name 重复） |
| 项目级 | 加载、保存、reload、导出 | 整表层 × N 节点 + RefIndex 跨表引用 |

### A.1 ValidationError 结构

整表层与项目级输出的统一结构（HTTP response 风格：状态码 + 上下文）：

```rust
struct ValidationError {
    code: ValidationCode,       // 预定义错误类型枚举（FieldNameKeyword / TypeInvalid / DuplicateId / ...）
    row: usize,                 // 数据行索引；SCHEMA_ROW (= usize::MAX) 表示表头层错误
    col: usize,                 // 0-based 列索引
    header_row: Option<TableHeaderRow>,  // 仅 Table schema 错误有意义
    field: String,              // 出错字段/常量/枚举条目名
    value: String,              // 出错单元格的值（数据行错误）
    message: String,            // 人类可读消息（不参与日志格式判断，仅用于显示）
}
```

### A.2 行/列范式枚举

为避免 0-based / 1-based 混用导致的歧义，固定范式编号统一以"第 N 行 / 第 N 列"语义（1-based）。内部用作下标必须调用 `.row()` / `.col()`（返回 0-based）：

| 枚举 | 用途 | 1-based 编号 = 第几行 / 第几列 |
|------|------|------------------|
| `TableHeaderRow` | Table 表头行号（4 行 UI 顺序） | 1=Desc, 2=Export, 3=Type, 4=Field |
| `ConstantCol` | Constant 行内列号（5 列固定范式） | 1=Name, 2=Type, 3=Value, 4=Export, 5=Desc |
| `EnumCol` | Enum 行内列号（3 列固定范式） | 1=Id, 2=Name, 3=Desc |

这三个枚举的命名差异（Row vs Col）反映了三种 mode 的**数据模型差异**：

- **Table 是表格型数据**：动态多列（用户定义的若干字段），但每个字段的元数据（描述/导出/类型/字段名）固定为四行 schema 头——所以用 `TableHeaderRow` 标识这四行表头中的某一行。
- **Constant / Enum 是离散型数据**：每条记录就是一行，行内列固定（5 列 / 3 列），没有可变字段——所以用 `ConstantCol` / `EnumCol` 标识行内的列位置。

`TableHeaderRow` 的编号顺序与 UI 表头从上到下一致，也与 `.tbl` 文件 `#desc → #export → #type → #field` 的物理顺序一致。

### A.3 RefIndex（跨表引用索引）

`RefIndex` 是项目级跨表索引，构建一次后供 `validate_ref_value` / `validate_ref_type` 查询：

```rust
RefIndex {
    map: HashMap<String, (RefKind, HashSet<String>)>
    // name → (Table | Enum | Constant, 该项的有效 id 集合)
}
```

### A.4 validation_errors 索引维护

`ProjectEngine.validation_errors: HashSet<(group, name, row, col)>` 是 UI 红框 / 树节点 `!` 的数据源。维护时机：

| 操作 | 索引变化 |
|------|----------|
| 加载 / reload / generate_test / clear | `revalidate_all` 重建全量 |
| 单元格 / 表头编辑提交 | `revalidate(group, name)`，仅当 `realtime_validate=true` |
| 保存 (`save_all`) | 内部 `revalidate_all`，与开关无关 |
| 新建节点（NewTable / NewConstant / NewEnum） | `revalidate(group, name)`，与开关无关 |
| 重命名 group / 节点 | (old_key) → (new_key) 平移 |
| 拷贝节点 (`copy_node`) | `revalidate(group, new_name)` |
| 删除节点 / 删除 group | 按 key retain 清除残留 entries |
| 行/列结构操作（insert/delete row+col、粘贴、清空） | `revalidate(group, name)`，仅当 `realtime_validate=true` |

`realtime_validate` 开关行为详见 @03.4.10.2。

### A.5 日志格式

项目级验证（`ProjectEngine::validate`）输出统一格式 `位置:[内容] -> 原因`：

```
[验证] hero/HeroBase 表头第3行D列:[type] -> "type" 是 Go 关键字
[验证] hero/HeroBase C3:[abc] -> 不是合法int, 示例: 1
```

- 表头错误：`表头第N行X列:[字段名] -> 原因`（Table，N 为 1–4）
  - Constant/Enum 表头无 N：`表头X列:[字段名] -> 原因`
- 数据行错误：`<列字母><行号>:[内容] -> 原因`，内容超过 16 字符截断为 `xxx...`

UI 上的视觉反馈（红框、树节点 `!`、日志框）见 @04.5.4。验证开关配置见 @03.4.10。
