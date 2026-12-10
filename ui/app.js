'use strict';
// Nightreign Dock 前端：海报模板 + 真实后端（Tauri invoke）。没有 Tauri 时（浏览器预览）用一份演示数据。

const T = window.__TAURI__;
const still = matchMedia('(prefers-reduced-motion: reduce)');
const $ = id => document.getElementById(id);
const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const dot = '<i class="dot"></i>';
const ck = '<svg class="i ck"><use href="#i-check"/></svg>';
const ico = id => `<svg class="i"><use href="#i-${id}"/></svg>`;
const meta = parts => `<span class="meta">${parts.filter(Boolean).map(t => `<span>${esc(t)}</span>`).join('')}</span>`;

// ---------- 浏览器预览用的演示数据 ----------
const Mock = (() => {
  const L = {}, cv = { health: 120, damage: 75, posture: 100 };
  const mk = (id, name, src, kind, mods, extra = {}) => ({ id, name, src, kind, sealed: kind === '独立启动器', size: '1.4 GB', when: '昨天', dir: 'C:\\NRDLibrary\\instances\\' + id + '\\files',
    fp: ['3A', '7F', 'C2', '19', 'E0'], fpRows: [[['ELDEN RING NIGHTREIGN', '1.03.2']], [['Mod Engine 3', '0.13.0']], [['示例', '1 GB']], [['示例', '2 个']], [['敌人血量', '120%']]],
    mods, seamless: true, slots: [{ name: '主存档', key: 'a' }], slot: 0, extra: '', ...extra });
  const st = { config: { sound: true, hero_art: true, backup_before_launch: true, auto_update_check: true }, current: 'demo1', running: null,
    env: { gameDir: 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\ELDEN RING NIGHTREIGN', gameOk: true, gameVersion: '1.3.2', me3Path: '', me3Version: '', saveDir: '', libraryDir: 'C:\\NRDLibrary', version: '0.1.0' },
    instances: [
      mk('demo1', '示例整合包 1.0.0', '示例整合包 1.0.0', '标准', [
        { id: 'm1', n: '武器平衡', d: '128 MB · 2 个 DLL', on: true }, { id: 'm2', n: '界面优化', d: '24 MB', on: true },
        { id: 'm3', n: '外观替换', d: '31 MB · 1 个 DLL', on: false }]),
      mk('demo2', '示例独立启动器包 1.0.0', '独立启动器', '独立启动器', [{ id: 'm1', n: 'CoreModule', d: '1 MB', on: true, lock: true }], { extra: '共 8 个 DLL，由独立启动器管理' }),
    ] };
  return {
    listen(ev, fn) { L[ev] = fn; window.__emit = (e, p) => L[e]?.(p); },
    async call(cmd, a) {
      if (cmd === 'boot_info') return { first: location.hash.startsWith('#boot') };
      if (cmd === 'get_state') return { ...JSON.parse(JSON.stringify(st)), ...(location.hash.includes('empty') ? { instances: [], current: '' } : {}) };
      if (cmd === 'coop_set') { Object.assign(cv, a.values); return null; }
      if (cmd === 'coop_get') return { has: true, readonly: a.id === 'demo2', ...cv, ext: 'nrddemoa', file: 'C:\\NRDLibrary\\…\\nrsc_settings.ini' };
      if (cmd === 'saves_get') return { saveDir: '', name: 'NR0000.nrddemoa', exists: true, size: '19 MB', modified: '12-07 00:58', vanilla: true, slots: [{ name: '主存档', exists: true, size: '19 MB', modified: '12-07 00:58', backups: 2, file: 'NR0000.nrddemoa' }, { name: '开荒号', exists: false, backups: 0 }], slot: 0, sealed: false,
        backups: [{ file: 'a', time: '12-07 00:58', reason: '退出后备份' }, { file: 'b', time: '12-07 00:20', reason: '启动前备份' }] };
      if (cmd === 'update_check') return { nrd: { current: '0.1.0', channel: true, latest: '0.2.0', newer: true, page: 'https://github.com/Waldsatte/NightreignDock/releases/latest' }, me3: { current: '', latest: '0.13.0', size: '7 MB', newer: true } };
      if (cmd === 'launch') throw '浏览器预览里不能启动游戏';
      return null;
    },
  };
})();

// ---------- 后端 ----------
const call = (cmd, args = {}) => T ? T.core.invoke(cmd, args) : Mock.call(cmd, args);
const on = (ev, fn) => T ? T.event.listen(ev, e => fn(e.payload)) : Mock.listen(ev, fn);
async function pick(opts) {
  if (!T) return null;
  const r = await T.dialog.open(opts);
  return r == null ? null : Array.isArray(r) ? r : [r];
}

// ---------- 状态 ----------
let S = { config: {}, env: {}, instances: [], current: '', running: null };
let page = 'home', curId = '';
const cur = () => S.instances.find(i => i.id === curId) || S.instances[0] || null;
const idx = () => Math.max(0, S.instances.findIndex(i => i.id === curId));

async function refresh() {
  try {
    S = await call('get_state');
  } catch (e) { toast('未能读取状态', String(e)); return; }
  curId = S.instances.some(i => i.id === curId) ? curId : S.current;
  renderAll();
}

// ---------- 音效 ----------
const tik = (() => {
  let ctx = null, lastAt = -1;
  return () => {
    try {
      if (!ctx) ctx = new (window.AudioContext || window.webkitAudioContext)();
      if (ctx.state === 'suspended') ctx.resume();
      if (ctx.currentTime - lastAt < .04) return;
      lastAt = ctx.currentTime;
      const t = ctx.currentTime, len = Math.ceil(.025 * ctx.sampleRate);
      const buf = ctx.createBuffer(1, len, ctx.sampleRate), d = buf.getChannelData(0);
      for (let i = 0; i < len; i++) d[i] = Math.random() * 2 - 1;
      const s = ctx.createBufferSource(), f = ctx.createBiquadFilter(), g = ctx.createGain();
      s.buffer = buf; f.type = 'bandpass'; f.frequency.value = 2600; f.Q.value = .8;
      g.gain.setValueAtTime(.0001, t); g.gain.exponentialRampToValueAtTime(.09, t + .001);
      g.gain.exponentialRampToValueAtTime(.0001, t + .015);
      s.connect(f).connect(g).connect(ctx.destination); s.start(t);
    } catch { /* 没声音也行 */ }
  };
})();
const click = () => S.config.sound !== false && tik();

// ---------- 动效 ----------
const OUT = { duration: 130, easing: 'cubic-bezier(.4,0,1,1)', fill: 'forwards' };
const IN = { duration: 400, easing: 'cubic-bezier(.16,1,.3,1)', fill: 'backwards' };
const settle = a => Promise.race([a.finished.catch(() => {}), new Promise(r => setTimeout(r, a.effect.getTiming().duration + 60))]);
const fadeOut = (els, dy = -4) => Promise.all(els.map(el => still.matches ? null : settle(el.animate([{ opacity: 0, transform: `translateY(${dy}px)` }], OUT))));
const fadeIn = (els, dy = 8, step = 50) => els.forEach((el, k) => {
  el.getAnimations().forEach(a => a.cancel());
  if (!still.matches) el.animate([{ opacity: 0, transform: `translateY(${dy}px)` }, { opacity: 1, transform: 'none' }], { ...IN, delay: k * step });
});

// ---------- 提示 ----------
function toast(title, body = '', ms = 6000, act) {
  const el = document.createElement('div');
  el.className = 'toast';
  el.innerHTML = `<b>${esc(title)}</b>${body ? `<small>${esc(body)}</small>` : ''}`;
  $('toasts').append(el); fadeIn([el], 8);
  el.addEventListener('click', () => { act?.(); el.remove(); });
  setTimeout(() => fadeOut([el], 4).then(() => el.remove()), ms);
}
// 确认场景：和首页海报同一套排版——整个窗口压暗虚化，左下角一个大标题（可以直接改字）、一行灰字、一颗主按钮和「取消」。
// Enter 确认，Esc 取消。返回 false，或者 { name }（标题改过后的文字）
function sheet({ title, edit = false, meta: m = [], ok, okIcon = '', cancel = '取消', extra = '', onOpen }) {
  return new Promise(done => {
    const st = document.createElement('div');
    st.className = 'stage';
    st.setAttribute('role', 'dialog'); st.setAttribute('aria-modal', 'true'); st.setAttribute('aria-label', title);
    st.innerHTML = `
      <h1 class="title st-t">${edit ? `<span class="ed" contenteditable="plaintext-only" spellcheck="false" aria-label="名称">${esc(title)}</span>` : esc(title)}${dot}</h1>
      ${m.length ? `<p class="st-m">${meta(m)}</p>` : ''}
      ${extra ? `<div class="rows st-o">${extra}</div>` : ''}
      <div class="cta"><button class="go st-ok">${okIcon ? `<span class="ic">${okIcon}</span>` : ''}<span>${esc(ok)}</span></button>
        ${cancel ? `<button class="st-x">${esc(cancel)}</button>` : ''}</div>`;
    document.body.append(st);
    const h = st.querySelector('.st-t'), ed = st.querySelector('.ed'), last = document.activeElement;
    const fit = () => {
      const max = Math.round(Math.min(innerWidth * .082, innerHeight * .145, 136));
      for (let s = max; s >= 40; s -= 2) { h.style.fontSize = s + 'px'; if (h.scrollHeight <= s * 1.02 * 2 + 4 && h.scrollWidth <= h.clientWidth + 1) return; }
    };
    fit();
    const parts = [...st.children];
    if (!still.matches) {
      st.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 360, easing: 'cubic-bezier(.16,1,.3,1)' });
      parts.forEach((el, k) => el.animate([{ opacity: 0, transform: 'translateY(12px)' }, { opacity: 1, transform: 'none' }],
        { duration: 440, delay: 80 + k * 55, easing: 'cubic-bezier(.16,1,.3,1)', fill: 'backwards' }));
    }
    let closed = false;
    const close = async v => {
      if (closed) return; closed = true; click();
      const name = ed ? ed.textContent.replace(/\s+/g, ' ').trim() : '';
      if (!still.matches) await Promise.all([...parts.map(el => settle(el.animate([{ opacity: 0, transform: 'translateY(-6px)' }], OUT))),
        settle(st.animate([{ opacity: 0 }], { ...OUT, duration: 170, delay: 40 }))]);
      st.remove(); removeEventListener('resize', fit); last?.focus?.();
      done(v ? { name } : false);
    };
    addEventListener('resize', fit);
    st.querySelector('.st-x')?.addEventListener('click', () => close(false));
    st.querySelector('.st-ok').addEventListener('click', () => close(true));
    st.addEventListener('keydown', e => {
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(false); }
      if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); close(true); }
    });
    onOpen?.(st);
    if (ed) {
      ed.addEventListener('input', fit);
      ed.addEventListener('paste', e => { e.preventDefault(); document.execCommand('insertText', false, (e.clipboardData.getData('text') || '').replace(/\s+/g, ' ')); });
      ed.focus();
      const r = document.createRange(); r.selectNodeContents(ed); const sel = getSelection(); sel.removeAllRanges(); sel.addRange(r);
    } else st.querySelector('.st-ok').focus();
  });
}
const fail = e => toast('操作失败', String(e?.message || e), 9000);

