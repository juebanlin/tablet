// 双端异构类型选择器兼容性矩阵自验。
// 前置：带 --remote-debugging-port=9222 启动 tablet，工作区为含 R 表（content 列）的测试项目。
//   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9222"
//   tablet.exe --gui --workdir=target/dual-test
//   node crates/app-tauri/scripts/verify-dual.mjs
import fs from "node:fs";

const PORT = process.env.CDP_PORT || 9222;
const OUT = process.env.SHOT_DIR || "target/tauri-shots";
fs.mkdirSync(OUT, { recursive: true });
const targets = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
const page = targets.find((t) => t.type === "page");
if (!page) throw new Error("没有找到页面 target");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
let seq = 0;
const pending = new Map();
ws.onmessage = (ev) => {
  const msg = JSON.parse(ev.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
};
const send = (method, params = {}) => new Promise((resolve) => {
  const id = ++seq;
  pending.set(id, resolve);
  ws.send(JSON.stringify({ id, method, params }));
});
async function evalJs(expression) {
  const msg = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (msg.error) throw new Error(JSON.stringify(msg.error));
  if (msg.result?.exceptionDetails) throw new Error(msg.result.exceptionDetails.exception?.description || "JS 异常");
  return msg.result?.result?.value;
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
function check(name, ok, detail) {
  results.push({ name, ok: !!ok });
  console.log(`${ok ? "OK" : "FAIL"} ${name}${ok ? "" : " " + JSON.stringify(detail)}`);
}
await send("Runtime.enable");
await send("Page.enable");
for (let i = 0; i < 80; i++) {
  if (await evalJs(`!!(window.__tt && __tt.state.snapshot)`)) break;
  await sleep(250);
}
const tree = await evalJs(`__tt.state.snapshot.tree`);
const table = tree.find((r) => r.kind === "table" && r.name === "R") || tree.find((r) => r.kind === "table");
if (!table) throw new Error("没有 table 节点");
await evalJs(`__tt.selectTree(${JSON.stringify(table.kind)}, ${JSON.stringify(table.project)}, ${JSON.stringify(table.group)}, ${JSON.stringify(table.name)}); true`);
await sleep(400);

// 打开 content 列的双端类型选择器
await evalJs(`__tt.runOp('commit_header', { headerRow: 1, col: 2, value: '双端异构' })`);
await sleep(350);
await evalJs(`__tt.grid.openHeaderPicker(2, 2, 'type'); true`);
await sleep(500);
const opened = await evalJs(`({
  modal: !document.getElementById('dual-type-selector').hidden,
  editors: document.querySelectorAll('#dual-type-selector .dts-editor').length,
  examples: [...document.querySelectorAll('#dual-type-selector [data-dts-example]')].map(e => e.textContent),
  refSearch: document.querySelectorAll('#dual-type-selector [data-dts-search]').length,
})`);
check("双端弹窗内嵌双栏", opened.modal && opened.editors === 2, opened);
check("两侧示例可见", opened.examples.every((x) => x && x !== "—"), opened);
check("引用类型搜索存在", opened.refSearch === 2, opened);

async function setSide(side, label, params = []) {
  // 内嵌选择器：先切到「数据类型」tab（引用 tab 会屏蔽范式点击的效果），
  // 等它重渲染出范式列表后再点。
  await evalJs(`(() => {
    const ed = document.querySelector('[data-dts-editor="${side}"]');
    const dataTab = ed.querySelector('[data-dts-tab="data"]');
    if (dataTab) dataTab.click();
    return true;
  })()`);
  await sleep(150);
  const ok = await evalJs(`(() => {
    const ed = document.querySelector('[data-dts-editor="${side}"]');
    const item = [...ed.querySelectorAll('[data-dts-paradigm]')].find(x => x.textContent === ${JSON.stringify(label)});
    if (!item) return false;
    item.click();
    return true;
  })()`);
  if (!ok) return false;
  await sleep(180);
  for (let i = 0; i < params.length; i++) {
    await evalJs(`(() => {
      const ed = document.querySelector('[data-dts-editor="${side}"]');
      const sel = ed.querySelectorAll('[data-dts-slot]')[${i}];
      if (!sel) return false;
      sel.value = ${JSON.stringify(params[i])};
      sel.dispatchEvent(new Event('change', { bubbles: true }));
      return true;
    })()`);
    await sleep(120);
  }
  return true;
}

async function applyPair(client, server) {
  await setSide("client", client.label, client.params);
  await setSide("server", server.label, server.params);
  await sleep(650);
  return evalJs(`({
    result: document.getElementById('dts-result').textContent,
    msg: document.getElementById('dts-compat').textContent,
    bad: document.getElementById('dts-compat').classList.contains('bad'),
    good: document.getElementById('dts-compat').classList.contains('good'),
  })`);
}

const B = (v) => ({ label: "基础类型", params: [v] });
const L = (v) => ({ label: "List<_>", params: [v] });
const LL = (v) => ({ label: "List<List<_>>", params: [v] });
const LLL = (v) => ({ label: "List<List<List<_>>>", params: [v] });
const T2 = (a, b) => ({ label: "Tuple2<_,_>", params: [a, b] });
const T5 = (a, b, c, d, e) => ({ label: "Tuple5<_,_,_,_,_>", params: [a, b, c, d, e] });
const T6 = (a, b, c, d, e, f) => ({ label: "Tuple6<_,_,_,_,_,_>", params: [a, b, c, d, e, f] });
const A1 = (v) => ({ label: "_[]", params: [v] });
const A2 = (v) => ({ label: "_[][]", params: [v] });
const A3 = (v) => ({ label: "_[][][]", params: [v] });
const S = (v) => ({ label: "Set<_>", params: [v] });
const M = (k, v) => ({ label: "Map<_,_>", params: [k, v] });

const matrix = [
  ["int / long", B("int"), B("long"), true],
  ["int / txt", B("int"), B("txt"), true],
  ["txt / int", B("txt"), B("int"), true],
  ["int / List<int>", B("int"), L("int"), false],
  ["List<int> / List<long>", L("int"), L("long"), true],
  ["List<int> / List<List<int>>", L("int"), LL("int"), false],
  ["List<int> / List<List<List<int>>>", L("int"), LLL("int"), false],
  ["List<int> / Set<int>", L("int"), S("int"), true],
  ["List<int> / Tuple2<int,int>", L("int"), T2("int", "int"), false],
  ["Tuple2<int,int> / Tuple2<int,int>", T2("int", "int"), T2("int", "int"), true],
  ["Map<int,str> / Map<int,str>", M("int", "str"), M("int", "str"), true],
  ["Map<int,str> / List<int>", M("int", "str"), L("int"), false],
  ["List<List<int>> / List<List<long>>", LL("int"), LL("long"), true],
  ["List<List<int>> / List<int>", LL("int"), L("int"), false],
  // 原生数组与同层 List 共用单元格表示
  ["int[] / List<int>", A1("int"), L("int"), true],
  ["List<int> / int[]", L("int"), A1("int"), true],
  ["int[][] / List<List<int>>", A2("int"), LL("int"), true],
  ["int[][][] / List<List<List<int>>>", A3("int"), LLL("int"), true],
  ["int[] / int[][]", A1("int"), A2("int"), false],
  ["int[] / int[][][]", A1("int"), A3("int"), false],
  // Tuple5 / Tuple6 家族
  ["Tuple5 / Tuple5", T5("int", "int", "int", "int", "int"), T5("int", "int", "int", "int", "int"), true],
  ["Tuple6 / Tuple6", T6("int", "int", "int", "int", "int", "int"), T6("int", "int", "int", "int", "int", "int"), true],
  ["Tuple5 / Tuple6", T5("int", "int", "int", "int", "int"), T6("int", "int", "int", "int", "int", "int"), false],
];

for (const [name, c, s, want] of matrix) {
  const got = await applyPair(c, s);
  const ok = want ? (got.good && !got.bad) : got.bad;
  check(`矩阵 ${name} -> ${want ? "兼容" : "不兼容"}`, ok, got);
}

// 单侧不导出 / 双端都空
await evalJs(`document.querySelector('[data-dts-off="client"]').click(); true`);
await sleep(300);
let oneSide = await evalJs(`({ r: document.getElementById('dts-result').textContent, bad: document.getElementById('dts-compat').classList.contains('bad') })`);
check("仅服务端导出", oneSide.r.startsWith("::") && !oneSide.bad, oneSide);
await evalJs(`document.querySelector('[data-dts-off="server"]').click(); true`);
await sleep(300);
let none = await evalJs(`({ r: document.getElementById('dts-result').textContent, bad: document.getElementById('dts-compat').classList.contains('bad'), ok: !document.getElementById('dts-ok').disabled })`);
check("双端都不导出", none.r === "::" && !none.bad && none.ok, none);

const shot = await send("Page.captureScreenshot", { format: "png" });
fs.writeFileSync(`${OUT}/tauri-dual-matrix.png`, Buffer.from(shot.result.data, "base64"));
await evalJs(`document.getElementById('dts-cancel').click(); true`);
console.log(`\n${results.filter((r) => r.ok).length}/${results.length} passed`);
if (results.some((r) => !r.ok)) process.exitCode = 1;
ws.close();
