// Nightreign Dock 安装程序界面
const T = window.__TAURI__;
const invoke = T.core.invoke;
const listen = T.event.listen;
const appWin = T.window.getCurrentWindow();

const $ = (id) => document.getElementById(id);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));

let info = null;
let dir = "";
let state = "";          // 当前画面
let onClose = () => quit();

// ───── 渲染

/** v: { title, sub, detail: {kind:'box',label,value,action,on} | {kind:'prog'} | null, buttons: [{text, primary, on}], closable } */
function render(v) {
  $("t").textContent = v.title;
  $("s").textContent = v.sub || "";
  const d = $("detail");
  d.innerHTML = "";
  if (v.detail && v.detail.kind === "box") {
    d.innerHTML = `<div class="box"><div class="col"><div class="lb">${esc(v.detail.label)}</div>` +
      `<div class="val" title="${esc(v.detail.value)}">${esc(v.detail.value)}</div></div>` +
      (v.detail.action ? `<button class="link">${esc(v.detail.action)}</button>` : "") + `</div>`;
    if (v.detail.action) d.querySelector(".link").onclick = v.detail.on;
  } else if (v.detail && v.detail.kind === "prog") {
    d.innerHTML = `<div class="prog"><div class="row"><span id="pl">${esc(v.detail.stage || "")}</span>` +
      `<span class="pct" id="pp">0%</span></div>` +
      `<div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0" id="pb"><div class="fill" id="pf"></div></div></div>`;
  }
  const f = $("foot");
  f.innerHTML = "";
  for (const b of v.buttons || []) {
    const el = document.createElement("button");
    el.className = b.primary ? "pri" : "sec";
    el.textContent = b.text;
    el.onclick = b.on;
    f.appendChild(el);
  }
  $("x").disabled = v.closable === false;
  const first = f.querySelector(".pri");
  if (first) first.focus({ preventScroll: true });
}

function setProgress(stage, pct) {
  const p = Math.max(0, Math.min(100, Math.round(pct)));
  if ($("pl") && stage) $("pl").textContent = stage;
  if ($("pp")) $("pp").textContent = p + "%";
  if ($("pf")) $("pf").style.width = p + "%";
  if ($("pb")) $("pb").setAttribute("aria-valuenow", p);
}

const quit = () => invoke("quit");
const openDir = (p) => () => invoke("open_dir", { path: p });

// ───── 安装

function welcome() {
  state = "welcome";
  onClose = quit;
  render({
    title: "安装 Nightreign Dock",
    sub: info.same_or_newer
      ? `已安装 Nightreign Dock ${info.installed_version}。继续安装将覆盖现有程序，库目录与存档保持不变。`
      : `ELDEN RING NIGHTREIGN 整合包启动器 · 版本 ${info.version}`,
    detail: { kind: "box", label: "安装路径", value: dir, action: "更改", on: changeDir },
    buttons: [
      { text: "安装", primary: true, on: install },
      { text: "取消", on: quit },
    ],
  });
}

async function changeDir() {
  const picked = await invoke("pick_dir", { current: dir });
  if (picked) {
    dir = picked;
    welcome();
  }
}

let lastStage = "正在检查运行环境";
let lastPct = 0;

function installing() {
  state = "installing";
  onClose = askCancel;
  render({
    title: "正在安装",
    sub: "正在安装 Nightreign Dock，请稍候。",
    detail: { kind: "prog", stage: lastStage },
    buttons: [{ text: "取消", on: askCancel }],
  });
  setProgress(lastStage, lastPct);
}

function install() {
  lastStage = "正在检查运行环境";
  lastPct = 0;
  installing();
  invoke("start_install", { dir });
}

function askCancel() {
  if (state !== "installing") return;
  invoke("set_ctl", { value: 1 });
  state = "confirm-cancel";
  onClose = () => {};
  render({
    title: "取消安装？",
    sub: "已复制的文件将被移除。",
    detail: null,
    buttons: [
      { text: "继续安装", primary: true, on: () => { invoke("set_ctl", { value: 0 }); installing(); } },
      { text: "取消安装", on: () => { invoke("set_ctl", { value: 2 }); state = "cancelling"; } },
    ],
    closable: false,
  });
}