// ---------- 标题排版：任意名字 ----------
function titleHTML(name) {
  const tok = name.trim().split(/(\s*(?:·|：|:|\s-\s)\s*)/);
  let html = '';
  for (let i = 0; i < tok.length; i += 2) {
    const p = tok[i], last = i === tok.length - 1;
    const sep = last ? '' : tok[i + 1].trim();
    const cut = last ? [...p].slice(0, -1).join('') : p;
    const tail = last ? `<span class="nb">${esc([...p].slice(-1).join(''))}${dot}</span>` : '';
    const sepHTML = !sep ? '' : sep === '·' ? '<span class="mid">·</span>' : esc(sep);
    const body = esc(cut) + tail + sepHTML;
    html += ([...p].length <= 8 ? `<span class="nb">${body}</span>` : body) + (last ? '' : ' ');
  }
  return html;
}
function fitTitle() {
  const el = $('title'); if (!el.textContent) return;
  const max = Math.round(Math.min(innerWidth * .082, innerHeight * .145, 136));
  const fits = (size, lines) => {
    el.style.fontSize = size + 'px';
    return Math.round(el.scrollHeight / (size * 1.02)) <= lines && el.scrollWidth <= el.clientWidth + 1;
  };
  for (const [lines, floor] of [[1, max * .8], [2, 64], [3, 40]])
    for (let s = max; s >= floor; s -= 2) if (fits(s, lines)) return;
  el.style.fontSize = '40px';
}

// ---------- 首页 ----------
const FP_INFO = [
  { name: '游戏本体', desc: '游戏主程序版本，版本不一致将无法联机游玩。' },
  { name: 'Mod Engine 3', desc: '加载模组所用的 Mod Engine 3 版本。' },
  { name: '模组内容', desc: '已启用的资源模组及其文件。' },
  { name: 'DLL', desc: '启动时加载的 DLL 及其顺序。' },
  { name: '联机设置', desc: '无缝联机的敌人倍率，联机游玩时以房主配置为准。' },
];
function renderHome() {
  const p = cur();
  const tt = $('title');
  if (!p) {
    // 空库：两句叠在同一位置，字号按两句一起定。开场时先显示「欢迎使用」，再滚动换成「拖入第一个整合包」
    tt.innerHTML = `<span class="tw a" aria-hidden="true">欢迎使用<br><span class="nb">Nightreign Dock${dot}</span></span>`
      + `<span class="tw b">拖入<br><span class="nb">第一个整合包${dot}</span></span>`;
    tt.classList.add('duo'); tt.classList.toggle('rolled', !welcome); tt.title = ''; fitTitle();
    $('dir').textContent = '将 .zip 压缩包或文件夹拖拽至此，或前往「导入」页添加。';
    $('tname').textContent = '暂无整合包';
    $('segs').innerHTML = ''; $('go').disabled = true;
    return;
  }
  $('go').disabled = false;
  tt.classList.remove('duo', 'rolled');
  tt.innerHTML = titleHTML(p.name); tt.title = p.name;
  fitTitle();
  $('dir').textContent = p.dir;
  $('segs').innerHTML = p.fp.map((s, k) => `<button class="seg" data-s="${k}" aria-expanded="false" aria-controls="pop" aria-label="${FP_INFO[k].name} ${s}">${s}</button>`).join('');
  $('tname').textContent = p.name;
  $('go-lbl').textContent = p.sealed ? '打开独立启动器' : '启动游戏';
  syncGo();
}
function renderMenu() {
  const html = S.instances.map((q, i) => `
    <button class="opt" role="option" data-id="${esc(q.id)}" aria-selected="${q.id === curId}">
      <span class="tx"><b>${esc(q.name)}</b><small>${meta([q.src, q.size, q.when])}</small></span>${ck}</button>`).join('')
    + `<button class="opt add" data-go="packs">${ico('plus')}导入或新建整合包</button>`;
  document.querySelectorAll('.menu').forEach(m => { m.innerHTML = html; });
}

// ---------- 整合包页 ----------
let confirmAt = '', editAt = '';
function packRow(q) {
  const id = esc(q.id);
  if (q.id === editAt) return `
    <div class="row pk edit" data-id="${id}">
      <span class="nm"><input class="name" id="name-in" value="${esc(q.name)}" maxlength="80" aria-label="整合包名称">
        <small>${meta([q.src, q.size])}</small></span>
      <span class="btns"><button class="link strong" data-act="done">完成</button></span></div>`;
  if (q.id === confirmAt) return `
    <div class="row pk confirm" data-id="${id}">
      <span class="nm"><b>${esc(q.name)}</b><small>${q.sealed ? '仅从列表中移除，原文件夹与存档保持不变。' : '将删除库中的副本与备份，原版存档保持不变。'}</small></span>
      <span class="btns"><button class="link" data-act="cancel">取消</button><button class="link strong" data-act="remove">移除</button></span></div>`;
  return `
    <div class="row pk" role="button" tabindex="0" data-use="1" data-id="${id}">
      <span class="nm"><b>${esc(q.name)}</b><small>${meta([q.src, q.kind !== q.src && q.kind, q.size])}</small></span>
      <small class="when">${esc(q.when)}</small>
      <span class="acts">
        <button class="ib" data-act="rename" aria-label="重命名" title="重命名">${ico('pen')}</button>
        <button class="ib" data-act="open" aria-label="打开所在文件夹" title="打开所在文件夹">${ico('folder')}</button>
        <button class="ib" data-act="ask" aria-label="移除" title="移除">${ico('trash')}</button>
      </span></div>`;
}
function renderPacks() {
  $('pk-rows').innerHTML = S.instances.length ? S.instances.map(packRow).join('')
    : `<div class="row"><span class="nm"><b>暂无整合包</b><small>点击「导入」，或将 .zip 压缩包与文件夹拖拽至此。</small></span></div>`;
  const inp = $('name-in');
  if (inp && document.activeElement !== inp) { inp.focus(); inp.select(); }
}

// ---------- 模组页 ----------
function renderMods() {
  const p = cur();
  $('md-h').innerHTML = p ? esc(p.name) + dot : '模组' + dot;
  $('md-adds').hidden = !p || p.sealed;
  if (!p) { $('md-rows').innerHTML = ''; return; }
  const sc = p.seamless ? [`<div class="row md lock" aria-checked="true"><span class="nm"><b>无缝联机<svg class="i lk" aria-label="已锁定"><use href="#i-lock"/></svg></b><small>始终启用</small></span><span class="sw"></span></div>`] : [];
  $('md-rows').innerHTML = sc.join('') + p.mods.map((m, j) => `
    <div class="row md${m.lock ? ' lock' : ''}" role="switch" tabindex="${m.lock ? -1 : 0}" data-j="${j}" aria-checked="${m.on}" aria-disabled="${!!m.lock}">
      ${m.lock ? '' : `<span class="grip" aria-label="拖拽排序" title="拖拽排序">${ico('grip')}</span>`}
      <span class="nm"><b>${esc(m.n)}${m.lock ? `<svg class="i lk" aria-label="已锁定"><use href="#i-lock"/></svg>` : ''}</b>${m.clash ? `<small class="err">${esc(m.clash)}</small>` : `<small>${esc(m.d || (m.tag ? '组件' : ''))}</small>`}</span>
      <span class="sw"></span></div>`).join('')
    + (p.extra ? `<div class="row md"><span class="nm"><small>${esc(p.extra)}</small></span><button class="link" data-act="open-own">打开独立启动器</button></div>` : '')
    + (!p.mods.length && !p.sealed ? `<div class="row"><span class="nm"><b>暂无模组</b><small>点击「导入模组」，或将模组文件夹拖拽至此。</small></span></div>` : '')
    + (p.mergeErr ? `<div class="warn">部分模组的设置未能合并，当前仅排在最后的模组生效。<br>${esc(p.mergeErr)}</div>` : '')
    + (p.buildWarn ? `<div class="warn">该整合包适配其他游戏版本，当前版本下可能无法启动。</div>` : '');
}

