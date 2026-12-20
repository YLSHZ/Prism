/* ============================================================
   Prism · 应用逻辑
   契约：前后端字段全为 snake_case（is_dir / size_class / elapsed_ms…）
   ============================================================ */
(() => {
  "use strict";

  const T = window.__TAURI__;
  if (!T) {
    document.body.innerHTML = "<div style='padding:40px;font-family:sans-serif;color:#fff'>未检测到 Tauri 运行环境（请通过 prism.exe 启动）</div>";
    return;
  }
  const invoke = (cmd, args) => T.core.invoke(cmd, args);
  const win = T.window.getCurrentWindow();

  const $ = (s) => document.querySelector(s);
  const $$ = (s) => Array.from(document.querySelectorAll(s));

  /* ---------------- 常量 ---------------- */
  const CAT_ORDER = ["document", "image", "video", "audio", "code", "archive", "executable", "font", "folder", "other"];
  const CAT_NAME = {
    document: "文档", image: "图片", video: "视频", audio: "音频", code: "代码",
    archive: "压缩包", executable: "程序", font: "字体", folder: "文件夹", none: "无扩展名", other: "其他",
  };
  const SIZE_NAME = { tiny: "<1KB", small: "<1MB", medium: "<100MB", large: "<1GB", huge: "≥1GB" };
  const TIME_NAME = { today: "今天", yesterday: "昨天", this_week: "本周", this_month: "本月", this_year: "今年", older: "更早" };
  const LIMIT_STEP = 500;

  /* ---------------- 全局状态 ---------------- */
  const state = {
    root: "",
    query: "",
    category: "all",   // all | 具体类别
    kind: "all",       // all | file | dir
    size_class: "all", // all | tiny | small | medium | large | huge
    time_class: "all", // all | today | ...
    ext: "",           // "" | 具体扩展名
    sort_by: "name",   // name | size | date | ext
    sort_dir: "asc",
    limit: LIMIT_STEP,
    include_hidden: false,
    fuzzy: true,
    indexed: 0,
    scanning: false,
    total: 0,
    truncated: false,
    selection: new Set(),   // 选中路径集合
    stats: null,
    dataDir: "",
  };

  let debounceTimer = null;
  let resultsShown = [];   // 当前渲染的行数据

  /* ---------------- 工具函数 ---------------- */
  const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  const normRoot = (r) => String(r || "").replace(/[\\/]+$/, "");

  function fmtSize(n) {
    if (n < 1024) return n + " B";
    const u = ["KB", "MB", "GB", "TB"];
    let v = n;
    for (let i = 0; i < u.length; i++) {
      v /= 1024;
      if (v < 1024 || i === u.length - 1) return v.toFixed(v < 10 ? 1 : 0) + " " + u[i];
    }
  }
  function fmtDate(sec) {
    if (!sec) return "—";
    const d = new Date(sec * 1000);
    const now = new Date();
    const pad = (x) => String(x).padStart(2, "0");
    const hm = pad(d.getHours()) + ":" + pad(d.getMinutes());
    const d0 = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() / 1000;
    if (sec >= d0) return "今天 " + hm;
    if (sec >= d0 - 86400) return "昨天 " + hm;
    if (d.getFullYear() === now.getFullYear()) return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${hm}`;
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  }
  function baseName(p) {
    p = String(p || "");
    const i = Math.max(p.lastIndexOf("\\"), p.lastIndexOf("/"));
    return i >= 0 ? p.slice(i + 1) : p;
  }

  /* ---------------- 图标 ---------------- */
  const ICON = {
    folder: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2v6.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" stroke-linejoin="round"/></svg>',
    document: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M6 3.5h8l4 4V20.5H6z" stroke-linejoin="round"/><path d="M14 3.5v4h4" stroke-linejoin="round"/><path d="M9.5 12h5M9.5 15.5h5" stroke-linecap="round"/></svg>',
    image: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="3.5" y="4.5" width="17" height="15" rx="2.2"/><circle cx="9" cy="10" r="1.7"/><path d="M3.5 16.5l5-4.5 4 3.6 3-2.6 5 4" stroke-linejoin="round"/></svg>',
    video: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="3.5" y="5.5" width="17" height="13" rx="2.5"/><path d="M10 9.5l4.2 2.5L10 14.5z" fill="currentColor" stroke="none"/></svg>',
    audio: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M9.5 17.5V6.8l8-1.8v10.7" stroke-linecap="round" stroke-linejoin="round"/><circle cx="7.2" cy="17.7" r="2.3"/><circle cx="15.2" cy="15.7" r="2.3"/></svg>',
    code: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M8 7.5L3.8 12 8 16.5M16 7.5l4.2 4.5L16 16.5" stroke-linecap="round" stroke-linejoin="round"/></svg>',
    archive: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M4 8.5h16v9.5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z" stroke-linejoin="round"/><path d="M4 8.5l1.6-4h12.8L20 8.5M10 12h4" stroke-linejoin="round"/></svg>',
    executable: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><circle cx="12" cy="12" r="8.2"/><path d="M10 9l4.6 3-4.6 3z" fill="currentColor" stroke="none"/></svg>',
    font: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M5 19L9.5 6h5L19 19M7.5 14.5h9" stroke-linecap="round" stroke-linejoin="round"/></svg>',
    none: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M6 4.5h10l3 3.5v11.5a1.8 1.8 0 0 1-1.8 1.8H6.8A1.8 1.8 0 0 1 5 19.5v-13A1.8 1.8 0 0 1 6.8 4.5z" stroke-linejoin="round"/><path d="M15.5 4.5v4H19" stroke-linejoin="round"/></svg>',
    other: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M6 4.5h10l3 3.5v11.5a1.8 1.8 0 0 1-1.8 1.8H6.8A1.8 1.8 0 0 1 5 19.5v-13A1.8 1.8 0 0 1 6.8 4.5z" stroke-linejoin="round"/><path d="M15.5 4.5v4H19" stroke-linejoin="round"/><circle cx="10" cy="12.5" r="1.6"/><path d="M8.4 16.4c.5-.4 1-.6 1.6-.6s1.1.2 1.6.6" stroke-linecap="round"/></svg>',
  };

  function iconFor(entry) {
    const k = entry.is_dir ? "folder" : (ICON[entry.category] ? entry.category : "other");
    return ICON[k] || ICON.other;
  }

  /* ============================================================
     启动
     ============================================================ */
  async function init() {
    try { state.dataDir = await T.path.appDataDir(); } catch (_) { state.dataDir = ""; }
    bindEvents();
    await loadDrives();
    loadFavs();
    bindScanProgress();
    bindIndexChanged();
    bindIndexLoaded();
    // 默认选中第一个盘
    if (drives.length) selectRoot(drives[0].letter + ":\\");
    focusSearch();
    initSearchboxSwitch();
  }

  /* ============================================================
     搜索框开关（墨滴开关：墨色从左下圆点扩散填充）
     ============================================================ */
  async function initSearchboxSwitch() {
    const btn = $("#sw-searchbox");
    if (!btn) return;
    try {
      const on = await invoke("get_searchbox_enabled");
      btn.setAttribute("aria-checked", on ? "true" : "false");
    } catch (_) { }
    btn.addEventListener("click", async () => {
      const next = btn.getAttribute("aria-checked") !== "true";
      btn.setAttribute("aria-checked", next ? "true" : "false");
      try { await invoke("set_searchbox_enabled", { enabled: next }); } catch (_) { }
      setStatus(next ? "搜索框已开启" : "搜索框已关闭");
    });
  }

  let drives = [];
  async function loadDrives() {
    drives = await invoke("get_drives");
    const box = $("#drive-list");
    if (!drives.length) {
      box.innerHTML = '<div class="stat-name" style="color:var(--lg-foreground-3)">未发现磁盘</div>';
      return;
    }
    box.innerHTML = drives.map((d, i) => `
      <div class="drive-item ${i === 0 ? "active" : ""}" data-letter="${d.letter}" title="${esc(d.label)} 盘 (${
        esc(d.label) ? esc(d.label) : d.letter + ":\\"
      })">
        <span class="drive-ico">${ICON.folder}</span>
        <div style="min-width:0">
          <div class="drive-name">${d.letter}:</div>
          <div class="drive-label">${esc(d.label || "本地磁盘")}</div>
        </div>
      </div>`).join("");
    $$("#drive-list .drive-item").forEach((el) => {
      el.addEventListener("click", () => selectRoot(el.dataset.letter + ":\\"));
    });
  }

  /* ---------------- 盘符切换 + 索引 ---------------- */
  async function selectRoot(root) {
    if (state.root === root) return;
    state.root = root;
    state.limit = LIMIT_STEP;
    state.selection.clear();
    $$("#drive-list .drive-item").forEach((el) =>
      el.classList.toggle("active", el.dataset.letter + ":\\" === root)
    );
    const n = await invoke("root_indexed", { root });
    state.indexed = n;
    if (n > 0) {
      setStatus("索引就绪");
      refreshStats();
      doSearch();
    } else {
      // 启动阶段缓存可能正在后台加载（load_all_caches），避免误触全量扫描
      const loading = await invoke("cache_loading", { root });
      if (loading) {
        setStatus("正在加载缓存索引…", true);
        return; // 缓存加载完成会发 index://changed 自动刷新
      }
      setStatus("首次使用，正在建立索引…", true);
      invoke("start_scan", { root, full: true });
    }
  }

  /* 绑定扫描进度事件 */
  function bindScanProgress() {
    T.event.listen("scan://progress", (ev) => {
      const p = ev.payload;
      if (normRoot(p.root) !== normRoot(state.root)) return;
      if (p.done) {
        state.scanning = false;
        hideProgress();
        refreshStats();
        doSearch();
        setStatus(`索引完成，共 ${p.scanned.toLocaleString()} 条`);
      } else {
        state.scanning = true;
        setProgressText(`扫描中… ${p.scanned.toLocaleString()} 项`);
      }
    });
  }

  /* 实时监听驱动的索引更新：无需用户点击，自动刷新统计与结果（防抖合并高频事件） */
  let indexEventTimer = null;
  function bindIndexChanged() {
    T.event.listen("index://changed", (ev) => {
      const p = ev.payload;
      if (normRoot(p.root) !== normRoot(state.root)) return;
      clearTimeout(indexEventTimer);
      indexEventTimer = setTimeout(async () => {
        refreshStats();
        doSearch();
        // 兜底：当前盘已不在加载中却没有清提示时，这里补一次
        if (!state.scanning) {
          try {
            const loading = await invoke("cache_loading", { root: state.root });
            if (!loading) {
              const n = await invoke("root_indexed", { root: state.root });
              if (n > 0) setStatus("索引就绪");
            }
          } catch (_) { }
        }
      }, 200);
    });
  }

  /* 全部缓存加载完成：清除「正在加载缓存索引…」提示 */
  function bindIndexLoaded() {
    T.event.listen("index://loaded", () => {
      if (state.scanning) return;
      invoke("root_indexed", { root: state.root }).then((n) => {
        if (n > 0) setStatus("索引就绪");
      }).catch(() => { });
    });
  }

  /* ---------------- 分类统计（侧栏） ---------------- */
  let statDim = "category";
  async function refreshStats() {
    const st = await invoke("scan_stats", { root: state.root });
    state.stats = st;
    renderStats();
  }
  function renderStats() {
    const st = state.stats;
    if (!st) { $("#stat-list").innerHTML = ""; return; }
    const map = {
      category: { data: st.categories, name: CAT_NAME, active: state.category },
      size: { data: st.size_classes, name: SIZE_NAME, active: state.size_class },
      time: { data: st.time_classes, name: TIME_NAME, active: state.time_class },
      ext: { data: st.ext_groups, name: null, active: state.ext },
    }[statDim];
    const col = {
      category: ["#4da6ff", "#b08aff", "#ff7aa8", "#c07aff", "#5ee8a4", "#ffc857", "#ff9d6e", "#5ee3e5", "#7ab8ff", "#9aa"][0],
    };
    if (!map) return;
    const list = $("#stat-list");
    if (!map.data || !map.data.length) { list.innerHTML = '<div class="stat-name" style="color:var(--lg-foreground-3)">暂无数据</div>'; return; }
    // 顶行：全部
    const allKey = statDim === "ext" ? "" : "all";
    list.innerHTML = `
      <div class="stat-item ${map.active === allKey ? "active" : ""}" data-key="__all__">
        <span class="stat-dot" style="background:#9aa6c9"></span>
        <span class="stat-name">全部</span>
        <span class="stat-count">${st.total.toLocaleString()}</span>
      </div>` +
      map.data.map((c) => {
        const name = map.name ? (map.name[c.name] || c.name) : c.name;
        const dotColor = c.name.startsWith("#") ? c.name : pickDot(c.name);
        return `
        <div class="stat-item ${map.active === c.name ? "active" : ""}" data-key="${esc(c.name)}">
          <span class="stat-dot" style="background:${dotColor}"></span>
          <span class="stat-name">${esc(name)}</span>
          <span class="stat-count">${c.count.toLocaleString()}</span>
        </div>`;
      }).join("");
    $$("#stat-list .stat-item").forEach((el) => {
      el.addEventListener("click", () => {
        const key = el.dataset.key;
        if (key === "__all__") { setDimFilter("all"); return; }
        if (map.active === key) setDimFilter("all");
        else setDimFilter(key);
      });
    });
  }
  const DOT = ["#4da6ff", "#b08aff", "#ff7aa8", "#c07aff", "#5ee8a4", "#ffc857", "#ff9d6e", "#5ee3e5", "#7ab8ff", "#e67a9a", "#9aa6c9"];
  function pickDot(name) {
    let h = 0; for (const ch of String(name)) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
    return DOT[h % DOT.length];
  }
  function setDimFilter(key) {
    if (statDim === "category") state.category = key;
    else if (statDim === "size") state.size_class = key;
    else if (statDim === "time") state.time_class = key;
    else state.ext = key;
    state.limit = LIMIT_STEP;
    renderCatSeg();
    renderStats();
    doSearch();
  }

  /* ---------------- 顶部类型分段 ---------------- */
  function renderCatSeg() {
    const seg = $("#cat-seg");
    const opts = [["all", "全部"], ...CAT_ORDER.map((c) => [c, CAT_NAME[c] || c])];
    seg.innerHTML = opts.map(([v, label]) =>
      `<button class="seg-opt ${state.category === v ? "active" : ""}" data-cat="${v}">${label}</button>`
    ).join("");
    $$("#cat-seg .seg-opt").forEach((b) => {
      b.addEventListener("click", () => {
        state.category = b.dataset.cat;
        state.limit = LIMIT_STEP;
        renderCatSeg();
        renderStats();
        doSearch();
      });
    });
  }

  /* ---------------- 搜索 ---------------- */
  function doSearch() {
    clearTimeout(debounceTimer);
    debounceTimer = setTimeout(execSearch, 160);
  }
  async function execSearch() {
    if (!state.root) return;
    if (state.scanning || state.indexed === 0) {
      const n = await invoke("root_indexed", { root: state.root });
      state.indexed = n;
      if (n === 0) {
        // 启动阶段缓存可能正在后台加载，避免误触发全量扫描
        const loading = await invoke("cache_loading", { root: state.root });
        if (loading) {
          $("#result-list").innerHTML = "";
          showEmpty("缓存索引加载中，请稍候…");
          setStatus("正在加载缓存索引…", true);
          return; // 缓存加载完成会发 index://changed 自动刷新
        }
        $("#result-list").innerHTML = "";
        showEmpty("索引构建中，请稍候…");
        setStatus("正在建立索引…", true);
        invoke("start_scan", { root: state.root, full: true });
        return;
      }
    }
    const opts = {
      query: state.query,
      root: state.root,
      category: state.category === "all" ? null : state.category,
      size_class: state.size_class === "all" ? null : state.size_class,
      time_class: state.time_class === "all" ? null : state.time_class,
      ext: state.ext || null,
      kind: state.kind === "all" ? null : state.kind,
      sort_by: state.sort_by,
      sort_dir: state.sort_dir,
      limit: state.limit,
      include_hidden: state.include_hidden,
      fuzzy: state.fuzzy,
    };
    const t0 = performance.now();
    const res = await invoke("search_files", { opts });
    const cost = (performance.now() - t0).toFixed(0);
    renderResults(res);
    renderStatus(res, cost);
    // 防抖已生效：搜索真正执行时才保存历史，避免每次击键写盘
    saveHistory();
  }

  /* 渲染：分批插入（首批 120 行，其余每帧 160 行），避免一次性长任务造成卡顿 */
  let renderSeq = 0;
  const byPath = new Map();
  function rowHtml(it, i) {
    return `
      <div class="result-row ${state.selection.has(it.path) ? "selected" : ""} ${i < 24 ? "anim" : ""}" data-path="${esc(it.path)}">
        <span class="row-ico cat-${esc(it.category)}">${iconFor(it)}</span>
        <span class="row-name" title="${esc(it.path)}">${esc(it.name)}${it.is_dir ? '<span class="sub">文件夹</span>' : it.ext ? '<span class="sub">.' + esc(it.ext) + "</span>" : ""}</span>
        <span class="row-size">${it.is_dir ? "—" : fmtSize(it.size)}</span>
        <span class="row-date">${fmtDate(it.modified)}</span>
        <span class="row-path" title="${esc(it.path)}">${esc(it.path)}</span>
      </div>`;
  }
  function appendLoadMore(list) {
    const more = document.getElementById("load-more-wrap");
    if (more) more.remove();
    if (!state.truncated) return;
    const wrap = document.createElement("div");
    wrap.id = "load-more-wrap";
    wrap.style.cssText = "display:flex;justify-content:center;padding:10px 0 4px";
    const b = document.createElement("button");
    b.className = "btn-glass";
    b.textContent = `加载更多（已显示 ${state.limit} / ${state.total.toLocaleString()}）`;
    b.addEventListener("click", () => { state.limit += LIMIT_STEP; doSearch(); });
    wrap.appendChild(b);
    list.appendChild(wrap);
  }
  function renderResults(res) {
    const t0 = performance.now();
    const seq = ++renderSeq;
    // 一次性事件委托（幂等）：保证单击结果弹出快捷菜单
    bindResultEvents();
    resultsShown = res.items || [];
    byPath.clear();
    for (const it of resultsShown) byPath.set(it.path, it);
    state.total = res.total || 0;
    state.truncated = !!res.truncated;
    const list = $("#result-list");
    if (!resultsShown.length) {
      list.innerHTML = "";
      appendLoadMore(list);
      showEmpty(state.query ? "没有找到匹配项" : "输入关键词开始搜索");
      return;
    }
    hideEmpty();
    const FIRST = 120, STEP = 160;
    list.innerHTML = resultsShown.slice(0, FIRST).map(rowHtml).join("");
    let idx = Math.min(FIRST, resultsShown.length);
    const finish = () => {
      if (seq !== renderSeq) return;
      appendLoadMore(list);
      window.__perf = {
        seq: seq,
        rows: resultsShown.length,
        render_ms: Math.round(performance.now() - t0),
        dom_rows: list.querySelectorAll(".result-row").length
      };
    };
    if (idx >= resultsShown.length) { finish(); return; }
    const step = () => {
      if (seq !== renderSeq) return;
      const end = Math.min(idx + STEP, resultsShown.length);
      list.insertAdjacentHTML("beforeend", resultsShown.slice(idx, end).map((it, k) => rowHtml(it, idx + k)).join(""));
      idx = end;
      if (idx < resultsShown.length) requestAnimationFrame(step);
      else finish();
    };
    requestAnimationFrame(step);
  }

  /* 事件委托：列表只绑定一次，避免每行 3 个监听器（1410 行 => 4230 个） */
  function bindResultEvents() {
    const list = $("#result-list");
    if (list.dataset.bound) return;
    list.dataset.bound = "1";
    list.addEventListener("click", (e) => {
      const row = e.target.closest(".result-row");
      if (!row) return;
      const path = row.dataset.path;
      if (e.ctrlKey) {
        if (state.selection.has(path)) state.selection.delete(path); else state.selection.add(path);
      } else {
        state.selection = new Set([path]);
      }
      updateSelectionUI();
      showQuickMenu(e.clientX, e.clientY, byPath.get(path));
    });
    list.addEventListener("dblclick", (e) => {
      const row = e.target.closest(".result-row");
      if (!row) return;
      closeQuickMenu();
      openPath(row.dataset.path);
    });
    list.addEventListener("contextmenu", (e) => {
      const row = e.target.closest(".result-row");
      if (!row) return;
      e.preventDefault();
      const path = row.dataset.path;
      if (!state.selection.has(path)) { state.selection = new Set([path]); updateSelectionUI(); }
      showCtxMenu(e.clientX, e.clientY, Array.from(state.selection), byPath.get(path));
    });
  }
  let lastSelected = new Set();
  function updateSelectionUI() {
    for (const row of $$("#result-list .result-row")) {
      const p = row.dataset.path;
      const is = state.selection.has(p);
      if (lastSelected.has(p) !== is) row.classList.toggle("selected", is);
    }
    lastSelected = new Set(state.selection);
  }

  /* ---------------- 右键菜单 ---------------- */
  function showCtxMenu(x, y, paths, entry) {
    const m = $("#ctx-menu");
    const isSingle = paths.length === 1;
    const favIcon = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M12 3.8l2.5 5.2 5.7.8-4.1 4 1 5.6L12 16.8l-5.1 2.6 1-5.6-4.1-4 5.7-.8z" stroke-linejoin="round"/></svg>';
    const copyIcon = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="8.5" y="8.5" width="11" height="11" rx="2"/><path d="M5.5 15.5h-1a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1h9a1 1 0 0 1 1 1v1" stroke-linejoin="round"/></svg>';
    const openIcon = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M5 19V5.5A1.5 1.5 0 0 1 6.5 4h12v12l-5 4H7a2 2 0 0 1-2-2z" stroke-linejoin="round"/><path d="M18.5 4v7h-6" stroke-linejoin="round"/></svg>';
    const revealIcon = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2v6.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" stroke-linejoin="round"/></svg>';
    m.innerHTML = `
      ${isSingle ? `<button data-act="open">${openIcon}打开</button>` : ""}
      ${isSingle ? `<button data-act="reveal">${revealIcon}在资源管理器中显示</button>` : ""}
      <button data-act="copy">${copyIcon}复制路径${isSingle ? "" : "（" + paths.length + " 项）"}</button>
      <button data-act="fav">${favIcon}${isSingle && entry ? (checkFav(paths[0]) ? "取消收藏" : "收藏") : "收藏选中项"}</button>
      <div class="pop-sep"></div>
      <button data-act="close" class="ctx-danger">关闭菜单（Esc）</button>`;
    m.hidden = false;
    // 位置钳制
    const r = m.getBoundingClientRect();
    const vw = window.innerWidth, vh = window.innerHeight;
    m.style.left = Math.min(x, vw - r.width - 8) + "px";
    m.style.top = Math.min(y, vh - r.height - 8) + "px";
    m.__paths = paths;
    m.onclick = (e) => {
      const act = e.target.closest("button")?.dataset.act;
      if (!act) return;
      m.hidden = true;
      const ps = m.__paths || [];
      if (act === "open") ps.forEach((p) => openPath(p));
      else if (act === "reveal") invoke("reveal_in_explorer", { path: ps[0] });
      else if (act === "copy") invoke("copy_paths", { paths: ps });
      else if (act === "fav") { favPaths(ps); }
    };
  }
  function hideCtx() { $("#ctx-menu").hidden = true; }

  /* ---------------- 单击快捷菜单：打开 / 打开所在位置 / 复制路径 ---------------- */
  let quickMenu = null;
  function closeQuickMenu() {
    if (quickMenu) {
      quickMenu.remove();
      quickMenu = null;
    }
  }
  function showQuickMenu(x, y, entry) {
    if (!entry) return;
    closeQuickMenu();
    const m = document.createElement("div");
    m.className = "ctx-menu quick-menu";
    m.innerHTML = `
      <button data-act="open">打开文件</button>
      <button data-act="reveal">打开文件所在位置</button>
      <button data-act="copy">复制文件路径</button>`;
    document.body.appendChild(m);
    const r = m.getBoundingClientRect();
    m.style.left = Math.min(x, window.innerWidth - r.width - 8) + "px";
    m.style.top = Math.min(y, window.innerHeight - r.height - 8) + "px";
    m.addEventListener("click", (e) => {
      const act = e.target.closest("button")?.dataset.act;
      if (!act) return;
      if (act === "open") openPath(entry.path);
      else if (act === "reveal") invoke("reveal_in_explorer", { path: entry.path });
      else if (act === "copy") {
        invoke("copy_paths", { paths: [entry.path] })
          .then(() => setStatus("已复制文件路径"))
          .catch(() => setStatus("复制失败"));
      }
      closeQuickMenu();
    });
    quickMenu = m;
  }

  /* ---------------- 收藏 ---------------- */
  let favorites = [];
  const favFile = () => (state.dataDir ? state.dataDir.replace(/[\\/]$/, "") + "\\favorites.json" : "");
  const hisFile = () => (state.dataDir ? state.dataDir.replace(/[\\/]$/, "") + "\\history.json" : "");

  function checkFav(p) { return favorites.includes(p); }
  async function loadFavs() {
    const f = favFile();
    if (!f) return;
    favorites = await invoke("favorite_list", { dir: f });
    renderFavs();
  }
  function renderFavs() {
    const box = $("#fav-list");
    box.innerHTML = favorites.length ? favorites.map((p, i) => `
      <div class="fav-item" data-path="${esc(p)}">
        <svg viewBox="0 0 24 24" fill="currentColor"><path d="M12 3.8l2.5 5.2 5.7.8-4.1 4 1 5.6L12 16.8l-5.1 2.6 1-5.6-4.1-4 5.7-.8z"/></svg>
        <span class="fav-name" title="${esc(p)}">${esc(baseName(p))}</span>
        <button class="fav-del" title="取消收藏" aria-label="取消收藏"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M7 7l10 10M17 7L7 17" stroke-linecap="round"/></svg></button>
      </div>`).join("") : '<div class="stat-name" style="color:var(--lg-foreground-3)">右键结果行可收藏</div>';
    $$("#fav-list .fav-item").forEach((el) => {
      const p = el.dataset.path;
      el.querySelector(".fav-name").addEventListener("click", () => openPath(p));
      el.querySelector(".fav-del").addEventListener("click", async (e) => {
        e.stopPropagation();
        favorites = await invoke("favorite_remove", { dir: favFile(), path: p });
        state.selection.delete(p);
        renderFavs();
      });
    });
  }
  async function favPaths(paths) {
    const f = favFile();
    for (const p of paths) favorites = await invoke("favorite_add", { dir: f, path: p });
    renderFavs();
    renderResultsShallow();
  }
  function renderResultsShallow() { /* 只刷新收藏相关 UI，不改列表（保持简单） */ }

  /* ---------------- 历史 ---------------- */
  async function saveHistory() {
    const q = state.query.trim();
    if (!q || !state.dataDir) return;
    await invoke("history_add", { dir: hisFile(), query: q });
  }
  async function showHistory(e) {
    const pop = $("#history-pop");
    if (pop) pop.remove();
    e.stopPropagation();
    const list = await invoke("history_list", { dir: hisFile() });
    if (!list.length) { setStatus("暂无搜索历史"); return; }
    const d = document.createElement("div");
    d.id = "history-pop";
    d.className = "glass-panel pop-menu";
    d.style.cssText = "top:" + (e.target.closest("#history-wrap").getBoundingClientRect().bottom + 6) + "px;right:16px;min-width:260px";
    d.innerHTML = '<div class="pop-head"><span>搜索历史</span><button class="pop-clear" title="清空全部历史">清空</button></div>' + list.map((q) =>
      `<div class="pop-item" data-q="${esc(q)}">
        <button class="pop-go" title="使用该词搜索"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M4 12a8 8 0 1 0 2.3-5.7M4 4v4h4" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 8v4l3 2"/></svg><span class="pop-label">${esc(q)}</span></button>
        <button class="pop-del" title="删除该条历史"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M7 7l10 10M17 7L7 17" stroke-linecap="round"/></svg></button>
      </div>`
    ).join("");
    document.body.appendChild(d);
    d.querySelectorAll(".pop-item").forEach((it) => {
      it.querySelector(".pop-go").addEventListener("click", () => {
        $("#search-input").value = it.dataset.q;
        setQuery(it.dataset.q);
        d.remove();
      });
      it.querySelector(".pop-del").addEventListener("click", async (ev) => {
        ev.stopPropagation();
        await invoke("history_remove", { dir: hisFile(), query: it.dataset.q });
        it.remove();
        if (!d.querySelector(".pop-item")) d.remove();
      });
    });
    d.querySelector(".pop-clear").addEventListener("click", async () => {
      await invoke("history_clear", { dir: hisFile() });
      d.remove();
      setStatus("已清空搜索历史");
    });
    closeOnOutside(d);
  }

  /* ---------------- 状态栏 ---------------- */
  function setStatus(text, busy) {
    $("#status-text").textContent = text;
    if (busy) setProgressText(text); else hideProgress();
  }
  function setProgressText(t) {
    const p = $("#scan-progress");
    p.hidden = false;
    $("#progress-bar").style.width = "100%";
    $("#status-text").textContent = t;
  }
  function hideProgress() { $("#scan-progress").hidden = true; }

  function renderStatus(res, cost) {
    $("#status-count").textContent = res.total ? `${res.total.toLocaleString()} 项` : "";
    const sz = (res.items || []).reduce((a, b) => a + (b.is_dir ? 0 : b.size), 0);
    $("#status-size").textContent = res.total ? fmtSize(sz) : "";
    $("#status-time").textContent = cost ? `${cost} ms` : "";
  }

  /* ---------------- 空状态 ---------------- */
  function showEmpty(t) {
    const el = $("#empty-state");
    $("#empty-text").textContent = t;
    el.hidden = false;
    el.style.display = "flex";
  }
  function hideEmpty() {
    const el = $("#empty-state");
    el.hidden = true;
    el.style.display = "none";
  }

  /* ---------------- 打开 / 搜索入口 ---------------- */
  function openPath(p) {
    invoke("open_file", { path: p }).catch(() => setStatus("无法打开：" + baseName(p)));
  }

  function setQuery(q) {
    state.query = q;
    doSearch();
  }
  function doSearchNow() { clearTimeout(debounceTimer); execSearch(); }

  function focusSearch() { $("#search-input").focus(); }

  /* ---------------- 事件绑定 ---------------- */
  function bindEvents() {
    // 窗口控制
    // 无边框窗口拖拽兜底：data-tauri-drag-region 依赖 start-dragging 权限，
    // 这里再绑一次 mousedown，确保按住标题栏任意空白处都能拖动窗口。
    const titlebarEl = $("#titlebar");
    if (titlebarEl) {
      titlebarEl.addEventListener("mousedown", (e) => {
        if (e.button !== 0) return;
        if (e.target.closest("button, input, textarea, select, .tb-btn")) return;
        try { win.startDragging(); } catch (_) { }
      });
    }
    $("#btn-min").addEventListener("click", () => win.minimize());
    $("#btn-max").addEventListener("click", () => win.toggleMaximize());
    $("#btn-close").addEventListener("click", () => win.close());
    $("#btn-refresh").addEventListener("click", (e) => {
      if (!state.root) return;
      const full = e.shiftKey; // Shift+点击：全量重扫兜底
      state.scanning = true;
      if (full) {
        state.indexed = 0;
        setStatus("全量重扫中…", true);
      } else {
        setStatus("正在增量刷新索引…", true);
      }
      invoke("start_scan", { root: state.root, full });
    });

    // 搜索输入
    const input = $("#search-input");
    input.addEventListener("input", () => setQuery(input.value));
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") { doSearchNow(); input.blur(); }
      if (e.key === "Escape") { if (input.value) { input.value = ""; setQuery(""); } }
    });
    $("#btn-search").addEventListener("click", () => { doSearchNow(); focusSearch(); });

    // 历史
    $("#btn-history").addEventListener("click", (e) => showHistory(e));

    // 过滤
    $("#chk-hidden").addEventListener("change", (e) => { state.include_hidden = e.target.checked; doSearch(); });
    $("#chk-fuzzy").addEventListener("change", (e) => { state.fuzzy = e.target.checked; doSearch(); });
    renderKindSeg();
    renderCatSeg();

    // 全局
    // 屏蔽 WebView2 系统默认右键菜单（返回/刷新/另存为/打印）：
    // 结果行的 contextmenu 处理器已先执行并显示自定义菜单，事件冒泡到此处
    // 再 preventDefault 只会阻止系统菜单，不影响工具自身的右键菜单。
    document.addEventListener("contextmenu", (e) => e.preventDefault());
    document.addEventListener("click", (e) => {
      if (!e.target.closest("#ctx-menu")) hideCtx();
      // 单击结果行会重新弹出快捷菜单，这里不重复关闭
      if (quickMenu && !e.target.closest(".quick-menu") && !e.target.closest(".result-row")) closeQuickMenu();
    });
    document.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") { e.preventDefault(); focusSearch(); }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "h") { e.preventDefault(); $("#btn-history").click(); }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "w") { e.preventDefault(); win.close(); }
      if (e.key === "Escape") { hideCtx(); closeQuickMenu(); }
      if (e.key === "F5") { e.preventDefault(); $("#btn-refresh").click(); }
    });

    // 侧栏统计维度切换
    $$(".stat-tab").forEach((t) => {
      t.addEventListener("click", () => {
        statDim = t.dataset.dim;
        $$(".stat-tab").forEach((x) => x.classList.toggle("active", x === t));
        renderStats();
      });
    });
  }

  function renderKindSeg() {
    const seg = $("#kind-seg");
    const opts = [["all", "全部"], ["file", "文件"], ["dir", "文件夹"]];
    seg.innerHTML = opts.map(([v, label]) =>
      `<button class="seg-opt seg-sm-opt ${state.kind === v ? "active" : ""}" data-kind="${v}">${label}</button>`
    ).join("");
    $$("#kind-seg .seg-opt").forEach((b) => {
      b.addEventListener("click", () => {
        state.kind = b.dataset.kind;
        renderKindSeg();
        doSearch();
      });
    });
  }

  function closeOnOutside(el) {
    const h = (e) => { if (!el.contains(e.target) && !e.target.closest("#btn-history")) { el.remove(); document.removeEventListener("mousedown", h); } };
    document.addEventListener("mousedown", h);
  }

  /* ---------------- 启动 ---------------- */
  init();
})();