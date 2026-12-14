---
name: tablet
description: 生成 / 修改 / 校验 tablet 配置表，并用 tablet-cli 跑通「建项目 → 验证 → 导出」流水线。当用户要新建或扩展 .tblschema 模板、设计字段与类型、追加 # @preset 预设数据、手改 .tbl 数据文件、用 CLI 导入 / 导出 Excel 组、给列 / 表加校验规则（# @rule，多规则各自级别）、从 Unity 插件 / bat 调外部工具刷新配置、查看工作区版本分支，或执行 tablet-cli 命令（project new / schema / validate / export / excel / workspace）时使用。涵盖 .tblschema v1 与 .tbl v3/v2 格式、8 个基础类型 + 复合范式 + @Ref、规则表达式（when/and/or）、错误/警告/信息分级、12 种导出格式、解析器强制的命名规则、退出码约定。
user-invocable: true
allowed-tools:
  - Read
  - Write
  - Edit
  - Glob
  - Grep
  - Bash
---

# tablet —— 配置表格式 + CLI 流水线

`tablet-cli` 把若干 `.tbl` / `.tblschema` 编译成 JSON/XML/二进制数据和 7 种语言的代码。
**AI 只做两件事：写文件、跑命令。** 写错了解析器会带行号报错，跑错了退出码非零——不要绕过它们。

- 格式细节 → `references/format.md`
- 类型系统 → `references/types.md`
- 命令全表 → `references/cli.md`
- Unity / 外部宿主调用 → `references/unity.md`
- 可验证的完整例子 → `references/example.tblschema`

## 一、先选路线

| 场景 | 怎么做 |
|---|---|
| 从零建一套配置 | 写 `<id>.tblschema`（含 `# @preset` 数据）→ `project new --from-file` |
| 已有的项目加/改数据 | 直接改 `projects/<id>/config/<group>/<Name>.tbl` → `workspace save` |
| 数据在 `.xlsx` 里的组（工作簿组） | 见 §五之二：用 `excel export-tbl` / `import-tbl` 编辑 `.tbl` 文本镜像；或 `excel export/import` 往返工作簿，不要手写 xlsx |
| 用户给的是任意布局的 Excel | 先整理成标准 4 行表头后 `project import-xlsx`；或写 `.tblschema` + `util xlsx-to-tbl`。任意布局列映射没有 CLI 等价命令 |
| 加一个组 / 表 / 常量 / 枚举 / Struct | `tablet-cli schema add-*`（会自动校验并落盘） |
| 只想知道结构 | `tablet-cli schema show --fmt json` |
| 看每个节点的有效校验规则 | `tablet-cli schema show --rules` |
| 给某列加约束 | 新建模板写在 `.tblschema` 段内的 `# @rule`；已有项目直接编辑 `project.tblmanifest`（见 §五之三） |
| 导出项目结构 / 存为模板 | `tablet-cli schema export --out <file>` / `--as-template --meta-id ID` |
| 看工作区在哪个分支 | `tablet-cli workspace info`（不占锁，CLI / Unity 插件都能读） |
| Unity 插件按钮刷新配置 | 见 §六之二；宿主直接调 `export data --json` + `export code --csharp-unity` |
| 打包给程序读 | `tablet-cli export all -o <dir>` |

> **真相源**：两种组后端（@02.26.8）——
> - `.tbl` 组：结构与数据都在各 `.tbl` 里；`project.tblmanifest` 只是节点索引 / 规则 / storage，不含字段。
> - `.xlsx` 组：结构与数据都在工作簿里（4 行表头 + sheet）；manifest 只记录节点索引与 storage。
>
> 项目建好之后改 `.tblschema` 不会改动已有的项目；模板只在导入时使用。

## 二、三步流水线（最常用）

