use std::path::PathBuf;

use crate::enums::{
    Encoding, LineEnding, JsonEmptyAs, XmlEmptyAs, LogLevel,
    PickerTrigger, RefPickerStrategy, ProjectSort,
};
use crate::schema_model::{SchemaMetadata, TblSchema};
pub use crate::schema_model::GroupStorage;
pub use crate::rules::{
    builtin_rules, effective_rules, function_spec, CompareOp, Condition, FunctionSpec,
    FunctionStatus, Granularity, NodeMode, ParamKind, Rule, RuleExpr, RuleKind, RuleScope,
    RuleSource, RuleTarget, Severity, ValueExpr, FUNCTIONS,
};

/// 项目状态：区分已落盘 vs 未落盘
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectState {
    /// 从磁盘加载的已存盘项目
    Loaded,
    /// 新建的未落盘项目（待保存）
    Pending,
}

impl ProjectState {
    pub fn is_loaded(&self) -> bool {
        matches!(self, ProjectState::Loaded)
    }

    pub fn is_pending(&self) -> bool {
        matches!(self, ProjectState::Pending)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// CLI 的 `-w` workdir：`tablet.toml` 与 `gen/` 所在目录。仓库级，全局共享。
    pub workdir: PathBuf,
    /// 当前 Project 的根目录：`project.tblmanifest` / `config/` 在它下面。
    /// - 多 Project 模式：`<workdir>/projects/<id>/`
    pub project_root: PathBuf,
    /// 项目配置（来自 project.toml），业务逻辑使用。
    pub config: ProjectConfig,
    /// 运行时投影：meta / separators / 节点索引来自 manifest，字段由数据文件补全。
    /// - `schema.meta.id / name / created_at / source_template* / category / version` = 项目身份
    /// - `schema.sections` = 节点索引 / storage / 规则 / display，由 ops 在 group/node 变动时增量同步
    pub schema: TblSchema,
    /// 上次落盘时的 `schema.meta` / `schema.separators` 快照。
    ///
    /// **只有这两样是项目「自己的属性」**——`schema.sections` 是 groups 的投影
    /// （`schema_from_project` 只读组名 / 节点名 / 列定义 / `# @display`），
    /// 拿它跟一份快照比等于把缓存和自己的副本对一遍。所以这里不存 `original_schema`。
    /// 见 [`Project::schema_changed`]。
    pub original_meta: SchemaMetadata,
    pub original_separators: crate::types::SeparatorsSection,
    /// 上次落盘时的 `[export]`（住在 `project.toml`，与 `project.tblmanifest` 是两个文件）。
    /// 语义同上：只在 load / save 两个点写。
    pub original_export: ExportConfig,
    /// 上次落盘时的 `[validate]`。语义同 `original_export`。
    pub original_validate: ValidateConfig,
    pub groups: Vec<Group>,
    /// 项目状态：Loaded（已落盘）或 Pending（待保存）。
    /// save 时 Pending 项目会先 create_dir_all，然后切换为 Loaded。
    pub state: ProjectState,
    /// 启动加载时发现、但不妨碍继续启动的问题（目前是 xlsx 组 / sheet 从工作簿消失）。
    /// 仅内存，不参与落盘；由 GUI / CLI 打进日志。项目加载后这些节点已从
    /// `schema.sections` 与 `project.tblmanifest` 移除。
    pub load_warnings: Vec<String>,
}

impl Project {
    /// 数据目录：当前 Project 的 .tbl 根目录 `<project_root>/config/`
    pub fn data_dir(&self) -> PathBuf {
        self.project_root.join("config")
    }

    /// 缓存目录：当前 Project 的 .tbl-cache 目录 `<project_root>/.tbl-cache/`
    pub fn cache_dir(&self) -> PathBuf {
        self.project_root.join(".tbl-cache")
    }

    /// 导出根：Project 导出目录 `<project_root>/`（每个 Project 独立 gen/，避免互相覆盖）
    pub fn export_root(&self) -> &std::path::Path {
        self.project_root.as_path()
    }

    /// 从 `groups` 重推 `schema.sections`（`meta` / `separators` 原样保留）。
    ///
    /// 单纯刷新投影缓存，**不碰任何"脏"状态**——脏是算出来的（见
    /// [`Project::schema_changed`]），没有可以写错的标。
    pub fn resync_schema(&mut self) {
        let previous_sections = std::mem::take(&mut self.schema.sections);
        let mut s = crate::schema_projection::schema_from_project(&self.groups, false);
        // 组是按目录名排序加载的，manifest 的段序却是创建 / 上次保存时的顺序。
        // 不沿用旧段序的话，加载后第一次保存就会把整份 manifest 重排一遍——
        // 内容语义没变，git 却多出一堆挪动。
        s.sections = preserve_section_order(s.sections, &previous_sections);
        s.meta = self.schema.meta.clone();
        s.separators = self.schema.separators.clone();
        self.schema = s;
    }

    /// 结构上是否偏离盘上：`meta` / `separators` 或任一子节点的 `schema_changed()`。
    ///
    /// 项目「自己的属性」只有 `meta` 与 `separators`；`schema.sections` 是 groups 的
    /// 投影，所以结构变化由**子节点自己**回答（`Group::schema_changed`），不在这里
    /// 另存一份快照去比——那等于把缓存和它自己的副本对一遍。
    ///
    /// **这不是「`project.tblmanifest` 要不要写」的判据。** 列定义（desc / type /
    /// export）变了这里也为真，但 manifest 不记字段行，重写出来是同一份字节，只会白刷
    /// mtime。落盘判据是文本比较，见 `ops::save_project_files`。
    pub fn schema_changed(&self) -> bool {
        self.state.is_pending()
            || self.schema.meta != self.original_meta
            || self.schema.separators != self.original_separators
            || self.groups.iter().any(|g| g.schema_changed())
    }

    /// 这个项目现在写盘会有任何东西落地吗——**UI 树的项目行 🟡** 就是它。
    ///
    /// 与 [`schema_changed`](Self::schema_changed) 的区别：这里子层用 `is_dirty()`，
    /// 连"只改了一个格子的值"也算（那个格子确实要写进 .tbl，只是不动 schema 文件）。
    pub fn is_dirty(&self) -> bool {
        self.state.is_pending()
            || self.schema.meta != self.original_meta
            || self.schema.separators != self.original_separators
            || self.toml_changed()
            || self.groups.iter().any(|g| g.is_dirty())
    }