// ---------- 联机页 ----------
const PRESETS = [
  { n: '原版', v: [100, 100, 100] },
  { n: '轻松', v: [80, 70, 80] },
  { n: '加强', v: [150, 125, 130] },
  { n: '硬核', v: [200, 150, 150] },
];
const SCALE = [['health', '敌人血量'], ['damage', '敌人伤害'], ['posture', '敌人架势']];
let coop = null, coopVals = [100, 100, 100];
function paintCoop() {
  const box = $('co-body'), pres = box.querySelector('.presets');
  box.querySelectorAll('[data-k]').forEach((el, j) => { if (document.activeElement !== el) el.value = coopVals[j]; });
  box.querySelectorAll('.roll').forEach((r, j) => roll(r, coopVals[j]));
  if (!pres) return;
  const btns = [...pres.querySelectorAll('.pre')];
  const k = btns.findIndex(b => b.dataset.v === coopVals.join(','));
  btns.forEach((b, j) => b.setAttribute('aria-checked', j === k));
  const pill = pres.querySelector('.pill');
  pill.style.opacity = k < 0 ? 0 : 1;
  if (k >= 0) pill.style.transform = `translateX(${k * 100}%)`;
}
// 数字换值：旧的往上淡出（快），新的从下面升上来（慢）；变小则方向相反
function roll(r, v) {
  const old = r.lastElementChild, was = +old.textContent;
  if (was === v) return;
  const dir = v > was ? 1 : -1, nu = document.createElement('i');
  nu.textContent = v; r.append(nu);
  old.classList.add('gone');
  if (still.matches) { old.remove(); return; }
  old.animate([{ opacity: 1, transform: 'none' }, { opacity: 0, transform: `translateY(${-dir * 55}%)` }], { duration: 140, easing: 'cubic-bezier(.4,0,1,1)', fill: 'forwards' })
    .finished.then(() => old.remove(), () => old.remove());
  nu.animate([{ opacity: 0, transform: `translateY(${dir * 55}%)` }, { opacity: 1, transform: 'none' }], { duration: 380, delay: 60, easing: 'cubic-bezier(.16,1,.3,1)', fill: 'backwards' });
}
async function renderCoop() {
  const p = cur(), box = $('co-body');
  $('co-h').innerHTML = '联机设置' + dot;
  if (!p) { box.innerHTML = ''; box.dataset.id = ''; return; }
  try { coop = await call('coop_get', { id: p.id }); } catch (e) { coop = { has: false }; }
  const shape = `${p.id}|${coop.has}|${coop.readonly}`;
  if (coop.has) coopVals = [+coop.health, +coop.damage, +coop.posture];
  if (box.dataset.id === shape) return paintCoop();
  box.dataset.id = shape;
  if (!coop.has) {
    box.innerHTML = `<p class="pc">未包含无缝联机</p>
      <div class="adds" style="grid-template-columns:1fr;width:min(360px,100%)"><button class="act" id="co-add">${ico('plus')}添加无缝联机…</button></div>`;
    return;
  }
  const ro = coop.readonly, list = PRESETS;
  box.innerHTML = `
    ${ro ? `<p class="pc">由独立启动器管理。</p>` : `
    <div class="presets" role="radiogroup" aria-label="预设" style="--n:${list.length}">
      <i class="pill" aria-hidden="true"></i>
      ${list.map(x => `<button class="pre" role="radio" data-v="${x.v.join(',')}"><b>${x.n}</b><small>${x.v.join('<i>·</i>')}</small></button>`).join('')}
    </div>`}
    <div class="rows coop">${SCALE.map(([k, n], j) => `
      <div class="row"><span class="nm"><b>${n}</b></span>
        ${ro ? `<span class="val">${coopVals[j]}<small>%</small></span>` : `
        <span class="step">
          <button data-d="-5" data-sk="${k}" aria-label="${n}减少 5">${ico('minus')}</button>
          <label class="val"><span class="roll" data-r="${k}"><i>${coopVals[j]}</i></span><small>%</small>
            <input inputmode="numeric" maxlength="4" data-k="${k}" aria-label="${n}"></label>
          <button data-d="5" data-sk="${k}" aria-label="${n}增加 5">${ico('plus')}</button>
        </span>`}</div>`).join('')}
    </div>`;
  paintCoop();
  const pill = box.querySelector('.pill');
  if (pill) { pill.style.transition = 'none'; requestAnimationFrame(() => { pill.style.transition = ''; }); }
}
let coopTk = 0;
async function setCoop(values) {
  const p = cur(); if (!p) return;
  SCALE.forEach(([k], j) => { if (k in values) coopVals[j] = Math.max(0, Math.min(1000, Math.round(values[k]))); });
  paintCoop(); click();
  const tk = ++coopTk;
  try {
    await call('coop_set', { id: p.id, values: Object.fromEntries(SCALE.map(([k], j) => [k, coopVals[j]])) });
    if (tk === coopTk) await refresh();
  } catch (e) { fail(e); box_reset(); }
}
const box_reset = () => { $('co-body').dataset.id = ''; renderCoop(); };

// ---------- 存档页 ----------
// 一个整合包可以有多个「存档位」（独立进度线），启动时使用当前选中项；下方为该存档位的备份列表，点击即可恢复
let restoreAsk = '', slotEdit = -1, vanAsk = false, sv = null;
async function renderSaves() {
  const p = cur(), box = $('sv-body');
  $('sv-h').innerHTML = '存档' + dot;
  if (!p) { box.innerHTML = ''; return; }
  try { sv = await call('saves_get', { id: p.id }); } catch (e) { box.innerHTML = `<p class="pc">${esc(e)}</p>`; return; }
  const v = sv, c = v.slots[v.slot] || v.slots[0];
  const slotRow = (s, k) => k === slotEdit ? `
      <div class="row slot edit"><span class="nm"><input class="name" id="slot-in" value="${esc(s.name)}" maxlength="40" aria-label="存档位名称"></span>
        <span class="btns"><button class="link strong" data-slot-done="${k}">完成</button></span></div>` : `
      <div class="row slot" role="radio" tabindex="0" data-slot="${k}" aria-checked="${k === v.slot}">
        <span class="nm"><b>${esc(s.name)}</b><small>${s.exists ? meta([s.modified, s.size, s.backups ? s.backups + ' 份备份' : '']) : '尚未建立存档，首次启动时将复制原版存档'}</small></span>
        <span class="tail">${v.sealed ? '<span></span>' : `<button class="ib" data-slot-ren="${k}" aria-label="重命名" title="重命名">${ico('pen')}</button>`}${ck}</span>
      </div>`;
  box.innerHTML = `
    <div class="rows slots" role="radiogroup" aria-label="存档位">${v.slots.map(slotRow).join('')}
    ${v.sealed ? '' : `<button class="row add-row" id="sv-add">${ico('plus')}<span>新建存档位</span></button>`}</div>
    <h3 class="sub">备份<small>${esc(c.name)}</small></h3>
    <div class="rows">${v.backups.length ? v.backups.map(b => b.file === restoreAsk ? `
      <div class="row confirm"><span class="nm"><b>${esc(b.time)}</b><small>是否恢复至此备份？恢复前将自动备份当前存档。</small></span>
        <span class="btns"><button class="link" data-bk-cancel="1">取消</button><button class="link strong" data-bk-do="${esc(b.file)}">恢复</button></span></div>` : `
      <div class="row bk" data-bk="${esc(b.file)}" data-use="1" tabindex="0"><span class="nm"><b>${esc(b.time)}</b><small>${esc(b.reason)}</small></span><span class="acts"><span class="link">恢复</span></span></div>`).join('')
      : ''}</div>${v.backups.length ? '' : `<p class="empty">暂无备份。游戏启动前与退出后将自动创建备份。</p>`}
    <div class="links">
      <button class="link" data-sv="open">打开存档文件夹</button>
      ${c.exists ? '<button class="link" data-sv="backup">立即备份</button>' : ''}
      ${v.vanilla && !v.sealed ? `<button class="link${vanAsk ? ' strong' : ''}" data-sv="vanilla">${vanAsk ? '确定从原版存档覆盖？' : '从原版存档覆盖'}</button>` : ''}
    </div>`;
  box.dataset.dir = v.saveDir || '';
  box.dataset.file = v.saveDir && c.exists ? v.saveDir + '\\' + c.file : '';
  const inp = $('slot-in'); if (inp) { inp.focus(); inp.select(); }
}
async function slotRename(k, cancel) {
  const v = $('slot-in')?.value.trim(); slotEdit = -1;
  if (!cancel && v) { try { await call('slot_rename', { id: cur().id, index: k, name: v }); } catch (e) { fail(e); } }
  renderSaves();
}

