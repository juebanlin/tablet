// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 juebanlin <juebanlin@gmail.com>

//! Tauri 版 GUI：窗口 + 命令层。
//!
//! 启动分流 / 锁 / 日志 / 崩溃日志走本 crate 的 [`shell`]（@docs/17 §4）；
//! 业务状态在 [`backend::Backend`]（内部包 `tablet_core::ops::ProjectEngine`）。

mod backend;
mod shell;
mod updater;

use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{Emitter, Manager};

use backend::{
    Backend, CellIssue, CreateProjectRequest, EditResult, ExcelExportSelection, ExcelImportRequest,
    ExcelMapRequest, ExcelPreview, ExcelSheetInspect, ExportFormatsUi, ExportReport, ExportUi,
    GlobalSettingsUi, PasteGroupPreviewUi, PasteGroupRowUi, ProjectSettings, RefPickerData,
    RuleItem, RulesPayload, SchemaImportPreview, SchemaOutlineGroup, SchemaPreview, SepInput,
    Snapshot, StructFieldUi, StructInfoUi, TemplateItem, TypePairCheck, TypePickerInfo,
    TypePreview, UniverApplyResult, UniverGroupPayload, UniverOpenRequest, ValidateUi,
};

struct AppState {
    backend: Mutex<Backend>,
    updater: Mutex<updater::UpdaterState>,
}

fn lock(state: &AppState) -> Result<std::sync::MutexGuard<'_, Backend>, String> {
    state
        .backend
        .lock()
        .map_err(|e| format!("状态锁已损坏: {e}"))
}

fn lock_updater(
    state: &AppState,
) -> Result<std::sync::MutexGuard<'_, updater::UpdaterState>, String> {
    state
        .updater
        .lock()
        .map_err(|e| format!("更新状态锁已损坏: {e}"))
}

#[tauri::command]
fn snapshot(state: tauri::State<'_, AppState>) -> Result<Snapshot, String> {
    Ok(lock(&state)?.snapshot())
}

#[tauri::command]
fn dependency_graph(
    state: tauri::State<'_, AppState>,
    project: Option<String>,
) -> Result<tablet_core::dep_graph::DepGraph, String> {
    let b = lock(&state)?;
    let project = match project {
        Some(id) => b
            .engine
            .find_project(&id)
            .ok_or_else(|| format!("项目未打开: {id}"))?,
        None => b
            .engine
            .active()
            .ok_or_else(|| "没有打开的项目".to_string())?,
    };
    Ok(tablet_core::dep_graph::analyze(project))
}

#[tauri::command]
fn select_node(
    state: tauri::State<'_, AppState>,
    project: String,
    kind: String,
    group: Option<String>,
    name: Option<String>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.select(&project, &kind, group.as_deref(), name.as_deref());
    Ok(b.snapshot())
}

#[tauri::command]
fn commit_cell(
    state: tauri::State<'_, AppState>,
    row: usize,
    col: usize,
    value: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    b.commit_cell(row, col, value);
    Ok(b.snapshot())
}

#[tauri::command]
fn commit_cell_fast(
    state: tauri::State<'_, AppState>,
    row: usize,
    col: usize,
    value: String,
) -> Result<EditResult, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    let display = b.commit_cell(row, col, value);
    let mut result = b.edit_result();
    result.display = display;
    Ok(result)
}

