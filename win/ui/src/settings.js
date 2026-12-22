// 设置窗口：读取 / 保存设置、管理下载通道、检查并下载更新。
// 调用时机：settings.html 加载时执行一次（窗口默认隐藏，点托盘「设置…」才显示）。

const invoke = window.__TAURI__.core.invoke;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

let S = null;        // 当前设置（和 Rust 侧 settings.json 一致）
let INFO = null;     // { version, arch, repo }
let dlRunning = false;
let dlSample = { got: 0, at: 0 };   // 上一次进度采样：算下载速度用

function toast(msg) {
  const el = $('toast');
  el.textContent = msg;
  el.hidden = false;
  clearTimeout(toast.t);
  toast.t = setTimeout(() => { el.hidden = true; }, 2400);
}

function esc(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
  }[c]));
}

/** 改设置：把 patch 发给 Rust（写入 + 存盘 + 通知 line 窗口），拿回改完的整份设置。 */
async function patch(p) {
  try {
    S = await invoke('update_settings', { patch: p });
    render();
  } catch (e) {
    toast('保存失败：' + e);
  }
}

/** 把当前 S 画到界面上。 */
function render() {
  if (!S) return;
  $('set-always').checked = !!S.always;
  $('set-sound').checked = !!S.sound;
  $('set-autostart').checked = !!S.autostart;
  for (const b of $('seg-peek').children) {
    b.classList.toggle('on', Number(b.dataset.v) === Number(S.peek || 3));
  }
  for (const b of $('seg-keep').children) {
    b.classList.toggle('on', Number(b.dataset.v) === Number(S.keep));
  }
  for (const b of $('seg-size').children) {
    b.classList.toggle('on', b.dataset.v === S.size);
  }
  renderChannels();
}

function renderChannels() {
  const box = $('channel-list');
  box.innerHTML = '';
  const list = S.channels || [];
  list.forEach((c, i) => {
    const row = document.createElement('div');
    row.className = 'chan-row';
    row.title = c.direct ? 'GitHub 直连：不加镜像前缀' : (c.prefix || '');
    row.innerHTML = `
      <button class="arrow up" title="上移" ${i === 0 ? 'disabled' : ''}>▲</button>
      <button class="arrow down" title="下移" ${i === list.length - 1 ? 'disabled' : ''}>▼</button>
      <span class="idx">${i + 1}</span>
      <span class="chan-name grow">${esc(c.name)}</span>
      ${c.builtin ? '<span class="badge">内置</span>' : ''}
      <span class="badge">${c.direct ? '直连' : '镜像'}</span>
      ${c.builtin ? '' : '<button class="arrow del" title="删除">✕</button>'}
      <label class="switch"><input type="checkbox" class="en" ${c.enabled ? 'checked' : ''}><span class="track"></span></label>`;
    row.querySelector('.up').onclick = () => moveChannel(i, -1);
    row.querySelector('.down').onclick = () => moveChannel(i, 1);
    row.querySelector('.en').onchange = (e) => toggleChannel(i, e.target.checked);
    const del = row.querySelector('.del');
    if (del) del.onclick = () => removeChannel(i);
    box.appendChild(row);
  });
}

async function moveChannel(i, d) {
  const j = i + d;
  if (j < 0 || j >= S.channels.length) return;
  const list = S.channels.slice();
  [list[i], list[j]] = [list[j], list[i]];
  await patch({ channels: list });
}

async function toggleChannel(i, on) {
  const list = S.channels.map((c, k) => (k === i ? { ...c, enabled: on } : c));
  if (!list.some((c) => c.enabled)) {
    toast('至少保留一个启用的通道');
    render();
    return;
  }
  await patch({ channels: list });
}

async function removeChannel(i) {
  const list = S.channels.filter((_, k) => k !== i);
  if (!list.some((c) => c.enabled)) {
    toast('至少保留一个启用的通道');
    return;
  }
  await patch({ channels: list });
}

// ---------- 绑定 ----------
$('set-always').onchange = (e) => patch({ always: e.target.checked });
$('set-sound').onchange = (e) => patch({ sound: e.target.checked });
$('set-autostart').onchange = (e) => patch({ autostart: e.target.checked });

$('seg-peek').onclick = (e) => {
  const b = e.target.closest('button');
  if (b) patch({ peek: Number(b.dataset.v) });
};
$('seg-keep').onclick = (e) => {
  const b = e.target.closest('button');
  if (b) patch({ keep: Number(b.dataset.v) });
};
$('seg-size').onclick = (e) => {
  const b = e.target.closest('button');
  if (b) patch({ size: b.dataset.v });
};

$('btn-clear').onclick = () => {
  invoke('clear_line').then(() => toast('已把线上的卡片全部取下')).catch((e) => toast('失败：' + e));
};