// ---------- 更新页 ----------
let upInfo = null, upBusy = false;
async function renderUpdate(check) {
  const e = S.env;
  if (check) {
    $('up-rows').innerHTML = `<div class="row"><span class="nm"><b>正在检查…</b><small>正在连接 GitHub</small></span></div>`;
    try { upInfo = await call('update_check'); } catch (err) { upInfo = { error: String(err) }; }
  }
  const u = upInfo;
  const me3Row = !u ? `<div class="row"><span class="nm"><b>Mod Engine 3</b><small>${esc(e.me3Version ? e.me3Version + ' · ' + e.me3Path : '未安装')}</small></span><button class="link" id="up-check">检查更新</button></div>`
    : u.error ? `<div class="row"><span class="nm"><b>Mod Engine 3</b><small class="err">${esc(u.error)}</small></span><button class="link" id="up-check">重试</button></div>`
    : `<div class="row"><span class="nm"><b>Mod Engine 3</b><small>${u.me3.current ? `当前 ${esc(u.me3.current)} · 最新 ${esc(u.me3.latest)}` : `未安装 · 最新 ${esc(u.me3.latest)}（${esc(u.me3.size)}）`}</small>
        <span class="bar" id="up-bar" hidden><i></i></span></span>
        ${u.me3.newer ? `<button class="link strong" id="up-me3">${u.me3.current ? '更新至 ' + esc(u.me3.latest) : '安装'}</button>` : `<span>已是最新版本</span>`}</div>`;
  const n = u && u.nrd;
  const nrd = !n ? '启动时自动检查' : !n.latest ? '暂时无法检查更新' : n.newer ? `发现新版本 ${esc(n.latest)}` : '已是最新版本';
  $('up-rows').innerHTML = `
    <div class="row"><span class="nm"><b>Nightreign Dock ${esc(e.version || '')}</b><small>${nrd}</small></span>${n?.newer ? `<button class="link strong" id="up-nrd">前往下载</button>` : ''}</div>
    ${me3Row}
    <div class="row" role="switch" tabindex="0" data-cfg="auto_update_check" aria-checked="${S.config.auto_update_check !== false}">
      <span class="nm"><b>启动时自动检查更新</b></span><span class="sw"></span></div>`;
}

// ---------- 设置 / 关于 / 导入记录 ----------
function renderSettings() {
  const c = S.config, e = S.env;
  const tog = (k, n) => `<div class="row" role="switch" tabindex="0" data-cfg="${k}" aria-checked="${c[k] !== false}"><span class="nm"><b>${n}</b></span><span class="sw"></span></div>`;
  $('st-rows').innerHTML = `
    <div class="row"><span class="nm"><b>游戏目录</b><small>${esc(e.gameOk ? e.gameDir + (e.gameVersion ? ' · 版本 ' + e.gameVersion : '') : '未检测到游戏，请指定 ELDEN RING NIGHTREIGN 文件夹')}</small></span><button class="link" data-set="game">更改</button></div>
    <div class="row"><span class="nm"><b>库目录</b><small>${esc(e.libraryDir)}</small></span><span class="btns"><button class="link" data-set="libopen">打开</button><button class="link" data-set="lib">更改</button></span></div>
    <div class="row"><span class="nm"><b>Mod Engine 3</b><small>${esc(e.me3Path ? (e.me3Version || '?') + ' · ' + e.me3Path : '未安装，可在「更新」页安装')}</small></span><button class="link" data-set="me3">指定 me3.exe</button></div>
    <div class="row"><span class="nm"><b>存档目录</b><small>${esc(e.saveDir || '未找到（首次运行游戏后生成）')}</small></span>${e.saveDir ? '<button class="link" data-set="saveopen">打开</button>' : ''}</div>
    ${tog('backup_before_launch', '启动前备份存档')}
    ${tog('sound', '交互音效')}
    ${tog('hero_art', '主视觉')}`;
}
function renderAbout() {
  $('ab-ver').textContent = `版本 ${S.env.version || ''}`;
  const C = [
    ['Mod Engine 3', 'garyttierney/me3 · MIT / Apache-2.0'],
    ['Seamless Co-op（黑夜君临版）', 'LukeYui'],
    ['思源宋体 / Cormorant Garamond', 'SIL Open Font License 1.1'],
    ['Lucide 图标', 'ISC'],
    ['主视觉', '来自本机 Steam 缓存 · FromSoftware / Bandai Namco'],
    ['Tauri', 'MIT / Apache-2.0'],
  ];
  $('ab-rows').innerHTML = C.map(([a, b]) => `<div class="row"><span class="nm"><b>${a}</b><small>${b}</small></span></div>`).join('');
}
$('ab-ver').addEventListener('click', () => go('update'));
const imports = [];
function renderImports() {
  $('im-rows').innerHTML = imports.slice(-8).reverse().map(x => `
    <div class="row"><span class="nm"><b>${esc(x.title)}</b><small class="${x.err ? 'err' : ''}">${esc(x.text)}</small>
    ${x.p != null ? `<span class="bar"><i style="transform:scaleX(${x.p})"></i></span>` : ''}</span>${x.id ? `<button class="link" data-goto="${esc(x.id)}">查看</button>` : ''}</div>`).join('');
}

// ---------- 切换 ----------
let swapTk = 0;
async function select(id) {
  if (id === curId) return;
  curId = id; closePop(); confirmAt = editAt = '';
  call('set_config', { key: 'current', value: id }).catch(() => {});
  renderMenu(); renderPacks();
  const tk = ++swapTk;
  const parts = page === 'home' ? [$('title'), $('path'), $('cta')] : page === 'mods' ? [$('md-h'), $('md-rows')] : [];
  if (!parts.length) { renderPage(); return; }
  await fadeOut(parts);
  if (tk === swapTk) { renderHome(); renderMods(); fadeIn(parts); }
}
function renderPage() {
  const R = { home: renderHome, packs: renderPacks, mods: renderMods, coop: renderCoop, saves: renderSaves,
    import: renderImports, update: () => renderUpdate(!upInfo), about: renderAbout, settings: renderSettings };
  return R[page]?.();
}
// 入场按块错开：标题、每一行、每个按钮各自进来
function parts(el, d = 0) {
  const out = [];
  for (const c of el.children) {
    if (c.hidden || c.matches('.menu,.pop,.pill')) continue;
    if (d < 3 && c.matches('.rows,[id$="-body"],.adds,.picker')) out.push(...parts(c, d + 1)); else out.push(c);
  }
  return out;
}
function placeCur(still) {
  const c = document.querySelector('.side .cur'), el = document.querySelector('.nav[aria-current="page"]');
  if (!c || !el) return;
  c.classList.toggle('still', !!still);
  c.style.height = el.offsetHeight + 'px';
  c.style.transform = `translateY(${el.offsetTop}px)`;
  if (still) { c.offsetWidth; c.classList.remove('still'); }
}
addEventListener('resize', () => placeCur(true));
document.fonts?.ready.then(() => placeCur(true));
let pageTk = 0;
function go(p) {
  if (p === page) return;
  closePop(); pickers.forEach(k => k.close()); confirmAt = editAt = restoreAsk = ''; slotEdit = -1; vanAsk = false;
  const from = $('p-' + page), to = $('p-' + p), tk = ++pageTk;
  page = p; document.body.dataset.page = p;
  document.querySelectorAll('.nav').forEach(el => el.dataset.p === p ? el.setAttribute('aria-current', 'page') : el.removeAttribute('aria-current'));
  placeCur();
  const ready = Promise.resolve(renderPage()).catch(() => {});
  Promise.all([fadeOut([from], 0), ready]).then(() => {
    if (tk !== pageTk) return;
    document.querySelectorAll('.page').forEach(el => { el.hidden = el !== to; el.getAnimations().forEach(a => a.cancel()); });
    if (p === 'home') { fitTitle(); fadeIn([to], 6); return; }
    const ps = parts(to);
    ps.forEach((el, k) => {
      el.getAnimations().forEach(a => a.cancel());
      if (!still.matches) el.animate([{ opacity: 0, transform: 'translateY(10px)' }, { opacity: 1, transform: 'none' }],
        { duration: 420, delay: Math.min(k, 10) * 32, easing: 'cubic-bezier(.16,1,.3,1)', fill: 'backwards' });
    });
  });
}
const renderAll = () => { renderMenu(); renderHome(); renderPage(); };

// ---------- 整合包下拉 ----------
function Picker(root) {
  const trig = root.querySelector('.trigger'), menu = root.querySelector('.menu');
  let hl = -1;
  const opts = () => [...menu.querySelectorAll('.opt')];
  const setHl = k => { hl = k; opts().forEach((o, j) => o.classList.toggle('hl', j === k)); };
  const self = {
    root, get isOpen() { return root.classList.contains('open'); },
    open() { closePop(); pickers.forEach(k => k !== self && k.close()); renderMenu(); root.classList.add('open'); trig.setAttribute('aria-expanded', 'true'); setHl(idx()); menu.focus({ preventScroll: true }); },
    close(focus) { if (!self.isOpen) return; root.classList.remove('open'); trig.setAttribute('aria-expanded', 'false'); if (focus) trig.focus(); },
    key(e) {
      const n = opts().length;
      if (e.key === 'ArrowDown') { e.preventDefault(); setHl((hl + 1) % n); }
      else if (e.key === 'ArrowUp') { e.preventDefault(); setHl((hl - 1 + n) % n); }
      else if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); opts()[hl]?.click(); }
      else if (e.key === 'Escape') { e.preventDefault(); click(); self.close(true); }
    },
  };
  trig.addEventListener('click', () => { click(); self.isOpen ? self.close() : self.open(); });
  menu.addEventListener('click', e => {
    const o = e.target.closest('.opt'); if (!o) return;
    click(); self.close(true);
    if (o.dataset.go) return go(o.dataset.go);
    select(o.dataset.id);
  });
  menu.addEventListener('pointermove', e => { const o = e.target.closest('.opt'); if (o) setHl(opts().indexOf(o)); });
  menu.addEventListener('pointerleave', () => setHl(-1));
  return self;
}
const pickers = [Picker($('picker')), Picker($('picker2'))];

