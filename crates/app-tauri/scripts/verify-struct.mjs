// Struct 专项自验：flat / JSON 创建、图标、类型选择器过滤、保存闸门、encoding 不可变。
// 前提：全新 demo 工作区（scripts/fixtures/demo.tblschema），CDP 启动 app，WORKDIR=<工作区绝对路径>。
import fs from "node:fs";
import path from "node:path";

const PORT = process.env.CDP_PORT || 9222;
const WORKDIR = process.env.WORKDIR || "";

const targets = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
const page = targets.find((t) => t.type === "page");
if (!page) throw new Error("没有找到页面 target");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = reject;
});
let seq = 0;
const pending = new Map();
ws.onmessage = (ev) => {
  const msg = JSON.parse(ev.data);
  if (msg.id && pending.has(msg.id)) {
    pending.get(msg.id)(msg);
    pending.delete(msg.id);
  }
};
const send = (method, params = {}) =>
  new Promise((resolve) => {
    const id = ++seq;
    pending.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });
async function evalJs(expression) {
  const msg = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (msg.result?.exceptionDetails) {
    throw new Error(msg.result.exceptionDetails.exception?.description || "JS 异常");
  }
  return msg.result?.result?.value;
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(expr, label, timeout = 8000) {
  const start = Date.now();
  while (Date.now() - start < timeout) {
    if (await evalJs(expr)) return true;
    await sleep(120);
  }
  throw new Error(`超时: ${label}`);
}

const results = [];
function check(name, cond, detail) {
  results.push({ name, ok: !!cond, detail });
  if (!cond) console.log(`FAIL ${name}:`, JSON.stringify(detail));
}

async function createStructViaMenu(name, encodingLabel) {
  await evalJs(`(() => {
    const el = [...document.querySelectorAll('.tree-item')].find(e => e.dataset.key === 'g:demo|struct_test');
    const r = el.getBoundingClientRect();
    el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: r.left + 20, clientY: r.top + 8 }));
  })()`);
  await sleep(150);
  await evalJs(`[...document.querySelectorAll('#ctx-menu .ctx-item')].find(e => e.textContent.includes('新建')).click()`);
  await sleep(100);
  await evalJs(
    `[...document.querySelectorAll('#ctx-submenu .ctx-item')].find(e => e.textContent.includes(${JSON.stringify(encodingLabel)})).click()`,
  );
  await until(`!document.getElementById('modal').hidden`, `新建 ${encodingLabel} 弹窗`);
  await sleep(150);
  await evalJs(`(() => {
    const i = document.getElementById('modal-input');
    i.value = ${JSON.stringify(name)};
    i.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  })()`);
  await sleep(300);
  await evalJs(`document.getElementById('modal-ok').click()`);
  await until(`__tt.state.snapshot.tree.some(r => r.name === ${JSON.stringify(name)})`, `创建 ${name}`);
}

async function openTypePicker() {
  await evalJs(`(() => { __tt.grid.beginCellEdit(0, 1); return true; })()`);
  await until(`!document.getElementById('type-selector').hidden`, "类型选择器");
  await sleep(250);
  return evalJs(`({
    paradigms: [...document.querySelectorAll('#ts-paradigms .ts-paradigm')].map(e => e.textContent.trim()),
    bases: [...document.querySelectorAll('#ts-slots select option')].map(e => e.value),
    refs: [...document.querySelectorAll('#ts-ref-list .ts-ref-item')].map(e => e.textContent.trim())
  })`);
}

async function closeTypePicker() {
  await evalJs(`document.getElementById('ts-cancel')?.click()`);
  await sleep(100);
}

await send("Runtime.enable");
await until(`!!(window.__tt && __tt.state.snapshot)`, "首份快照");

await evalJs(`(async () => { await __tt.runOp('new_group', { project: 'demo', name: 'struct_test', xlsx: false }); return true; })()`);
await until(`__tt.state.snapshot.tree.some(r => r.group === 'struct_test')`, "测试组");

// 1. 创建入口：flat / JSON 分开选，树图标统一 🧩。
await createStructViaMenu("FlatBox", "Struct（flat）");
await createStructViaMenu("JsonBox", "Struct（JSON）");
const encodings = await evalJs(`(async () => ({
  flat: (await window.__TAURI__.core.invoke('struct_info', { project: 'demo', group: 'struct_test', name: 'FlatBox' })).encoding,
  json: (await window.__TAURI__.core.invoke('struct_info', { project: 'demo', group: 'struct_test', name: 'JsonBox' })).encoding
}))()`);
check("创建时选择 flat / JSON", encodings.flat === "flat" && encodings.json === "json", encodings);
const icons = await evalJs(`(() => {
  const rows = [...document.querySelectorAll('.tree-item')];
  return rows.filter(e => /FlatBox|JsonBox/.test(e.textContent)).map(e => e.textContent.trim());
})()`);
check("树图标统一 🧩", icons.length === 2 && icons.every((t) => t.includes("🧩")), icons);

// 1.1 Struct 表列按普通文本编辑，不打开引用选择器（值不是 int id）。
await evalJs(`(async () => {
  await __tt.runOp('new_node', { project: 'demo', group: 'struct_test', kind: 'table', name: 'StructTable', fmt: 'v3' });
  await __tt.runOp('select_node', { project: 'demo', kind: 'table', group: 'struct_test', name: 'StructTable' });
  await __tt.runOp('insert_column', { at: 1 });
  await __tt.runOp('commit_header', { headerRow: 2, col: 1, value: '@FlatBox' });
  return true;
})()`);
const structCol = await evalJs(`({
  kinds: __tt.state.snapshot.grid.kinds,
  refCols: __tt.state.snapshot.grid.ref_cols
})`);
check("Struct 表列按文本编辑", structCol.kinds[1] === "text" && structCol.refCols[1] == null, structCol);

// 2. flat 类型选择器过滤；JSON 不限制。
await evalJs(`(async () => { __tt.selectTree('struct', 'demo', 'struct_test', 'FlatBox'); await new Promise(r => setTimeout(r, 500)); return true; })()`);
const flatPick = await openTypePicker();
check(
  "flat 选择器只留基础类型 + Table/Enum",
  flatPick.paradigms.length === 1 &&
    flatPick.paradigms[0] === "基础类型" &&
    flatPick.bases.includes("str") &&
    !flatPick.bases.includes("txt") &&
    !flatPick.refs.some((t) => t.includes("🧩")),
  flatPick,
);
await closeTypePicker();

await evalJs(`(async () => { __tt.selectTree('struct', 'demo', 'struct_test', 'JsonBox'); await new Promise(r => setTimeout(r, 500)); return true; })()`);
const jsonPick = await openTypePicker();
check(
  "JSON 选择器保留复合/str/Struct 引用",
  jsonPick.paradigms.length > 1 &&
    jsonPick.bases.includes("str") &&
    jsonPick.bases.includes("txt") &&
    jsonPick.refs.some((t) => t.includes("🧩")),
  jsonPick,
);
await closeTypePicker();

// 3. flat 非法复合类型 / 关键字字段名：网格标红 + 保存失败。
await evalJs(`(async () => {
  __tt.selectTree('struct', 'demo', 'struct_test', 'FlatBox');
  await new Promise(r => setTimeout(r, 400));
  await __tt.runOp('commit_cell', { row: 0, col: 0, value: 'num' });
  await __tt.runOp('commit_cell', { row: 0, col: 1, value: 'List<List<int>>' });
  await __tt.runOp('commit_cell', { row: 1, col: 0, value: 'type' });
  await __tt.runOp('commit_cell', { row: 1, col: 1, value: 'int' });
  return true;
})()`);
const invalid = await evalJs(`({
  errors: __tt.state.snapshot.grid?.errors || [],
  issues: __tt.state.snapshot.issues.filter(i => i.group === 'struct_test' && i.name === 'FlatBox').map(i => i.message)
})`);
check(
  "非法 flat 字段标红",
  invalid.errors.some(([r, c]) => r === 0 && c === 1) &&
    invalid.errors.some(([r, c]) => r === 1 && c === 0),
  invalid,
);
check(
  "非法字段进入问题面板",
  invalid.issues.some((m) => m.includes("复合类型")) && invalid.issues.some((m) => m.includes("关键字")),
  invalid.issues,
);
const saveBlocked = await evalJs(`(async () => {
  try { await __tt.runOp('save_workspace', {}); return { ok: true }; }
  catch (e) { return { ok: false, err: String(e) }; }
})()`);
check("非法 Struct 保存被拦截", saveBlocked.ok === false, saveBlocked);

// 4. encoding 不能中途改。
const encLock = await evalJs(`(async () => {
  try {
    await window.__TAURI__.core.invoke('set_struct', {
      project: 'demo', group: 'struct_test', name: 'FlatBox', encoding: 'json', fields: []
    });
    return { ok: true };
  } catch (e) { return { ok: false, err: String(e) }; }
})()`);
check("encoding 创建后不可改", encLock.ok === false && encLock.err.includes("创建时确定"), encLock);

// 5. 改成合法字段后可以保存，且不再出现「未知节点类型: struct」。
await evalJs(`(async () => {
  __tt.selectTree('struct', 'demo', 'struct_test', 'FlatBox');
  await new Promise(r => setTimeout(r, 300));
  await __tt.runOp('commit_cell', { row: 0, col: 0, value: 'count' });
  await __tt.runOp('commit_cell', { row: 0, col: 1, value: 'int' });
  await __tt.runOp('commit_cell', { row: 1, col: 0, value: 'amount' });
  await __tt.runOp('commit_cell', { row: 1, col: 1, value: 'long' });
  await __tt.runOp('commit_cell', { row: 2, col: 0, value: 'label' });
  await __tt.runOp('commit_cell', { row: 2, col: 1, value: 'str' });
  __tt.selectTree('struct', 'demo', 'struct_test', 'JsonBox');
  await new Promise(r => setTimeout(r, 300));
  await __tt.runOp('commit_cell', { row: 0, col: 0, value: 'raw' });
  await __tt.runOp('commit_cell', { row: 0, col: 1, value: 'str' });
  return true;
})()`);
const saved = await evalJs(`(async () => {
  try { await __tt.runOp('save_workspace', {}); }
  catch (e) { return { ok: false, err: String(e) }; }
  return {
    ok: __tt.state.snapshot.status.dirty === false,
    badLog: __tt.state.snapshot.logs.some(l => l.message.includes('未知节点类型: struct'))
  };
})()`);
check("合法 Struct 保存成功", saved.ok === true, saved);
check("不再报未知节点类型", saved.badLog === false, saved);

// 6. Struct 列宽写入 user-data.json（NodeKind::Struct 已接入本地视图状态）。
if (WORKDIR) {
  await evalJs(`window.__TAURI__.core.invoke('save_grid_view', {
    project: 'demo', group: 'struct_test', kind: 'struct', name: 'FlatBox', auto: true, widths: {}
  })`);
  await sleep(250);
  const file = path.join(WORKDIR, ".data", "user-data.json");
  const text = fs.existsSync(file) ? fs.readFileSync(file, "utf8") : "";
  check("Struct 视图状态落盘", text.includes('"kind": "struct"'), text.slice(0, 120));
}

const failed = results.filter((r) => !r.ok);
console.log(results.map((r) => `${r.ok ? "PASS" : "FAIL"}  ${r.name}`).join("\n"));
console.log(failed.length ? `\n${failed.length} 项失败` : "\n全部通过");
ws.close();
process.exit(failed.length ? 1 : 0);