```bash
# 1. 新建项目：schema 里的 # @preset 会落成 .tbl 数据；校验不过则整个项目撤回
tablet-cli -w <workdir> project new --from-file demo.tblschema --id demo

# 2. 验证：0 = 通过；1 = 有错（逐条打印定位）
tablet-cli -w <workdir> --project demo validate

# 3. 导出（默认落在 projects/<id>/gen/ 下；-o 相对项目根解析，拿不准用绝对路径）
tablet-cli -w <workdir> --project demo export all -o artifacts/demo
```

`export all` = 数据（JSON+XML+CSV）+ Java/Go/Lua/GDScript/TypeScript/C++/C#。
只要数据：`export data --json`（或 `--xml` / `--csv`）；只要某种代码：`export code --java`。
CSV 是与 JSON/XML 同级的通用格式：默认全端，`--csv-side client|server|all` 可选列过滤，`--csv-types` 加类型行。
C#/Unity 需要二进制数据时：`export data --bin`（整项目 `bin/config.bytes`）或
`export data --bin-split`（`bin/parts/<Node>.bytes`），两者可同时用；默认只含客户端列（`cs+c`），
服务端用 `--bin-side server|all`；BIN v5 对所有列先做值去重，全量包再对跨表相同类型的唯一值做全局池；唯一值按类型走 bitpack / shape 字典 / 位置流 / delta / RLE / 分层 / 长度字典 / 字符串前缀复用；`--bin-level fast` 可关闭分层换取更低分配；每张表生成 `Tbl_LoadAll`（急加载）/ `Tbl_LoadLazy`（按需物化）/ `Tbl_Scan`（不建行对象）三种入口；`Tbl_Scan*` 直接接受 split 单表 bytes，`Loader.LoadAllLazy` 批量登记懒加载，`Tbl_MaterializeAll` 可全表物化；读取器和实测见 docs/20。

## 三、硬规则（写错就一定失败）

这些是解析器 / 校验器强制的，不是风格建议。

### 名字

| 对象 | 规则 | 例子 |
|---|---|---|
| 段名（= 表/常量/枚举名 = `.tbl` 文件名 = 生成类名） | 大写字母开头，只含英文数字下划线，全项目唯一（忽略大小写） | `HeroBase` ✅ `hero_base` ❌ |
| 组名（= 目录名） | 只能是中英文、数字、下划线 | `hero` ✅ `战斗系统` ✅ `bad group!` ❌ |
| 字段名 / 常量名 | `[a-z][a-z0-9_]*`，**不能是 Java/Go/Lua 关键字** | `max_level` ✅ `class` ❌ `type` ❌ |
| 枚举条目名 | `[A-Z][A-Z0-9_]*`（UPPER_SNAKE），同一枚举内唯一 | `WARRIOR` ✅ `Warrior` ❌ |
| 枚举 id | 正整数，**不能是 0**（0 = 未设置）；**不要求连续**，允许跨段预留 | `1` ✅ `0` ❌ |
| Table 的 `id` | 正整数、同表内唯一（整行全空的占位行除外） | `0` / `-1` ❌ |
| `# @meta id` | `[a-z0-9_-]{1,32}`；不写也行，写了就必须合法 | `demo` ✅ `Bad-Id` ❌ |

### 导出列

**只认短码**：`cs`（默认，双端同类型）/ `c`（客户端）/ `s`（服务器）/ `-`（不导出）/
`d`（双端异构：类型单元格写 `client::server`，空侧 = 该侧不导出；只有同一格两侧规则都能通过时才用，
否则拆成两个字段分别导 `c` / `s`）。
留空 = `cs`。**中文「前后端/客户端/服务器/不导出/双端异构」不是磁盘格式**，写进文件会解析失败。

### 模式

- `table`：段体就是字段行 `name | type | export | desc`；第一列必须是 `id | int | ...`。
- `constant`：段体必须是空的，条目只写在 `# @preset` 里，5 列 `name | type | value | export | desc`。
- `enum`：段体必须是空的，条目只写在 `# @preset` 里，3 列 `id | name | desc`。
- `# @preset` 必须出现在某个 `[group/Name]` 之后，作用到下一个段头为止。
- preset 行的列数**不能超过**声明（Table = 字段数，Constant = 5，Enum = 3）；少写可以，多写会报错。

