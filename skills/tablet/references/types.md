# 类型系统参考

类型字符串由 `TblType::parse` 解析，**只接受本文列出的形式**。写别的（`List<List<List<List<int>>>>`、
`Tuple7<..>`、`Set<Tuple2<..>>`、`int[][][][]`、`Integer`、`string`）一律报"类型不合法"。

## 基础类型（8）

| 类型 | 含义 | 值示例 | Java | Go | Lua |
|---|---|---|---|---|---|
| `int` | 32 位整数 | `100` | `int` | `int32` | number |
| `long` | 64 位整数 | `123456789012` | `long` | `int64` | number |
| `date` | 日期时间（Unix 毫秒时间戳）**只能独立成列** | `1704067200000` | `long` | `int64` | number |
| `float` | 单精度 | `1.5` | `float` | `float32` | number |
| `double` | 双精度 | `3.14` | `double` | `float64` | number |
| `str` | 简单字符串（不含 `\|` / 换行 / 制表符） | `hello` | `String` | `string` | string |
| `bool` | 布尔 | `true` / `false` | `boolean` | `bool` | boolean |
| `txt` | 自由文本（描述、JSON、多行）**只能独立成列** | `多行\n文本` | `String` | `string` | string |

### `date` 最小示例

```text
#!tblschema v1
# @meta id: time_demo

[time/Event] table
id       | int  | cs | 事件ID
name     | str  | cs | 名称
start_at | date | cs | 开始时间
# @preset
1 | 开服活动 | 1704067200000
```

`1704067200000` 是 Unix 毫秒时间戳（UTC 2024-01-01 00:00:00）。写日期文本（如
`2024-01-01 08:00:00`）会被验证拒绝；需要可读时间时由 UI / Excel 负责转换。
`date` 只能这样独立成列，不能写 `List<date>` / `Tuple2<int,date>` / `Map<str,date>`。

## 双端异构类型（`export: d`）

类型单元格写成 `client::server`，只在 `export: d` 下合法：

```text
@field content
  export:d
  type:txt::int
```

- 左侧客户端，右侧服务端；空侧表示该侧不导出；不写 `::` 等价于 `client::`（仅客户端）：
  - `::List<int>`：仅客户端 List<int>
  - `List<int>::`：仅服务端 List<int>
  - `::` 或空类型 `""`：两侧都不导出，等价于 `-`（保留 d 模式，避免被降级为私有列）
- **双端异构的前提是同一格能同时通过两侧规则**；不兼容的文件不要用 `d` 共享列，
  应拆成两个字段分别标 `c` / `s`（各写各的数据与类型）。
- 不做类型之间的硬编码兼容矩阵：两侧类型只需能解析成系统类型，同一单元格分别按两侧类型校验；
  哪一侧不通过就报单元格错误，只有类型/表头语法本身非法才降级私有列；
- 允许 `int::txt`、`@Struct::txt`、`List<int>::int[]`；禁止 `int::long`、`@A::@B`；
- 数据、校验、分隔符仍按 canonical 类型走；代码生成 / BIN 按侧类型走；
- `int[] / int[][] / int[][][]` 是一等类型；与同层 `List` 共用单元格表示与 BIN 编码，
  客户端生成原生数组（C#/Java `int[]`、Go `[]int32`、TS `number[]`），`TblBin` 用 `GetArray/2/3` 精确读取。

## 复合范式

`P` = 任意基础类型（`txt` / `date` 除外）或 `@Ref`。

| 类型 | 值示例 | 用到的分隔符 |
|---|---|---|
| `Tuple2<P,P>` … `Tuple6<P,...>` | `5,10` / `1,2,3,4,5` | `TupleN`（默认 `,`） |
| `P[]` / `P[][]` / `P[][][]` | `1;2;3` / `1,2;3,4` / `1,2:3,4;5,6:7,8` | 复用 `List` / `List_List` / `List_List_List`；P 可为标量（含 `str`）或 `@Ref` |
| `List<P>` | `1;2;3` | `List`（默认 `;`） |
| `Set<P>` | `1;2;3` | `Set`（默认 `;`） |
| `Map<K,V>` | `hp:100;mp:50` | `Map.kv`（`:`）+ `Map.entry`（`;`） |
| `List<Tuple2<P,P>>`（Tuple3/4/5/6 同理） | `1,2;3,4` | `List_TupleN.tuple` + `.list` |
| `Map<K,Tuple2<P,P>>`（Tuple3/4/5/6 同理） | `atk:5,10;def:3,8` | `Map_TupleN.kv/.tuple/.entry` |
| `Map<K,List<P>>` | `hp:1,2,3;mp:4,5` | `Map_List.kv/.item/.entry` |
| `List<List<P>>` | `1,2;3,4` | `List_List.list`（外层，默认 `;`）+ `.item`（内层，默认 `,`） |
| `List<List<List<P>>>` | `1,2:3,4;5,6:7,8` | `List_List_List.list`（外层 `;`）+ `.middle`（`:`）+ `.item`（`,`）；P 可为标量 / `@Table` / `@Enum` |
| `List<Map<K,V>>` | `atk:10,hp:50;def:5` | `List_Map.list`（`;`）+ `.entry`（`,`）+ `.kv`（`:`） |
| `Map<K,Map<K2,V>>` | `1:gold=100,exp=10;2:gold=200` | `Map_Map.kv`（`:`）+ `.entry`（`;`）+ `.inner_kv`（`=`）+ `.inner_entry`（`,`） |
| `@SomeTable` / `@SomeEnum` | `1001` | — |