// ---------- 指纹说明 ----------
const pop = $('pop');
let popAt = -1;
function openPop(k) {
  const p = cur(), info = FP_INFO[k], seg = $('segs').children[k];
  pop.innerHTML = `
    <div class="top"><span>${info.name}</span><b>${p.fp[k]}</b></div>
    <p>${info.desc}</p>
    <ul>${(p.fpRows[k] || []).map(([a, b]) => `<li><span>${esc(a)}</span><span>${esc(b)}</span></li>`).join('')}</ul>
    <button class="copy" id="copy">${ico('copy')}<span>复制完整指纹</span></button>`;
  pop.style.setProperty('--x', seg.offsetLeft - 14 + 'px');
  [...$('segs').children].forEach((s, j) => s.setAttribute('aria-expanded', j === k));
  $('segs').classList.add('focus');
  pop.classList.add('on'); popAt = k;
}
function closePop() {
  if (popAt < 0) return;
  pop.classList.remove('on'); popAt = -1;
  $('segs').classList.remove('focus');
  [...$('segs').children].forEach(s => s.setAttribute('aria-expanded', 'false'));
}
$('segs').addEventListener('click', e => {
  const s = e.target.closest('.seg'); if (!s) return;
  click(); +s.dataset.s === popAt ? closePop() : openPop(+s.dataset.s);
});
pop.addEventListener('click', e => {
  const b = e.target.closest('#copy'); if (!b) return;
  click();
  navigator.clipboard?.writeText(cur().fp.join('-')).catch(() => {});
  b.lastElementChild.textContent = '已复制';
  setTimeout(() => { if (b.isConnected) b.lastElementChild.textContent = '复制完整指纹'; }, 1600);
});
$('path').addEventListener('click', () => { const p = cur(); if (p) { click(); call('open_path', { path: p.dir }); } });

// ---------- 启动 ----------
const goBtn = $('go');
function goState(state) {
  goBtn.dataset.state = state;
  goBtn.querySelectorAll('[data-s]').forEach(el => {
    const on = el.dataset.s === state, was = el.classList.contains('on');
    if (on === was) return;
    el.classList.toggle('on', on);
    if (still.matches) return;
    el.animate(on ? [{ opacity: 0, transform: 'translateY(10px)' }, { opacity: 1, transform: 'none' }]
                  : [{ opacity: 1, transform: 'none' }, { opacity: 0, transform: 'translateY(-10px)' }],
      on ? { duration: 380, delay: 70, easing: 'cubic-bezier(.16,1,.3,1)', fill: 'backwards' } : { duration: 160, easing: 'cubic-bezier(.4,0,1,1)' });
  });
}
let fillAnim = null;
function syncGo() {
  const want = S.running ? (runState === 'running' ? 'run' : 'busy') : 'idle';
  if (goBtn.dataset.state !== want) goState(want);
  const fill = goBtn.querySelector('.fill');
  if (want === 'busy' && !fillAnim) fillAnim = fill.animate([{ transform: 'scaleX(0)' }, { transform: 'scaleX(.92)' }], { duration: 20000, easing: 'cubic-bezier(.2,.6,.2,1)', fill: 'forwards' });
  if (want !== 'busy' && fillAnim) { fillAnim.cancel(); fillAnim = null; }
  goBtn.disabled = !cur() || (S.running && S.running !== curId);
}
let runState = '';
goBtn.addEventListener('click', async () => {
  const p = cur(); if (!p || goBtn.dataset.state !== 'idle') return;
  click();
  try {
    const notes = await call('launch', { id: p.id });
    S.running = p.id; runState = 'starting'; syncGo();
    if (notes?.length) toast(p.sealed ? '已打开独立启动器' : '正在启动', notes.join('\n'));
  } catch (e) { fail(e); }
});
on('run', async ev => {
  runState = ev.state;
  if (ev.state === 'running') { S.running = ev.id; toast('游戏已启动', '退出后将自动备份当前存档。'); }
  if (ev.state === 'exited') { S.running = null; toast('游戏已退出', '存档已备份。'); await refresh(); }
  if (ev.state === 'failed') { S.running = null; toast('启动失败', ev.error || '', 15000); }
  if (ev.state === 'closed') { S.running = null; }
  syncGo();
});

// ---------- 整合包页交互 ----------
async function commitName(cancel) {
  if (!editAt) return;
  const id = editAt, v = $('name-in')?.value.trim();
  editAt = '';
  if (!cancel && v) { try { await call('rename_instance', { id, name: v }); } catch (e) { fail(e); } }
  await refresh();
}
$('pk-rows').addEventListener('click', async e => {
  const row = e.target.closest('.row'); if (!row || e.target.closest('input')) return;
  const id = row.dataset.id, act = e.target.closest('[data-act]')?.dataset.act, q = S.instances.find(i => i.id === id);
  if (!q) return;
  if (act === 'done') { click(); return commitName(); }
  if (row.classList.contains('edit')) return;
  click();
  if (act === 'open') return call('open_path', { path: q.dir });
  if (act === 'rename') { editAt = id; confirmAt = ''; return renderPacks(); }
  if (act === 'ask') { confirmAt = id; return renderPacks(); }
  if (act === 'cancel') { confirmAt = ''; return renderPacks(); }
  if (act === 'remove') {
    confirmAt = '';
    const a = still.matches ? null : row.animate([{ height: row.offsetHeight + 'px', opacity: 1 }, { height: '0px', opacity: 0, paddingTop: 0, paddingBottom: 0, minHeight: 0 }], { duration: 220, easing: 'cubic-bezier(.4,0,.2,1)', fill: 'forwards' });
    try { await call('remove_instance', { id }); } catch (err) { fail(err); }
    if (a) await settle(a);
    return refresh();
  }
  if (row.dataset.use) { await select(id); go('mods'); }
});
$('pk-rows').addEventListener('keydown', e => {
  if (e.target.id !== 'name-in') return;
  if (e.key === 'Enter') { e.preventDefault(); click(); commitName(); }
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); click(); commitName(true); }
});
$('pk-rows').addEventListener('focusout', e => { if (e.target.id === 'name-in' && !e.relatedTarget?.closest('.edit')) setTimeout(() => editAt && commitName(), 0); });
// 新建整合包：起名，顺便问要不要带上无缝联机（从库里已有的整合包里取，不用另外下载）
$('new').addEventListener('click', async () => {
  click();
  const [src, rv] = T ? await Promise.all([call('seamless_sources').catch(() => []), call('revenant_sources').catch(() => [])])
    : [[{ from: '示例整合包 1.0.0', path: '', version: '' }], [{ from: '示例独立启动器包 1.0.0', path: '', version: '1.0.0' }]];
  let useSc = src.length > 0, useRv = useSc && rv.length > 0, k = 0;
  const from = () => `源自 ${src[k].from}${src[k].version ? ' · ' + src[k].version : ''}`;
  const rvFrom = `源自 ${rv[0]?.from}${rv[0]?.version ? ' · ' + rv[0].version : ''}`;
  const r = await sheet({
    title: '新建整合包', edit: true, ok: '创建', okIcon: ico('plus'),
    extra: src.length ? `
      <div class="row" role="switch" tabindex="0" id="nw-sc" aria-checked="true">
        <span class="nm"><b>无缝联机</b><small>${src.length > 1 ? `<button class="cyc" id="nw-from">${esc(from())}${ico('chev')}</button>` : esc(from())}</small></span><span class="sw"></span></div>
      ${rv.length ? `<div class="row" role="switch" tabindex="0" id="nw-rv" aria-checked="true">
        <span class="nm"><b>重连与多人修复</b><small>${esc(rvFrom)}</small></span><span class="sw"></span></div>` : ''}` : '',
    onOpen: st => {
      const row = st.querySelector('#nw-sc'); if (!row) return;
      row.addEventListener('click', e => {
        if (e.target.closest('#nw-from')) { k = (k + 1) % src.length; e.target.closest('#nw-from').firstChild.textContent = from(); click(); return; }
        useSc = !useSc; row.setAttribute('aria-checked', useSc); click();
        if (rvRow) { rvRow.classList.toggle('off', !useSc); rvRow.setAttribute('aria-disabled', !useSc); rvRow.setAttribute('aria-checked', useSc && useRv); }
      });
      const rvRow = st.querySelector('#nw-rv');
      rvRow?.addEventListener('click', () => { if (!useSc) return; useRv = !useRv; rvRow.setAttribute('aria-checked', useRv); click(); });
      [row, rvRow].forEach(x => x?.addEventListener('keydown', e => { if (e.key === ' ') { e.preventDefault(); e.stopPropagation(); x.click(); } }));
    },
  });
  if (!r) return;
  try {
    const id = await call('create_instance', { name: r.name || '新建整合包' });
    if (useSc && src[k]?.path) {
      await call('add_seamless', { id, path: src[k].path });
      await call('coop_set', { id, values: { health: 100, damage: 100, posture: 100 } });
      if (useRv && rv[0]?.path) await call('add_revenant', { id, path: rv[0].path });
    }
    curId = id; await refresh(); go('mods');
  } catch (e) { fail(e); }
});