### 类型

合法类型字符串只有这些（详见 `references/types.md`）：

```
int long date float double str bool txt
Tuple2<..>..Tuple6<..>                List<..>  Set<..>  Map<..,..>
T[]  T[][]  T[][][]
List<Tuple2<..>>..List<Tuple6<..>>
List<List<..>>  List<List<List<..>>>  List<Map<..,..>>  Map<..,Map<..,..>>
Map<..,Tuple2<..>>..Map<..,Tuple6<..>>  Map<..,List<..>>
@SomeTable   @SomeEnum
```

- `txt` 只能独立成列；`date` 只能独立成列或作为三层复合的叶子（`List<List<List<..>>>` / `date[][][]`）；三层列表 / 数组叶子还允许 `@Table` / `@Enum` 引用（存 id），但不允许 `@Struct`。其余基础类型可嵌套，`@Ref` 也能出现在参数位。
- 原生数组 `T[]` / `T[][]` / `T[][][]` 是一等类型（不是 List 别名）：叶子只能是基础标量（含 `str`）或 `@Ref`，最多三层；单元格写法与同层 List 完全一致，客户端生成原生数组。
- `date` 存 Unix 毫秒时间戳（如 `1704067200000`），生成代码按 `long` / `int64` / `number`。
- `@Ref` 的目标必须是 table 或 enum，**不能是 constant**；数据里存的是 int id。
- `List<List<..>>` / `List<Map<..>>` / `Map<..,Map<..>>` 只允许两层；`List<List<List<T>>>` 与 `T[][][]` 固定三层，叶子只能是基础标量 / `@Table` / `@Enum`（不允许 `@Struct`）；`Set<Tuple<..>>`、四层以上嵌套、`txt[]` 都不合法。
- `str` 不能含 `|` 换行 制表符——需要这些字符就用 `txt`。

### 值（`.tblschema` 的 preset / `.tbl` 的格子）

| 类型 | 写法 | 示例 |
|---|---|---|
| 基础 | 直接写 | `100` / `1.5` / `true` / `hello` |
| `date` | Unix 毫秒 | `1704067200000` |
| Tuple | 逗号 | `5,10` / `1,2,3,4,5` |
| List / Set | 分号 | `1;2;3` |
| 数组 `T[]` | 与 List 相同 | `1;2;3`（`T[][]` 用 `1,2;3,4`） |
| Map | `k:v` 之间分号 | `hp:100;mp:50` |
| List\<Tuple\> | 元组内逗号，元组间分号 | `1,2;3,4` |
| Map\<K,Tuple\> | `atk:5,10;def:3,8` | |
| Map\<K,List\> | `hp:1,2,3;mp:4,5` | |

默认分隔符就是上面这些；**没有特殊要求不要写 `# @sep`**。空元素（`1;;3`）永远非法；中文标点 `，；：、` 一律非法。

## 四、`.tblschema` 骨架

```text
#!tblschema v1                 ← 第一行，必须逐字一致
# @meta id: demo               ← 可选；最终项目 id 由 --id 决定
# @meta name: 演示项目          ← 可选；--from-file 且没给 --name 时用它当项目名

[hero/HeroType] enum           ← 段顺序无关；先写枚举便于阅读
# @preset
1 | WARRIOR | 战士
2 | MAGE    | 法师

[hero/HeroBase] table
# @display: name               ← 可选：别处 @HeroBase 引用时显示 name 列
id     | int      | cs | 英雄ID
name   | str      | cs | 名字
kind   | @HeroType| cs | 职业
skills | List<int>| cs | 技能
born   | Tuple2<int,int> | cs | 坐标
# @rule column name: unique()  ← 只写 schema，不落 .tbl
# @preset
1001 | 亚瑟 | 1 | 1;2;3 | 5,10

[global/GameConst] constant
# @preset
max_level | int | 100 | cs | 等级上限
```