语言兼容策略：能补生成物就补（如 Go `Set<bool>` 有专属 `parseSetBool`）；语言没有对应概念时做
显式降级（GDScript 无 Set → Array；TS 数字 Map key 在对象里变字符串 key；复合类型内 enum 引用退化为 int）。
解析器不认识/不支持的嵌套直接报错，不做静默兜底。

Map 的 key 用 `int` / `long` / `float` / `double` / `str`。`bool` key 解析器不拦，但 UI 类型选择器不提供、
生成代码也没验证过——别用。

## 引用 `@Xxx`

- `Xxx` 必须是本项目的 table 或 enum 段名（大小写敏感、PascalCase）。
- 数据里存的是 int id；空值 = "无引用"。
- **可以嵌套**：`List<@Item>`、`Map<int,@Hero>`、`Tuple2<@A,@B>` 都合法。
- 目标不能是 constant（常量没有 id）。
- 引用到不存在的 id 会让 `validate` 失败——所以**先建被引用的表/枚举，再写引用方**。

### 生成代码里的样子

| 引用目标 | Java | Go | Lua |
|---|---|---|---|
| enum | `XxxEnum` | 具名 int 类型 | int |
| table | `int` | `int32` | int |

## 非法组合

| 写法 | 原因 |
|---|---|
| `List<Map<K,Map<..>>>` / `Map<K,Map<K2,Map<..>>>` / `Set<List<P>>` / `List<Set<P>>` | 只允许两层，且内层只能是基础类型 / 引用 |
| `Set<Tuple2<..>>` | Set 元素只能是基础类型 / 引用 |
| `List<List<List<@Struct>>>` | 三层列表叶子只能是标量 / `@Table` / `@Enum`，不接受 Struct 引用 |
| `List<txt>` / `Map<str,txt>` | `txt` 不能嵌套 |
| `List<date>` / `Tuple2<int,date>` / `Map<str,date>` | `date` 不能嵌套；唯一例外是 `List<List<List<date>>>` / `date[][][]` 的叶子 |
| `Map<bool,P>` | 解析器不拦，但生成代码没验证过；改用 int / str key |
| `Tuple1<..>` / `Tuple7<..>` | 只有 2/3/4/5/6 |
| `int[][][][]` | 数组最多三层 |
| `txt[]` / `List<int>[]` / `@Struct[]` | 数组叶子只能是基础标量（含 `str`）或 `@Ref`；Struct 列只支持 `@Struct` / `List<@Struct>` |

## 空值

单元格留空是合法的，表示"未设置"：

| 类型 | 空值语义 |
|---|---|
| `int` / `long` / `date` / `float` / `double` | `0` / `0.0`（date 的 0 = 1970-01-01） |
| `str` / `txt` | `""` |
| `bool` | `false` |
| List / Set / Map | 空集合 |
| `T[]` / `T[][]` / `T[][][]` | 空数组 |
| `@Ref` | 无引用（id 0） |

但**集合内部不能有空元素**：`1;;3`、`a:1;;b:2` 都会被拒绝。中文标点 `，；：、` 在任何单元格里都非法。

## 字段 / 常量 / 枚举条目：不能用的名字

首字符与字符集规则见 SKILL.md；另外这三套关键字取**并集**，命中即报错。

```text
# Java (53)
abstract assert boolean break byte case catch char class const continue default do
double else enum extends final finally float for goto if implements import
instanceof int interface long native new package private protected public return
short static strictfp super switch synchronized this throw throws transient try
void volatile while true false null

# Go (25)
break case chan const continue default defer else fallthrough for func go goto if
import interface map package range return select struct switch type var

# Lua (22)
and break do else elseif end false for function goto if in local nil not or
repeat return then true until while
```

常见踩坑：`type`、`map`、`range`、`class`、`interface`、`default`、`new`、`end`。
换成 `kind` / `category` / `class_id` / `map_kind` 之类。

## 设计习惯

1. **固定集合宁可开枚举**：职业、品质、资源类型 → 一个 `enum` 段 + `@XxxEnum`，比裸 `str` 安全。
2. **Map 的 key 优先用枚举 id**（`Map<int,int>` + `@AttrEnum`），别用 `Map<str,int>` 硬编码字符串。
3. **跨表关联用 `@Table`**，别用 int 裸存。
4. **定长数值组用 Tuple**（坐标、区间、min/max）；字段超过 6 个就拆子表。
5. `long` 留给时间戳 / 大计数；实体 id 用 `int`。
6. 需要换行 / 竖线的长文本用 `txt`，不要硬塞进 `str`。