    /// `project.toml` 现在写盘会和盘上不一样吗。
    ///
    /// 这个文件里是项目的完整配置（`[export]` / `[validate]`），与 `schema_changed()`
    /// 管的是**两个不同的文件**，所以要分开问：改设置不该顺手重写
    /// `project.tblmanifest`，反之亦然。
    ///
    /// 注意：**首次保存不看这个谓词**——文件缺席时即使没改过也要写一份完整配置
    /// （`save_project_files` 的条件是 `toml_changed() || !path.is_file()`，@02.26.3）。
    pub fn toml_changed(&self) -> bool {
        self.config.export != self.original_export
            || self.config.validate != self.original_validate
    }

    /// 项目的「自己的属性」有没有偏离盘上——`meta` / `separators`（进 `project.tblmanifest`）
    /// 加 `[export]`（进 `project.toml`）。
    ///
    /// **刻意不含 `groups`**：那些是数据与结构，这个谓词喂给项目设置的「全部还原」按钮，
    /// 而那个按钮还原不了数据改动，不该为它们亮起来。
    pub fn settings_changed(&self) -> bool {
        self.schema.meta != self.original_meta
            || self.schema.separators != self.original_separators
            || self.toml_changed()
    }

    /// 把 `meta` / `separators` / `[export]` 三块整体还原成盘上的样子。
    ///
    /// 与节点上的 [`Table::revert_to_saved`] 是同一条路径的两种粒度：都是「把
    /// `original_*` 写回状态」。连续撤销已经落地后，调用方（项目设置）会把这次
    /// 写回包进一条普通历史记录，因此撤销/重做也能回到还原前后的状态；
    /// 这里仍然只负责写回内容，不碰历史栈。
    pub fn revert_settings(&mut self) {
        self.schema.meta = self.original_meta.clone();
        self.schema.separators = self.original_separators.clone();
        self.config.export = self.original_export.clone();
        self.config.validate = self.original_validate.clone();
    }
}

/// 按上一次的段序（加载时即 manifest 顺序）排列新投影；新出现的节点保持投影
/// 里的相对顺序追加到末尾。这样「只改数据」不会把 manifest 段落搬来搬去。
fn preserve_section_order(
    mut sections: Vec<crate::schema_model::SchemaSection>,
    previous: &[crate::schema_model::SchemaSection],
) -> Vec<crate::schema_model::SchemaSection> {
    use std::collections::HashMap;
    let mut rank: HashMap<(&str, &str), usize> = HashMap::new();
    for (i, sec) in previous.iter().enumerate() {
        rank.entry((sec.group.as_str(), sec.name.as_str())).or_insert(i);
    }
    let tail = previous.len();
    // 稳定排序：没匹配到旧段序的节点（新增）彼此保持原顺序。
    sections.sort_by_key(|sec| {
        rank.get(&(sec.group.as_str(), sec.name.as_str())).copied().unwrap_or(tail)
    });
    sections
}

/// `tablet.toml` 反序列化的顶层结构（全局配置）。
/// `[project]` 段对应 `ProjectManagementConfig`（项目管理状态）；
/// 其它段（export / ui / separators）是所有 Project 共享的工作空间默认值。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct GlobalConfig {
    /// 项目管理配置段：`[project]`。
    #[serde(default = "default_project_management_section", rename = "project")]
    pub project_management: ProjectManagementConfig,
    #[serde(default)]
    pub export: Option<ExportConfig>,
    #[serde(default)]
    pub ui: Option<UiConfig>,
    #[serde(default)]
    pub separators: crate::types::SeparatorsSection,
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            project_management: default_project_management_section(),
            export: Some(ExportConfig::default()),
            ui: Some(UiConfig::default()),
            separators: crate::types::SeparatorsSection::default(),
        }
    }
}