- `# @meta` / `# @sep` 只在第一个 `[段]` 之前有效，之后当注释。
- `#` 开头是注释；例外是指令 `# @meta` / `# @sep` / `# @display` / `# @rule` / `# @preset`。
- 规范顺序：段头 → 字段行 → `# @display` → `# @rule` → `# @preset`（`# @preset` 必须最后，它会打开数据模式）。
- 井号在行中不是注释——不要写行尾注释。

## 五、改已有项目的数据（`.tbl`）

**表（v3，块式）** `projects/<id>/config/<group>/<Name>.tbl`：

```text
#!tbl v3
#mode table
---

@field id
  desc:英雄ID
  export:cs
  type:int

@field hp
  desc:血量
  export:s
  type:int

[1001]
  name:亚瑟
  hp:1200
```

- 所有 `@field` 块必须在第一条 `[id]` 之前；每条记录以 `[<id>]` 开头，id 就是第一列。
- 只写非空字段；省略 = 空（0 / `""` / `false` / 空集合 / 无引用）。
- 值用该类型的分隔符；`txt` 里的 `\` / 换行 要转义（`str` 根本不允许这些字符）。
- 字段名 / 属性名拼错会**报错**，不会静默丢数据。

**常量 / 枚举（v2，CSV）**：

```text
#!tbl v2
#mode constant
---
max_level|int|100|cs|等级上限
```
```text
#!tbl v2
#mode enum
---
1|WARRIOR|战士
```

**加字段** = 在 `@field` 区加一个块，再在需要的那几条记录里补 `字段名:值`（老记录不补 = 空值）。
**加记录** = 追加一个 `[<新id>]` 块，id 不能与已有记录重复。

改完 `.tbl` 跑一次 `workspace save`；结构留在 `.tbl` 里，manifest 只刷新节点索引。
**一个 `.tbl` 写坏了，整个项目会拒绝加载**（不会再静默少一张表）。

## 五之二、Xlsx 组（工作簿组）

有的项目把数据放在 `config/<group>.xlsx` 里：**一个组一个工作簿，节点 = sheet**。工具把它当普通组用——
`validate` / `export` / `schema show` 完全一样，导出结果和 `.tbl` 组没有区别。

- **结构与数据都在 workbook 里**：4 行表头定义字段，sheet 是数据；manifest 不含字段。
- Table sheet：第 1–4 行是 desc / export / type / 字段名，第 5 行起是数据。
  这 4 行**就是结构真相源**，字段名 / 类型 / export 改了会按新表头加载。
- Constant sheet：1 行表头 `name | type | value | export | desc`；Enum：`id | name | desc`。
- **不要用文本工具手写 `.xlsx`**（二进制）。两种往返方式：
  - 主推：`excel export-tbl --group G -o <dir>` → 编辑 `.tbl` 文本 → `excel import-tbl --group G --dir <dir>`；
    只更新已有节点，保留工作簿样式、私有列、私有 sheet，适合 CLI / AI。
  - 工作簿方式：`excel export --group G -o <file.xlsx>` / `excel import --group G --file <file.xlsx>`；
    导入会按表头更新**已有 Table 节点的字段结构**，但不能增删 sheet / 节点。
  - 文本镜像不含私有列；导入时私有列按原列号原样保留；manifest 里的规则 / `@display` 也保持原值。
- 建组：`schema add-group --name G --storage xlsx`；之后 `add-table` / `add-constant` / `add-enum` / `add-struct`
  自动落成 sheet（节点名 = sheet 名，必须 PascalCase 且 ≤31 字符）。
- 已有组可原地换存储：`schema convert-group --group G --storage tbl|xlsx`（项目必须已保存；
  xlsx → tbl 时私有列保留为 `@aux`，非节点 sheet 要 `--drop-private-sheets`，样式会丢；
  转换前自动备份到 `.data/backup/`）。
- 同一工作区已有 tablet 进程持锁时 CLI 会拒绝执行（`util` / `list-templates` 除外）。

## 五之三、校验规则（`# @rule`）