// ---------- 导入 ----------
const importing = {};
function importPaths(paths) {
  if (!paths?.length) return;
  click();
  paths.forEach(p => taskCard(p.split(/[\\/]/).pop()).querySelector('.st').textContent = '正在准备…');
  call('import_paths', { paths }).catch(e => { paths.forEach(p => dropCard(p.split(/[\\/]/).pop(), 0)); fail(e); });
}
function importMods(paths) {
  const p = cur(); if (!p || !paths?.length) return;
  click();
  call('import_mod', { id: p.id, paths }).catch(fail);
}
// 导入进度卡：在右下角，任何页面都看得见；完成后变成结果，点一下去首页
const cards = {};
function taskCard(origin) {
  let el = cards[origin];
  if (el) return el;
  el = cards[origin] = document.createElement('div');
  el.className = 'toast task';
  el.innerHTML = `<b></b><small class="st"></small><span class="bar"><i></i></span>`;
  el.querySelector('b').textContent = origin;
  $('toasts').append(el); fadeIn([el], 8);
  return el;
}
function dropCard(origin, ms) {
  const el = cards[origin]; if (!el) return;
  delete cards[origin];
  setTimeout(() => fadeOut([el], 4).then(() => el.remove()), ms);
}
const busyImports = () => Object.keys(importing).length > 0;
on('import', async ev => {
  let x = importing[ev.origin];
  if (!x && ev.state === 'progress') { x = importing[ev.origin] = { title: ev.origin, text: '', p: 0 }; imports.push(x); }
  x = x || { title: ev.origin };
  const card = taskCard(ev.origin), st = card.querySelector('.st'), bar = card.querySelector('.bar');
  if (ev.state === 'progress') {
    const bytes = (ev.stage === '解压中' || ev.stage === '复制中') && ev.total;
    x.text = ev.stage; x.p = ev.p;
    card.classList.toggle('wait', ev.stage === '识别中');
    st.textContent = ev.stage === '识别中' ? '正在识别…'
      : `${{ 解压中: '正在解压', 复制中: '正在复制' }[ev.stage] || ev.stage} ${Math.floor(ev.p * 100)}%${bytes ? ` · ${ev.done} / ${ev.total}` : ''}`;
    bar.firstElementChild.style.transform = `scaleX(${ev.stage === '识别中' ? 1 : ev.p})`;
  }
  if (ev.state === 'done') {
    delete importing[ev.origin]; x.p = null;
    x.title = ev.mod ? `已添加模组：${ev.name}` : ev.name;
    x.text = ev.mod ? '源自 ' + ev.origin : ['源自 ' + ev.origin, ...(ev.notes || [])].join('\n');
    if (!ev.mod) { x.id = ev.id; curId = ev.id; }
    card.classList.remove('wait'); card.classList.add('ok');
    card.querySelector('b').textContent = ev.mod ? `已导入模组：${ev.name}` : `已导入：${ev.name}`;
    st.textContent = ev.mod ? '' : (ev.notes || []).join('\n') || '前往主页';
    bar.hidden = true;
    if (!ev.mod) card.onclick = () => { select(ev.id); go('home'); };
    dropCard(ev.origin, 8000);
    await refresh();
  }
  if (ev.state === 'error') {
    delete importing[ev.origin]; x.p = null; x.err = true; x.text = ev.error;
    card.classList.remove('wait'); card.classList.add('bad');
    card.querySelector('b').textContent = '导入失败：' + ev.origin;
    st.textContent = ev.error; bar.hidden = true;
    dropCard(ev.origin, 14000);
  }
  if (page === 'import') renderImports();
});
$('imp').addEventListener('click', async () => { click(); importPaths(await pick({ multiple: true, filters: [{ name: '整合包', extensions: ['zip', 'nrpack'] }] })); });
$('pick-zip').addEventListener('click', async () => { click(); importPaths(await pick({ multiple: true, filters: [{ name: '整合包', extensions: ['zip', 'nrpack'] }] })); });
$('pick-dir').addEventListener('click', async () => { click(); importPaths(await pick({ directory: true, multiple: true })); });
$('md-imp').addEventListener('click', async () => { click(); importMods(await pick({ multiple: true, filters: [{ name: '模组', extensions: ['zip', 'dll'] }] })); });
let packing = '';
$('md-pack').addEventListener('click', async () => {
  const p = cur(); if (!p || packing) return;
  click();
  const on = p.mods.filter(m => m.on).length, sc = p.scaling;
  const r = await sheet({
    title: p.name, edit: true, ok: '选择保存位置', okIcon: ico('folder'),
    meta: [`${on} 个模组`, p.size, sc ? `联机倍率 ${sc.health} / ${sc.damage} / ${sc.posture}` : ''],
  });
  if (!r) return;
  let name = r.name;
  name = name.trim() || p.name;
  const out = T ? await T.dialog.save({ title: '导出整合包', defaultPath: name.replace(/[\\/:*?"<>|]/g, ' ') + '.nrpack', filters: [{ name: 'NRD 整合包', extensions: ['nrpack'] }] }) : null;
  if (!out) return;
  packing = p.id; packUI(0);
  call('export_pack', { id: p.id, name, path: out }).catch(e => { packing = ''; packUI(); fail(e); });
});
function packUI(pr) {
  const b = $('md-pack'), on = packing && packing === cur()?.id;
  b.classList.toggle('busy', !!on);
  b.style.setProperty('--p', on ? pr : 0);
  b.querySelector('.lbl').textContent = on ? `正在导出 ${Math.round(pr * 100)}%` : '导出整合包';
}
on('merged', () => refresh());
on('export', ev => {
  if (ev.state === 'progress') return packUI(ev.p);
  packing = ''; packUI();
  if (ev.state === 'done') toast('导出完成', `${ev.size} · 打开所在文件夹`, 9000, () => call('open_path', { path: ev.path }));
  if (ev.state === 'error') fail(ev.error);
});
$('md-open').addEventListener('click', () => { const p = cur(); if (p) { click(); call('open_path', { path: p.dir }); } });
$('im-rows').addEventListener('click', async e => { const b = e.target.closest('[data-goto]'); if (b) { click(); await select(b.dataset.goto); go('home'); } });

// 拖进窗口：Tauri 给的是真实路径
const dz = $('dz');
const dragUI = on => {
  if (on && page === 'packs') $('imp').classList.add('over');
  else if (on && page === 'mods' && cur() && !cur().sealed) $('md-imp').classList.add('over');
  else if (on) { $('dz-b').textContent = '松开以导入'; dz.classList.add('on'); }
  else { $('imp').classList.remove('over'); $('md-imp').classList.remove('over'); dz.classList.remove('on'); }
};
if (T) {
  T.webviewWindow.getCurrentWebviewWindow().onDragDropEvent(ev => {
    const t = ev.payload.type;
    if (t === 'enter') dragUI(true);
    else if (t === 'leave') dragUI(false);
    else if (t === 'drop') { dragUI(false); (page === 'mods' && cur() && !cur().sealed ? importMods : importPaths)(ev.payload.paths); }
  });
}

// ---------- 模组页：开关与拖动排序 ----------
let justDragged = false;
$('md-rows').addEventListener('click', async e => {
  if (justDragged) { justDragged = false; return; }
  if (e.target.closest('[data-act="open-own"]')) { click(); return goBtn.click(); }
  const r = e.target.closest('[data-j]'); if (!r) return;
  if (r.classList.contains('lock')) return click();
  const p = cur(), m = p.mods[+r.dataset.j];
  m.on = !m.on; r.setAttribute('aria-checked', m.on); click();
  try { await call('toggle_mod', { id: p.id, modId: m.id, on: m.on }); } catch (err) { fail(err); }
  await refresh();
});
$('md-rows').addEventListener('pointerdown', e => {
  const grip = e.target.closest('.grip'); if (!grip) return;
  e.preventDefault();
  const p = cur(), row = grip.closest('.row'), from = +row.dataset.j;
  const rows = [...$('md-rows').querySelectorAll('.row[data-j]')];
  const step = rows[1] ? rows[1].offsetTop - rows[0].offsetTop : row.offsetHeight;
  const min = p.mods.findIndex(m => !m.lock), max = p.mods.length - 1;
  const y0 = e.clientY;
  let to = from, moved = false;
  try { row.setPointerCapture(e.pointerId); } catch { /* 合成事件 */ }
  row.classList.add('dragging'); click();
  rows.forEach(r => { if (r !== row) r.style.transition = 'transform .22s cubic-bezier(.16,1,.3,1)'; });
  const move = ev => {
    const dy = Math.max((min - from) * step - 6, Math.min((max - from) * step + 6, ev.clientY - y0));
    if (Math.abs(dy) > 3) moved = true;
    row.style.transform = `translateY(${dy}px)`;
    to = Math.max(min, Math.min(max, from + Math.round(dy / step)));
    rows.forEach((r, j) => {
      if (r === row) return;
      const s = from < to && j > from && j <= to ? -step : to < from && j >= to && j < from ? step : 0;
      r.style.transform = s ? `translateY(${s}px)` : '';
    });
  };
  const up = () => {
    row.removeEventListener('pointermove', move); row.removeEventListener('pointerup', up); row.removeEventListener('pointercancel', up);
    justDragged = moved;
    const back = still.matches ? null : row.animate([{ transform: row.style.transform || 'none' }, { transform: `translateY(${(to - from) * step}px)` }], { duration: 180, easing: 'cubic-bezier(.16,1,.3,1)', fill: 'forwards' });
    (back ? settle(back) : Promise.resolve()).then(async () => {
      if (to !== from) {
        p.mods.splice(to, 0, p.mods.splice(from, 1)[0]); click();
        try { await call('reorder_mods', { id: p.id, order: p.mods.map(m => m.id) }); } catch (err) { fail(err); }
        await refresh();
      } else renderMods();
    });
  };
  row.addEventListener('pointermove', move); row.addEventListener('pointerup', up); row.addEventListener('pointercancel', up);
});

// ---------- 联机页交互 ----------
$('co-body').addEventListener('click', async e => {
  const pre = e.target.closest('.pre');
  if (pre) { const v = pre.dataset.v.split(',').map(Number); return setCoop({ health: v[0], damage: v[1], posture: v[2] }); }
  const st = e.target.closest('[data-sk]');
  if (st) { const j = SCALE.findIndex(([k]) => k === st.dataset.sk); return setCoop({ [st.dataset.sk]: coopVals[j] + +st.dataset.d }); }
  if (e.target.closest('#co-add')) {
    click();
    const r = await pick({ directory: true });
    if (!r) return;
    try { await call('add_seamless', { id: cur().id, path: r[0] }); toast('已添加无缝联机'); await refresh(); } catch (err) { fail(err); }
  }
});
$('co-body').addEventListener('change', e => {
  const k = e.target.dataset.k; if (!k) return;
  setCoop({ [k]: +e.target.value || 0 });
});
$('co-body').addEventListener('keydown', e => {
  if (!e.target.dataset.k) return;
  if (e.key === 'Enter') e.target.blur();
  if (e.key === 'Escape') { e.target.value = coopVals[SCALE.findIndex(([k]) => k === e.target.dataset.k)]; e.target.blur(); }
  if (e.key === 'ArrowUp' || e.key === 'ArrowDown') { e.preventDefault(); const k = e.target.dataset.k, j = SCALE.findIndex(([x]) => x === k); setCoop({ [k]: coopVals[j] + (e.key === 'ArrowUp' ? 5 : -5) }); }
});
$('co-body').addEventListener('focusin', e => { if (e.target.dataset.k) { e.target.closest('.val').classList.add('edit'); e.target.select(); } });
$('co-body').addEventListener('focusout', e => { if (e.target.dataset.k) e.target.closest('.val').classList.remove('edit'); });

// ---------- 存档页交互 ----------
$('sv-body').addEventListener('click', async e => {
  const p = cur(); if (!p || e.target.closest('input')) return;
  const t = e.target.closest('[data-slot],[data-slot-ren],[data-slot-done],[data-sv],[data-bk],[data-bk-cancel],[data-bk-do],#sv-add');
  if (!t) return;
  click();
  try {
    if (t.dataset.slotRen != null) { e.stopPropagation(); slotEdit = +t.dataset.slotRen; return renderSaves(); }
    if (t.dataset.slotDone != null) return slotRename(+t.dataset.slotDone);
    if (t.dataset.slot != null) { if (e.target.closest('.ib')) return; if (+t.dataset.slot !== sv.slot) { await call('slot_select', { id: p.id, index: +t.dataset.slot }); restoreAsk = ''; await refresh(); } return; }
    if (t.id === 'sv-add') { const i = await call('slot_add', { id: p.id, name: '' }); await call('slot_select', { id: p.id, index: i }); slotEdit = i; await refresh(); return; }
    if (t.dataset.sv === 'open') return call('open_path', { path: $('sv-body').dataset.file || $('sv-body').dataset.dir });
    if (t.dataset.sv === 'backup') { await call('backup_now', { id: p.id }); toast('已创建备份'); }
    if (t.dataset.sv === 'vanilla') {
      if (!vanAsk) { vanAsk = true; setTimeout(() => { if (vanAsk) { vanAsk = false; if (page === 'saves') renderSaves(); } }, 4000); }
      else { vanAsk = false; await call('save_import_vanilla', { id: p.id }); toast('已从原版存档覆盖', '此前存档已自动备份。'); }
    }
    if (t.dataset.bkCancel) restoreAsk = '';
    else if (t.dataset.bkDo) { await call('backup_restore', { id: p.id, file: t.dataset.bkDo }); restoreAsk = ''; toast('已恢复备份', '此前存档已自动备份。'); }
    else if (t.dataset.bk) restoreAsk = t.dataset.bk;
  } catch (err) { fail(err); }
  renderSaves();
});
$('sv-body').addEventListener('keydown', e => {
  if (e.target.id !== 'slot-in') return;
  if (e.key === 'Enter') { e.preventDefault(); slotRename(slotEdit); }
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); slotRename(slotEdit, true); }
});

// ---------- 更新页 / 设置页交互 ----------
$('up-rows').addEventListener('click', async e => {
  if (e.target.closest('#up-check')) { click(); return renderUpdate(true); }
  if (e.target.closest('#up-nrd') && upInfo?.nrd?.page) { call('open_path', { path: upInfo.nrd.page }); return; }
  if (e.target.closest('#up-me3') && !upBusy) {
    click(); upBusy = true;
    e.target.closest('#up-me3').textContent = '正在下载…';
    $('up-bar').hidden = false;
    call('me3_install').catch(err => { upBusy = false; fail(err); });
  }
});
on('update', async ev => {
  if (ev.state === 'progress') { const b = document.querySelector('#up-bar i'); if (b) b.style.transform = `scaleX(${ev.p})`; }
  if (ev.state === 'done') { upBusy = false; toast('Mod Engine 3 已就绪', '版本 ' + ev.version); await refresh(); renderUpdate(true); }
  if (ev.state === 'error') { upBusy = false; fail(ev.error); renderUpdate(false); }
});
document.addEventListener('click', async e => {
  const sw = e.target.closest('[data-cfg]');
  if (sw) {
    const k = sw.dataset.cfg, v = sw.getAttribute('aria-checked') !== 'true';
    sw.setAttribute('aria-checked', v); click();
    try { await call('set_config', { key: k, value: v }); S.config[k] = v; if (k === 'hero_art') loadArt(); } catch (err) { fail(err); }
  }
});
$('st-rows').addEventListener('click', async e => {
  const b = e.target.closest('[data-set]'); if (!b) return;
  click();
  const k = b.dataset.set;
  try {
    if (k === 'game') { const r = await pick({ directory: true, title: '选择 ELDEN RING NIGHTREIGN 文件夹' }); if (r) await call('set_config', { key: 'game_dir', value: r[0] }); }
    if (k === 'lib') { const r = await pick({ directory: true, title: '选择库目录（仅支持纯英文路径）' }); if (r) await call('set_config', { key: 'library_dir', value: r[0] }); }
    if (k === 'me3') { const r = await pick({ filters: [{ name: 'me3.exe', extensions: ['exe'] }] }); if (r) await call('set_config', { key: 'me3_path', value: r[0] }); }
    if (k === 'libopen') call('open_path', { path: S.env.libraryDir });
    if (k === 'saveopen') call('open_path', { path: S.env.saveDir });
  } catch (err) { fail(err); }
  await refresh();
});

// ---------- 其余交互 ----------
addEventListener('pointerdown', e => {
  pickers.forEach(k => { if (!k.root.contains(e.target)) k.close(); });
  if (!$('fp').contains(e.target)) closePop();
});
addEventListener('keydown', e => {
  const open = pickers.find(k => k.isOpen);
  if (open) return open.key(e);
  if (e.key === 'Escape') {
    if (popAt >= 0) { click(); closePop(); }
    else if (confirmAt) { click(); confirmAt = ''; renderPacks(); }
    return;
  }
  const a = document.activeElement;
  if ((e.key === ' ' || e.key === 'Enter') && a && a.matches('[role="switch"], .row[data-use]')) { e.preventDefault(); a.click(); }
});
document.querySelector('.side').addEventListener('click', e => { const b = e.target.closest('.nav'); if (b) { click(); go(b.dataset.p); } });
addEventListener('resize', fitTitle);
document.fonts?.ready.then(fitTitle);
document.fonts?.addEventListener('loadingdone', fitTitle);

// ---------- 窗口三键（无系统标题栏） ----------
if (T) {
  const w = T.window.getCurrentWindow();
  const syncMax = async () => document.body.classList.toggle('maxed', await w.isMaximized());
  $('wc-min').addEventListener('click', () => w.minimize());
  $('wc-max').addEventListener('click', () => w.toggleMaximize());
  $('wc-close').addEventListener('click', async () => {
    if (busyImports() && !await sheet({ title: '正在导入', ok: '仍然关闭', cancel: '继续导入', meta: ['关闭窗口将中断导入，残留的未完成文件将在下次启动时自动清理。'] })) return;
    w.close();
  });
  w.onResized(syncMax); syncMax();
  const wc = document.querySelector('.wc'), hl = wc.querySelector('.hl');
  wc.addEventListener('pointerover', e => {
    const b = e.target.closest('.wb'); if (!b) return;
    if (!wc.classList.contains('on')) { hl.style.transition = 'none'; hl.style.transform = `translateX(${b.offsetLeft - 4}px)`; hl.offsetWidth; hl.style.transition = ''; }
    hl.style.transform = `translateX(${b.offsetLeft - 4}px)`; wc.classList.add('on');
  });
  wc.addEventListener('pointerleave', () => wc.classList.remove('on'));
} else document.querySelector('.wc').hidden = true;

// ---------- 颗粒 ----------
{
  const d = Math.min(2, devicePixelRatio || 1), n = Math.round(256 * d);
  const gc = document.createElement('canvas'); gc.width = gc.height = n;
  const gx = gc.getContext('2d'), img = gx.createImageData(n, n), px = img.data;
  for (let i = 0; i < px.length; i += 4) {
    const v = Math.random(), w = v > .5 ? 255 : 0;
    px[i] = px[i + 1] = px[i + 2] = w; px[i + 3] = Math.abs(v - .5) * 2 * 38;
  }
  gx.putImageData(img, 0, 0);
  const g = $('grain'); g.style.backgroundImage = `url(${gc.toDataURL()})`;
  setInterval(() => { if (!still.matches && !document.hidden) g.style.backgroundPosition = `${(Math.random() * 256) | 0}px ${(Math.random() * 256) | 0}px`; }, 166);
}

// 海报颗粒：灰度噪点略作模糊成团，overlay 叠在主视觉上；静止不动，像印刷品
{
  const d = Math.min(2, devicePixelRatio || 1), n = Math.round(384 * d);
  const a = document.createElement('canvas'); a.width = a.height = n;
  const ax = a.getContext('2d'), img = ax.createImageData(n, n), px = img.data;
  for (let i = 0; i < px.length; i += 4) {
    const v = (Math.random() + Math.random() + Math.random() - 1.5) / 1.5;
    px[i] = px[i + 1] = px[i + 2] = 128 + v * 150; px[i + 3] = 255;
  }
  ax.putImageData(img, 0, 0);
  const t = document.createElement('canvas'); t.width = t.height = 3 * n;   // 先铺 3×3 再模糊取中间，接缝处也是连续的
  const tx = t.getContext('2d'); for (let y = 0; y < 3; y++) for (let x = 0; x < 3; x++) tx.drawImage(a, x * n, y * n);
  const b = document.createElement('canvas'); b.width = b.height = n;
  const bx = b.getContext('2d'); bx.filter = `blur(${.5 * d}px) contrast(1.3)`; bx.drawImage(t, -n, -n);
  $('film').style.backgroundImage = `url(${b.toDataURL()})`;
}

// ---------- 主视觉与分层视差 ----------
const art = $('art');
// 返回的 Promise 在主视觉载好、载不出或不用主视觉时结束（开场要等它）
async function loadArt() {
  if (S.config.hero_art === false) { art.classList.remove('on'); return; }
  const src = T ? await call('hero_art').catch(() => null) : null;
  if (!src) return;
  const done = new Promise(r => { art.addEventListener('load', r, { once: true }); art.addEventListener('error', r, { once: true }); });
  art.src = src;
  await done;
}
{
  const hero = $('hero'), FAR = 10, NEAR = 3;
  let base = { x: 0, y: 0 }, tx = 0, ty = 0, x = 0, y = 0, vx = 0, vy = 0, raf = 0, last = 0;
  const place = () => {
    art.style.transform = `translate3d(${base.x - x * FAR}px,${base.y - y * FAR}px,0)`;
    hero.style.transform = `translate3d(${x * NEAR}px,${y * NEAR}px,0)`;
  };
  const fit = () => {
    if (!art.naturalWidth) return;
    const W = innerWidth, H = innerHeight, iw = art.naturalWidth, ih = art.naturalHeight;
    const s = Math.max((W + 2 * FAR) / iw, (H + 2 * FAR) / ih), w = iw * s, h = ih * s;
    const left = Math.min(-FAR, Math.max(W + FAR - w, .68 * W - .5 * w));
    art.style.width = w + 'px'; art.style.height = h + 'px';
    base = { x: left, y: (H - h) / 2 }; place();
  };
  const K = 38, C = 2 * Math.sqrt(K);
  const tick = now => {
    const dt = Math.min(.033, (now - (last || now)) / 1000); last = now;
    vx += (K * (tx - x) - C * vx) * dt; vy += (K * (ty - y) - C * vy) * dt;
    x += vx * dt; y += vy * dt; place();
    if (Math.abs(tx - x) + Math.abs(ty - y) + Math.abs(vx) + Math.abs(vy) > .002) raf = requestAnimationFrame(tick);
    else { raf = 0; last = 0; }
  };
  const kick = () => { if (!raf && !still.matches) raf = requestAnimationFrame(tick); };
  addEventListener('pointermove', e => { tx = e.clientX / innerWidth * 2 - 1; ty = e.clientY / innerHeight * 2 - 1; kick(); });
  document.documentElement.addEventListener('pointerleave', () => { tx = ty = 0; kick(); });
  addEventListener('resize', fit);
  art.onload = () => { fit(); requestAnimationFrame(() => art.classList.add('on')); };
}

// ---------- 开场 ----------
// 每次启动：黑场盖住 WebView 白闪，状态到了就 200ms 淡出。
// 每个版本第一次打开：黑场里只有字标和一行状态（状态跟着真实的检测走，慢了就停在当前一条），
// 回到全黑后主视觉从 116% 推开，界面一层层落定；空库时标题先「欢迎使用」再滚动换成「拖入第一个整合包」。
// 节拍：一拍 0.6 秒，所有时长都是半拍或四分之一拍的整数倍（CSS 里的 body.reveal 同此）。点任意处直接进主页。
const boot = $('boot'), BEAT = 600;
const wait = ms => new Promise(r => setTimeout(r, ms));
let booted = false, welcome = false, bootDone;
const bootEnd = new Promise(r => { bootDone = r; });
function finishBoot() {
  if (booted) return;
  booted = true;
  if (welcome) { welcome = false; $('title').classList.add('rolled', 'now'); requestAnimationFrame(() => $('title').classList.remove('now')); }
  document.body.classList.remove('veil', 'reveal', 'booting');
  boot.remove();
  bootDone();
}
function quickBoot() {
  document.body.classList.remove('veil');
  boot.classList.add('gone');
  setTimeout(finishBoot, 220);
}
async function firstBoot(ready) {
  const body = document.body, [s1, s2, s3] = boot.querySelectorAll('.st>span');
  const next = (a, b) => { a.classList.replace('on', 'gone'); b.classList.add('on'); };
  body.classList.add('booting');
  boot.addEventListener('click', finishBoot, { once: true });
  s1.classList.add('on');
  const t0 = performance.now(), at = beats => wait(Math.max(0, beats * BEAT - (performance.now() - t0)));
  await at(1); if (booted) return;
  boot.classList.add('in');                                   // 字标 1–3 拍淡入，状态 3–4 拍
  await at(5); if (booted) return;
  next(s1, s2);                                               // 定位游戏目录 → 检查 Mod Engine 3
  await Promise.all([at(7), ready]); if (booted) return;
  const art = loadArt().catch(() => {});                      // 主视觉第一次要从网上取，藏在这里等
  await Promise.race([art, wait(6000)]); if (booted) return;
  next(s2, s3);                                               // 准备就绪
  await wait(2 * BEAT); if (booted) return;
  boot.classList.add('out');                                  // 字标与状态原地淡出，回到全黑（2 拍）
  await wait(2 * BEAT); if (booted) return;
  boot.classList.add('clear');
  body.classList.replace('veil', 'reveal');                   // 主视觉推开 8 拍，界面依次落定
  await wait(6.5 * BEAT); if (booted) return;
  if (welcome) { welcome = false; $('title').classList.add('rolled'); }   // 欢迎 → 拖入第一个整合包
  await wait(2 * BEAT);
  finishBoot();
}

// ---------- 开始 ----------
(async () => {
  const info = await call('boot_info').catch(() => null);
  const first = !!info?.first && !still.matches;
  welcome = first;
  const ready = refresh().then(() => {
    placeCur(true);
    if (S.startPage) { const [pa, act] = S.startPage.split('#'), [pg, pid] = pa.split('@'); if (pid && S.instances.some(i => i.id === pid)) { curId = pid; renderAll(); } go(pg); if (act) setTimeout(() => $(act)?.click(), 1500); }
  });
  if (first) firstBoot(ready);
  else { await ready; quickBoot(); loadArt(); }
  await ready;
  if (S.config.auto_update_check !== false && T) call('update_check').then(async u => {
    upInfo = u;
    await bootEnd;
    if (u.nrd?.newer) toast(`发现 Nightreign Dock 新版本 ${u.nrd.latest}`, '前往「更新」页下载。', 9000);
    if (u.me3?.newer) toast(u.me3.current ? `发现 Mod Engine 3 新版本 ${u.me3.latest}` : '未安装 Mod Engine 3', '前往「更新」页安装。', 9000);
  }).catch(() => {});
})();