function installed() {
  state = "done";
  onClose = quit;
  render({
    title: "安装完成",
    sub: "Nightreign Dock 已就绪。",
    detail: { kind: "box", label: "安装路径", value: dir, action: "打开", on: openDir(dir) },
    buttons: [
      { text: "启动", primary: true, on: () => invoke("launch", { dir }) },
      { text: "关闭", on: quit },
    ],
  });
}

function installFailed(reason) {
  state = "failed";
  onClose = quit;
  render({
    title: "安装失败",
    sub: reason,
    detail: null,
    buttons: [
      { text: "重试", primary: true, on: welcome },
      { text: "关闭", on: quit },
    ],
  });
}

// ───── 卸载

function libBox(label) {
  return info.library ? { kind: "box", label, value: info.library, action: "打开", on: openDir(info.library) } : null;
}

function confirmUninstall(warning) {
  state = "confirm";
  onClose = quit;
  render({
    title: "卸载 Nightreign Dock",
    sub: warning
      ? "Nightreign Dock 或游戏正在运行，请先关闭后再卸载。"
      : info.library ? "将删除程序文件，库目录与存档保持不变。" : "将删除程序文件，存档保持不变。",
    detail: libBox("库目录（保留）"),
    buttons: [
      { text: warning ? "重试" : "卸载", primary: true, on: tryUninstall },
      { text: "取消", on: quit },
    ],
  });
}

async function tryUninstall() {
  if (await invoke("app_running")) return confirmUninstall(true);
  state = "uninstalling";
  onClose = () => {};
  render({
    title: "正在卸载",
    sub: "正在卸载 Nightreign Dock，请稍候。",
    detail: { kind: "prog", stage: "正在删除程序文件" },
    buttons: [],
    closable: false,
  });
  invoke("start_uninstall");
}

function uninstalled() {
  state = "done";
  onClose = quit;
  render({
    title: "卸载完成",
    sub: info.library ? "库目录与存档已保留，重新安装后可继续使用。" : "存档已保留，重新安装后可继续使用。",
    detail: libBox("库目录"),
    buttons: [{ text: "完成", primary: true, on: quit }],
  });
}

function uninstallFailed(reason) {
  state = "failed";
  onClose = quit;
  render({
    title: "卸载未完成",
    sub: reason,
    detail: null,
    buttons: [
      { text: "重试", primary: true, on: tryUninstall },
      { text: "关闭", on: quit },
    ],
  });
}

// ───── 事件

listen("progress", (e) => {
  lastStage = e.payload.stage;
  lastPct = e.payload.pct;
  setProgress(lastStage, lastPct);
});

listen("finished", (e) => {
  const r = e.payload;
  if (info.mode === "install") {
    if (r.cancelled) return quit();
    if (r.ok) { setProgress(lastStage, 100); setTimeout(installed, 150); }
    else installFailed(r.error || "未知错误。");
  } else {
    if (r.ok) { setProgress(lastStage, 100); setTimeout(uninstalled, 150); }
    else uninstallFailed(r.error || "未知错误。");
  }
});

listen("close-requested", () => onClose());
$("x").onclick = () => onClose();

// 拖动窗口：点在空白处
document.addEventListener("mousedown", (e) => {
  if (e.button !== 0 || e.target.closest("button")) return;
  appWin.startDragging();
});
document.addEventListener("contextmenu", (e) => e.preventDefault());
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") onClose();
  if ((e.ctrlKey && ["r", "p", "f", "g", "u"].includes(e.key.toLowerCase())) || e.key === "F5") e.preventDefault();
});

(async () => {
  info = await invoke("info");
  dir = info.dir;
  if (info.mode === "install") welcome();
  else confirmUninstall(false);
})();