#[tauri::command]
fn set_column_aux(
    state: tauri::State<'_, AppState>,
    col: usize,
    aux: bool,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.set_column_aux(col, aux)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn commit_header(
    state: tauri::State<'_, AppState>,
    header_row: usize,
    col: usize,
    value: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    b.commit_header(header_row, col, value);
    Ok(b.snapshot())
}

#[tauri::command]
fn clear_cells(
    state: tauri::State<'_, AppState>,
    cells: Vec<(usize, usize)>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    b.clear_cells(cells);
    Ok(b.snapshot())
}

#[tauri::command]
fn paste_cells(
    state: tauri::State<'_, AppState>,
    row: usize,
    col: usize,
    cells: Vec<Vec<String>>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    b.paste_cells(row, col, cells);
    Ok(b.snapshot())
}

#[tauri::command]
fn insert_row(state: tauri::State<'_, AppState>, at: usize) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    b.insert_row(at);
    Ok(b.snapshot())
}

#[tauri::command]
fn delete_rows(
    state: tauri::State<'_, AppState>,
    start: usize,
    end: usize,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    b.delete_rows(start, end);
    Ok(b.snapshot())
}

#[tauri::command]
fn insert_column(state: tauri::State<'_, AppState>, at: usize) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    b.insert_column(at);
    Ok(b.snapshot())
}

#[tauri::command]
fn delete_column(state: tauri::State<'_, AppState>, at: usize) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    b.delete_column(at);
    Ok(b.snapshot())
}

// ── 节点增删改 ──────────────────────────────────────────────
#[tauri::command]
fn new_group(
    state: tauri::State<'_, AppState>,
    project: String,
    name: String,
    xlsx: bool,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.new_group(&project, name, xlsx)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn new_node(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    kind: String,
    name: String,
    fmt: Option<String>,
    encoding: Option<String>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.new_node(&project, &group, &kind, name, fmt, encoding)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn struct_info(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    name: String,
) -> Result<StructInfoUi, String> {
    let b = lock(&state)?;
    b.struct_info(&project, &group, &name)
}

#[tauri::command]
fn set_struct(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    name: String,
    encoding: String,
    fields: Vec<StructFieldUi>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.set_struct(&project, &group, &name, encoding, fields)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn rename_group(
    state: tauri::State<'_, AppState>,
    project: String,
    old_name: String,
    new_name: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &old_name)?;
    b.rename_group(&project, old_name, new_name)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn rename_node(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    old_name: String,
    new_name: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.rename_node(&project, &group, old_name, new_name)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn group_convert_plan(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    target: String,
) -> Result<tablet_core::ops::GroupConvertPlan, String> {
    lock(&state)?.plan_group_conversion(&project, &group, &target)
}

#[tauri::command]
fn group_convert_storage(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    target: String,
    drop_private_sheets: bool,
) -> Result<tablet_core::ops::GroupConvertReport, String> {
    lock(&state)?.convert_group_storage(&project, &group, &target, drop_private_sheets)
}

#[tauri::command]
fn delete_group(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.delete_group(&project, &group);
    Ok(b.snapshot())
}

#[tauri::command]
fn delete_node(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    name: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.delete_node(&project, &group, &name);
    Ok(b.snapshot())
}

#[tauri::command]
fn copy_node(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    name: String,
    kind: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.copy_node(&project, &group, &name, &kind);
    Ok(b.snapshot())
}

#[tauri::command]
fn copy_group(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.copy_group(&project, &group);
    Ok(b.snapshot())
}

#[tauri::command]
fn paste_node(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    fmt: Option<String>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.paste_node(&project, &group, fmt);
    Ok(b.snapshot())
}

#[tauri::command]
fn revert_node(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    name: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.revert_node(&project, &group, &name);
    Ok(b.snapshot())
}

// ── 新建项目 / 项目设置 ─────────────────────────────────────
#[tauri::command]
fn create_project(
    state: tauri::State<'_, AppState>,
    request: CreateProjectRequest,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.create_project(request)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn schema_preview(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<SchemaPreview, String> {
    lock(&state)?.schema_preview(path)
}

#[tauri::command]
fn template_preview(
    state: tauri::State<'_, AppState>,
    template_id: String,
) -> Result<SchemaPreview, String> {
    lock(&state)?.template_preview(template_id)
}

#[tauri::command]
fn list_templates(state: tauri::State<'_, AppState>) -> Result<Vec<TemplateItem>, String> {
    Ok(lock(&state)?.list_templates())
}

#[tauri::command]
fn create_project_empty(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.create_project_empty(id, name)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn create_project_from_template(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
    template_id: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.create_project_from_template(id, name, template_id)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn create_project_from_file(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
    path: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.create_project_from_file(id, name, path)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn project_settings(
    state: tauri::State<'_, AppState>,
    project: String,
) -> Result<ProjectSettings, String> {
    lock(&state)?
        .project_settings(&project)
        .ok_or_else(|| format!("项目不存在: {project}"))
}

#[tauri::command]
fn save_project_settings(
    state: tauri::State<'_, AppState>,
    project: String,
    name: String,
    category: String,
    version: String,
    separators: Vec<SepInput>,
    export_settings: ExportUi,
    validate: ValidateUi,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.save_project_settings(
        &project,
        name,
        category,
        version,
        separators,
        export_settings,
        validate,
    );
    Ok(b.snapshot())
}

// ── 校验规则 ────────────────────────────────────────────────
#[tauri::command]
fn rules_payload(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    name: String,
) -> Result<RulesPayload, String> {
    lock(&state)?.rules_payload(&project, &group, &name)
}

#[tauri::command]
fn rules_save(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    name: String,
    rules: Vec<RuleItem>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.rules_save(&project, &group, &name, rules)?;
    Ok(b.snapshot())
}

// ── 引用显示 ────────────────────────────────────────────────
#[tauri::command]
fn set_show_ref_name(state: tauri::State<'_, AppState>, on: bool) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.set_show_ref_name(on);
    Ok(b.snapshot())
}

#[tauri::command]
fn set_display_field(
    state: tauri::State<'_, AppState>,
    field: Option<String>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_unlocked()?;
    b.set_display_field_selected(field);
    Ok(b.snapshot())
}

#[tauri::command]
fn save_grid_view(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    kind: String,
    name: String,
    auto: bool,
    widths: std::collections::BTreeMap<String, f32>,
) -> Result<(), String> {
    lock(&state)?.save_grid_view(&project, &group, &kind, &name, auto, widths)
}

#[tauri::command]
fn export_formats(
    state: tauri::State<'_, AppState>,
) -> Result<std::collections::BTreeMap<String, bool>, String> {
    Ok(lock(&state)?.export_formats())
}

#[tauri::command]
fn save_export_formats(
    state: tauri::State<'_, AppState>,
    formats: std::collections::BTreeMap<String, bool>,
) -> Result<(), String> {
    lock(&state)?.save_export_formats(formats)
}

#[tauri::command]
fn xlsx_poll(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<backend::XlsxExternalChangeUi>, String> {
    Ok(lock(&state)?.xlsx_poll())
}

#[tauri::command]
fn reload_xlsx_external(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.reload_xlsx_external(&project, &group)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn set_project_sort(state: tauri::State<'_, AppState>, sort: String) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.set_project_sort(&sort)?;
    Ok(b.snapshot())
}

// ── 全局设置 / 导出执行 ─────────────────────────────────────
#[tauri::command]
fn global_settings(state: tauri::State<'_, AppState>) -> Result<GlobalSettingsUi, String> {
    Ok(lock(&state)?.global_settings())
}

#[tauri::command]
fn validate_name(
    state: tauri::State<'_, AppState>,
    project: String,
    group: Option<String>,
    kind: String,
    name: String,
    old_name: Option<String>,
) -> Result<Option<String>, String> {
    let b = lock(&state)?;
    Ok(b.validate_name(
        &project,
        group.as_deref(),
        &kind,
        &name,
        old_name.as_deref(),
    ))
}

#[tauri::command]
fn set_show_meta_id(state: tauri::State<'_, AppState>, on: bool) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.set_show_meta_id(on)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn save_global_settings(
    state: tauri::State<'_, AppState>,
    settings: GlobalSettingsUi,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.save_global_settings(settings)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn export_project(
    state: tauri::State<'_, AppState>,
    formats: ExportFormatsUi,
) -> Result<ExportReport, String> {
    Ok(lock(&state)?.export_project(formats))
}

// ── Schema / Excel ──────────────────────────────────────────
#[tauri::command]
fn schema_export(
    state: tauri::State<'_, AppState>,
    path: String,
    with_preset: bool,
    groups: Vec<String>,
    nodes: Vec<String>,
    meta_id: Option<String>,
    meta_name: Option<String>,
    meta_category: Option<String>,
    meta_version: Option<String>,
    as_template: bool,
) -> Result<String, String> {
    lock(&state)?.schema_export(
        path,
        with_preset,
        groups,
        nodes,
        meta_id,
        meta_name,
        meta_category,
        meta_version,
        as_template,
    )
}

#[tauri::command]
fn schema_outline(state: tauri::State<'_, AppState>) -> Result<Vec<SchemaOutlineGroup>, String> {
    lock(&state)?.schema_outline()
}

#[tauri::command]
fn schema_import_preview(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<SchemaImportPreview, String> {
    lock(&state)?.schema_import_preview(&path)
}

#[tauri::command]
fn schema_import(
    state: tauri::State<'_, AppState>,
    path: String,
    with_preset: bool,
    sections: Option<Vec<String>>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_active_project_unlocked()?;
    b.schema_import(path, with_preset, sections)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn excel_export_selected(
    state: tauri::State<'_, AppState>,
    path: String,
    selections: Vec<ExcelExportSelection>,
) -> Result<String, String> {
    lock(&state)?.excel_export_selected(path, selections)
}

#[tauri::command]
fn excel_inspect_workbook(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Vec<ExcelSheetInspect>, String> {
    lock(&state)?.excel_inspect_workbook(&path)
}

#[tauri::command]
fn excel_import_multi(
    state: tauri::State<'_, AppState>,
    request: ExcelImportRequest,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.excel_import_multi(request)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn excel_preview(
    state: tauri::State<'_, AppState>,
    path: String,
    sheet: Option<String>,
    header_row: Option<u32>,
    data_start: Option<u32>,
    desc_row: Option<u32>,
    type_row: Option<u32>,
    export_row: Option<u32>,
) -> Result<ExcelPreview, String> {
    lock(&state)?.excel_preview(
        path, sheet, header_row, data_start, desc_row, type_row, export_row,
    )
}

#[tauri::command]
fn excel_detect_layout(
    state: tauri::State<'_, AppState>,
    path: String,
    sheet: String,
) -> Result<crate::backend::ExcelDetectedLayout, String> {
    lock(&state)?.excel_detect_layout(path, sheet)
}

#[tauri::command]
fn excel_semantic_rows(
    state: tauri::State<'_, AppState>,
    path: String,
    sheet: String,
    header_row: u32,
) -> Result<crate::backend::ExcelSemanticRows, String> {
    lock(&state)?.excel_semantic_rows(path, sheet, header_row)
}

#[tauri::command]
fn excel_sheet_info(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Vec<crate::backend::ExcelSheetInfo>, String> {
    lock(&state)?.excel_sheet_info(path)
}

#[tauri::command]
fn excel_check_mapping(
    state: tauri::State<'_, AppState>,
    request: ExcelMapRequest,
) -> Result<Vec<crate::backend::ExcelFieldIssue>, String> {
    Ok(lock(&state)?.excel_check_mapping(request))
}

#[tauri::command]
fn excel_import_mapped(
    state: tauri::State<'_, AppState>,
    request: ExcelMapRequest,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.excel_import_mapped(request)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn open_url(state: tauri::State<'_, AppState>, url: String) -> Result<(), String> {
    lock(&state)?.open_url(&url)
}

#[tauri::command]
fn cell_issue(
    state: tauri::State<'_, AppState>,
    row: usize,
    col: usize,
) -> Result<Option<CellIssue>, String> {
    Ok(lock(&state)?.cell_issue(row, col))
}

#[tauri::command]
fn ref_picker(
    state: tauri::State<'_, AppState>,
    target: String,
    strategy: Option<String>,
) -> Result<RefPickerData, String> {
    lock(&state)?.ref_picker_data(&target, strategy.as_deref())
}

#[tauri::command]
fn type_picker_info(
    state: tauri::State<'_, AppState>,
    group: String,
    name: String,
    current: String,
) -> Result<TypePickerInfo, String> {
    lock(&state)?.type_picker_info(&group, &name, &current)
}

#[tauri::command]
fn type_preview(
    state: tauri::State<'_, AppState>,
    paradigm: usize,
    params: Vec<String>,
) -> TypePreview {
    lock(&state)
        .map(|b| b.type_preview(paradigm, params))
        .unwrap_or_else(|e| TypePreview {
            valid: false,
            type_string: String::new(),
            example: String::new(),
            java: String::new(),
            go: String::new(),
            lua: String::new(),
            error: Some(e),
        })
}

#[tauri::command]
fn type_pair_check(
    state: tauri::State<'_, AppState>,
    client: String,
    server: String,
) -> TypePairCheck {
    lock(&state)
        .map(|b| b.type_pair_check(client, server))
        .unwrap_or_else(|e| TypePairCheck {
            compatible: false,
            message: e,
        })
}

// ── 原生文件对话框 ──────────────────────────────────────────
#[tauri::command]
fn pick_file(title: String, extensions: Vec<String>) -> Option<String> {
    let mut dialog = rfd::FileDialog::new().set_title(&title);
    for ext in &extensions {
        if !ext.is_empty() {
            dialog = dialog.add_filter(ext, &[ext.as_str()]);
        }
    }
    dialog.pick_file().map(|p| p.display().to_string())
}

#[tauri::command]
fn pick_files(title: String, extensions: Vec<String>) -> Option<Vec<String>> {
    let mut dialog = rfd::FileDialog::new().set_title(&title);
    for ext in &extensions {
        if !ext.is_empty() {
            dialog = dialog.add_filter(ext, &[ext.as_str()]);
        }
    }
    dialog
        .pick_files()
        .map(|files| files.iter().map(|p| p.display().to_string()).collect())
}

#[tauri::command]
fn pick_save(title: String, default_name: String, extensions: Vec<String>) -> Option<String> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(&title)
        .set_file_name(&default_name);
    for ext in &extensions {
        if !ext.is_empty() {
            dialog = dialog.add_filter(ext, &[ext.as_str()]);
        }
    }
    dialog.save_file().map(|p| p.display().to_string())
}

#[tauri::command]
fn pick_folder(title: String) -> Option<String> {
    rfd::FileDialog::new()
        .set_title(&title)
        .pick_folder()
        .map(|p| p.display().to_string())
}

#[tauri::command]
fn set_title(window: tauri::Window, title: String) -> Result<(), String> {
    window.set_title(&title).map_err(|e| e.to_string())
}

// ── Univer 编辑窗口 ─────────────────────────────────────────
/// 一个组一个独立窗口（类似 Excel 多开），可并排查看 / 比对多个组。
#[tauri::command]
async fn open_univer_editor(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
) -> Result<(), String> {
    if env!("TABLET_UNIVER_ASSETS") != "1" {
        return Err(
            "Univer 编辑器资源未构建：cd crates/app-tauri/univer-editor && npm ci && npm run build"
                .to_string(),
        );
    }
    let label = Backend::univer_window_label(&project, &group);
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    {
        let mut b = lock(&state)?;
        b.prepare_univer_window(&label, &project, &group)?;
    }
    let built = tauri::WebviewWindowBuilder::new(
        &app,
        label.clone(),
        tauri::WebviewUrl::App("univer/index.html".into()),
    )
    .title(format!("Univer 编辑 — {group}"))
    .inner_size(1180.0, 760.0)
    .min_inner_size(860.0, 520.0)
    .build();
    let win = match built {
        Ok(w) => w,
        Err(e) => {
            if let Ok(mut b) = lock(&state) {
                b.release_univer_window(&label);
            }
            return Err(format!("打开 Univer 窗口失败: {e}"));
        }
    };
    // 窗口被关掉（含强制关闭）时释放这一组的锁。
    let handle = app.clone();
    let window_label = label.clone();
    win.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            let state = handle.state::<AppState>();
            if let Ok(mut b) = state.backend.lock() {
                b.release_univer_window(&window_label);
            }
            let _ = handle.emit_to("main", "tablet://state-changed", ());
        }
    });
    Ok(())
}

/// 窗口加载时凭自己的 label 取「这个窗口该打开哪个组」。
#[tauri::command]
fn univer_initial_context(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
) -> Result<Option<UniverOpenRequest>, String> {
    let label = window.label().to_string();
    Ok(lock(&state)?.univer_window_context(&label))
}

#[tauri::command]
fn univer_load_group(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
) -> Result<UniverGroupPayload, String> {
    let payload = lock(&state)?.univer_load_group(&project, &group)?;
    // 组进入 Univer，主界面立刻切成只读并显示提示。
    let _ = app.emit_to("main", "tablet://state-changed", ());
    Ok(payload)
}

#[tauri::command]
fn univer_apply_group(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    data: String,
) -> Result<UniverApplyResult, String> {
    let mut b = lock(&state)?;
    let result = b.univer_apply_group(&project, &group, &data)?;
    // 主界面立刻刷新（脏标记 / 表格内容），但这里不落盘。
    let _ = app.emit_to("main", "tablet://state-changed", ());
    Ok(result)
}

#[tauri::command]
fn univer_close_group(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
) -> Result<(), String> {
    lock(&state)?.univer_close_group(&project, &group);
    let _ = app.emit_to("main", "tablet://state-changed", ());
    Ok(())
}

#[tauri::command]
fn import_tbl(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
    paths: Vec<String>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.import_tbl(&project, &group, paths)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn import_xlsx_group(
    state: tauri::State<'_, AppState>,
    project: String,
    path: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.import_xlsx_group(&project, path)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn open_project_dir(state: tauri::State<'_, AppState>, project: String) -> Result<(), String> {
    lock(&state)?.open_project_dir(&project)
}

#[tauri::command]
fn open_group_dir(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
) -> Result<(), String> {
    lock(&state)?.open_group_dir(&project, &group)
}

#[tauri::command]
fn reload_group(
    state: tauri::State<'_, AppState>,
    project: String,
    group: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_group_unlocked(&project, &group)?;
    b.reload_group(&project, &group)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn export_template(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
) -> Result<String, String> {
    lock(&state)?.export_template(id, name)
}

#[tauri::command]
fn clear_logs(state: tauri::State<'_, AppState>) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.clear_logs();
    Ok(b.snapshot())
}

#[tauri::command]
fn save_workspace(state: tauri::State<'_, AppState>) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    if !b.save() {
        return Err("保存失败：校验未通过或文件写入失败，请查看下方日志".to_string());
    }
    Ok(b.snapshot())
}

#[tauri::command]
fn undo(state: tauri::State<'_, AppState>) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_active_project_unlocked()?;
    b.undo();
    Ok(b.snapshot())
}

#[tauri::command]
fn redo(state: tauri::State<'_, AppState>) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_active_project_unlocked()?;
    b.redo();
    Ok(b.snapshot())
}

#[tauri::command]
fn reload_workspace(state: tauri::State<'_, AppState>) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_no_univer_windows()?;
    b.reload();
    Ok(b.snapshot())
}

#[tauri::command]
fn validate_workspace(state: tauri::State<'_, AppState>) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.validate();
    Ok(b.snapshot())
}

#[tauri::command]
fn open_project(state: tauri::State<'_, AppState>, project: String) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.open_project(&project);
    Ok(b.snapshot())
}

#[tauri::command]
fn close_project(state: tauri::State<'_, AppState>, project: String) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_project_unlocked(&project)?;
    b.close_project(&project);
    Ok(b.snapshot())
}

#[tauri::command]
fn delete_project(state: tauri::State<'_, AppState>, project: String) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.ensure_project_unlocked(&project)?;
    b.delete_project(&project)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn clone_project(
    state: tauri::State<'_, AppState>,
    source: String,
    new_id: String,
    new_name: String,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.clone_project(&source, new_id, new_name)?;
    Ok(b.snapshot())
}

#[tauri::command]
fn paste_group(
    state: tauri::State<'_, AppState>,
    project: String,
    storage: Option<String>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.paste_group(&project, storage);
    Ok(b.snapshot())
}

#[tauri::command]
fn paste_group_preview(
    state: tauri::State<'_, AppState>,
    project: String,
) -> Result<Option<PasteGroupPreviewUi>, String> {
    Ok(lock(&state)?.paste_group_preview(&project))
}

#[tauri::command]
fn paste_group_named(
    state: tauri::State<'_, AppState>,
    project: String,
    storage: Option<String>,
    group_name: String,
    nodes: Vec<PasteGroupRowUi>,
) -> Result<Snapshot, String> {
    let mut b = lock(&state)?;
    b.paste_group_named(&project, storage, group_name, nodes)?;
    Ok(b.snapshot())
}

// ── 版本信息 / 更新 / 下载 / Skill ─────────────────────────
#[tauri::command]
fn app_info(state: tauri::State<'_, AppState>) -> Result<updater::AppInfo, String> {
    let workdir = lock(&state)?.workdir.clone();
    Ok(updater::app_info(&workdir))
}

#[tauri::command]
async fn check_update(
    app: tauri::AppHandle,
    include_prerelease: bool,
) -> Result<updater::UpdateCheck, String> {
    let candidate =
        tauri::async_runtime::spawn_blocking(move || updater::check_update(include_prerelease))
            .await
            .map_err(|e| format!("检查更新任务失败: {e}"))??;
    {
        let state = app.state::<AppState>();
        lock_updater(&state)?.candidate = Some(candidate.clone());
    }
    Ok(candidate.check)
}

#[tauri::command]
async fn list_current_assets(app: tauri::AppHandle) -> Result<updater::ReleaseAssets, String> {
    let (release, ui) = tauri::async_runtime::spawn_blocking(updater::list_current_assets)
        .await
        .map_err(|e| format!("加载当前版本资产失败: {e}"))??;
    {
        let state = app.state::<AppState>();
        lock_updater(&state)?.current_release = Some(release);
    }
    Ok(ui)
}

#[tauri::command]
async fn download_update(
    app: tauri::AppHandle,
    allow_unverified: bool,
) -> Result<updater::PendingUpdateInfo, String> {
    let (candidate, workdir) = {
        let state = app.state::<AppState>();
        let candidate = lock_updater(&state)?
            .candidate
            .clone()
            .ok_or_else(|| "请先检查更新".to_string())?;
        let workdir = lock(&state)?.workdir.clone();
        (candidate, workdir)
    };
    let emitter = app.clone();
    let pending = tauri::async_runtime::spawn_blocking(move || {
        updater::stage_update(&candidate, &workdir, allow_unverified, |progress| {
            let _ = emitter.emit_to("main", "tablet://update-progress", progress);
        })
    })
    .await
    .map_err(|e| format!("下载更新任务失败: {e}"))??;
    let info = updater::info_for_pending(&pending);
    {
        let state = app.state::<AppState>();
        lock_updater(&state)?.pending = Some(pending);
    }
    Ok(info)
}

#[tauri::command]
async fn download_release_asset(
    app: tauri::AppHandle,
    name: String,
    dir: String,
) -> Result<updater::AssetDownloadResult, String> {
    if dir.trim().is_empty() {
        return Err("下载目录不能为空".into());
    }
    let release = {
        let state = app.state::<AppState>();
        let release = lock_updater(&state)?
            .current_release
            .clone()
            .ok_or_else(|| "请先加载当前版本下载列表".to_string())?;
        release
    };
    let dir = PathBuf::from(dir);
    let emitter = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        updater::download_release_asset(&release, &name, &dir, |progress| {
            let _ = emitter.emit_to("main", "tablet://update-progress", progress);
        })
    })
    .await
    .map_err(|e| format!("下载资产任务失败: {e}"))?
}

#[tauri::command]
async fn sync_skills(
    app: tauri::AppHandle,
    dir: String,
) -> Result<updater::SkillSyncResult, String> {
    if dir.trim().is_empty() {
        return Err("Skill 目录不能为空".into());
    }
    let dir = PathBuf::from(dir);
    let emitter = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        updater::sync_skills(None, &dir, |progress| {
            let _ = emitter.emit_to("main", "tablet://update-progress", progress);
        })
    })
    .await
    .map_err(|e| format!("同步 Skill 任务失败: {e}"))?
}

#[tauri::command]
fn apply_update_and_restart(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let pending = {
        let mut u = lock_updater(&state)?;
        u.pending
            .take()
            .ok_or_else(|| "没有待安装的更新，请先下载".to_string())?
    };
    {
        let mut backend = lock(&state)?;
        if backend.engine.is_dirty_any() && !backend.save() {
            lock_updater(&state)?.pending = Some(pending);
            return Err("保存失败，已取消重启。请先处理校验错误或写入失败。".into());
        }
    }
    if let Err(e) = updater::spawn_apply_helper(&pending, std::process::id()) {
        lock_updater(&state)?.pending = Some(pending);
        return Err(e);
    }
    app.exit(0);
    Ok(())
}

fn main() {
    shell::dispatch("tablet", run_gui);
}

fn run_gui(workdir_arg: Option<std::path::PathBuf>) -> anyhow::Result<()> {
    // 锁 / 日志 / 崩溃日志；shell 必须活到窗口结束（锁在 drop 时释放）。
    let shell = shell::Shell::init("tablet", workdir_arg)?;
    let backend = Backend::load(&shell.workdir)?;

    tauri::Builder::default()
        .manage(AppState {
            backend: Mutex::new(backend),
            updater: Mutex::new(updater::UpdaterState::default()),
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            dependency_graph,
            select_node,
            commit_cell,
            commit_cell_fast,
            commit_header,
            set_column_aux,
            clear_cells,
            paste_cells,
            insert_row,
            delete_rows,
            insert_column,
            delete_column,
            new_group,
            new_node,
            struct_info,
            set_struct,
            rename_group,
            rename_node,
            delete_group,
            group_convert_plan,
            group_convert_storage,
            delete_node,
            copy_node,
            copy_group,
            paste_node,
            revert_node,
            list_templates,
            create_project,
            schema_preview,
            template_preview,
            create_project_empty,
            create_project_from_template,
            create_project_from_file,
            project_settings,
            save_project_settings,
            rules_payload,
            rules_save,
            set_show_ref_name,
            set_display_field,
            save_grid_view,
            export_formats,
            save_export_formats,
            xlsx_poll,
            reload_xlsx_external,
            set_project_sort,
            global_settings,
            save_global_settings,
            set_show_meta_id,
            validate_name,
            export_project,
            schema_export,
            schema_outline,
            schema_import_preview,
            schema_import,
            excel_export_selected,
            excel_inspect_workbook,
            excel_import_multi,
            open_univer_editor,
            univer_initial_context,
            univer_load_group,
            univer_apply_group,
            univer_close_group,
            excel_preview,
            excel_detect_layout,
            excel_semantic_rows,
            excel_sheet_info,
            excel_check_mapping,
            excel_import_mapped,
            open_url,
            ref_picker,
            cell_issue,
            type_picker_info,
            type_preview,
            type_pair_check,
            pick_file,
            pick_files,
            pick_save,
            pick_folder,
            set_title,
            app_info,
            check_update,
            list_current_assets,
            download_update,
            download_release_asset,
            sync_skills,
            apply_update_and_restart,
            save_workspace,
            clear_logs,
            undo,
            redo,
            reload_workspace,
            validate_workspace,
            open_project,
            close_project,
            delete_project,
            clone_project,
            paste_group,
            paste_group_preview,
            paste_group_named,
            import_tbl,
            import_xlsx_group,
            open_project_dir,
            open_group_dir,
            reload_group,
            export_template,
        ])
        .run(tauri::generate_context!())
        .map_err(|e| anyhow::anyhow!("Tauri 启动失败: {e}"))
}