fn default_project_management_section() -> ProjectManagementConfig {
    ProjectManagementConfig {
        last_project: String::new(),
        opened_projects: Vec::new(),
        project_sort: crate::enums::ProjectSort::default(),
        project_order: Vec::new(),
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct ExportConfig {
    pub json: Option<JsonExport>,
    pub xml: Option<XmlExport>,
    pub server: Option<ServerExport>,
    pub client: Option<ClientConfig>,
    #[serde(default)]
    pub encoding: Option<Encoding>,
    #[serde(default)]
    pub line_ending: Option<LineEnding>,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            json: Some(JsonExport::default()),
            xml: Some(XmlExport::default()),
            server: Some(ServerExport::default()),
            client: Some(ClientConfig::default()),
            encoding: Some(Encoding::Utf8),
            line_ending: Some(LineEnding::Lf),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct JsonExport {
    #[serde(default)]
    pub empty_as: Option<JsonEmptyAs>,
}

impl Default for JsonExport {
    fn default() -> Self {
        Self {
            empty_as: Some(JsonEmptyAs::Null),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct XmlExport {
    #[serde(default)]
    pub empty_as: Option<XmlEmptyAs>,
}

impl Default for XmlExport {
    fn default() -> Self {
        Self {
            empty_as: Some(XmlEmptyAs::Empty),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct ServerExport {
    pub data_output: Option<String>,
    pub java: Option<JavaExport>,
    pub go: Option<GoExport>,
    pub cpp: Option<CppExport>,
    pub csharp_dotnet: Option<DotNetExport>,
    pub typescript: Option<ServerTypeScriptExport>,
}

impl Default for ServerExport {
    fn default() -> Self {
        Self {
            data_output: Some("gen/server/data".to_string()),
            java: Some(JavaExport::default()),
            go: Some(GoExport::default()),
            cpp: Some(CppExport::default()),
            csharp_dotnet: Some(DotNetExport::default()),
            typescript: Some(ServerTypeScriptExport::default()),
        }
    }
}

/// Java 服务端导出
///
/// `deny_unknown_fields`：`[export.server.java]` 下拼错的键要直接报错，不能被 serde 静默吞掉
/// （与 ServerTypeScriptExport 同样的理由，见 @11.3.1 A3 那次事故）。
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct JavaExport {
    pub package: Option<String>,
    pub code_output: Option<String>,
    /// 用 Lombok 的 `@Getter` 代替逐字段手写 getter，默认开。
    ///
    /// 导出侧只写注解，不打包也不附带 lombok.jar —— 消费方自己加编译期依赖。
    /// 代价与坑（不打包 jar、`boolean` 字段变 `isXxx()`、JDK 23+ 要显式开注解处理）见 @11.3.4。
    #[serde(default)]
    pub lombok: Option<bool>,

    /// 产物里带上「业务扩展保留区间」：类型末尾一对 `// <TBL-CUSTOM-*> ` 标记，
    /// 重新导出时把标记**之间**的手写代码原样搬过去（区间外一律重新生成）。
    ///
    /// 默认 **true**——生成产物默认就带标记，不需要它的人显式关掉。
    /// 契约与边界情况见 @02.11 与 @11.3.4。
    #[serde(default)]
    pub custom_regions: Option<bool>,
}

impl Default for JavaExport {
    fn default() -> Self {
        Self {
            package: Some("com.game.config".to_string()),
            code_output: Some("gen/server/java".to_string()),
            lombok: Some(true),
            custom_regions: Some(true),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct GoExport {
    pub package: Option<String>,
    pub code_output: Option<String>,

    /// 产物里带上「业务扩展保留区间」：类型末尾一对 `// <TBL-CUSTOM-*> ` 标记，
    /// 重新导出时把标记**之间**的手写代码原样搬过去（区间外一律重新生成）。
    ///
    /// 默认 **true**——生成产物默认就带标记，不需要它的人显式关掉。
    /// 契约与边界情况见 @02.11 与 @11.3.4。
    #[serde(default)]
    pub custom_regions: Option<bool>,
}

impl Default for GoExport {
    fn default() -> Self {
        Self {
            package: Some("config".to_string()),
            code_output: Some("gen/server/go".to_string()),
            custom_regions: Some(true),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct CppExport {
    pub namespace: Option<String>,
    pub code_output: Option<String>,
    #[serde(default)]
    pub json_lib: Option<crate::enums::CppJsonLib>,

    /// 产物里带上「业务扩展保留区间」：类型末尾一对 `// <TBL-CUSTOM-*> ` 标记，
    /// 重新导出时把标记**之间**的手写代码原样搬过去（区间外一律重新生成）。
    ///
    /// 默认 **true**——生成产物默认就带标记，不需要它的人显式关掉。
    /// 契约与边界情况见 @02.11 与 @11.3.4。
    #[serde(default)]
    pub custom_regions: Option<bool>,
}

impl Default for CppExport {
    fn default() -> Self {
        Self {
            namespace: Some("game::config".to_string()),
            code_output: Some("gen/server/cpp".to_string()),
            json_lib: Some(crate::enums::CppJsonLib::Nlohmann),
            custom_regions: Some(true),
        }
    }
}

/// .NET 服务端导出
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct DotNetExport {
    pub namespace: Option<String>,
    pub code_output: Option<String>,

    /// `TblBin.cs` 是否使用 `BinaryPrimitives` + Span；不写按 runtime 默认
    /// （.NET = true，Unity = false，Godot = true）。
    #[serde(default)]
    pub span: Option<bool>,

    /// 产物里带上「业务扩展保留区间」：类型末尾一对 `// <TBL-CUSTOM-*> ` 标记，
    /// 重新导出时把标记**之间**的手写代码原样搬过去（区间外一律重新生成）。
    ///
    /// 默认 **true**——生成产物默认就带标记，不需要它的人显式关掉。
    /// 契约与边界情况见 @02.11 与 @11.3.4。
    #[serde(default)]
    pub custom_regions: Option<bool>,
}

impl Default for DotNetExport {
    fn default() -> Self {
        Self {
            namespace: Some("Game.Config.Server".to_string()),
            code_output: Some("gen/server/csharp".to_string()),
            span: Some(true),
            custom_regions: Some(true),
        }
    }
}

/// Unity 客户端 C# 导出
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct UnityCSharpExport {
    pub namespace: Option<String>,
    pub code_output: Option<String>,

    /// `TblBin.cs` 是否使用 `BinaryPrimitives` + Span；默认 false（兼容 Unity 2021），
    /// 新版 Unity 可显式打开。
    #[serde(default)]
    pub span: Option<bool>,

    /// 产物里带上「业务扩展保留区间」：类型末尾一对 `// <TBL-CUSTOM-*> ` 标记，
    /// 重新导出时把标记**之间**的手写代码原样搬过去（区间外一律重新生成）。
    ///
    /// 默认 **true**——生成产物默认就带标记，不需要它的人显式关掉。
    /// 契约与边界情况见 @02.11 与 @11.3.4。
    #[serde(default)]
    pub custom_regions: Option<bool>,
}

impl Default for UnityCSharpExport {
    fn default() -> Self {
        Self {
            namespace: Some("Game.Config.Client".to_string()),
            code_output: Some("gen/client/csharp_unity".to_string()),
            span: Some(false),
            custom_regions: Some(true),
        }
    }
}

/// Godot 客户端 C# 导出
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct GodotCSharpExport {
    pub namespace: Option<String>,
    pub code_output: Option<String>,

    /// `TblBin.cs` 是否使用 `BinaryPrimitives` + Span；不写按 runtime 默认
    /// （Godot 4 = true）。
    #[serde(default)]
    pub span: Option<bool>,

    /// 产物里带上「业务扩展保留区间」：类型末尾一对 `// <TBL-CUSTOM-*> ` 标记，
    /// 重新导出时把标记**之间**的手写代码原样搬过去（区间外一律重新生成）。
    ///
    /// 默认 **true**——生成产物默认就带标记，不需要它的人显式关掉。
    /// 契约与边界情况见 @02.11 与 @11.3.4。
    #[serde(default)]
    pub custom_regions: Option<bool>,
}

impl Default for GodotCSharpExport {
    fn default() -> Self {
        Self {
            namespace: Some("Game.Config.Client".to_string()),
            code_output: Some("gen/client/csharp_godot".to_string()),
            span: Some(true),
            custom_regions: Some(true),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct ClientConfig {
    pub lua: Option<LuaExport>,
    pub gdscript: Option<GdScriptExport>,
    pub typescript: Option<ClientTypeScriptExport>,
    pub csharp_unity: Option<UnityCSharpExport>,
    pub csharp_godot: Option<GodotCSharpExport>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            lua: Some(LuaExport::default()),
            gdscript: Some(GdScriptExport::default()),
            typescript: Some(ClientTypeScriptExport::default()),
            csharp_unity: Some(UnityCSharpExport::default()),
            csharp_godot: Some(GodotCSharpExport::default()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct LuaExport {
    pub output: Option<String>,
}

impl Default for LuaExport {
    fn default() -> Self {
        Self {
            output: Some("gen/client".to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct GdScriptExport {
    pub output: Option<String>,
}

impl Default for GdScriptExport {
    fn default() -> Self {
        Self {
            output: Some("gen/client/gdscript".to_string()),
        }
    }
}

// 注意：两个 TS 导出段都开了 deny_unknown_fields。产物统一为 ESM 源码后，
// 老配置里残留的 `module_kind = "..."` 会在加载时直接报错，而不是被静默忽略
// ——见 docs/11 §3.1 A3。
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ServerTypeScriptExport {
    pub output: Option<String>,
}

impl Default for ServerTypeScriptExport {
    fn default() -> Self {
        Self {
            output: Some("gen/server/typescript".to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClientTypeScriptExport {
    pub output: Option<String>,
}

impl Default for ClientTypeScriptExport {
    fn default() -> Self {
        Self {
            output: Some("gen/client/typescript".to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct UiConfig {
    #[serde(default = "default_true")]
    pub auto_commit_on_blur: bool,
    #[serde(default)]
    pub realtime_validate: bool,
    #[serde(default)]
    pub log_level: Option<LogLevel>,
    #[serde(default)]
    pub ref_picker: RefPickerConfig,
    /// 表头 picker 单元格（Table type/export 行）的呼出方式：Single | Double
    /// 默认 Single：表头每列一格、几乎不批量改，单击直出选择器更顺手。
    #[serde(default = "default_picker_trigger_header")]
    pub picker_trigger_header: PickerTrigger,
    /// 数据区 picker 单元格（Ref / Constant type / export 列）的呼出方式：Single | Double
    /// 默认 Double：让单击保留为"瞄准选中"，是 Ctrl+C/V 批量复制 ref id / enum 值的前提。
    #[serde(default = "default_picker_trigger_data")]
    pub picker_trigger_data: PickerTrigger,
    /// 模板/Project 列表里展示 id 还是 name；默认 false → 显示 name。
    /// 切换效果类似枚举显示 id/name。Project 实际目录始终用 id；此开关只决定**显示文本**。
    #[serde(default)]
    pub show_meta_id: bool,
    /// 是否允许 Constant 表使用 @Xxx 引用类型。
    /// 默认 true：常量值经常需要指向某条 table/enum 项（如 default_hero = @HeroType:1）。
    /// 设 false 则恢复早期行为，schema 校验会把 constant 段里的 @Xxx 报为 ConstantRefForbidden。
    #[serde(default = "default_true")]
    pub constant_ref_allowed: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            auto_commit_on_blur: true,
            realtime_validate: false,
            log_level: Some(LogLevel::Debug),
            ref_picker: RefPickerConfig::default(),
            picker_trigger_header: PickerTrigger::Single,
            picker_trigger_data: PickerTrigger::Double,
            show_meta_id: false,
            constant_ref_allowed: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct RefPickerConfig {
    /// 引用选择弹窗对 Table 的列展示策略：
    /// - Auto（默认）：id + 最多 2 个 export=cs 且类型为字符串的辅助列
    /// - Full：schema 全部字段（除了 export=- 不导出列）
    #[serde(default)]
    pub default_strategy: RefPickerStrategy,
}

fn default_picker_trigger_header() -> PickerTrigger { PickerTrigger::Single }
fn default_picker_trigger_data() -> PickerTrigger { PickerTrigger::Double }

fn default_true() -> bool { true }

/// `[project]` toml 段：仓库级项目管理配置，不随 Project 切换。
///
/// 持有 Project 列表管理状态（启动 last_project / 已打开列表 / 排序）。
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct ProjectManagementConfig {
    /// 启动时进入的 Project id；为空 = 扫到的第一个。
    #[serde(default)]
    pub last_project: String,
    /// 启动时自动打开的 Project id 列表（DBeaver-style 多 Project 工作空间）。
    /// 为空时仅打开 `last_project`。
    #[serde(default)]
    pub opened_projects: Vec<String>,
    /// 项目排序方式：Id / Name / Open / Created / Manual
    #[serde(default)]
    pub project_sort: ProjectSort,
    /// project_sort = Manual 时使用：用户拖拽得到的 id 序列。
    #[serde(default)]
    pub project_order: Vec<String>,
}

/// 校验级别的处理方式（项目级「验证设置」，@01.10.7）。
///
/// 照 EDA 的 DRC 思路：级别本身只表达「多严重」，**要不要拦保存是策略**。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SeverityAction {
    /// 阻断保存；同时进红框 / 树上 `!`。
    #[default]
    Block,
    /// 只提示：进日志、状态栏、工具栏计数，不拦保存。
    Report,
    /// 完全忽略：不产生任何结果。
    Ignore,
}

impl SeverityAction {
    pub fn as_str(self) -> &'static str {
        match self {
            SeverityAction::Block => "block",
            SeverityAction::Report => "report",
            SeverityAction::Ignore => "ignore",
        }
    }

    /// UI 下拉用的中文标签。
    pub fn label(self) -> &'static str {
        match self {
            SeverityAction::Block => "阻断保存",
            SeverityAction::Report => "仅提示",
            SeverityAction::Ignore => "忽略",
        }
    }

    pub fn from_index(i: i32) -> Self {
        match i {
            1 => SeverityAction::Report,
            2 => SeverityAction::Ignore,
            _ => SeverityAction::Block,
        }
    }

    pub fn to_index(self) -> i32 {
        match self {
            SeverityAction::Block => 0,
            SeverityAction::Report => 1,
            SeverityAction::Ignore => 2,
        }
    }
}

/// 项目级校验策略：每个级别一个动作。
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ValidateConfig {
    pub error: SeverityAction,
    pub warning: SeverityAction,
    pub info: SeverityAction,
}

impl Default for ValidateConfig {
    fn default() -> Self {
        Self {
            error: SeverityAction::Block,
            warning: SeverityAction::Report,
            info: SeverityAction::Ignore,
        }
    }
}

impl ValidateConfig {
    pub fn action(&self, severity: Severity) -> SeverityAction {
        match severity {
            Severity::Error => self.error,
            Severity::Warning => self.warning,
            Severity::Info => self.info,
        }
    }

    /// 给 UI 用的三项（级别, 动作）。
    pub fn entries(&self) -> [(Severity, SeverityAction); 3] {
        [
            (Severity::Error, self.error),
            (Severity::Warning, self.warning),
            (Severity::Info, self.info),
        ]
    }
}

/// 项目级配置（来自 project.toml）。
/// 包含项目的导出配置，新建项目时从全局配置拷贝初始值，之后独立维护。
///
/// 注意：
/// - UI 配置仅在全局级别（GlobalConfig），项目级不支持覆盖。
/// - 分隔符配置存储在 TblSchema 中，不在此处。
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize, Default)]
pub struct ProjectConfig {
    #[serde(default)]
    pub export: ExportConfig,
    /// 校验策略（@01.10.7）：每个级别是阻断保存 / 仅提示 / 忽略。
    #[serde(default)]
    pub validate: ValidateConfig,
}

/// 一个组的数据落在什么容器里。**一组一种后端，不混存**（@02.27）。
///
/// | 后端 | 结构真相源 | 数据真相源 |
/// |---|---|---|
/// | `Tbl`  | 各 `.tbl` 自己（自描述） | 各 `.tbl` |
/// | `Xlsx` | workbook 的 4 行表头 | `config/<group>.xlsx` 的 sheet |
///
/// 节点（`Table` / `Constant` / `EnumDef`）在内存里两种后端完全同型，
/// 所以差别只在「加载时从哪读、保存时往哪写」，不在模型里。
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    /// 上次落盘时的组名。改名不在改名那一刻动盘，只记在这里，save 时才搬目录。
    /// 语义同 `Table::original_name`：**只在 load / save 两个点写**。
    pub original_name: String,
    pub dir: PathBuf,
    pub tables: Vec<Table>,
    pub constants: Vec<Constant>,
    pub enums: Vec<EnumDef>,
    pub structs: Vec<StructDef>,
    pub is_new: bool,
    /// 存储后端（@02.27）。Tbl 组用不到 workbook 路径，Xlsx 组由 [`Group::book_path`] 推导。
    pub storage: GroupStorage,
    /// 加载时 workbook 的 `(mtime, size)`；保存前用来发现「外部改过」。
    /// Tbl 组恒为 `None`。
    pub book_stamp: Option<(std::time::SystemTime, u64)>,
}

impl Group {
    /// Xlsx 组的工作簿路径 `dir/<name>.xlsx`。Xlsx 组的 `dir` 是 `config` 根；
    /// Tbl 组的 `dir` 是自己的组目录。
    pub fn book_path(&self) -> PathBuf {
        self.dir.join(format!("{}.xlsx", self.name))
    }

    pub fn is_xlsx(&self) -> bool {
        self.storage == GroupStorage::Xlsx
    }

    /// 影响 `project.tblmanifest` 的改动：自己的名字 / 新增，或**任何子节点**。
    /// 「A.B.C 里只有 C 改了」在这里体现为 C 说 true，A 和 B 只是把它聚合上来。
    pub fn schema_changed(&self) -> bool {
        self.is_new
            || self.original_name != self.name
            || self.tables.iter().any(|t| node_pending(t.deleted, t.saved, t.schema_changed()))
            || self.constants.iter().any(|c| node_pending(c.deleted, c.saved, c.schema_changed()))
            || self.enums.iter().any(|e| node_pending(e.deleted, e.saved, e.schema_changed()))
            || self.structs.iter().any(|s| node_pending(s.deleted, s.saved, s.schema_changed()))
    }

    /// UI 树投影用：连「只改了数据」也算（那个格子确实要写进 .tbl）。
    pub fn is_dirty(&self) -> bool {
        self.is_new
            || self.original_name != self.name
            || self.tables.iter().any(|t| node_pending(t.deleted, t.saved, t.dirty))
            || self.constants.iter().any(|c| node_pending(c.deleted, c.saved, c.dirty))
            || self.enums.iter().any(|e| node_pending(e.deleted, e.saved, e.dirty))
            || self.structs.iter().any(|s| node_pending(s.deleted, s.saved, s.dirty))
    }
}

/// 一个叶子节点「save 会不会有动作」。
///
/// 软删的节点不再看它自己的 `dirty`：删掉一个**落过盘**的节点 save 要 remove 文件
/// （算有动作），而「新建了又没保存就删掉」的节点盘上从来没有过、save 什么也不做。
fn node_pending(deleted: bool, saved: bool, changed: bool) -> bool {
    if deleted { saved } else { changed }
}

/// 校验级别（@01.10.7）：错误拦保存，警告只提示。
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub name: String,
    /// 上次落盘时的表名，`.tbl` 在盘上叫什么。
    ///
    /// **只在 load / save 两个点写，改名时不动**——这正是连续改名 A→B→C 仍然
    /// 找得到 `A.tbl` 的原因；若记成「上一次改名前叫什么」，第二次改名就把 A
    /// 覆盖掉，save 时会去找一个不存在的 `B.tbl`。
    /// 与 `original_records` / `original_fields` 同源：都是「上次落盘时的样子」。
    pub original_name: String,
    pub path: PathBuf,
    pub schema: TableSchema,
    pub records: Vec<Vec<String>>,
    pub dirty: bool,
    pub deleted: bool,
    /// 上次落盘时的 records 快照，用于 update_dirty() 比对。
    pub original_records: Vec<Vec<String>>,
    /// 上次落盘时的 schema.fields 快照，用于检测表头变更。
    pub original_fields: Vec<FieldDef>,
    pub saved: bool,
    /// 文件格式版本。load 时检测，save 时按原版本序列化。
    /// 新建表默认 V3。
    pub fmt_ver: crate::tbl::TblVersion,
    /// 被引用展示列（@10）：被 `@本表` 引用时展示哪一列。`None` = 显示原始 id；
    /// `Some(列名)` = 展示该列（须为 str/int/txt 叶子类型）。
    /// 持久化在 project.tblmanifest 段内的 `# @display` 行；本字段是运行时真相源。
    pub display_field: Option<String>,
    /// 上次落盘时的 `display_field`。`# @display` 写在 project.tblmanifest 里，
    /// 所以要进 `schema_changed()`（@02.26.2）。
    pub original_display_field: Option<String>,
    /// 节点级校验规则（@01.10.7）。顺序即优先级；只存 project.tblmanifest，不写 `.tbl`。
    pub rules: Vec<Rule>,
    /// 上次落盘时的 `rules` 快照。语义同 `original_display_field`。
    pub original_rules: Vec<Rule>,
}

impl Table {
    /// 影响 `project.tblmanifest` 的改动。
    ///
    /// **不含 `records`**——改一个格子的值会让本表要写盘，但 schema 文件一个字都不用动。
    /// 父层的聚合必须用这个而不是 `dirty`，否则每次单元格编辑都会把 schema 标脏。
    pub fn schema_changed(&self) -> bool {
        // 改名也是一次未落盘的改动：盘上还是旧文件名，save 时才搬。
        self.original_name != self.name
            || self.schema.fields != self.original_fields
            || self.original_display_field != self.display_field
            || self.rules != self.original_rules
    }

    /// 这个 `.tbl` 现在写盘会和盘上不一样吗。UI 树节点行 🟡 就是它。
    pub fn update_dirty(&mut self) {
        self.dirty = self.records != self.original_records || self.schema_changed();
    }

    /// 单元格级别的 dirty 快速路径：绝大多数编辑只是把某格改成新值，
    /// 直接 O(1) 置脏；只有「改回盘上原值」时才退回全表比较。
    /// 10 万行 × 20 列时，每次 keystroke 做 200 万字符串比较会明显拖慢编辑。
    pub fn update_dirty_after_cell(&mut self, row: usize, col: usize) {
        let cur = self.records.get(row).and_then(|r| r.get(col));
        let orig = self.original_records.get(row).and_then(|r| r.get(col));
        if cur != orig {
            self.dirty = true;
        } else {
            self.update_dirty();
        }
    }

    /// 把盘上的样子写回来（内容 + 结构 + 身份四样）。
    ///
    /// **不含「存在性」**：新建未保存的节点压根没有盘上的样子（见 [`revertable`]），
    /// 软删的节点还原了内容也仍然是删着的——那两件事归右键的新建/删除管，不混进「还原」。
    ///
    /// 改名**不需要任何文件系统动作**：改名本来就不在改名那一刻动盘（C2，@02.26.1），
    /// 名字改回 `original_name` 等价于从没改过，save 时也不会去搬文件。
    pub fn revert_to_saved(&mut self) {
        self.records = self.original_records.clone();
        self.schema.fields = self.original_fields.clone();
        self.name = self.original_name.clone();
        self.display_field = self.original_display_field.clone();
        self.rules = self.original_rules.clone();
        self.update_dirty();
    }

    /// 「还原」按钮该不该亮：盘上得有它，而且它现在和盘上不一样。
    pub fn revertable(&self) -> bool {
        self.saved && self.dirty
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableSchema {
    pub fields: Vec<FieldDef>,
}

impl TableSchema {
    pub fn index_col(&self) -> Option<usize> {
        self.fields.iter().position(|f| !f.is_aux() && f.name == "id")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldDef {
    pub name: String,
    pub desc: String,
    pub tbl_type: String,
    pub export: Export,
    /// 辅助列元数据：`Some` = 不参与校验 / 引用 / 导出，只随表格展示与保存。
    /// `name` 是内部唯一 key（`aux_1` 等），原始表头/非法 export 放这里。
    pub aux: Option<AuxMeta>,
    /// xlsx 组里这一列在 workbook 的源列号（1-based）。保存时优先按它回写，
    /// 这样“辅助列升级/改名”不会因为找不到旧表头而被追加到最后一列。
    /// `.tbl` 组为 None。
    pub source_col: Option<u32>,
}

impl Table {
    /// 生成某一侧的代码/数据时使用的表副本：`d` 字段替换成该侧类型。
    pub fn effective_for(&self, side: crate::type_pair::Side) -> Table {
        let mut t = self.clone();
        t.schema.fields = t.schema.fields.iter().map(|f| f.effective_for(side)).collect();
        t
    }
}

/// 辅助列（Excel 里的非 tablet 规范列）需要原样保留的原始信息。
#[derive(Debug, Clone, PartialEq)]
pub struct AuxMeta {
    /// 原始表头（可以不是合法字段名）。
    pub label: String,
    /// 原始 export 单元格文本；非法值也原样保留，保存时写回。
    pub raw_export: String,
}

impl FieldDef {
    pub fn is_aux(&self) -> bool {
        self.aux.is_some()
    }

    /// 展示名：辅助列用原始表头，普通列用字段名。
    pub fn label(&self) -> &str {
        self.aux.as_ref().map(|a| a.label.as_str()).unwrap_or(&self.name)
    }

    pub fn is_dual(&self) -> bool {
        self.export == Export::Dual
    }

    /// 解析 `d` 模式的类型单元格；普通字段返回 canonical = tbl_type。
    pub fn parse_type_pair(&self) -> anyhow::Result<crate::type_pair::TypePair> {
        if self.is_dual() {
            crate::type_pair::parse(&self.tbl_type)
        } else {
            Ok(crate::type_pair::TypePair {
                client: Some(self.tbl_type.clone()),
                server: Some(self.tbl_type.clone()),
                canonical: self.tbl_type.clone(),
                array_used: false,
            })
        }
    }

    /// 数据 / 校验使用的 canonical 类型。
    pub fn canonical_type(&self) -> String {
        if self.is_dual() {
            self.parse_type_pair().map(|p| p.canonical).unwrap_or_else(|_| self.tbl_type.clone())
        } else {
            self.tbl_type.clone()
        }
    }

    pub fn type_for(&self, side: crate::type_pair::Side) -> Option<String> {
        if self.is_dual() {
            let p = self.parse_type_pair().ok()?;
            match side {
                crate::type_pair::Side::Client => p.client,
                crate::type_pair::Side::Server => p.server,
            }
        } else {
            Some(self.tbl_type.clone())
        }
    }

    /// 这一侧是否导出。`d` 模式由类型单元格的非空侧决定。
    pub fn exported(&self, side: crate::type_pair::Side) -> bool {
        use crate::type_pair::Side;
        match self.export {
            Export::ClientServer => true,
            Export::ClientOnly => side == Side::Client,
            Export::ServerOnly => side == Side::Server,
            Export::None => false,
            Export::Dual => self.type_for(side).is_some(),
        }
    }

    /// 给某个运行时生成代码/数据时使用的字段：把 `d` 解析成该侧的具体类型，
    /// 并把 export 归一成该侧可见的普通值。非 `d` 字段原样返回。
    pub fn effective_for(&self, side: crate::type_pair::Side) -> FieldDef {
        let mut f = self.clone();
        if self.is_dual() {
            match self.type_for(side) {
                Some(t) => {
                    f.tbl_type = t;
                    f.export = Export::ClientServer;
                }
                None => {
                    f.export = Export::None;
                }
            }
        }
        f
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Constant {
    pub name: String,
    /// 上次落盘时的常量表名。语义同 `Table::original_name`。
    pub original_name: String,
    pub path: PathBuf,
    pub entries: Vec<ConstEntry>,
    pub dirty: bool,
    pub deleted: bool,
    /// 上次落盘时的 entries 快照。
    pub original_entries: Vec<ConstEntry>,
    pub saved: bool,
}

impl Constant {
    /// 影响 `project.tblmanifest` 的改动：只有名字（常量段在 schema 里只剩段头）。
    ///
    /// 常量**不支持** `# @rule`：`value` 列每行的类型可以不同，列级规则无法定义
    /// 统一的比较口径；`name` 唯一这类约束也已经由内置校验覆盖（@01.8.8）。
    pub fn schema_changed(&self) -> bool {
        self.original_name != self.name
    }

    pub fn update_dirty(&mut self) {
        self.dirty = self.entries != self.original_entries || self.schema_changed();
    }

    /// 把盘上的样子写回来。语义与 [`Table::revert_to_saved`] 一致（含「不含存在性」那条）。
    pub fn revert_to_saved(&mut self) {
        self.entries = self.original_entries.clone();
        self.name = self.original_name.clone();
        self.update_dirty();
    }

    /// 「还原」按钮该不该亮。
    pub fn revertable(&self) -> bool {
        self.saved && self.dirty
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstEntry {
    pub name: String,
    pub tbl_type: String,
    pub value: String,
    pub export: Export,
    pub desc: String,
}

/// 枚举未显式设 `display_field` 时，被引用时默认展示的列（@10）。
/// 枚举固定 id|name|desc，`name` 是天然标签；表无此默认（默认显原始 id）。
pub const ENUM_DEFAULT_DISPLAY_FIELD: &str = "name";

/// 枚举定义：mode=enum 的 .tbl 文件
///
/// 表头固定 id|name|desc 三列，无 #desc/#type/#export/#field 头。
#[derive(Debug, Clone, PartialEq)]
pub struct EnumDef {
    pub name: String,
    /// 上次落盘时的枚举名。语义同 `Table::original_name`。
    pub original_name: String,
    pub path: PathBuf,
    pub entries: Vec<EnumEntry>,
    pub dirty: bool,
    pub deleted: bool,
    /// 上次落盘时的 entries 快照。
    pub original_entries: Vec<EnumEntry>,
    pub saved: bool,
    /// 被引用展示列（@10）：被 `@本枚举` 引用时展示 `name` 还是 `desc`。`None` = 显示原始 id。
    /// 持久化在 project.tblmanifest 段内的 `# @display` 行；本字段是运行时真相源。
    pub display_field: Option<String>,
    /// 上次落盘时的 `display_field`。语义同 `Table::original_display_field`。
    pub original_display_field: Option<String>,
    /// 节点级校验规则（@01.10.7）。顺序即优先级；只存 project.tblmanifest。
    pub rules: Vec<Rule>,
    /// 上次落盘时的 `rules` 快照。语义同 `Table::original_rules`。
    pub original_rules: Vec<Rule>,
}

impl EnumDef {
    /// 影响 `project.tblmanifest` 的改动：名字 + `# @display` + 规则（**不含 entries**）。
    pub fn schema_changed(&self) -> bool {
        self.original_name != self.name
            || self.original_display_field != self.display_field
            || self.rules != self.original_rules
    }

    pub fn update_dirty(&mut self) {
        self.dirty = self.entries != self.original_entries || self.schema_changed();
    }

    /// 把盘上的样子写回来。语义与 [`Table::revert_to_saved`] 一致（含「不含存在性」那条）。
    pub fn revert_to_saved(&mut self) {
        self.entries = self.original_entries.clone();
        self.name = self.original_name.clone();
        self.display_field = self.original_display_field.clone();
        self.rules = self.original_rules.clone();
        self.update_dirty();
    }

    /// 「还原」按钮该不该亮。
    pub fn revertable(&self) -> bool {
        self.saved && self.dirty
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnumEntry {
    pub id: String,
    pub name: String,
    pub desc: String,
}

/// Struct 的单元格编码方式（@21）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StructEncoding {
    /// 普通 Struct：字段按位置用 `Struct.field` 分隔。
    #[default]
    Flat,
    /// JSON Struct：值用标准 JSON 对象表示。
    Json,
}

impl StructEncoding {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "flat" | "" => Some(Self::Flat),
            "json" => Some(Self::Json),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Json => "json",
        }
    }
}

/// Struct 字段：只描述形状，不带 export / aux。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StructField {
    pub name: String,
    pub desc: String,
    pub tbl_type: String,
}

/// Struct 定义：`#mode struct` 的 `.tbl` 文件，或 xlsx 里的 Struct sheet。
#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    pub name: String,
    /// 上次落盘时的名字。语义同 [`Table::original_name`]。
    pub original_name: String,
    pub path: PathBuf,
    pub encoding: StructEncoding,
    /// 上次落盘时的编码。
    pub original_encoding: StructEncoding,
    pub fields: Vec<StructField>,
    /// 上次落盘时的字段快照。
    pub original_fields: Vec<StructField>,
    pub dirty: bool,
    pub deleted: bool,
    pub saved: bool,
}

impl StructDef {
    /// 影响 `project.tblmanifest` 的改动：名字 / 编码变化。
    ///
    /// 字段行不写进 manifest，但 `.tbl` / xlsx 自己会写，所以字段变化不算 schema 变更。
    pub fn schema_changed(&self) -> bool {
        self.original_name != self.name || self.original_encoding != self.encoding
    }

    pub fn update_dirty(&mut self) {
        self.dirty = self.fields != self.original_fields || self.schema_changed();
    }

    pub fn revert_to_saved(&mut self) {
        self.fields = self.original_fields.clone();
        self.encoding = self.original_encoding;
        self.name = self.original_name.clone();
        self.update_dirty();
    }

    pub fn revertable(&self) -> bool {
        self.saved && self.dirty
    }
}

/// 节点种类。树、剪贴板、撤销快照都用它标识「这是哪种节点」。
///
/// 放在 model 而不是 ops：它是纯领域类型，引擎和撤销栈都依赖它，
/// 不应该让 `history` 为了拿它去反向依赖 `ops`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeKind {
    Table,
    Constant,
    Enum,
    Struct,
}

/// 节点的深拷贝载荷：粘贴和撤销快照共用。
///
/// 只由 [`Table`] / [`Constant`] / [`EnumDef`] 组成，不携带引擎行为。
/// 放在 model 里，`history` 才能只依赖领域模型而不依赖 `ops`。
#[derive(Clone, Debug, PartialEq)]
pub enum NodeBody {
    Table(Table),
    Constant(Constant),
    Enum(EnumDef),
    Struct(StructDef),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Export {
    ClientServer,
    ClientOnly,
    ServerOnly,
    None,
    /// `d`：类型单元格按 `client::server` 解析，是否导出由非空侧决定。
    Dual,
}

impl Export {
    /// **严格**解析：只认短码 `cs` / `c` / `s` / `-`；空串按 @01.10 的约定算默认 `cs`。
    ///
    /// 读 `.tbl` 与 `.tblschema` 一律走这里——**不合法就是 `None`，由调用方报错**，
    /// 不静默兜底。中文展示值是给人和 Excel 用的，不是磁盘格式的一部分。
    pub fn parse_code(s: &str) -> Option<Self> {
        match s.trim() {
            "" | "cs" => Some(Self::ClientServer),
            "c" => Some(Self::ClientOnly),
            "s" => Some(Self::ServerOnly),
            "-" => Some(Self::None),
            "d" => Some(Self::Dual),
            _ => None,
        }
    }

    /// **宽松**解析：短码 + 中文展示值。**只给「人给的输入」用**——
    /// 表头单元格编辑、剪贴板粘贴、以及 Excel 导入回读（策划在 Excel 里看到的就是中文）。
    ///
    /// 认不出来时返回双端导出（UI 侧输入框本来就有下拉，落到这里说明不是手打就是脏数据）。
    pub fn from_input(s: &str) -> Self {
        Self::parse_code(s).unwrap_or(match s.trim() {
            "前后端" => Self::ClientServer,
            "客户端" => Self::ClientOnly,
            "服务器" => Self::ServerOnly,
            "不导出" => Self::None,
            "双端异构" => Self::Dual,
            _ => Self::ClientServer,
        })
    }

    /// 展示值（界面用）：前后端 / 客户端 / 服务器 / 不导出
    pub fn display(&self) -> &str {
        match self {
            Self::ClientServer => "前后端",
            Self::ClientOnly => "客户端",
            Self::ServerOnly => "服务器",
            Self::None => "不导出",
            Self::Dual => "双端异构",
        }
    }

    /// 短码形式（tbl/schema/剪贴板用）：cs / c / s / -
    pub fn to_tbl(&self) -> &str {
        self.code()
    }

    /// 短码形式（tbl/schema/剪贴板用）：cs / c / s / -
    pub fn code(&self) -> &str {
        match self {
            Self::ClientServer => "cs",
            Self::ClientOnly => "c",
            Self::ServerOnly => "s",
            Self::None => "-",
            Self::Dual => "d",
        }
    }

    pub fn options() -> &'static [Export] {
        &[Export::ClientServer, Export::ClientOnly, Export::ServerOnly, Export::None, Export::Dual]
    }
}

#[cfg(test)]
mod export_parse_tests {
    use super::*;

    #[test]
    fn parse_code_is_strict_and_from_input_is_not() {
        // 短码：两个入口都认
        for (raw, want) in [
            ("", Export::ClientServer), ("cs", Export::ClientServer), (" cs ", Export::ClientServer),
            ("c", Export::ClientOnly), ("s", Export::ServerOnly), ("-", Export::None), ("d", Export::Dual),
        ] {
            assert_eq!(Export::parse_code(raw), Some(want.clone()), "raw={:?}", raw);
            assert_eq!(Export::from_input(raw), want, "raw={:?}", raw);
        }
        // 中文：只有宽松入口认（UI 展示 / Excel 回读）
        for raw in ["前后端", "客户端", "服务器", "不导出", "双端异构"] {
            assert_eq!(Export::parse_code(raw), None, "严格解析不该接受中文: {}", raw);
        }
        assert_eq!(Export::from_input("前后端"), Export::ClientServer);
        assert_eq!(Export::from_input("不导出"), Export::None);
        assert_eq!(Export::from_input("双端异构"), Export::Dual);
        // 垃圾值：严格拒绝；宽松兜底成双端（UI 输入框本来就有下拉）
        assert_eq!(Export::parse_code("xyz"), None);
        assert_eq!(Export::from_input("xyz"), Export::ClientServer);
    }
}

#[cfg(test)]
mod section_order_tests {
    use super::*;
    use crate::schema_model::SchemaSection;

    fn sec(group: &str, name: &str) -> SchemaSection {
        SchemaSection {
            group: group.to_string(),
            name: name.to_string(),
            mode: Default::default(),
            storage: GroupStorage::Tbl,
            fields: Vec::new(),
            preset: Vec::new(),
            display: None,
            rules: Vec::new(),
            struct_encoding: Default::default(),
        }
    }

    /// 加载后组按目录名排序，manifest 的段序却是上次保存的顺序；
    /// 重推投影时必须沿用旧段序，否则只改数据也会把整份 manifest 重排。
    #[test]
    fn reorder_keeps_previous_section_order_and_appends_new() {
        let previous = vec![sec("hero", "HeroBase"), sec("hero", "HeroType")];
        let projected = vec![sec("hero", "HeroType"), sec("item", "Item"), sec("hero", "HeroBase")];
        let out = preserve_section_order(projected, &previous);
        let names: Vec<&str> = out.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["HeroBase", "HeroType", "Item"]);
    }
}