规则**只写在 `project.tblmanifest` 的段内**（不写 `.tbl`、不进 Excel），对 Table / Enum 生效；
Constant 不支持（`value` 逐行类型不同，写了会在解析期带行号报错）。

### 格式

```text
# @rule column <列名>: <表达式> [error|warn|info]
# @rule table: <表达式> [error|warn|info]
```

- `column <列名>`：列级规则。列名同时是错误锚点，也是列域函数**省略的主列参数**。
- `table`：表级规则。可使用逐行多列 / 全表函数，只能用于 Table。
- 一条一行，**行序即优先级**；每条规则一个级别，缺省 `error`。
- 同一作用域可以有多条规则，**规则之间完全独立**：一条规则内可以组合，跨规则不能写 `and/or`。
- 整体结果是各规则 Issue 的聚合：`error` 阻断保存，`warning` / `info` 默认只报告
  （项目策略可改；`validate --strict` 把提示级也算失败）。
- 旧格式 `# @rule: <列> = <表达式>` 已废弃，加载直接报错（完整模型见 `docs/16-规则表达式与作用域.md`）。

### 列域验证器

列级写法省略主列；表级写法所有列参数显式。同一个函数只有这一份实现。

| 函数 | 列级 / 表级 | 含义 | 适用列 |
|---|---|---|---|
| `unique` | `unique()` / `unique(col)` | 非空值不重复（整数 `01` == `1`） | 全部标量 |
| `non_empty` | `non_empty()` / `non_empty(col)` | 必填（整行全空占位行不算） | 全部标量 |
| `ref_exists` | `ref_exists(节点.列)` / `ref_exists(col, 节点.列)` | 值必须出现在目标列 | 全部标量 |
| `range` | `range(min, max)` / `range(col, min, max)` | 数值区间，留空一侧不限 | 整数 / 浮点 |
| `len` | `len(min, max)` / `len(col, min, max)` | 字符数区间 | 文本 |
| `one_of` | `one_of(v...)` / `one_of(col, v...)` | 必须是候选之一 | 全部标量 |
| `matches` | `matches("正则")` / `matches(col, "正则")` | 匹配正则（整串用 `^...$`） | 文本 |
| `compare` | `compare(op, other)` / `compare(col, op, other)` | 跨列比较；`op` = `< <= > >= == !=` | 整数 / 浮点 |
| `positive_int` | `positive_int()` / `positive_int(col)` | 必须是正整数 | 整数 |
| `upper_snake` | `upper_snake()` / `upper_snake(col)` | 必须 UPPER_SNAKE_CASE | 文本 |

### 表级验证器（只能 `table:`）

| 函数 | 含义 | 粒度 |
|---|---|---|
| `all_non_empty(col1, col2, ...)` | 这些列都必须有值 | 逐行 |
| `at_least_one(col1, col2, ...)` | 至少一列有值 | 逐行 |
| `exactly_one(col1, col2, ...)` | 恰好一列有值 | 逐行 |
| `row_count(min, max)` | 非占位行数在区间内 | 全表 |
| `id_contiguous()` | id 集合恰好是 `1..=N` | 全表 |
| `unique_combination(col1, ...)` | 列组合不重复 | 全表 |
| `no_empty_rows()` | 不允许整行全空占位行（预留，未实现） | 全表 |

### 条件与组合

`when(条件, 规则表达式)` 是**行集合过滤器**：条件不成立的行不参与验证器；全表函数也只统计命中的行
（`unique` 带条件 = 只在命中行内查重）。条件函数：

