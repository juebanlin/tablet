//! 导出编排：按 [`ExportFormats`] 选项依次调 `engine.export_*`，
//! 每种格式的成功 / 失败都装进 [`ExportSummary`] 返给调用方。
//!
//! 注意：单种格式失败不会停下其它格式（与原 CLI 行为一致——逐项 print，
//! 一项报错也继续下一项）。调用方按需聚合 / 提示。

use tablet_core::export::{CsvOptions, DataFilter, ExportResult};
use tablet_core::ops::ProjectEngine;

/// 选哪些格式。`all()` = 啥都没选时的默认（全跑）。
#[derive(Debug, Clone, Copy, Default)]
pub struct ExportFormats {
    pub json: bool,
    pub xml: bool,
    pub csv: bool,
    pub java: bool,
    pub go: bool,
    pub cpp: bool,
    pub csharp_dotnet: bool,
    pub csharp_unity: bool,
    pub csharp_godot: bool,
    pub lua: bool,
    pub gdscript: bool,
    pub typescript_client: bool,
    pub typescript_server: bool,
}

impl ExportFormats {
    pub fn all() -> Self {
        Self {
            json: true, xml: true, csv: true, java: true, go: true, cpp: true,
            csharp_dotnet: true, csharp_unity: true, csharp_godot: true,
            lua: true, gdscript: true,
            typescript_client: true, typescript_server: true,
        }
    }

    /// 任一 flag 为真 = 用户显式指定子集；全 false = 走 all() 兜底。
    pub fn any(&self) -> bool {
        self.json || self.xml || self.csv || self.java || self.go || self.cpp
            || self.csharp_dotnet || self.csharp_unity || self.csharp_godot
            || self.lua || self.gdscript
            || self.typescript_client || self.typescript_server
    }
}

/// 单个格式的导出结果（成功或失败）。
#[derive(Debug)]
pub enum FormatOutcome {
    Ok(ExportResult),
    Err(String),
}

/// 一次 export 的总结：每种实际跑过的格式各一条。
#[derive(Debug, Default)]
pub struct ExportSummary {
    pub per_format: Vec<(&'static str, FormatOutcome)>,
}

impl ExportSummary {
    pub fn has_error(&self) -> bool {
        self.per_format.iter().any(|(_, o)| matches!(o, FormatOutcome::Err(_)))
    }

    pub fn to_json_value(&self) -> serde_json::Value {
        let formats: Vec<serde_json::Value> = self.per_format.iter().map(|(label, outcome)| {
            match outcome {
                FormatOutcome::Ok(r) => serde_json::json!({
                    "format": label,
                    "status": "ok",
                    "added": r.added(),
                    "modified": r.modified(),
                    "deleted": r.deleted(),
                    "unchanged": r.unchanged(),
                    "warnings": r.warnings,
                }),
                FormatOutcome::Err(msg) => serde_json::json!({
                    "format": label,
                    "status": "error",
                    "message": msg,
                }),
            }
        }).collect();
        serde_json::json!({ "formats": formats })
    }
}

/// 按 formats 的 flag 跑导出；空选集 = 全跑。
pub fn run_export(engine: &mut ProjectEngine, formats: ExportFormats) -> ExportSummary {
    let formats = if formats.any() { formats } else { ExportFormats::all() };
    let mut summary = ExportSummary::default();

    if formats.json {
        summary.per_format.push(("JSON", outcome(engine.export_json())));
    }
    if formats.xml {
        summary.per_format.push(("XML", outcome(engine.export_xml())));
    }
    if formats.csv {
        summary.per_format.push((
            "CSV",
            outcome(engine.export_csv_filtered(&DataFilter::default(), CsvOptions::default())),
        ));
    }
    if formats.java {
        summary.per_format.push(("Java", outcome(engine.export_java())));
    }
    if formats.go {
        summary.per_format.push(("Go", outcome(engine.export_go())));
    }
    if formats.cpp {
        summary.per_format.push(("C++", outcome(engine.export_cpp())));
    }
    if formats.csharp_dotnet {
        summary.per_format.push(("C# (.NET)", outcome(engine.export_csharp_dotnet())));
    }
    if formats.typescript_server {
        summary.per_format.push(("TypeScript (Node.js)", outcome(engine.export_typescript_server())));
    }
    if formats.lua {
        summary.per_format.push(("Lua", outcome(engine.export_lua())));
    }
    if formats.gdscript {
        summary.per_format.push(("GDScript", outcome(engine.export_gdscript())));
    }
    if formats.typescript_client {
        summary.per_format.push(("TypeScript (前端)", outcome(engine.export_typescript_client())));
    }
    if formats.csharp_unity {
        summary.per_format.push(("C# (Unity)", outcome(engine.export_csharp_unity())));
    }
    if formats.csharp_godot {
        summary.per_format.push(("C# (Godot)", outcome(engine.export_csharp_godot())));
    }
    summary
}

/// 带 group/node 过滤的数据导出（JSON/XML/CSV/BIN）。
pub fn run_export_data(
    engine: &mut ProjectEngine,
    json: bool,
    xml: bool,
    csv: bool,
    csv_side: tablet_core::export::BinSide,
    csv_types: bool,
    csv_enums: bool,
    csv_meta: bool,
    bin: bool,
    bin_split: bool,
    bin_side: tablet_core::export::BinSide,
    bin_level: tablet_core::export::BinLevel,
    group: Option<&str>,
    node: Option<&str>,
) -> ExportSummary {
    use tablet_core::export::{CsvOptions, DataFilter};
    let filter = DataFilter {
        group: group.map(|s| s.to_string()),
        node: node.map(|s| s.to_string()),
        bin_side,
        bin_level,
    };
    let any_selected = json || xml || csv || bin || bin_split;
    let do_json = json || !any_selected;
    let do_xml = xml || !any_selected;
    let do_csv = csv || !any_selected;
    let do_bin_bundle = bin;
    let do_bin_parts = bin_split;
    let mut summary = ExportSummary::default();

    if do_json {
        summary.per_format.push(("JSON", outcome(engine.export_json_filtered(&filter))));
    }
    if do_xml {
        summary.per_format.push(("XML", outcome(engine.export_xml_filtered(&filter))));
    }
    if do_csv {
        let opts = CsvOptions {
            side: csv_side,
            include_types: csv_types,
            include_enums: csv_enums,
            include_meta: csv_meta,
        };
        summary.per_format.push(("CSV", outcome(engine.export_csv_filtered(&filter, opts))));
    }
    if do_bin_bundle {
        summary.per_format.push(("BIN", outcome(engine.export_bin_filtered(&filter, true))));
    }
    if do_bin_parts {
        summary.per_format.push(("BIN (split)", outcome(engine.export_bin_filtered(&filter, false))));
    }
    summary
}

fn outcome(r: anyhow::Result<ExportResult>) -> FormatOutcome {
    match r {
        Ok(r) => FormatOutcome::Ok(r),
        Err(e) => FormatOutcome::Err(format!("{}", e)),
    }
}
