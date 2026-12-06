(() => {
  const params = new URLSearchParams(window.location.search);
  const TOKEN = params.get("token") || "";

  const MAX_PRELOADED_IMAGES = 96;
  const DL_ICON_SVG =
    '<svg class="mdi mdi-sm" viewBox="0 0 24 24" aria-hidden="true"><path d="M5,20H19V18H5M19,9H15V3H9V9H5L12,16L19,9Z"/></svg>';
  const CHECK_ICON_SVG =
    '<svg class="mdi mdi-sm" viewBox="0 0 24 24" aria-hidden="true"><path d="M21,7L9,19L3.5,13.5L4.91,12.09L9,16.17L19.59,5.59L21,7Z"/></svg>';

  const state = {
    session: null,
    view: "series",
    sortNewestFirst: true,
    chapterFilter: "",
    chapterIdx: 0,
    pages: [],
    loadedPages: new Set(),
    pagesCache: new Map(),
    preloadedImages: new Map(),
    downloads: new Map(),
    downloadPollTimer: null,
    currentPage: 0,
    pendingStartAtEnd: false,
    mode: localStorage.getItem("dmanga.reader.mode") || "strip",
    width: Number(localStorage.getItem("dmanga.reader.width") || 840),
    gap: localStorage.getItem("dmanga.reader.gap") === "1",
    autoScroll: false,
    autoScrollRaf: null,
    readChapters: new Set(),
    observer: null,
    draggingScroll: false,
    dragOffsetY: 0,
    scrubbing: false,
  };

  const el = {
    customScrollbar: document.getElementById("customScrollbar"),
    customScrollThumb: document.getElementById("customScrollThumb"),

    seriesView: document.getElementById("seriesView"),
    readerView: document.getElementById("readerView"),
    seriesSourceBadge: document.getElementById("seriesSourceBadge"),
    btnContinueReading: document.getElementById("btnContinueReading"),
    continueLabel: document.getElementById("continueLabel"),
    seriesCover: document.getElementById("seriesCover"),
    seriesCoverPlaceholder: document.getElementById("seriesCoverPlaceholder"),
    seriesStatus: document.getElementById("seriesStatus"),
    seriesChapterCount: document.getElementById("seriesChapterCount"),
    seriesTitle: document.getElementById("seriesTitle"),
    seriesCredits: document.getElementById("seriesCredits"),
    seriesGenres: document.getElementById("seriesGenres"),
    seriesSynopsis: document.getElementById("seriesSynopsis"),
    btnReadFirst: document.getElementById("btnReadFirst"),
    btnReadLatest: document.getElementById("btnReadLatest"),
    chapterFilterMeta: document.getElementById("chapterFilterMeta"),
    chapterSearch: document.getElementById("chapterSearch"),
    btnSortChapters: document.getElementById("btnSortChapters"),
    chapterList: document.getElementById("chapterList"),

    btnBackToSeries: document.getElementById("btnBackToSeries"),
    readerMangaTitle: document.getElementById("readerMangaTitle"),
    readerChapterSubtitle: document.getElementById("readerChapterSubtitle"),
    btnPrevCh: document.getElementById("btnPrevCh"),
    chapterSelect: document.getElementById("chapterSelect"),
    btnNextCh: document.getElementById("btnNextCh"),
    readerStage: document.getElementById("readerStage"),
    readerStatus: document.getElementById("readerStatus"),
    pagesContainer: document.getElementById("pagesContainer"),
    chapterFooterNav: document.getElementById("chapterFooterNav"),
    btnFooterPrev: document.getElementById("btnFooterPrev"),
    btnFooterSeries: document.getElementById("btnFooterSeries"),
    btnFooterNext: document.getElementById("btnFooterNext"),
    scrubberRow: document.getElementById("scrubberRow"),
    scrubberStart: document.getElementById("scrubberStart"),
    scrubberEnd: document.getElementById("scrubberEnd"),
    scrubberTrack: document.getElementById("scrubberTrack"),
    scrubberBubble: document.getElementById("scrubberBubble"),
    scrubberSegments: document.getElementById("scrubberSegments"),
    pageCounter: document.getElementById("pageCounter"),
    pageRemaining: document.getElementById("pageRemaining"),
    preparingStatus: document.getElementById("preparingStatus"),
    modeSelect: document.getElementById("modeSelect"),
    widthSliderWrap: document.getElementById("widthSliderWrap"),
    widthSlider: document.getElementById("widthSlider"),
    widthValue: document.getElementById("widthValue"),
    btnGapToggle: document.getElementById("btnGapToggle"),
    btnAutoScroll: document.getElementById("btnAutoScroll"),
    btnFullscreen: document.getElementById("btnFullscreen"),
    fullscreenLabel: document.getElementById("fullscreenLabel"),
  };

  function apiUrl(path) {
    const sep = path.includes("?") ? "&" : "?";
    return `${path}${sep}token=${encodeURIComponent(TOKEN)}`;
  }

  function storageKey() {
    const title = state.session ? state.session.manga_title : "default";
    return `dmanga.readHistory.${title}`;
  }

  function loadReadHistory() {
    try {
      const raw = localStorage.getItem(storageKey());
      const arr = raw ? JSON.parse(raw) : [];
      state.readChapters = new Set(Array.isArray(arr) ? arr : []);
    } catch {
      state.readChapters = new Set();
    }
  }

  function markChapterRead(idx) {
    state.readChapters.add(idx);
    try {
      localStorage.setItem(storageKey(), JSON.stringify([...state.readChapters]));
      localStorage.setItem(`${storageKey()}.last`, String(idx));
    } catch {
      // Ignore storage quota issues.
    }
  }

  function lastReadChapterIdx() {
    try {
      const val = Number(localStorage.getItem(`${storageKey()}.last`));
      if (Number.isInteger(val) && state.session && val >= 0 && val < state.session.chapters.length) {
        return val;
      }
    } catch {
      // Ignore.
    }
    return null;
  }

  function formatDate(ms) {
    if (!ms || ms <= 0) return "";
    const d = new Date(ms);
    if (Number.isNaN(d.getTime())) return "";
    return d.toISOString().slice(0, 10);
  }

  /* ==================== Custom Edge Scrollbar ==================== */
  function updateCustomScrollbar() {
    const isFit = state.view === "reader" && state.mode !== "strip";
    const docH = document.documentElement.scrollHeight;
    const winH = window.innerHeight;
    const maxScroll = docH - winH;

    if (isFit || maxScroll <= 2) {
      el.customScrollbar.classList.add("hidden");
      return;
    }

    el.customScrollbar.classList.remove("hidden");
    const trackH = winH;
    const thumbH = Math.max(28, Math.round((winH / docH) * trackH));
    const ratio = Math.min(1, Math.max(0, window.scrollY / maxScroll));
    const top = Math.round(ratio * (trackH - thumbH));

    el.customScrollThumb.style.height = `${thumbH}px`;
    el.customScrollThumb.style.transform = `translateY(${top}px)`;
  }

  el.customScrollbar.addEventListener("mousedown", (e) => {
    e.preventDefault();
    const rect = el.customScrollbar.getBoundingClientRect();
    const thumbRect = el.customScrollThumb.getBoundingClientRect();
    const docH = document.documentElement.scrollHeight;
    const winH = window.innerHeight;
    const maxScroll = Math.max(1, docH - winH);

    if (e.target === el.customScrollThumb) {
      state.draggingScroll = true;
      state.dragOffsetY = e.clientY - thumbRect.top;
    } else {
      const clickY = e.clientY - rect.top - thumbRect.height / 2;
      const trackSpan = Math.max(1, rect.height - thumbRect.height);
      const ratio = Math.min(1, Math.max(0, clickY / trackSpan));
      window.scrollTo({ top: ratio * maxScroll, behavior: "instant" });
      state.draggingScroll = true;
      state.dragOffsetY = thumbRect.height / 2;
    }
    el.customScrollbar.classList.add("dragging");
  });

  window.addEventListener("mousemove", (e) => {
    if (!state.draggingScroll) return;
    const rect = el.customScrollbar.getBoundingClientRect();
    const thumbH = el.customScrollThumb.getBoundingClientRect().height;
    const trackSpan = Math.max(1, rect.height - thumbH);
    const ratio = Math.min(1, Math.max(0, (e.clientY - rect.top - state.dragOffsetY) / trackSpan));
    const maxScroll = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
    window.scrollTo({ top: ratio * maxScroll, behavior: "instant" });
  });

  window.addEventListener("mouseup", () => {
    if (!state.draggingScroll) return;
    state.draggingScroll = false;
    el.customScrollbar.classList.remove("dragging");
  });

  window.addEventListener("scroll", updateCustomScrollbar, { passive: true });
  window.addEventListener("resize", updateCustomScrollbar);

  /* ==================== Reader Preferences ==================== */
  function applyReaderPreferences() {
    document.documentElement.style.setProperty("--strip-width", `${state.width}px`);
    document.documentElement.style.setProperty("--strip-gap", state.gap ? "10px" : "0px");
    el.modeSelect.value = state.mode;
    el.widthSlider.value = String(state.width);
    el.widthValue.textContent = `${state.width}px`;
    el.btnGapToggle.textContent = state.gap ? "Gap: On" : "Gap: Off";
    el.btnGapToggle.classList.toggle("active", state.gap);

    const isStrip = state.mode === "strip";
    el.widthSliderWrap.classList.toggle("hidden", !isStrip);
    el.btnGapToggle.classList.toggle("hidden", !isStrip);
    el.btnAutoScroll.classList.toggle("hidden", !isStrip);
    document.body.classList.toggle("fit-screen", state.view === "reader" && !isStrip);
    updateCustomScrollbar();
  }

  function stopAutoScroll() {
    state.autoScroll = false;
    if (state.autoScrollRaf) {
      cancelAnimationFrame(state.autoScrollRaf);
      state.autoScrollRaf = null;
    }
    el.btnAutoScroll.textContent = "Auto: Off";
    el.btnAutoScroll.classList.remove("active");
  }

  function toggleAutoScroll() {
    if (state.mode !== "strip") return;
    if (state.autoScroll) {
      stopAutoScroll();
      return;
    }
    state.autoScroll = true;
    el.btnAutoScroll.textContent = "Auto: On";
    el.btnAutoScroll.classList.add("active");
    const step = () => {
      if (!state.autoScroll || state.view !== "reader") return;
      window.scrollBy(0, 1.6);
      state.autoScrollRaf = requestAnimationFrame(step);
    };
    state.autoScrollRaf = requestAnimationFrame(step);
  }

  /* ==================== Series Detail View ==================== */
  function renderSeriesDetail() {
    const s = state.session;
    if (!s) return;

    document.title = `${s.manga_title} - Dmanga`;
    el.seriesSourceBadge.textContent = s.source_name;
    el.seriesStatus.textContent = s.status || "UNKNOWN";
    el.seriesChapterCount.textContent = `${s.chapters.length} chapter(s)`;
    el.seriesTitle.textContent = s.manga_title;

    const credits = [];
    if (s.author) credits.push(`<span>Author <strong>${escapeHtml(s.author)}</strong></span>`);
    if (s.artist && s.artist !== s.author) {
      credits.push(`<span>Artist <strong>${escapeHtml(s.artist)}</strong></span>`);
    }
    el.seriesCredits.innerHTML = credits.join("");

    el.seriesGenres.innerHTML = "";
    (s.genres || []).forEach((genre) => {
      const chip = document.createElement("span");
      chip.className = "genre-chip";
      chip.textContent = genre;
      el.seriesGenres.appendChild(chip);
    });

    el.seriesSynopsis.textContent =
      s.description && s.description.trim()
        ? s.description.trim()
        : "No synopsis available.";

    if (s.has_cover) {
      let triedDirectFallback = false;
      el.seriesCover.onload = () => {
        el.seriesCover.classList.remove("hidden");
        el.seriesCoverPlaceholder.classList.add("hidden");
      };
      el.seriesCover.onerror = () => {
        if (!triedDirectFallback && s.cover_url) {
          triedDirectFallback = true;
          el.seriesCover.referrerPolicy = "no-referrer";
          el.seriesCover.src = s.cover_url;
          return;
        }
        el.seriesCover.classList.add("hidden");
        el.seriesCoverPlaceholder.classList.remove("hidden");
      };
      el.seriesCover.src = apiUrl("/api/cover");
    }

    const lastIdx = lastReadChapterIdx();
    if (lastIdx !== null) {
      el.continueLabel.textContent = `Continue (${s.chapters[lastIdx].name})`;
    } else if (s.chapters.length > 0) {
      el.continueLabel.textContent = `Start (${s.chapters[0].name})`;
    }

    renderChapterList();
    requestAnimationFrame(updateCustomScrollbar);
  }

  function getDownloadStatus(chIdx) {
    return (
      state.downloads.get(chIdx) || {
        state: "idle",
        done: 0,
        total: 0,
        failed: 0,
        error: null,
      }
    );
  }

  function hasActiveDownloads() {
    for (const status of state.downloads.values()) {
      if (status.state === "queued" || status.state === "downloading") {
        return true;
      }
    }
    return false;
  }

  function countSavedChapters() {
    let saved = 0;
    for (const status of state.downloads.values()) {
      if (status.state === "downloaded") saved++;
    }
    return saved;
  }

  function updateChapterMetaLabel(visibleCount) {
    const total = state.session ? state.session.chapters.length : 0;
    const query = state.chapterFilter.trim();
    const saved = countSavedChapters();
    const base = query ? `${visibleCount} of ${total}` : `${total} total`;
    el.chapterFilterMeta.textContent = saved > 0 ? `${base}  /  ${saved} saved` : base;
  }

  function renderDownloadControls(container, chIdx) {
    container.innerHTML = "";
    if (state.readChapters.has(chIdx)) {
      const tag = document.createElement("span");
      tag.className = "read-tag";
      tag.textContent = "Read";
      container.appendChild(tag);
    }

    if (!state.session || !state.session.downloads_enabled) {
      return;
    }

    const dl = getDownloadStatus(chIdx);
    if (dl.state === "downloaded") {
      const badge = document.createElement("span");
      badge.className = "dl-badge dl-saved";
      badge.innerHTML = `${CHECK_ICON_SVG}<span>Saved</span>`;
      container.appendChild(badge);
    } else if (dl.state === "queued") {
      const badge = document.createElement("span");
      badge.className = "dl-badge dl-active";
      badge.textContent = "Queued";
      container.appendChild(badge);
    } else if (dl.state === "downloading") {
      const badge = document.createElement("span");
      badge.className = "dl-badge dl-active";
      badge.textContent = dl.total > 0 ? `Downloading ${dl.done}/${dl.total}` : "Downloading...";
      container.appendChild(badge);
    } else if (dl.state === "failed") {
      const badge = document.createElement("span");
      badge.className = "dl-badge dl-failed";
      badge.textContent = "Failed";
      if (dl.error) badge.title = dl.error;
      container.appendChild(badge);

      const retryBtn = document.createElement("button");
      retryBtn.type = "button";
      retryBtn.className = "btn btn-dl-sm";
      retryBtn.innerHTML = `${DL_ICON_SVG}<span>Retry</span>`;
      retryBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        triggerChapterDownload(chIdx);
      });
      container.appendChild(retryBtn);
    } else {
      const dlBtn = document.createElement("button");
      dlBtn.type = "button";
      dlBtn.className = "btn btn-dl-sm";
      dlBtn.title = "Download chapter";
      dlBtn.innerHTML = `${DL_ICON_SVG}<span>Download</span>`;
      dlBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        triggerChapterDownload(chIdx);
      });
      container.appendChild(dlBtn);
    }
  }

  function refreshVisibleDownloadBadges() {
    if (state.view !== "series") return;
    const rows = el.chapterList.querySelectorAll(".chapter-row[data-ch-idx]");
    rows.forEach((row) => {
      const idx = Number(row.dataset.chIdx);
      const right = row.querySelector(".chapter-row-right");
      if (!Number.isNaN(idx) && right) {
        renderDownloadControls(right, idx);
      }
    });
    updateChapterMetaLabel(rows.length);
  }

  function startDownloadPolling() {
    if (state.downloadPollTimer !== null) return;
    state.downloadPollTimer = window.setInterval(async () => {
      try {
        const resp = await fetch(apiUrl("/api/downloads"));
        if (!resp.ok) return;
        const data = await resp.json();
        const map = data.downloads || {};
        for (const [k, v] of Object.entries(map)) {
          const idx = Number(k);
          if (!Number.isNaN(idx)) {
            const prev = state.downloads.get(idx);
            state.downloads.set(idx, v);
            // If chapter just finished downloading, invalidate remote page cache so reader uses local files.
            if (v.state === "downloaded" && (!prev || prev.state !== "downloaded")) {
              state.pagesCache.delete(idx);
            }
          }
        }
        refreshVisibleDownloadBadges();
        if (!hasActiveDownloads()) {
          stopDownloadPolling();
        }
      } catch {
        // Ignore transient poll errors.
      }
    }, 700);
  }

  function stopDownloadPolling() {
    if (state.downloadPollTimer !== null) {
      window.clearInterval(state.downloadPollTimer);
      state.downloadPollTimer = null;
    }
  }

  async function triggerChapterDownload(chIdx) {
    state.downloads.set(chIdx, {
      state: "queued",
      done: 0,
      total: 0,
      failed: 0,
      error: null,
    });
    refreshVisibleDownloadBadges();
    startDownloadPolling();

    try {
      const resp = await fetch(apiUrl(`/api/chapter/${chIdx}/download`), { method: "POST" });
      if (!resp.ok) {
        const errBody = await resp.json().catch(() => ({}));
        state.downloads.set(chIdx, {
          state: "failed",
          done: 0,
          total: 0,
          failed: 0,
          error: errBody.error || `HTTP ${resp.status}`,
        });
      } else {
        const status = await resp.json();
        state.downloads.set(chIdx, status);
      }
    } catch (err) {
      state.downloads.set(chIdx, {
        state: "failed",
        done: 0,
        total: 0,
        failed: 0,
        error: err.message,
      });
    }
    refreshVisibleDownloadBadges();
    if (!hasActiveDownloads()) {
      stopDownloadPolling();
    }
  }

  function renderChapterList() {
    const s = state.session;
    if (!s) return;

    const query = state.chapterFilter.trim().toLowerCase();
    let list = s.chapters.slice();
    if (state.sortNewestFirst) {
      list.reverse();
    }
    if (query) {
      list = list.filter((ch) => {
        const hay = `${ch.name} ${ch.chapter_number} ${ch.scanlator || ""}`.toLowerCase();
        return hay.includes(query);
      });
    }

    el.btnSortChapters.textContent = state.sortNewestFirst ? "Newest First" : "Oldest First";
    updateChapterMetaLabel(list.length);

    el.chapterList.innerHTML = "";
    if (list.length === 0) {
      const empty = document.createElement("div");
      empty.className = "chapter-empty";
      empty.textContent = "No matching chapters.";
      el.chapterList.appendChild(empty);
      requestAnimationFrame(updateCustomScrollbar);
      return;
    }

    const frag = document.createDocumentFragment();
    list.forEach((ch) => {
      const row = document.createElement("div");
      row.role = "button";
      row.tabIndex = 0;
      row.dataset.chIdx = String(ch.index);
      row.className = "chapter-row" + (state.readChapters.has(ch.index) ? " is-read" : "");
      row.addEventListener("click", () => navigateToReader(ch.index));
      row.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          navigateToReader(ch.index);
        }
      });

      const main = document.createElement("div");
      main.className = "chapter-row-main";

      const title = document.createElement("span");
      title.className = "chapter-row-title";
      title.textContent = ch.name;
      main.appendChild(title);

      const subParts = [];
      if (ch.scanlator) subParts.push(ch.scanlator);
      const dateStr = formatDate(ch.date_upload);
      if (dateStr) subParts.push(dateStr);
      if (subParts.length > 0) {
        const sub = document.createElement("div");
        sub.className = "chapter-row-sub";
        sub.textContent = subParts.join("  /  ");
        main.appendChild(sub);
      }

      const right = document.createElement("div");
      right.className = "chapter-row-right";
      renderDownloadControls(right, ch.index);

      row.appendChild(main);
      row.appendChild(right);
      frag.appendChild(row);
    });
    el.chapterList.appendChild(frag);
    requestAnimationFrame(updateCustomScrollbar);
  }

  /* ==================== Chapter Reader View ==================== */
  function populateChapterSelect() {
    el.chapterSelect.innerHTML = "";
    state.session.chapters.forEach((ch) => {
      const opt = document.createElement("option");
      opt.value = String(ch.index);
      opt.textContent = ch.name;
      el.chapterSelect.appendChild(opt);
    });
  }

  function preloadImageUrl(url, onLoaded) {
    const existing = state.preloadedImages.get(url);
    if (existing) {
      if (existing.complete && existing.naturalWidth > 0) {
        if (onLoaded) onLoaded();
      } else if (onLoaded) {
        existing.addEventListener("load", onLoaded, { once: true });
      }
      return;
    }

    if (state.preloadedImages.size >= MAX_PRELOADED_IMAGES) {
      const oldestKey = state.preloadedImages.keys().next().value;
      if (oldestKey !== undefined) {
        state.preloadedImages.delete(oldestKey);
      }
    }

    const img = new Image();
    img.decoding = "async";
    if (onLoaded) {
      img.addEventListener("load", onLoaded, { once: true });
    }
    state.preloadedImages.set(url, img);
    img.src = url;
  }

  function preloadCurrentChapterAhead(chIdx) {
    if (state.chapterIdx !== chIdx || state.pages.length === 0) return;
    const total = state.pages.length;
    const start = Math.max(0, state.currentPage);
    const lookahead = state.mode === "strip" ? 8 : 10;
    const end = Math.min(total, start + lookahead);

    for (let i = start; i < end; i++) {
      const p = state.pages[i];
      if (!p) continue;
      preloadImageUrl(p.url, () => {
        if (state.chapterIdx !== chIdx) return;
        state.loadedPages.add(i);
        updatePreparingStatus();
      });
    }
  }

  async function fetchChapterPagesData(idx) {
    if (state.pagesCache.has(idx)) {
      return state.pagesCache.get(idx);
    }
    const resp = await fetch(apiUrl(`/api/chapter/${idx}/pages`));
    if (!resp.ok) {
      const errBody = await resp.json().catch(() => ({}));
      throw new Error(errBody.error || `HTTP ${resp.status}`);
    }
    const data = await resp.json();
    state.pagesCache.set(idx, data);
    return data;
  }

  async function prefetchUpcomingChapters(baseIdx) {
    const s = state.session;
    if (!s) return;

    // Warm next two chapters in order: page metadata into client cache + initial images into browser cache.
    const targets = [
      { idx: baseIdx + 1, imageCount: 8 },
      { idx: baseIdx + 2, imageCount: 4 },
    ];

    for (const target of targets) {
      if (target.idx >= s.chapters.length) break;
      if (state.chapterIdx !== baseIdx || state.view !== "reader") return;
      try {
        const data = await fetchChapterPagesData(target.idx);
        const pages = data.pages || [];
        const limit = Math.min(pages.length, target.imageCount);
        for (let i = 0; i < limit; i++) {
          if (state.chapterIdx !== baseIdx || state.view !== "reader") return;
          preloadImageUrl(pages[i].url);
        }
      } catch {
        // Ignore background prefetch errors.
      }
    }
  }

  async function loadChapter(idx) {
    const s = state.session;
    if (!s || idx < 0 || idx >= s.chapters.length) return;

    stopAutoScroll();
    state.chapterIdx = idx;
    state.currentPage = 0;
    state.pages = [];
    state.loadedPages = new Set();
    markChapterRead(idx);

    const ch = s.chapters[idx];
    document.title = `${ch.name} - ${s.manga_title} - Dmanga`;
    el.readerMangaTitle.textContent = s.manga_title;
    el.readerChapterSubtitle.textContent = `${ch.name}  /  ${s.source_name}`;
    el.chapterSelect.value = String(idx);

    const hasPrev = idx > 0;
    const hasNext = idx + 1 < s.chapters.length;
    el.btnPrevCh.disabled = !hasPrev;
    el.btnNextCh.disabled = !hasNext;
    el.btnFooterPrev.disabled = !hasPrev;
    el.btnFooterNext.disabled = !hasNext;

    const alreadyWarm = state.pagesCache.has(idx);
    el.pagesContainer.innerHTML = "";
    el.chapterFooterNav.classList.add("hidden");
    if (!alreadyWarm) {
      el.readerStatus.classList.remove("hidden");
      el.readerStatus.textContent = `Loading ${ch.name}...`;
    }
    updatePageCounter();
    window.scrollTo({ top: 0, behavior: "instant" });

    try {
      const data = await fetchChapterPagesData(idx);
      if (state.chapterIdx !== idx) return;
      state.pages = data.pages || [];

      if (state.pages.length === 0) {
        state.pendingStartAtEnd = false;
        el.readerStatus.classList.remove("hidden");
        el.readerStatus.textContent = "No pages returned for this chapter.";
        return;
      }

      if (state.pendingStartAtEnd) {
        state.pendingStartAtEnd = false;
        if (state.mode === "double") {
          const remainder = state.pages.length % 2;
          state.currentPage = Math.max(0, state.pages.length - (remainder === 0 ? 2 : 1));
        } else {
          state.currentPage = state.pages.length - 1;
        }
      }

      // Seed loadedPages with any images already decoded by prior prefetch.
      state.pages.forEach((p, i) => {
        const cachedImg = state.preloadedImages.get(p.url);
        if (cachedImg && cachedImg.complete && cachedImg.naturalWidth > 0) {
          state.loadedPages.add(i);
        }
      });

      el.readerStatus.classList.add("hidden");
      buildScrubberSegments();
      updatePreparingStatus();
      renderPages();

      // Immediately warm remaining pages of current chapter + next chapters in background.
      preloadCurrentChapterAhead(idx);
      prefetchUpcomingChapters(idx);
    } catch (err) {
      if (state.chapterIdx !== idx) return;
      el.readerStatus.classList.remove("hidden");
      el.readerStatus.textContent = `Failed to load chapter: ${err.message}`;
    }
  }

  function renderPages() {
    if (state.observer) {
      state.observer.disconnect();
      state.observer = null;
    }

    applyReaderPreferences();
    el.pagesContainer.innerHTML = "";
    el.pagesContainer.className = `pages-container mode-${state.mode}`;

    if (state.mode === "strip") {
      state.pages.forEach((p, idx) => {
        el.pagesContainer.appendChild(createPageSlot(p, idx));
      });
      el.chapterFooterNav.classList.remove("hidden");
      attachStripObserver();
      updatePageCounter();
    } else if (state.mode === "single") {
      el.chapterFooterNav.classList.add("hidden");
      const clamped = Math.max(0, Math.min(state.currentPage, state.pages.length - 1));
      state.currentPage = clamped;
      el.pagesContainer.appendChild(createPageSlot(state.pages[clamped], clamped));
      updatePageCounter();
    } else {
      el.chapterFooterNav.classList.add("hidden");
      const clamped = Math.max(0, Math.min(state.currentPage, state.pages.length - 1));
      state.currentPage = clamped;
      el.pagesContainer.appendChild(createPageSlot(state.pages[clamped], clamped));
      if (clamped + 1 < state.pages.length) {
        el.pagesContainer.appendChild(createPageSlot(state.pages[clamped + 1], clamped + 1));
      }
      updatePageCounter();
    }

    requestAnimationFrame(updateCustomScrollbar);
  }

  function updatePreparingStatus() {
    const total = state.pages.length;
    const loaded = state.loadedPages.size;
    if (total === 0 || loaded >= total) {
      el.preparingStatus.classList.add("hidden");
      return;
    }
    el.preparingStatus.textContent = `Preparing Image ${loaded}/${total}`;
    el.preparingStatus.classList.remove("hidden");
  }

  function createPageSlot(page, idx) {
    const total = state.pages.length;
    const slot = document.createElement("div");
    slot.className = "page-slot";
    slot.dataset.index = String(idx);

    const skeleton = document.createElement("div");
    skeleton.className = "page-skeleton";
    const skText = document.createElement("span");
    skText.textContent = `Preparing Image ${idx + 1}/${total}`;
    const skBar = document.createElement("div");
    skBar.className = "skeleton-bar";
    skeleton.appendChild(skText);
    skeleton.appendChild(skBar);
    slot.appendChild(skeleton);

    const markLoaded = () => {
      state.loadedPages.add(idx);
      skeleton.remove();
      slot.classList.add("loaded");
      updatePreparingStatus();
      updateCustomScrollbar();
    };

    const img = document.createElement("img");
    img.loading = state.mode === "strip" && idx >= 6 ? "lazy" : "eager";
    img.decoding = "async";
    img.alt = `Page ${idx + 1}`;
    img.src = page.url;
    img.onload = markLoaded;
    if (img.complete && img.naturalWidth > 0) {
      markLoaded();
    }
    img.onerror = () => {
      skeleton.remove();
      slot.innerHTML = "";
      const err = document.createElement("div");
      err.className = "page-error";
      err.textContent = `Failed to load page ${idx + 1}. Click to retry.`;
      err.style.cursor = "pointer";
      err.addEventListener("click", () => {
        slot.innerHTML = "";
        slot.appendChild(skeleton);
        const retryImg = img.cloneNode();
        retryImg.src = `${page.url}&retry=${Date.now()}`;
        retryImg.onload = markLoaded;
        slot.appendChild(retryImg);
      });
      slot.appendChild(err);
    };

    slot.appendChild(img);
    return slot;
  }

  function attachStripObserver() {
    state.observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            const idx = Number(entry.target.dataset.index);
            if (!Number.isNaN(idx)) {
              state.currentPage = idx;
              updatePageCounter();
              preloadCurrentChapterAhead(state.chapterIdx);
            }
          }
        }
      },
      { rootMargin: "-35% 0px -35% 0px", threshold: 0.01 }
    );
    el.pagesContainer.querySelectorAll(".page-slot").forEach((slot) => {
      state.observer.observe(slot);
    });
  }

  function buildScrubberSegments() {
    const total = state.pages.length;
    el.scrubberSegments.innerHTML = "";
    if (total === 0) {
      el.scrubberRow.classList.add("hidden");
      return;
    }
    el.scrubberRow.classList.remove("hidden");
    el.scrubberStart.textContent = "1";
    el.scrubberEnd.textContent = String(total);

    const frag = document.createDocumentFragment();
    for (let i = 0; i < total; i++) {
      const seg = document.createElement("div");
      seg.className = "scrubber-seg";
      seg.dataset.index = String(i);
      frag.appendChild(seg);
    }
    el.scrubberSegments.appendChild(frag);
  }

  function updateScrubberHighlights() {
    const total = state.pages.length;
    if (total === 0) return;
    const endIdx =
      state.mode === "double"
        ? Math.min(total - 1, state.currentPage + 1)
        : state.currentPage;
    const segs = el.scrubberSegments.children;
    for (let i = 0; i < segs.length; i++) {
      const seg = segs[i];
      const isCurrent = i >= state.currentPage && i <= endIdx;
      const isPassed = i < state.currentPage;
      seg.classList.toggle("is-current", isCurrent);
      seg.classList.toggle("is-passed", isPassed);
    }
  }

  function scrubberIndexFromClientX(clientX) {
    const rect = el.scrubberTrack.getBoundingClientRect();
    if (rect.width <= 0 || state.pages.length === 0) return 0;
    const ratio = Math.min(0.9999, Math.max(0, (clientX - rect.left) / rect.width));
    return Math.floor(ratio * state.pages.length);
  }

  function showScrubberBubble(idx) {
    const total = state.pages.length;
    if (total === 0) return;
    const pct = ((idx + 0.5) / total) * 100;
    el.scrubberBubble.textContent = String(idx + 1);
    el.scrubberBubble.style.left = `${pct}%`;
    el.scrubberBubble.classList.remove("hidden");
  }

  function jumpToPage(idx) {
    const total = state.pages.length;
    if (total === 0) return;
    const clamped = Math.max(0, Math.min(idx, total - 1));
    state.currentPage = clamped;
    if (state.mode === "strip") {
      const target = el.pagesContainer.querySelector(`.page-slot[data-index="${clamped}"]`);
      if (target) {
        target.scrollIntoView({ behavior: "instant", block: "start" });
      }
      updatePageCounter();
    } else {
      renderPages();
    }
    preloadCurrentChapterAhead(state.chapterIdx);
  }

  function updatePageCounter() {
    const total = state.pages.length;
    if (total === 0) {
      el.pageCounter.textContent = "Page 0 / 0";
      el.pageRemaining.textContent = "0 left";
      el.scrubberRow.classList.add("hidden");
      return;
    }

    const shownEnd =
      state.mode === "double"
        ? Math.min(total, state.currentPage + 2)
        : Math.min(total, state.currentPage + 1);
    const remaining = Math.max(0, total - shownEnd);

    if (state.mode === "double" && state.currentPage + 1 < total) {
      el.pageCounter.textContent = `Page ${state.currentPage + 1}-${shownEnd} / ${total}`;
    } else {
      el.pageCounter.textContent = `Page ${shownEnd} / ${total}`;
    }
    el.pageRemaining.textContent = remaining === 0 ? "Last page" : `${remaining} left`;
    updateScrubberHighlights();
  }

  function stepPage(delta) {
    if (state.mode === "strip") {
      window.scrollBy({ top: delta * window.innerHeight * 0.85, behavior: "smooth" });
      return;
    }
    const step = state.mode === "double" ? 2 : 1;
    const next = state.currentPage + delta * step;
    if (next < 0) {
      if (state.chapterIdx > 0) {
        state.pendingStartAtEnd = true;
        navigateToReader(state.chapterIdx - 1);
      }
      return;
    }
    if (next >= state.pages.length) {
      if (state.chapterIdx + 1 < state.session.chapters.length) {
        navigateToReader(state.chapterIdx + 1);
      }
      return;
    }
    state.currentPage = next;
    renderPages();
    preloadCurrentChapterAhead(state.chapterIdx);
  }

  /* ==================== Routing ==================== */
  function showSeriesView() {
    stopAutoScroll();
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    }
    document.body.classList.remove("hud-hidden", "fit-screen");
    state.view = "series";
    el.readerView.classList.add("hidden");
    el.seriesView.classList.remove("hidden");
    renderSeriesDetail();
    window.scrollTo({ top: 0, behavior: "instant" });
    requestAnimationFrame(updateCustomScrollbar);
  }

  function showReaderView(chIdx) {
    state.view = "reader";
    el.seriesView.classList.add("hidden");
    el.readerView.classList.remove("hidden");
    applyReaderPreferences();
    loadChapter(chIdx);
  }

  function navigateToSeries() {
    window.location.hash = "#/series";
  }

  function navigateToReader(chIdx) {
    window.location.hash = `#/read/${chIdx}`;
  }

  function handleRoute() {
    if (!state.session) return;
    const hash = window.location.hash;
    const readMatch = hash.match(/^#\/read\/(\d+)$/);
    if (readMatch) {
      const idx = Number(readMatch[1]);
      if (idx >= 0 && idx < state.session.chapters.length) {
        showReaderView(idx);
        return;
      }
    }
    showSeriesView();
  }

  function escapeHtml(str) {
    return str
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;");
  }

  /* ==================== Event Bindings ==================== */
  el.btnContinueReading.addEventListener("click", () => {
    const lastIdx = lastReadChapterIdx();
    navigateToReader(lastIdx !== null ? lastIdx : 0);
  });
  el.btnReadFirst.addEventListener("click", () => navigateToReader(0));
  el.btnReadLatest.addEventListener("click", () => {
    if (state.session && state.session.chapters.length > 0) {
      navigateToReader(state.session.chapters.length - 1);
    }
  });
  el.chapterSearch.addEventListener("input", (e) => {
    state.chapterFilter = e.target.value;
    renderChapterList();
  });
  el.btnSortChapters.addEventListener("click", () => {
    state.sortNewestFirst = !state.sortNewestFirst;
    renderChapterList();
  });

  el.scrubberTrack.addEventListener("mousemove", (e) => {
    if (state.pages.length === 0) return;
    const idx = scrubberIndexFromClientX(e.clientX);
    showScrubberBubble(idx);
    if (state.scrubbing) {
      jumpToPage(idx);
    }
  });

  el.scrubberTrack.addEventListener("mouseleave", () => {
    if (!state.scrubbing) {
      el.scrubberBubble.classList.add("hidden");
    }
  });

  el.scrubberTrack.addEventListener("mousedown", (e) => {
    if (state.pages.length === 0) return;
    e.preventDefault();
    state.scrubbing = true;
    const idx = scrubberIndexFromClientX(e.clientX);
    showScrubberBubble(idx);
    jumpToPage(idx);
  });

  window.addEventListener("mousemove", (e) => {
    if (!state.scrubbing) return;
    const idx = scrubberIndexFromClientX(e.clientX);
    showScrubberBubble(idx);
    jumpToPage(idx);
  });

  window.addEventListener("mouseup", () => {
    if (!state.scrubbing) return;
    state.scrubbing = false;
    el.scrubberBubble.classList.add("hidden");
  });

  el.btnBackToSeries.addEventListener("click", navigateToSeries);
  el.btnFooterSeries.addEventListener("click", navigateToSeries);
  el.btnPrevCh.addEventListener("click", () => navigateToReader(state.chapterIdx - 1));
  el.btnNextCh.addEventListener("click", () => navigateToReader(state.chapterIdx + 1));
  el.btnFooterPrev.addEventListener("click", () => navigateToReader(state.chapterIdx - 1));
  el.btnFooterNext.addEventListener("click", () => navigateToReader(state.chapterIdx + 1));
  el.chapterSelect.addEventListener("change", (e) => navigateToReader(Number(e.target.value)));

  el.modeSelect.addEventListener("change", (e) => {
    state.mode = e.target.value;
    localStorage.setItem("dmanga.reader.mode", state.mode);
    stopAutoScroll();
    renderPages();
  });
  el.widthSlider.addEventListener("input", (e) => {
    state.width = Number(e.target.value);
    localStorage.setItem("dmanga.reader.width", String(state.width));
    applyReaderPreferences();
  });
  el.btnGapToggle.addEventListener("click", () => {
    state.gap = !state.gap;
    localStorage.setItem("dmanga.reader.gap", state.gap ? "1" : "0");
    applyReaderPreferences();
  });
  el.btnAutoScroll.addEventListener("click", toggleAutoScroll);

  function toggleFullscreen() {
    if (!document.fullscreenElement) {
      document.documentElement.requestFullscreen().catch(() => {});
    } else {
      document.exitFullscreen().catch(() => {});
    }
  }

  function syncFullscreenButton() {
    const active = Boolean(document.fullscreenElement);
    el.btnFullscreen.classList.toggle("active", active);
    if (el.fullscreenLabel) {
      el.fullscreenLabel.textContent = active ? "Exit (F)" : "Full (F)";
    }
    requestAnimationFrame(updateCustomScrollbar);
  }

  el.btnFullscreen.addEventListener("click", toggleFullscreen);
  document.addEventListener("fullscreenchange", syncFullscreenButton);

  el.pagesContainer.addEventListener("click", (e) => {
    if (e.target.closest(".page-error")) return;
    document.body.classList.toggle("hud-hidden");
  });

  window.addEventListener("keydown", (e) => {
    if (e.target && ["INPUT", "SELECT", "TEXTAREA"].includes(e.target.tagName)) return;
    if (state.view !== "reader") return;
    switch (e.key) {
      case "ArrowRight":
      case "d":
      case "D":
        stepPage(1);
        break;
      case "ArrowLeft":
      case "a":
      case "A":
        stepPage(-1);
        break;
      case "[":
        if (state.chapterIdx > 0) navigateToReader(state.chapterIdx - 1);
        break;
      case "]":
        if (state.chapterIdx + 1 < state.session.chapters.length) {
          navigateToReader(state.chapterIdx + 1);
        }
        break;
      case "h":
      case "H":
        document.body.classList.toggle("hud-hidden");
        break;
      case "s":
      case "S":
        toggleAutoScroll();
        break;
      case "f":
      case "F":
        e.preventDefault();
        toggleFullscreen();
        break;
      case "Escape":
        navigateToSeries();
        break;
    }
  });

  window.addEventListener("hashchange", handleRoute);

  /* ==================== Boot ==================== */
  async function boot() {
    applyReaderPreferences();
    try {
      const resp = await fetch(apiUrl("/api/session"));
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      state.session = await resp.json();
      state.downloads.clear();
      (state.session.chapters || []).forEach((ch) => {
        if (ch.download && ch.download.state && ch.download.state !== "idle") {
          state.downloads.set(ch.index, ch.download);
        }
      });
      if (hasActiveDownloads()) {
        startDownloadPolling();
      }
      loadReadHistory();
      populateChapterSelect();

      if (!window.location.hash) {
        if (state.session.start_in_reader) {
          window.location.replace(`#/read/${state.session.initial_chapter_idx}`);
        } else {
          window.location.replace("#/series");
        }
      }
      handleRoute();
    } catch (err) {
      el.seriesView.classList.remove("hidden");
      el.seriesTitle.textContent = "Failed to load session";
      el.seriesSynopsis.textContent = err.message;
    }
  }

  boot();
})();