| 条件函数 | 用法 |
|---|---|
| `eq/ne/lt/le/gt/ge(a, b)` | 比较；`lt/le/gt/ge` 两边必须是数值 |
| `in(列, 值, ...)` | 列属于候选集合 |
| `match(列, "正则")` | 列匹配正则（与验证器 `matches` 区分） |
| `and(...)` / `or(...)` / `not(...)` | 组合条件；`and/or` ≥ 2 个参数 |

### 规则体成员函数

规则体是一个组；**组成员是函数调用**，`unique(...)`、`range(...)`、`when(条件, 规则表达式)`
都是**同一级**的成员。`when` 不是组，也不是 `and/or` 那种连接符：它是成员函数，
第一个参数是条件，第二个参数是规则表达式；条件不成立的行不参与该成员内的验证器，
全表函数也只统计命中的行。

| 成员 | 用法 | 说明 |
|---|---|---|
| 验证器 | `unique(...)` / `range(...)` / ... | 产生 Issue；见上面的函数表 |
| `when` | `when(条件, 规则表达式)` | 过滤成员，与验证器同级；可放在组里与其他成员用 `and/or` 连接 |

### 组合子

| 函数 | 用法 | 说明 |
|---|---|---|
| `and` | `and(规则表达式...)` / `and(条件...)` | 全部满足；条件上下文和规则上下文同名 |
| `or` | `or(规则表达式...)` / `or(条件...)` | 至少一个满足；规则级 `or` 只允许逐行粒度 |
| `not` | `not(条件)` | 只在条件上下文；规则级 `not` 不支持 |

裸标识符 = 列，引号字符串 / 数字 = 字面量；反斜杠原样保留（`\d` 与 `\\d` 等价）。
`and/or` 也能组合规则表达式（规则上下文）；规则级 `or` 目前只允许逐行粒度的子表达式。
**不支持跨表条件**。`required_if(条件列, 值)` 是输入糖，加载时展开为
`when(eq(条件列, 值), non_empty(...))`，不参与序列化；新规则建议直接用 `when`。

### 示例

```text
[hero/Hero] table
id   | int | cs | 英雄ID
name | str | cs | 名字
kind | int | cs | 类型
hp   | int | s  | 血量
atk  | int | s  | 攻击
# @rule column name: non_empty()
# @rule column kind: ref_exists(HeroType.id)
# @rule column hp: range(0, )
# @rule column hp: when(eq(kind, 2), non_empty())
# @rule column atk: compare(<, hp) [warn]
# @rule table: all_non_empty(name, hp)
# @rule table: row_count(1, 100)
```

### 内置与约束

系统内置规则自动生效，**不要重复声明**：table 的 `id`（唯一 / 必填 / 正整数）、
enum 的 `id`（唯一 / 必填 / 正整数）、enum 的 `name`（唯一 / 必填 / UPPER_SNAKE）。
`positive_int` / `upper_snake` 也开放给用户显式书写；与内置重复只会得到非阻断的 `RuleRedundant` 警告。

无意义组合直接报错：`ref_exists` / `compare` 引用本列自己；区间两端都空；
`matches("")` 空正则；函数不在当前 scope；列参数不存在 / 是复合类型 / 类型不匹配；
条件列不存在或大小比较用在非数值列。

- 改了被引用节点（`@X` 或 `ref_exists` 的目标）后，依赖它的节点会**自动重算**。
- 阻断保存的级别由项目策略决定（`project.toml` 的 `[validate]`：error / warning / info
  各取 `block` / `report` / `ignore`，默认 error=block、warning=report、info=ignore）。
  直接编辑 `project.toml` 的 `[validate]`；这是文本配置，不是生成物。
- CI 用 `validate --strict`：所有「仅提示」级也算失败。
- 查看有效规则：`tablet-cli schema show --rules`。

## 六、CLI 速查

```bash
tablet-cli [-w <workdir>] [--project <id>] [--fmt json] <命令>
```