// ---------- 下载通道：添加 ----------
$('chan-add').onclick = async () => {
  let prefix = $('chan-prefix').value.trim();
  let name = $('chan-name').value.trim();
  if (!prefix) { toast('请填镜像前缀'); return; }
  if (!/^https?:\/\//i.test(prefix)) { toast('前缀要以 http:// 或 https:// 开头'); return; }
  if (!prefix.endsWith('/')) prefix += '/';
  if (!name) {
    try { name = new URL(prefix).host; } catch { name = prefix; }
  }
  const list = [...(S.channels || []), {
    id: 'custom-' + Date.now(), name, prefix, enabled: true, builtin: false, direct: false,
  }];
  await patch({ channels: list });
  $('chan-name').value = '';
  $('chan-prefix').value = '';
  toast('已添加镜像：' + name);
};

// ---------- 更新 ----------
$('btn-check').onclick = async () => {
  $('btn-check').disabled = true;
  $('update-status').textContent = '正在查询更新源…';
  $('update-box').hidden = true;
  try {
    const r = await invoke('check_update');
    if (!r.has_update) {
      $('update-status').textContent = `已是最新版本（${r.latest}）。`;
      return;
    }
    $('update-status').textContent = `发现新版本 ${r.tag}（当前 ${r.current}）`;
    $('update-box').hidden = false;
    $('new-ver').textContent = r.tag;
    $('new-asset').textContent = r.asset
      ? `${r.asset} · ${(r.size / 1048576).toFixed(2)} MB`
      : '这个版本没有找到本架构的安装包';
    $('new-notes').textContent = (r.notes || '').trim() || '（这个版本没有写更新说明）';
    const btn = $('btn-install');
    btn.disabled = !r.url;
    btn.dataset.url = r.url || '';
    btn.dataset.size = String(r.size || 0);
    $('dl-state').textContent = '';
    $('dl-progress').hidden = true;
    $('dl-bar').style.width = '0%';
  } catch (e) {
    $('update-status').textContent = '检查失败：' + e;
  } finally {
    $('btn-check').disabled = false;
  }
};

$('btn-install').onclick = async () => {
  if (dlRunning) return;
  const url = $('btn-install').dataset.url || '';
  const size = Number($('btn-install').dataset.size || 0);
  if (!url) return;
  dlRunning = true;
  $('btn-install').disabled = true;
  $('dl-state').textContent = '准备下载…';
  $('dl-progress').hidden = false;
  $('dl-bar').style.width = '0%';
  try {
    await invoke('download_update', { url, size });
  } catch (e) {
    dlRunning = false;
    $('btn-install').disabled = false;
    $('dl-state').textContent = '下载失败：' + e;
  }
};

// 下载进度 / 结果由 Rust 侧发事件回来
listen('update-progress', (e) => {
  const p = e.payload || {};
  if (p.stage === 'channel') {
    dlSample = { got: 0, at: 0 };
    $('dl-state').textContent = `正在通过 ${p.name} 下载…`;
  } else if (p.stage === 'downloading') {
    const total = p.total || 0;
    const got = p.got || 0;
    const now = performance.now();
    let speed = '';
    if (dlSample.at && now > dlSample.at && got >= dlSample.got) {
      const bps = (got - dlSample.got) / ((now - dlSample.at) / 1000);
      if (bps >= 1048576) speed = ` · ${(bps / 1048576).toFixed(2)} MB/s`;
      else if (bps >= 1024) speed = ` · ${Math.round(bps / 1024)} KB/s`;
      else speed = ` · ${Math.round(bps)} B/s`;
    }
    dlSample = { got, at: now };
    const pct = total > 0 ? Math.round((got / total) * 100) + '%' : '';
    if (total > 0) $('dl-bar').style.width = `${Math.min(100, Math.round((got / total) * 100))}%`;
    $('dl-state').textContent = `正在通过 ${p.name} 下载… ${pct}${speed} · ${(got / 1048576).toFixed(2)} / ${(total / 1048576).toFixed(2)} MB`;
  } else if (p.stage === 'channel-failed') {
    $('dl-state').textContent = `${p.name} 失败（${p.error}），换下一个通道…`;
  } else if (p.stage === 'downloaded') {
    $('dl-bar').style.width = '100%';
    $('dl-state').textContent = `下载完成（${p.channel}），正在安装并重启…`;
    invoke('install_update').catch((err) => {
      dlRunning = false;
      $('btn-install').disabled = false;
      $('dl-state').textContent = '安装失败：' + err;
    });
  } else if (p.stage === 'error') {
    dlRunning = false;
    $('btn-install').disabled = false;
    $('dl-state').textContent = '下载失败：' + p.error;
  }
});

// 托盘菜单改了设置（保留张数 / 尺寸 / 一直显示）也要同步到设置窗口
listen('settings-changed', (e) => {
  const incoming = JSON.stringify(e.payload);
  if (S && JSON.stringify(S) === incoming) return;
  S = e.payload;
  render();
});

// ---------- 启动 ----------
(async () => {
  try {
    S = await invoke('get_settings');
    INFO = await invoke('app_info');
    $('ver').textContent = 'v' + INFO.version;
    $('cur-ver').textContent = INFO.version;
    $('arch-badge').textContent = INFO.arch === 'aarch64' ? 'Windows ARM64' : 'Windows x64';
    render();
  } catch (e) {
    toast('读取设置失败：' + e);
  }
})();