| 目的 | 命令 |
|---|---|
| 看模板 | `list-templates` |
| 项目 | `project list` / `info` / `new` / `rename` / `delete --confirm` / `clone` |
| 原生导入 | `project import-tbl --id P [--group G] <PATH>...`；`project import-xlsx --id P <FILE.xlsx>` |
| 模板驱动 Excel 取数 | `util xlsx-to-tbl <f.xlsx> --schema <tpl.tblschema> -o <dir>`（列名要匹配模板；任意布局没有 CLI 等价命令） |
| 结构 | `schema show [--rules]`；`add-group --name G [--storage tbl\|xlsx]`；`add-table --group G --name N [--tbl-fmt v2\|v3]`；`add-constant --group G --name N`；`add-enum --group G --name N --entry 1:X:说明`；`add-struct --group G --name N --encoding flat|json --field name:type[:desc]` |
| 导出结构 | `schema export --out <file> [--group G] [--node G/N] [--with-preset]`；`schema export --as-template --meta-id ID` |
| 改名 / 删除 | `schema rename-group --old A --new B`；`schema rename-node --group G --old A --new B`；`schema delete-group --name G`；`schema delete-node --group G --name N` |
| 验证 | `validate [--group G] [--node N] [--strict]` |
| 导出 | `export data [--json\|--xml\|--bin\|--bin-split] [--bin-side client\|server\|all] [--group G] [--node N] [-o DIR]`；`export code --java\|--go\|--cpp\|--lua\|--gdscript\|--typescript[-client\|-server]\|--csharp[-dotnet\|-unity\|-godot]\|--all [-o DIR]`；`export all [-o DIR]` |
| Excel | `excel export --group G [-o f.xlsx]`；`excel import --group G --file f.xlsx` |
| 工作区 | `workspace info`（分支 / 修订 / 项目列表）；`workspace save`（同时刷新 `project.tblmanifest` 索引） |

- `--fmt json` 只对查询类命令有效：`project list/info`、`schema show`、`schema export`、`validate`、`export`、`workspace info`、`sep show`。
- `--project` 覆盖 `last_project`；不写则跟随 `[project] last_project`。
- **`-w` / `--project` / `-s` 必须写在子命令前面**；`--fmt` 是全局参数，位置随意。
- `-o` 的**相对路径按项目根 `projects/<id>/` 算**（不是当前目录）；默认导出到 `projects/<id>/gen/`。
- `export code` 的 `-o`：只选一种格式 = 精确目录；选多种 = 输出根，按 `server/java`、`client/csharp_unity` 等标准子目录展开。
- `--switch-after false` 可让 `project new` 不修改 `last_project`。

## 六之二、Unity 插件 / 外部宿主调用

tablet 不内置 Unity 配置或命令。宿主（bat / Unity EditorWindow）自己调用：

1. 一次性把导出路径设好（编辑 `project.toml` 的 `[export]`；也可每次命令用 `-o` 覆盖）：
   - `[export.server] data_output` → JSON 落到 `<data_output>/json/`
   - `[export.client.csharp_unity] code_output` → C# 落到该目录
   - 绝对 / 相对都可以；**相对路径按 `projects/<id>/` 解析**。
2. 宿主调三条命令（`-w` / `--project` 在子命令前）：

```bash
tablet-cli -w <config仓库根> --project game validate
tablet-cli -w <config仓库根> --project game export data --json
tablet-cli -w <config仓库根> --project game export code --csharp-unity
```

3. 显示当前配置分支：`tablet-cli -w <config仓库根> --fmt json workspace info`
   （不加载 `.tbl`、不占工作区锁；Git / SVN 都支持）。

完整布局、`build_config.bat`、Unity `EditorWindow` 代码和失败表 → `references/unity.md`。

## 七、失败时怎么读

| 退出码 | 含义 |
|---|---|
| `0` | 成功，结果可信 |
| `1` | 验证不过 / 目标不存在 / 解析失败 / 落盘被拦下 |
| `2` | 用法错误（缺参数、未知选项） |

- 错误在 **stderr**；`--fmt json` 时 stdout 只有 JSON。
- `schema add-*` / `rename-*` / `delete-*` 成功才有输出；目标不存在、名字非法、保存失败都会非零退出。
- 见到 `验证通过，无错误` 才算真的通过——`--group` / `--node` 指到不存在的目标同样退出 1。
- 修 schema 报错时优先看行号：`line N: ...` 指向 `.tblschema` / `.tbl` 的具体行。

## 八、不要做的事

- ❌ 不要手写二进制 / 生成物。`.tblschema` / `.tbl` / `project.tblmanifest` / `project.toml` / `tablet.toml` 都是文本配置，可按格式直接编辑；能用 CLI 表达的改动优先用 CLI。
- ❌ 不要在 `.tblschema` 里给 constant / enum 段写数据行——只能进 `# @preset`。
- ❌ 不要用中文导出码、不要给枚举或 table 的 id 用 0 / 负数、不要用关键字当字段名。
- ❌ 不要给系统已保证的列再挂 `unique()` / `non_empty()`（只会得到冗余警告）。
- ❌ 不要在 constant 段写 `# @rule`（解析期直接报错）。
- ❌ 不要用 `export code --csharp` 给 Unity：它会同时生成 dotnet / unity / godot 三套；
  用 `--csharp-unity` 只出 Unity。（多格式 `-o` 现在会按标准子目录展开，不会互相覆盖。）
- ❌ 不要在 Unity 按钮里跑 `workspace save` / `cargo build` / `git pull`；导出只读磁盘，按钮只做 validate + export。
- ❌ 不要把导出目录指到 `Assets/Scripts` 根：sync 会删除目录里未生成的 `.cs` / `.json`。
- ❌ 不要为了"兼容"去猜格式：读不懂就报错是有意为之。
- ❌ 不要跳过 `validate` 直接 `export` 交付。

## 九、仓库约定（.gitignore）

**必须提交**：`tablet.toml`、`projects/<id>/project.tblmanifest`、`projects/<id>/project.toml`（首次保存即生成）、
`projects/<id>/config/**`（`.tbl` 文件，以及 xlsx 组的 `config/<group>.xlsx`）。

**应忽略**（工具产生的临时物 / 派生产物）：

```gitignore
# 本机用户数据（列宽等）+ 进程锁；不进版本库
.data/
# 运行日志（写在 workdir 根）
tablet.log
tablet-crash.log
# 导出 Excel 的默认落点（对话框里可改路径）
projects/*/.excel/
# Univer 回写临时工作簿（回写结束 / 进程启动时自动清理）
projects/*/.tbl-cache/
# xlsx 组保存时的中间文件
**/*.xlsx.tmp
# Excel / LibreOffice 打开工作簿时产生的锁文件
**/~$*.xlsx
**/.~lock.*#
# 导出产物（团队若要把生成代码入库，删掉这行或用 git add -f）
projects/*/gen/
# 系统垃圾
.DS_Store
Thumbs.db
```

`projects/*/gen/` 是 `export` 的产物，**不要手改**；要不要提交取决于你们是否让 CI 重新生成。

`.data/` 是每个 checkout 的本机用户数据（`user-data.json`：列宽、导出格式勾选等视图偏好）和进程锁
（`tablet.lock`），**不要提交**。

- **SVN 仓库**：用同一份清单 `svn propset svn:ignore -F .svnignore .`；`tablet-cli.exe` 可以直接提交，
  Git 仓库建议走 LFS。
- config 作为子模块时，工作区不要放进 `Assets/`，也不要在按钮里 `cargo build`。

## 十、交付前的自检

1. `tablet-cli --project <id> validate` 退出 0。
2. `export all` 退出 0，且日志里没有 `[警告]`。
3. 抽查生成的数据文件（`gen/server/data/json/*.json`）键值与设计一致。
4. 把「加了哪些段、多少行数据、用了哪些类型」用 3-5 条说清楚，不要复述整份文件。
