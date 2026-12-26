(() => {
  'use strict';

  const STORE_LABELS = Object.freeze({
    steam: 'Steam',
    epic: 'Epic Games',
    gog: 'GOG',
    itch: 'itch.io',
    ea: 'EA App',
    ubisoft: 'Ubisoft Connect',
    battlenet: 'Battle.net',
    xbox: 'Xbox',
    lutris: 'Lutris',
    local: 'Local',
  });

  const FILTERS = Object.freeze([
    { id: 'all', label: 'All games' },
    { id: 'steam', label: 'Steam' },
    { id: 'epic', label: 'Epic Games' },
    { id: 'gog', label: 'GOG' },
    { id: 'itch', label: 'itch.io' },
    { id: 'ea', label: 'EA App' },
    { id: 'ubisoft', label: 'Ubisoft Connect' },
    { id: 'battlenet', label: 'Battle.net' },
    { id: 'xbox', label: 'Xbox' },
    { id: 'lutris', label: 'Lutris' },
    { id: 'local', label: 'Local' },
  ]);

  const LAUNCHER_NAMES = 'Steam, Epic Games, GOG, itch.io, EA App, Ubisoft Connect, Battle.net, Xbox and Lutris';

  const STATS_INTERVAL = 5000;
  const TOAST_MS = 5200;
  const REQUEST_TIMEOUT = 15000;
  const STATS_TIMEOUT = 8000;
  const LAUNCH_FOCUS_CODES = new Set([
    'missing_executable',
    'not_executable',
    'proton_missing',
    'install_missing',
  ]);
  const GENERIC_TITLE_WORDS = new Set([
    'test',
    'game',
    'games',
    'the',
    'of',
    'a',
    'an',
    'and',
    'demo',
  ]);
  const TOAST_ICONS = {
    success: 'i-check',
    error: 'i-warning',
    info: 'i-info',
  };

  const state = {
    loaded: false,
    loading: true,
    loadError: null,
    games: [],
    roots: [],
    running: new Map(),
    importedAt: null,
    warnings: [],
    hiddenCount: 0,
    customRoots: [],
    version: 'v1.0.0',
    platform: '',
    supportedStores: [],
    filter: 'all',
    sort: 'name-asc',
    query: '',
    launching: new Set(),
    stats: null,
    statsLoaded: false,
    statsTimer: null,
    reloadTimer: null,
    statsReloadPending: false,
    toastTimer: null,
    banner: null,
    import: {
      status: 'idle',
      mode: 'scan',
      result: null,
      preview: null,
      selected: null,
      error: null,
      folderError: '',
      adding: false,
      restoring: false,
      scanning: false,
    },
    game: {
      id: null,
      overrideError: '',
      overrideSuccess: '',
      overrideBusy: false,
      inputDirty: false,
      confirmRemove: false,
      removing: false,
      removeError: '',
    },
  };

  let importTrigger = null;
  let gameTrigger = null;

  const $ = (id) => document.getElementById(id);

  const els = {
    appBanner: $('app-banner'),
    appBannerText: $('app-banner-text'),
    bannerDismiss: $('banner-dismiss'),
    searchInput: $('search-input'),
    engineChip: $('engine-chip'),
    engineChipText: $('engine-chip-text'),
    filterRail: $('filter-rail'),
    filterMobile: $('filter-mobile'),
    sourceCount: $('source-count'),
    sourceList: $('source-list'),
    railVersion: $('rail-version'),
    footerVersion: $('footer-version'),
    statRss: $('stat-rss'),
    statRssSub: $('stat-rss-sub'),
    statCpu: $('stat-cpu'),
    statUptime: $('stat-uptime'),
    statGames: $('stat-games'),
    statLibraries: $('stat-libraries'),
    libraryCount: $('library-count'),
    sortSelect: $('sort-select'),
    libraryWarnings: $('library-warnings'),
    libraryRegion: $('library-region'),
    loadingState: $('loading-state'),
    stateError: $('state-error'),
    stateErrorText: $('state-error-text'),
    stateRetryButton: $('state-retry-button'),
    emptyState: $('empty-state'),
    emptyTitle: $('empty-title'),
    emptyCopy: $('empty-copy'),
    emptyImportButton: $('empty-import-button'),
    emptyAddButton: $('empty-add-button'),
    noResults: $('no-results'),
    noResultsCopy: $('no-results-copy'),
    clearFiltersButton: $('clear-filters-button'),
    gameGrid: $('game-grid'),
    importDialog: $('import-dialog'),
    importCloseButton: $('import-close-button'),
    importDoneButton: $('import-done-button'),
    importResult: $('import-result'),
    folderForm: $('folder-form'),
    folderInput: $('folder-input'),
    folderError: $('folder-error'),
    addFolderButton: $('add-folder-button'),
    gameDialog: $('game-dialog'),
    gameDialogTitle: $('game-dialog-title'),
    gameCloseButton: $('game-close-button'),
    gameDoneButton: $('game-done-button'),
    gameDetailStore: $('game-detail-store'),
    gameDetailInstall: $('game-detail-install'),
    gameDetailExe: $('game-detail-exe'),
    gameDetailMode: $('game-detail-mode'),
    gameDetailSize: $('game-detail-size'),
    gameDetailStatus: $('game-detail-status'),
    gameLaunchButton: $('game-launch-button'),
    gameLaunchLabel: $('game-launch-label'),
    gameLaunchNote: $('game-launch-note'),
    overrideForm: $('override-form'),
    overrideInput: $('override-input'),
    overrideButton: $('override-button'),
    overrideError: $('override-error'),
    overrideSuccess: $('override-success'),
    removeButton: $('remove-button'),
    removeConfirm: $('remove-confirm'),
    removeConfirmTitle: $('remove-confirm-title'),
    removeKeepButton: $('remove-keep-button'),
    removeConfirmButton: $('remove-confirm-button'),
    removeError: $('remove-error'),
    gameFootNote: $('game-foot-note'),
    toast: $('toast'),
    toastIcon: $('toast-icon'),
    toastText: $('toast-text'),
  };

  function escapeHtml(value) {
    return String(value ?? '').replace(/[&<>"']/g, (ch) => {
      switch (ch) {
        case '&': return '&amp;';
        case '<': return '&lt;';
        case '>': return '&gt;';
        case '"': return '&quot;';
        default: return '&#39;';
      }
    });
  }

  function icon(name, extraClass = '') {
    const cls = extraClass ? `icon ${extraClass}` : 'icon';
    return `<svg class="${cls}" aria-hidden="true"><use href="#${name}"></use></svg>`;
  }

  function storeLabel(store) {
    return STORE_LABELS[store] || 'Local';
  }

  function storeKey(store) {
    return Object.prototype.hasOwnProperty.call(STORE_LABELS, store) ? store : 'local';
  }

  function plural(count, one, many) {
    return `${count} ${count === 1 ? one : many}`;
  }

  function formatSize(bytes) {
    const n = Number(bytes);
    if (!Number.isFinite(n) || n <= 0) return 'Size unknown';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let value = n;
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
      value /= 1024;
      unit += 1;
    }
    const digits = unit <= 1 ? 0 : 1;
    return `${value.toFixed(digits)} ${units[unit]}`;
  }

  function formatRss(bytes) {
    const n = Number(bytes);
    if (!Number.isFinite(n) || n <= 0) return '—';
    const mb = n / (1024 * 1024);
    if (mb >= 1) return `${mb.toFixed(1)} MB`;
    return `${Math.max(1, Math.round(n / 1024))} KB`;
  }

  function formatCpu(seconds) {
    const n = Number(seconds);
    if (seconds === null || seconds === undefined || !Number.isFinite(n)) return '—';
    return `${n.toFixed(2)} s`;
  }

  function formatUptime(seconds) {
    const n = Number(seconds);
    if (!Number.isFinite(n)) return '—';
    const total = Math.max(0, Math.floor(n));
    if (total < 60) return `${total}s`;
    const minutes = Math.floor(total / 60);
    const secs = total % 60;
    if (minutes < 60) return `${minutes}m ${String(secs).padStart(2, '0')}s`;
    const hours = Math.floor(minutes / 60);
    const mins = minutes % 60;
    return `${hours}h ${String(mins).padStart(2, '0')}m`;
  }

  function monogram(title) {
    const words = String(title || '').split(/[^\p{L}\p{N}]+/u).filter(Boolean);
    if (!words.length) return '?';
    const significant = words.filter((word) => !GENERIC_TITLE_WORDS.has(word.toLowerCase()));
    const pick = (significant.length ? significant : words).slice(0, 2);
    return pick.map((word) => Array.from(word)[0].toUpperCase()).join('');
  }

  async function api(path, options = {}) {
    const { method = 'GET', body, timeout = REQUEST_TIMEOUT } = options;
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeout);
    try {
      const init = {
        method,
        signal: controller.signal,
        cache: 'no-store',
        headers: { Accept: 'application/json' },
      };
      if (body !== undefined) {
        init.headers['Content-Type'] = 'application/json';
        init.body = JSON.stringify(body);
      }
      let response;
      try {
        response = await fetch(path, init);
      } catch (cause) {
        const aborted = cause && cause.name === 'AbortError';
        const err = new Error(
          aborted
            ? 'The local engine took too long to answer. Try again.'
            : 'The local engine could not be reached. Check that Ruster is still running, then try again.'
        );
        err.code = aborted ? 'timeout' : 'network';
        throw err;
      }
      const raw = await response.text();
      let data = null;
      if (raw) {
        try {
          data = JSON.parse(raw);
        } catch {
          data = null;
        }
      }
      if (!response.ok || (data && data.ok === false)) {
        const contentType = response.headers.get('content-type') || '';
        if (!data && contentType.includes('text/html')) {
          const err = new Error(
            'This is a preview of the interface only. The Ruster engine runs on your computer — install Ruster, launch it there, and the dashboard opens automatically.'
          );
          err.code = 'static_preview';
          err.status = response.status;
          throw err;
        }
        const info = data && data.error ? data.error : {};
        const err = new Error(info.message || `The engine answered with an error (${response.status}).`);
        err.code = info.code || 'http_error';
        err.status = response.status;
        throw err;
      }
      if (data === null) {
        const err = new Error('The engine sent an answer Ruster could not read. Try again.');
        err.code = 'bad_response';
        throw err;
      }
      return data;
    } finally {
      clearTimeout(timer);
    }
  }

  function setEngineChip(online) {
    if (els.engineChip) els.engineChip.classList.toggle('is-offline', !online);
    if (els.engineChipText) els.engineChipText.textContent = online ? 'Engine ready' : 'Engine offline';
  }

  function applyState(data) {
    state.games = Array.isArray(data.games) ? data.games : [];
    state.roots = Array.isArray(data.roots) ? data.roots : [];
    state.running = new Map();
    if (Array.isArray(data.running)) {
      for (const run of data.running) {
        if (run && run.game_id) state.running.set(run.game_id, run);
      }
    }
    state.importedAt = data.imported_at ?? null;
    state.warnings = Array.isArray(data.warnings) ? data.warnings : [];
    state.hiddenCount = Number(data.hidden_count) || 0;
    state.customRoots = Array.isArray(data.custom_roots) ? data.custom_roots : [];
    if (typeof data.version === 'string' && data.version) {
      state.version = data.version.startsWith('v') ? data.version : `v${data.version}`;
    }
    if (typeof data.platform === 'string') state.platform = data.platform;
    if (Array.isArray(data.supported_stores)) state.supportedStores = data.supported_stores;
    if (!FILTERS.some((filter) => filter.id === state.filter)) state.filter = 'all';
  }

  function applyImportData(data) {
    if (Array.isArray(data.games)) state.games = data.games;
    if (Array.isArray(data.roots)) state.roots = data.roots;
    if (data.imported_at !== undefined) state.importedAt = data.imported_at;
    state.warnings = Array.isArray(data.warnings) ? data.warnings : [];
    if (typeof data.hidden === 'number') state.hiddenCount = data.hidden;
    state.loaded = true;
    state.loading = false;
    state.loadError = null;
  }

  async function loadState({ silent = false } = {}) {
    if (!silent) {
      state.loading = true;
      state.loadError = null;
      renderLibrary();
      renderStats();
    }
    if (els.libraryRegion) els.libraryRegion.setAttribute('aria-busy', 'true');
    try {
      const data = await api('/api/state');
      applyState(data);
      state.loaded = true;
      state.loadError = null;
      setEngineChip(true);
      renderAll();
      startStats();
      refreshStats();
    } catch (err) {
      if (!silent || !state.loaded) {
        state.loading = false;
        state.loadError = err.message || 'The local engine did not answer. Check that Ruster is still running, then try again.';
        setEngineChip(false);
        renderLibrary();
        renderStats();
      }
    } finally {
      state.loading = false;
      if (els.libraryRegion) els.libraryRegion.setAttribute('aria-busy', 'false');
    }
  }

  function startStats() {
    stopStats();
    state.statsTimer = setInterval(() => {
      if (document.visibilityState === 'visible') refreshStats();
    }, STATS_INTERVAL);
  }

  function stopStats() {
    if (state.statsTimer !== null) {
      clearInterval(state.statsTimer);
      state.statsTimer = null;
    }
  }

  function scheduleStateReload() {
    if (state.reloadTimer !== null) return;
    state.reloadTimer = setTimeout(() => {
      state.reloadTimer = null;
      loadState({ silent: true });
    }, 350);
  }

  async function refreshStats() {
    try {
      const stats = await api('/api/stats', { timeout: STATS_TIMEOUT });
      state.stats = stats;
      state.statsLoaded = true;
      renderStats();
      if (
        typeof stats.running_count === 'number' &&
        stats.running_count !== state.running.size &&
        !state.statsReloadPending
      ) {
        state.statsReloadPending = true;
        scheduleStateReload();
        setTimeout(() => {
          state.statsReloadPending = false;
        }, 1200);
      }
    } catch {
      // Keep the last measured numbers; the next poll will retry.
    }
  }

  function renderStats() {
    const stats = state.stats;
    const hasRss = stats && stats.rss_bytes !== null && stats.rss_bytes !== undefined;
    if (els.statRss) els.statRss.textContent = hasRss ? formatRss(stats.rss_bytes) : '—';
    if (els.statRssSub) {
      if (hasRss) els.statRssSub.textContent = 'Resident memory of the engine process';
      else if (state.statsLoaded) els.statRssSub.textContent = 'Not available on this platform';
      else els.statRssSub.textContent = 'Checking engine footprint…';
    }
    if (els.statCpu) els.statCpu.textContent = stats ? formatCpu(stats.cpu_seconds) : '—';
    if (els.statUptime) els.statUptime.textContent = stats ? formatUptime(stats.uptime_seconds) : '—';
    if (els.statGames) els.statGames.textContent = state.loaded ? String(state.games.length) : '—';
    if (els.statLibraries) els.statLibraries.textContent = state.loaded ? String(state.roots.length) : '—';
  }

  function storeCounts() {
    const counts = { all: state.games.length };
    for (const filter of FILTERS) {
      if (filter.id !== 'all') counts[filter.id] = 0;
    }
    for (const game of state.games) {
      const key = storeKey(game.store);
      counts[key] = (counts[key] || 0) + 1;
    }
    return counts;
  }

  function filterButtonHtml(filter, count) {
    const pressed = state.filter === filter.id ? 'true' : 'false';
    return (
      `<button type="button" class="filter-button" data-filter="${filter.id}" aria-pressed="${pressed}">` +
      `<span class="filter-dot" data-store="${filter.id}" aria-hidden="true"></span>` +
      `<span>${escapeHtml(filter.label)}</span>` +
      `<span class="filter-count">${count}</span>` +
      `</button>`
    );
  }

  function renderFilters() {
    const counts = storeCounts();
    if (state.filter !== 'all' && !(counts[state.filter] > 0)) state.filter = 'all';
    const visible = FILTERS.filter((filter) => filter.id === 'all' || (counts[filter.id] || 0) > 0);
    const html = visible.map((filter) => filterButtonHtml(filter, counts[filter.id] ?? 0)).join('');
    if (els.filterRail) els.filterRail.innerHTML = html;
    if (els.filterMobile) els.filterMobile.innerHTML = html;
  }

  function renderSources() {
    if (els.sourceCount) els.sourceCount.textContent = String(state.roots.length);
    if (!els.sourceList) return;
    if (!state.roots.length) {
      els.sourceList.innerHTML = '<li class="source-empty">Imported folders will appear here.</li>';
      return;
    }
    els.sourceList.innerHTML = state.roots
      .map((root) => {
        const store = storeKey(root.store);
        const count = Number(root.game_count) || 0;
        const origin = root.source ? `<span class="source-origin">${escapeHtml(root.source)}</span>` : '';
        return (
          `<li class="source-item">` +
          `<div class="source-top"><span class="store-badge" data-store="${store}">${escapeHtml(storeLabel(store))}</span>` +
          `<span class="source-count">${escapeHtml(plural(count, 'game', 'games'))}</span></div>` +
          `<p class="source-path" title="${escapeHtml(root.path || '')}">${escapeHtml(root.path || '')}</p>` +
          origin +
          `</li>`
        );
      })
      .join('');
  }

  function renderWarnings() {
    if (!els.libraryWarnings) return;
    if (!state.loaded || !state.warnings.length) {
      els.libraryWarnings.hidden = true;
      els.libraryWarnings.innerHTML = '';
      return;
    }
    els.libraryWarnings.hidden = false;
    els.libraryWarnings.innerHTML =
      `<p><strong>${escapeHtml(plural(state.warnings.length, 'note', 'notes'))} from the last scan</strong></p>` +
      state.warnings.map((warning) => `<p>${escapeHtml(warning)}</p>`).join('');
  }

  function matchesQuery(game, tokens) {
    const haystack = [
      game.title,
      storeLabel(game.store),
      game.install_dir,
      game.executable,
      game.source,
    ]
      .filter(Boolean)
      .join(' ')
      .toLowerCase();
    return tokens.every((token) => haystack.includes(token));
  }

  function visibleGames() {
    const tokens = state.query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const list = state.games.filter((game) => {
      if (state.filter !== 'all' && game.store !== state.filter) return false;
      if (tokens.length && !matchesQuery(game, tokens)) return false;
      return true;
    });
    const byName = (a, b) => String(a.title || '').localeCompare(String(b.title || ''), undefined, { sensitivity: 'base', numeric: true });
    const sorters = {
      'name-asc': byName,
      'name-desc': (a, b) => byName(b, a),
      'size-desc': (a, b) => (Number(b.size_bytes) || 0) - (Number(a.size_bytes) || 0) || byName(a, b),
      store: (a, b) => storeLabel(a.store).localeCompare(storeLabel(b.store)) || byName(a, b),
    };
    list.sort(sorters[state.sort] || sorters['name-asc']);
    return list;
  }

  function isFiltered() {
    return state.filter !== 'all' || state.query.trim() !== '';
  }

  function gameCardHtml(game) {
    const store = storeKey(game.store);
    const id = escapeHtml(game.id);
    const title = escapeHtml(game.title || 'Untitled game');
    const run = state.running.get(game.id);
    const launching = state.launching.has(game.id);
    const running = Boolean(run);
    const needsExecutable = Boolean(game.needs_executable) || !game.executable;
    const path = game.executable || game.install_dir || '';
    let actionLabel = 'Launch';
    let actionIcon = 'i-play';
    let ariaLabel = `Launch ${game.title}`;
    if (running) {
      actionLabel = 'Running';
      actionIcon = 'i-check-small';
      ariaLabel = `Running ${game.title}`;
    } else if (launching) {
      actionLabel = 'Starting…';
      ariaLabel = `Starting ${game.title}`;
    }
    const metaParts = [
      `<span class="store-badge" data-store="${store}">${escapeHtml(storeLabel(store))}</span>`,
      '<span class="meta-dot" aria-hidden="true">·</span>',
      `<span>${escapeHtml(formatSize(game.size_bytes))}</span>`,
    ];
    if (game.launch_kind === 'proton') {
      metaParts.push('<span class="meta-dot" aria-hidden="true">·</span>', '<span class="mode-tag">Proton runtime</span>');
    }
    const requirement = needsExecutable
      ? `<p class="game-requirement">${icon('i-warning')}<span>No executable picked yet. Open options to choose the game file.</span></p>`
      : '';
    const buttonInner = launching
      ? '<span class="spinner" aria-hidden="true"></span><span>Starting…</span>'
      : `${icon(actionIcon, 'icon-small')}<span>${actionLabel}</span>`;
    return (
      `<article class="game-card${running ? ' is-running' : ''}" data-game-id="${id}">` +
      `<div class="game-card-top">` +
      `<span class="game-tile tile-${store}" aria-hidden="true">${escapeHtml(monogram(game.title))}</span>` +
      `<div class="game-info"><h3 class="game-title">${title}</h3>` +
      `<div class="game-meta">${metaParts.join('')}</div>` +
      `<p class="game-path" title="${escapeHtml(path)}">${escapeHtml(path || 'No path recorded')}</p>` +
      `</div></div>` +
      requirement +
      `<div class="game-actions">` +
      `<button type="button" class="button button-primary button-launch${running ? ' is-running' : ''}" data-action="launch" data-id="${id}" aria-label="${escapeHtml(ariaLabel)}"${running || launching ? ' disabled' : ''}${launching ? ' aria-busy="true"' : ''}>${buttonInner}</button>` +
      `<button type="button" class="icon-button options-button" data-action="options" data-id="${id}" aria-label="Options for ${title}">${icon('i-more')}</button>` +
      `</div>` +
      `</article>`
    );
  }

  function setCountLabel(text) {
    if (els.libraryCount) els.libraryCount.textContent = text;
  }

  function showOnly(visibleKey) {
    const map = {
      loading: els.loadingState,
      error: els.stateError,
      empty: els.emptyState,
      noResults: els.noResults,
      grid: els.gameGrid,
    };
    for (const [key, node] of Object.entries(map)) {
      if (node) node.hidden = key !== visibleKey;
    }
  }

  function emptyCopy() {
    if (state.importedAt === null || state.importedAt === undefined) {
      return {
        title: 'Your library is ready for its first import.',
        copy: `Press Import libraries and Ruster will look through the usual ${LAUNCHER_NAMES} folders on this computer. No account, no sign-in, no downloads.`,
      };
    }
    return {
      title: 'No games found in the usual places yet.',
      copy: `Ruster checked ${LAUNCHER_NAMES} and the folders you added. Add a game folder to index it here, or import again after installing something.`,
    };
  }

  function renderLibrary() {
    if (!state.loaded) {
      if (state.loading) {
        showOnly('loading');
        setCountLabel('Loading…');
      } else {
        showOnly('error');
        if (els.stateErrorText) {
          els.stateErrorText.textContent =
            state.loadError || 'The local engine did not answer. Check that Ruster is still running, then try again.';
        }
        setCountLabel('Unavailable');
      }
      return;
    }

    if (!state.games.length) {
      const copy = emptyCopy();
      if (els.emptyTitle) els.emptyTitle.textContent = copy.title;
      if (els.emptyCopy) els.emptyCopy.textContent = copy.copy;
      showOnly('empty');
      setCountLabel(plural(0, 'game', 'games'));
      return;
    }

    const list = visibleGames();
    const filtered = isFiltered();
    if (!list.length) {
      showOnly('noResults');
      if (els.noResultsCopy) {
        const query = state.query.trim();
        const label = FILTERS.find((filter) => filter.id === state.filter)?.label || 'selected';
        if (query && state.filter !== 'all') {
          els.noResultsCopy.textContent = `No ${label} games match “${query}”. Try a different name or clear the launcher filter.`;
        } else if (query) {
          els.noResultsCopy.textContent = `No games match “${query}”. Try a different name or clear the search.`;
        } else {
          els.noResultsCopy.textContent = `No ${label} games are in the index yet. Clear the filter to see the rest of your library.`;
        }
      }
    } else {
      showOnly('grid');
      if (els.gameGrid) els.gameGrid.innerHTML = list.map(gameCardHtml).join('');
    }

    setCountLabel(
      filtered
        ? `${list.length} of ${plural(state.games.length, 'game', 'games')}`
        : plural(state.games.length, 'game', 'games')
    );
  }

  function importBusy() {
    return (
      state.import.status === 'loading' ||
      state.import.status === 'preview-loading' ||
      state.import.adding ||
      state.import.restoring ||
      state.import.scanning
    );
  }

  function previewRootsHtml() {
    const imp = state.import;
    const preview = imp.preview || { total: 0, roots: [], warnings: [] };
    const roots = Array.isArray(preview.roots) ? preview.roots : [];
    const total = Number(preview.total) || 0;
    const warnings = Array.isArray(preview.warnings) ? preview.warnings : [];
    const warnHtml = warnings.length ? warningsDetailsHtml(warnings) : '';
    if (!roots.length || total === 0) {
      return (
        `<div class="import-empty">` +
        `<div class="import-summary-head">` +
        `<span class="result-icon result-icon-empty" aria-hidden="true">${icon('i-search')}</span>` +
        `<div><h3 id="import-result-title" tabindex="-1">No installed games found</h3>` +
        `<p>Ruster checked the usual ${escapeHtml(LAUNCHER_NAMES)} locations and any folders you've added. Use Add a folder below to point it at a library.</p></div>` +
        `</div>${warnHtml}` +
        `</div>`
      );
    }
    const selected = imp.selected instanceof Set ? imp.selected : new Set(roots.map((_, index) => index));
    let chosen = 0;
    let rows = '';
    roots.forEach((root, index) => {
      const store = storeKey(root.store);
      const count = Number(root.game_count) || 0;
      const checked = selected.has(index);
      if (checked) chosen += count;
      rows +=
        `<label class="preview-root" title="${escapeHtml(root.path || '')}">` +
        `<input type="checkbox" data-preview-root="${index}"${checked ? ' checked' : ''}>` +
        `<span class="store-badge" data-store="${store}">${escapeHtml(storeLabel(store))}</span>` +
        `<span class="result-source-path">${escapeHtml(root.path || '')}</span>` +
        `<span class="result-source-count">${escapeHtml(plural(count, 'game', 'games'))}</span>` +
        `</label>`;
    });
    return (
      `<div class="import-preview">` +
      `<div class="import-summary-head">` +
      `<span class="result-icon result-icon-empty" aria-hidden="true">${icon('i-search')}</span>` +
      `<div><h3 id="import-result-title" tabindex="-1">${escapeHtml(plural(total, 'game', 'games'))} found in ${escapeHtml(plural(roots.length, 'library', 'libraries'))}</h3>` +
      `<p>Nothing is imported yet. Untick any library you want Ruster to leave out, then import the rest.</p></div>` +
      `</div>` +
      `<fieldset class="preview-roots"><legend class="sr-only">Libraries to import</legend>${rows}</fieldset>` +
      `<div class="preview-actions">` +
      `<span class="preview-actions-note" id="preview-selection-note">${chosen} of ${total} selected</span>` +
      `<button type="button" class="button button-primary" id="import-confirm-button" data-action="confirm-import"${chosen === 0 ? ' disabled' : ''}>` +
      `${icon('i-import', 'icon-small')}<span id="import-confirm-label">${escapeHtml(chosen === 0 ? 'Choose a library' : `Import ${plural(chosen, 'game', 'games')}`)}</span>` +
      `</button>` +
      `</div>` +
      `</div>${warnHtml}`
    );
  }

  function updatePreviewSelection() {
    const imp = state.import;
    const preview = imp.preview;
    if (!preview || !Array.isArray(preview.roots) || !(imp.selected instanceof Set)) return;
    let total = 0;
    let chosen = 0;
    preview.roots.forEach((root, index) => {
      const count = Number(root.game_count) || 0;
      total += count;
      if (imp.selected.has(index)) chosen += count;
    });
    const note = document.getElementById('preview-selection-note');
    if (note) note.textContent = `${chosen} of ${total} selected`;
    const button = document.getElementById('import-confirm-button');
    const label = document.getElementById('import-confirm-label');
    if (button) button.disabled = chosen === 0;
    if (label) label.textContent = chosen === 0 ? 'Choose a library' : `Import ${plural(chosen, 'game', 'games')}`;
  }

  function sourceRowHtml(root) {
    const store = storeKey(root.store);
    const count = Number(root.game_count) || 0;
    return (
      `<div class="result-source">` +
      `<span class="store-badge" data-store="${store}">${escapeHtml(storeLabel(store))}</span>` +
      `<span class="result-source-path" title="${escapeHtml(root.path || '')}">${escapeHtml(root.path || '')}</span>` +
      `<span class="result-source-count">${escapeHtml(plural(count, 'game', 'games'))}</span>` +
      `</div>`
    );
  }

  function warningsDetailsHtml(warnings) {
    return (
      `<details class="result-warnings"><summary>${escapeHtml(plural(warnings.length, 'note', 'notes'))} from the scan</summary><ul>` +
      warnings.map((warning) => `<li>${escapeHtml(warning)}</li>`).join('') +
      `</ul></details>`
    );
  }

  function restoreRowHtml(hidden) {
    const text = hidden === 1
      ? '1 hidden entry is kept out of the index.'
      : `${hidden} hidden entries are kept out of the index.`;
    return (
      `<div class="restore-row"><span>${escapeHtml(text)}</span>` +
      `<button type="button" class="button button-secondary button-compact" data-action="restore-hidden"><span>Restore hidden games</span></button></div>`
    );
  }

  function importResultHtml() {
    const imp = state.import;
    if (imp.status === 'loading' || imp.status === 'preview-loading') {
      const restoring = imp.mode === 'restore';
      const previewing = imp.status === 'preview-loading';
      return (
        `<div class="import-loading" role="status">` +
        `<span class="spinner spinner-lg" aria-hidden="true"></span>` +
        `<div><h3 id="import-result-title" tabindex="-1">${restoring ? 'Restoring hidden games…' : previewing ? 'Looking for installed games…' : 'Looking through your libraries…'}</h3>` +
        `<p>${restoring ? 'Reading the folders you already added so hidden entries come back into the index.' : `Checking ${escapeHtml(LAUNCHER_NAMES)} and your added folders. This usually takes a moment.`}</p></div>` +
        `</div>`
      );
    }
    if (imp.status === 'preview') {
      return previewRootsHtml();
    }
    if (imp.status === 'error') {
      return (
        `<div class="import-error" role="alert">` +
        `<span class="result-icon result-icon-error" aria-hidden="true">${icon('i-warning')}</span>` +
        `<div><h3 id="import-result-title" tabindex="-1">The scan could not finish.</h3>` +
        `<p>${escapeHtml(imp.error || 'The local engine did not answer. Try again in a moment.')}</p>` +
        `<button type="button" class="button button-secondary button-compact" data-action="retry">${icon('i-refresh', 'icon-small')}<span>Try again</span></button></div>` +
        `</div>`
      );
    }
    if (imp.status === 'idle') {
      return (
        `<div class="import-intro">` +
        `<span class="result-icon result-icon-empty" aria-hidden="true">${icon('i-search')}</span>` +
        `<div><h3 id="import-result-title" tabindex="-1">Ready when you are.</h3>` +
        `<p>Scan to pull in installed games from ${escapeHtml(LAUNCHER_NAMES)} and folders you already added. You'll review what was found before anything is imported. Or paste a game folder below.</p>` +
        `<button type="button" class="button button-secondary button-compact" data-action="scan-now">${icon('i-import', 'icon-small')}<span>Scan now</span></button></div>` +
        `</div>`
      );
    }
    if (imp.status === 'done') {
      const data = imp.result || {};
      const total = Number(data.total) || 0;
      const warnings = Array.isArray(data.warnings) ? data.warnings : [];
      const hidden = Number(data.hidden) || 0;
      const roots = Array.isArray(data.roots) ? data.roots : [];
      const warnHtml = warnings.length ? warningsDetailsHtml(warnings) : '';
      const hiddenHtml = hidden > 0 ? restoreRowHtml(hidden) : '';
      if (total > 0) {
        const sourcesHtml = roots.length
          ? `<div class="result-sources">${roots.map(sourceRowHtml).join('')}</div>`
          : '';
        return (
          `<div class="import-summary">` +
          `<div class="import-summary-head">` +
          `<span class="result-icon result-icon-success" aria-hidden="true">${icon('i-check')}</span>` +
          `<div><h3 id="import-result-title" tabindex="-1">${escapeHtml(plural(total, 'game', 'games'))} indexed</h3>` +
          `<p>${escapeHtml(data.message || '')} Nothing was moved or downloaded.</p></div>` +
          `</div>${sourcesHtml}${warnHtml}${hiddenHtml}` +
          `</div>`
        );
      }
      const prefix = imp.mode === 'folder' && data.message ? `${data.message} ` : '';
      return (
        `<div class="import-empty">` +
        `<div class="import-summary-head">` +
        `<span class="result-icon result-icon-empty" aria-hidden="true">${icon('i-search')}</span>` +
        `<div><h3 id="import-result-title" tabindex="-1">No installed games found</h3>` +
        `<p>${escapeHtml(prefix)}Ruster checked the usual ${escapeHtml(LAUNCHER_NAMES)} locations and any folders you've added. Use Add a folder below to point it at a library.</p></div>` +
        `</div>${warnHtml}${hiddenHtml}` +
        `</div>`
      );
    }
    return '';
  }

  function renderImportDialog() {
    const imp = state.import;
    if (els.importResult) els.importResult.innerHTML = importResultHtml();
    const busy = importBusy();
    if (els.folderInput) els.folderInput.disabled = busy;
    if (els.addFolderButton) {
      els.addFolderButton.disabled = busy;
      els.addFolderButton.setAttribute('aria-busy', imp.adding ? 'true' : 'false');
      const label = els.addFolderButton.querySelector('span');
      if (label) label.textContent = imp.adding ? 'Checking…' : 'Add folder';
    }
    if (els.importDoneButton) els.importDoneButton.disabled = false;
    if (els.importCloseButton) els.importCloseButton.disabled = false;
    if (els.folderError) {
      if (imp.folderError) {
        els.folderError.textContent = imp.folderError;
        els.folderError.hidden = false;
        els.folderInput.setAttribute('aria-invalid', 'true');
      } else {
        els.folderError.textContent = '';
        els.folderError.hidden = true;
        els.folderInput.removeAttribute('aria-invalid');
      }
    }
  }

  function focusImportResult() {
    if (!els.importDialog || !els.importDialog.open) return;
    const heading = document.getElementById('import-result-title');
    if (heading) heading.focus({ preventScroll: true });
  }

  function openImportDialog({ autoScan = true, focusFolder = false } = {}) {
    if (els.importDialog.open) return;
    importTrigger = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    state.import = {
      status: 'idle',
      mode: autoScan ? 'preview' : 'idle',
      result: null,
      preview: null,
      selected: null,
      error: null,
      folderError: '',
      adding: false,
      restoring: false,
      scanning: false,
    };
    renderImportDialog();
    els.importDialog.showModal();
    if (autoScan) {
      runPreview();
    } else if (focusFolder) {
      els.folderInput.focus();
    }
  }

  function closeImportDialog() {
    if (els.importDialog.open) els.importDialog.close();
  }

  async function runPreview() {
    if (state.import.adding || state.import.restoring || state.import.scanning) return;
    state.import.scanning = true;
    state.import.status = 'preview-loading';
    state.import.mode = 'preview';
    state.import.preview = null;
    state.import.selected = null;
    state.import.result = null;
    state.import.error = null;
    state.import.folderError = '';
    renderImportDialog();
    try {
      const data = await api('/api/preview');
      const roots = Array.isArray(data.roots) ? data.roots : [];
      state.import.preview = {
        total: Number(data.total) || 0,
        roots,
        warnings: Array.isArray(data.warnings) ? data.warnings : [],
      };
      state.import.selected = new Set(roots.map((_, index) => index));
      state.import.status = 'preview';
      state.import.error = null;
    } catch (err) {
      state.import.status = 'error';
      state.import.error = err.message || 'The scan could not finish. Try again in a moment.';
    } finally {
      state.import.scanning = false;
      renderImportDialog();
      if (state.import.status === 'preview') focusImportResult();
    }
  }

  async function runImport({ mode = 'scan', restoreHidden = false, selectedRoots = null } = {}) {
    if (state.import.adding || state.import.restoring || state.import.scanning) return;
    state.import.scanning = true;
    state.import.status = 'loading';
    state.import.mode = mode;
    state.import.error = null;
    state.import.folderError = '';
    if (mode === 'restore') state.import.restoring = true;
    renderImportDialog();
    try {
      const body = restoreHidden ? { restore_hidden: true } : {};
      if (!restoreHidden && Array.isArray(selectedRoots)) {
        const roots = (state.import.preview && state.import.preview.roots) || [];
        const chosen = selectedRoots
          .filter((index) => roots[index])
          .map((index) => ({ store: roots[index].store, path: roots[index].path }));
        if (chosen.length && chosen.length < roots.length) body.selected_roots = chosen;
      }
      const data = await api('/api/import', { method: 'POST', body });
      applyImportData(data);
      state.import.status = 'done';
      state.import.mode = mode;
      state.import.result = data;
      state.import.error = null;
      renderAll();
      focusImportResult();
      refreshStats();
    } catch (err) {
      state.import.status = 'error';
      state.import.error = err.message || 'The scan could not finish. Try again in a moment.';
      state.import.result = null;
      renderImportDialog();
    } finally {
      state.import.restoring = false;
      state.import.scanning = false;
      renderImportDialog();
    }
  }

  async function addFolder() {
    if (importBusy()) return;
    const path = els.folderInput.value.trim();
    if (!path) {
      state.import.folderError = 'Enter a folder path first.';
      renderImportDialog();
      els.folderInput.focus();
      return;
    }
    state.import.folderError = '';
    state.import.adding = true;
    renderImportDialog();
    try {
      const data = await api('/api/roots', { method: 'POST', body: { path } });
      applyImportData(data);
      state.import.status = 'done';
      state.import.mode = 'folder';
      state.import.result = data;
      state.import.error = null;
      els.folderInput.value = '';
      renderAll();
      focusImportResult();
      refreshStats();
    } catch (err) {
      state.import.folderError = err.message || 'That folder could not be added. Check the path and try again.';
    } finally {
      state.import.adding = false;
      renderImportDialog();
      if (state.import.folderError) els.folderInput.focus();
    }
  }

  function currentGame() {
    if (!state.game.id) return null;
    return state.games.find((game) => game.id === state.game.id) || null;
  }

  function openGameDialog(id, { focusOverride = false, trigger = null } = {}) {
    const game = state.games.find((item) => item.id === id);
    if (!game) return;
    gameTrigger = trigger || (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    state.game = {
      id,
      overrideError: '',
      overrideSuccess: '',
      overrideBusy: false,
      inputDirty: false,
      confirmRemove: false,
      removing: false,
      removeError: '',
    };
    if (els.overrideInput) els.overrideInput.value = game.executable || '';
    renderGameDialog();
    if (!els.gameDialog.open) els.gameDialog.showModal();
    if (focusOverride) {
      els.overrideInput.focus();
      if (typeof els.overrideInput.select === 'function') els.overrideInput.select();
    } else {
      els.gameCloseButton.focus();
    }
  }

  function closeGameDialog() {
    if (els.gameDialog.open) els.gameDialog.close();
  }

  function renderGameDialog() {
    const game = currentGame();
    if (!game) return;
    const store = storeKey(game.store);
    if (els.gameDialogTitle) els.gameDialogTitle.textContent = game.title || 'Game details';
    if (els.gameDetailStore) els.gameDetailStore.textContent = storeLabel(store);
    if (els.gameDetailInstall) els.gameDetailInstall.textContent = game.install_dir || 'Unknown';
    if (els.gameDetailExe) els.gameDetailExe.textContent = game.executable || 'No executable chosen yet';
    if (els.gameDetailMode) {
      els.gameDetailMode.textContent =
        game.launch_kind === 'proton' ? 'Proton runtime (Windows game on Linux)' : 'Direct executable';
    }
    if (els.gameDetailSize) els.gameDetailSize.textContent = formatSize(game.size_bytes);

    const run = state.running.get(game.id);
    const launching = state.launching.has(game.id);
    const running = Boolean(run);
    const busy = running || launching;
    if (els.gameDetailStatus) {
      els.gameDetailStatus.className = `status-pill${running ? ' is-running' : launching ? ' is-starting' : ''}`;
      els.gameDetailStatus.textContent = running
        ? run.pid
          ? `Running · PID ${run.pid}`
          : 'Running'
        : launching
          ? 'Starting…'
          : 'Not running';
    }
    if (els.gameLaunchLabel) {
      els.gameLaunchLabel.textContent = running ? 'Running' : launching ? 'Starting…' : 'Launch';
    }
    if (els.gameLaunchButton) {
      els.gameLaunchButton.disabled = busy;
      els.gameLaunchButton.setAttribute(
        'aria-label',
        running ? `Running ${game.title}` : launching ? `Starting ${game.title}` : `Launch ${game.title}`
      );
      els.gameLaunchButton.classList.toggle('is-running', running);
    }
    if (els.gameLaunchNote) {
      if (!game.executable) {
        els.gameLaunchNote.textContent = 'Choose an executable below before launching.';
      } else if (game.launch_kind === 'proton') {
        els.gameLaunchNote.textContent = 'Uses the installed Proton runtime directly. Steam is not opened.';
      } else {
        els.gameLaunchNote.textContent = 'Starts the executable directly from its install folder. No store client is opened.';
      }
    }

    if (els.overrideInput && !state.game.inputDirty) els.overrideInput.value = game.executable || '';
    if (els.overrideButton) {
      els.overrideButton.disabled = state.game.overrideBusy;
      els.overrideButton.textContent = state.game.overrideBusy ? 'Updating…' : 'Update executable';
      els.overrideButton.setAttribute('aria-busy', state.game.overrideBusy ? 'true' : 'false');
    }
    if (els.overrideError) {
      if (state.game.overrideError) {
        els.overrideError.textContent = state.game.overrideError;
        els.overrideError.hidden = false;
        els.overrideInput.setAttribute('aria-invalid', 'true');
      } else {
        els.overrideError.textContent = '';
        els.overrideError.hidden = true;
        els.overrideInput.removeAttribute('aria-invalid');
      }
    }
    if (els.overrideSuccess) {
      if (state.game.overrideSuccess) {
        els.overrideSuccess.textContent = state.game.overrideSuccess;
        els.overrideSuccess.hidden = false;
      } else {
        els.overrideSuccess.textContent = '';
        els.overrideSuccess.hidden = true;
      }
    }

    if (els.removeConfirm) els.removeConfirm.hidden = !state.game.confirmRemove;
    if (els.removeConfirmTitle) els.removeConfirmTitle.textContent = game.title || 'this game';
    if (els.removeButton) els.removeButton.disabled = state.game.confirmRemove || state.game.removing;
    if (els.removeKeepButton) els.removeKeepButton.disabled = state.game.removing;
    if (els.removeConfirmButton) {
      els.removeConfirmButton.disabled = state.game.removing;
      els.removeConfirmButton.textContent = state.game.removing ? 'Removing…' : 'Remove';
    }
    if (els.removeError) {
      if (state.game.removeError) {
        els.removeError.textContent = state.game.removeError;
        els.removeError.hidden = false;
      } else {
        els.removeError.textContent = '';
        els.removeError.hidden = true;
      }
    }
    if (els.gameFootNote) {
      const source = game.source || storeLabel(store);
      const appPart = game.app_id ? ` · App ${game.app_id}` : '';
      els.gameFootNote.textContent = `Source: ${source}${appPart}. Ruster only launches files that are already on this computer.`;
    }
  }

  async function submitOverride() {
    const game = currentGame();
    if (!game || state.game.overrideBusy) return;
    const value = els.overrideInput.value.trim();
    state.game.inputDirty = true;
    if (!value) {
      state.game.overrideError = "Enter the full path to an executable inside this game's folder.";
      state.game.overrideSuccess = '';
      renderGameDialog();
      els.overrideInput.focus();
      return;
    }
    state.game.overrideBusy = true;
    state.game.overrideError = '';
    state.game.overrideSuccess = '';
    renderGameDialog();
    try {
      const data = await api('/api/override', { method: 'POST', body: { id: game.id, executable: value } });
      if (data.game) {
        const index = state.games.findIndex((item) => item.id === game.id);
        if (index !== -1) state.games[index] = data.game;
      }
      state.game.overrideBusy = false;
      state.game.inputDirty = false;
      els.overrideInput.value = (data.game && data.game.executable) || value;
      state.game.overrideError = '';
      state.game.overrideSuccess = data.message || 'Executable updated.';
      renderAll();
      showToast(data.message || 'Executable updated.', 'success');
    } catch (err) {
      state.game.overrideBusy = false;
      state.game.overrideSuccess = '';
      state.game.overrideError = err.message || 'That executable could not be used. Pick another file inside the game folder.';
      renderAll();
      els.overrideInput.focus();
    }
  }

  async function confirmRemove() {
    const game = currentGame();
    if (!game || state.game.removing) return;
    state.game.removing = true;
    state.game.removeError = '';
    renderGameDialog();
    try {
      const data = await api('/api/remove', { method: 'POST', body: { id: game.id } });
      state.game.removing = false;
      state.games = state.games.filter((item) => item.id !== game.id);
      state.running.delete(game.id);
      state.launching.delete(game.id);
      if (data && typeof data.hidden === 'number') state.hiddenCount = data.hidden;
      else state.hiddenCount += 1;
      closeGameDialog();
      renderAll();
      refreshStats();
      showToast(data.message || `${game.title} was removed from the index.`, 'success');
    } catch (err) {
      state.game.removing = false;
      state.game.removeError = err.message || 'That game could not be removed. Try again.';
      renderGameDialog();
      els.removeConfirmButton.focus();
    }
  }

  async function launchGame(id) {
    if (!id || state.launching.has(id) || state.running.has(id)) return;
    const game = state.games.find((item) => item.id === id);
    if (!game) return;
    state.launching.add(id);
    renderAll();
    try {
      const data = await api('/api/launch', { method: 'POST', body: { id } });
      state.launching.delete(id);
      if (data.running && data.process && data.process.game_id) {
        state.running.set(id, data.process);
      } else {
        state.running.delete(id);
      }
      hideBanner();
      showToast(data.message || `${game.title} is launching straight from disk.`, 'success');
      renderAll();
      refreshStats();
    } catch (err) {
      state.launching.delete(id);
      if (err.code === 'already_running') {
        if (!state.running.has(id)) {
          state.running.set(id, { game_id: id, title: game.title, running: true });
        }
        showToast(err.message || `${game.title} is already running.`, 'info');
        renderAll();
        loadState({ silent: true });
      } else {
        showBanner(err.message || `${game.title} could not start.`);
        showToast(err.message || `${game.title} could not start.`, 'error');
        renderAll();
        if (LAUNCH_FOCUS_CODES.has(err.code)) {
          openGameDialog(id, { focusOverride: true });
        }
        refreshStats();
      }
    }
  }

  function showBanner(message) {
    if (!els.appBanner || !els.appBannerText) return;
    state.banner = message;
    els.appBannerText.textContent = message;
    els.appBanner.hidden = false;
  }

  function hideBanner() {
    state.banner = null;
    if (els.appBanner) els.appBanner.hidden = true;
    if (els.appBannerText) els.appBannerText.textContent = '';
  }

  function showToast(message, tone = 'success') {
    if (!els.toast || !els.toastText) return;
    const safeTone = TOAST_ICONS[tone] ? tone : 'info';
    els.toast.className = `toast toast-${safeTone}`;
    if (els.toastIcon) els.toastIcon.innerHTML = icon(TOAST_ICONS[safeTone], 'icon-small');
    els.toastText.textContent = message;
    els.toast.hidden = false;
    if (state.toastTimer !== null) clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(() => {
      state.toastTimer = null;
      els.toast.hidden = true;
    }, TOAST_MS);
  }

  function renderAll() {
    renderFilters();
    renderSources();
    renderWarnings();
    renderLibrary();
    renderStats();
    if (els.railVersion) els.railVersion.textContent = state.version;
    if (els.footerVersion) els.footerVersion.textContent = state.version;
    if (els.importDialog && els.importDialog.open) renderImportDialog();
    if (els.gameDialog && els.gameDialog.open) renderGameDialog();
  }

  function bindFilters(container) {
    if (!container) return;
    container.addEventListener('click', (event) => {
      const button = event.target.closest('[data-filter]');
      if (!button) return;
      const next = button.dataset.filter;
      if (!FILTERS.some((filter) => filter.id === next) || state.filter === next) return;
      state.filter = next;
      renderFilters();
      renderLibrary();
    });
  }

  function bindEvents() {
    document.querySelectorAll('[data-import-trigger]').forEach((button) => {
      button.addEventListener('click', () => openImportDialog({ autoScan: true }));
    });
    if (els.emptyAddButton) {
      els.emptyAddButton.addEventListener('click', () => openImportDialog({ autoScan: false, focusFolder: true }));
    }

    bindFilters(els.filterRail);
    bindFilters(els.filterMobile);

    if (els.searchInput) {
      els.searchInput.addEventListener('input', () => {
        state.query = els.searchInput.value;
        renderLibrary();
      });
    }
    if (els.sortSelect) {
      els.sortSelect.addEventListener('change', () => {
        state.sort = els.sortSelect.value;
        renderLibrary();
      });
    }
    if (els.clearFiltersButton) {
      els.clearFiltersButton.addEventListener('click', () => {
        state.filter = 'all';
        state.query = '';
        if (els.searchInput) els.searchInput.value = '';
        renderFilters();
        renderLibrary();
        if (els.searchInput) els.searchInput.focus();
      });
    }
    if (els.stateRetryButton) {
      els.stateRetryButton.addEventListener('click', () => loadState());
    }
    if (els.bannerDismiss) {
      els.bannerDismiss.addEventListener('click', hideBanner);
    }

    if (els.gameGrid) {
      els.gameGrid.addEventListener('click', (event) => {
        const button = event.target.closest('[data-action]');
        if (!button) return;
        const id = button.dataset.id;
        if (!id) return;
        if (button.dataset.action === 'launch') launchGame(id);
        else if (button.dataset.action === 'options') openGameDialog(id, { trigger: button });
      });
    }

    if (els.importDialog) {
      els.importDialog.addEventListener('click', (event) => {
        if (event.target === els.importDialog && !importBusy()) closeImportDialog();
      });
      els.importDialog.addEventListener('close', () => {
        state.import.folderError = '';
        state.import.adding = false;
        if (!importBusy()) {
          state.import.status = 'idle';
          state.import.mode = 'scan';
          state.import.result = null;
          state.import.preview = null;
          state.import.selected = null;
          state.import.error = null;
        }
        if (importTrigger && document.contains(importTrigger)) importTrigger.focus();
        importTrigger = null;
      });
    }
    if (els.importCloseButton) els.importCloseButton.addEventListener('click', closeImportDialog);
    if (els.importDoneButton) els.importDoneButton.addEventListener('click', closeImportDialog);
    if (els.importResult) {
      els.importResult.addEventListener('click', (event) => {
        const button = event.target.closest('[data-action]');
        if (!button) return;
        const action = button.dataset.action;
        if (action === 'scan-now') runPreview();
        else if (action === 'confirm-import') {
          const selected = state.import.selected instanceof Set ? Array.from(state.import.selected) : null;
          if (!selected || selected.length === 0) return;
          runImport({ mode: 'scan', selectedRoots: selected });
        } else if (action === 'retry') {
          if (state.import.mode === 'preview') {
            runPreview();
          } else {
            const restore = state.import.mode === 'restore';
            runImport({ mode: restore ? 'restore' : 'scan', restoreHidden: restore });
          }
        } else if (action === 'restore-hidden') {
          runImport({ mode: 'restore', restoreHidden: true });
        }
      });
      els.importResult.addEventListener('change', (event) => {
        const box = event.target.closest('[data-preview-root]');
        if (!box || !(state.import.selected instanceof Set)) return;
        const index = Number(box.dataset.previewRoot);
        if (!Number.isInteger(index)) return;
        if (box.checked) state.import.selected.add(index);
        else state.import.selected.delete(index);
        updatePreviewSelection();
      });
    }
    if (els.folderForm) {
      els.folderForm.addEventListener('submit', (event) => {
        event.preventDefault();
        addFolder();
      });
    }
    if (els.folderInput) {
      els.folderInput.addEventListener('input', () => {
        if (state.import.folderError) {
          state.import.folderError = '';
          renderImportDialog();
        }
      });
    }

    if (els.gameDialog) {
      els.gameDialog.addEventListener('click', (event) => {
        if (event.target === els.gameDialog) closeGameDialog();
      });
      els.gameDialog.addEventListener('close', () => {
        if (gameTrigger && document.contains(gameTrigger)) gameTrigger.focus();
        gameTrigger = null;
        state.game.id = null;
        state.game.confirmRemove = false;
        state.game.removeError = '';
        state.game.overrideError = '';
        state.game.overrideSuccess = '';
        state.game.overrideBusy = false;
        state.game.removing = false;
        state.game.inputDirty = false;
      });
    }
    if (els.gameCloseButton) els.gameCloseButton.addEventListener('click', closeGameDialog);
    if (els.gameDoneButton) els.gameDoneButton.addEventListener('click', closeGameDialog);
    if (els.gameLaunchButton) {
      els.gameLaunchButton.addEventListener('click', () => {
        if (state.game.id) launchGame(state.game.id);
      });
    }
    if (els.overrideForm) {
      els.overrideForm.addEventListener('submit', (event) => {
        event.preventDefault();
        submitOverride();
      });
    }
    if (els.overrideInput) {
      els.overrideInput.addEventListener('input', () => {
        state.game.inputDirty = true;
        if (state.game.overrideError) {
          state.game.overrideError = '';
          els.overrideError.textContent = '';
          els.overrideError.hidden = true;
          els.overrideInput.removeAttribute('aria-invalid');
        }
        if (state.game.overrideSuccess) {
          state.game.overrideSuccess = '';
          els.overrideSuccess.textContent = '';
          els.overrideSuccess.hidden = true;
        }
      });
    }
    if (els.removeButton) {
      els.removeButton.addEventListener('click', () => {
        state.game.confirmRemove = true;
        state.game.removeError = '';
        renderGameDialog();
        els.removeConfirmButton.focus();
      });
    }
    if (els.removeKeepButton) {
      els.removeKeepButton.addEventListener('click', () => {
        state.game.confirmRemove = false;
        state.game.removeError = '';
        renderGameDialog();
        els.removeButton.focus();
      });
    }
    if (els.removeConfirmButton) {
      els.removeConfirmButton.addEventListener('click', confirmRemove);
    }

    document.addEventListener('keydown', (event) => {
      if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
      if ((els.importDialog && els.importDialog.open) || (els.gameDialog && els.gameDialog.open)) return;
      const target = event.target;
      const tag = target && target.tagName ? target.tagName.toLowerCase() : '';
      const typing = tag === 'input' || tag === 'textarea' || tag === 'select' || (target && target.isContentEditable);
      if (event.key === '/' && !typing) {
        event.preventDefault();
        els.searchInput.focus();
        if (typeof els.searchInput.select === 'function') els.searchInput.select();
      } else if (event.key === 'Escape' && target === els.searchInput && els.searchInput.value) {
        event.preventDefault();
        els.searchInput.value = '';
        state.query = '';
        renderLibrary();
      }
    });

    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible' && state.loaded) refreshStats();
    });
    window.addEventListener('pagehide', stopStats);
  }

  function init() {
    if (!els.libraryRegion) return;
    bindEvents();
    renderFilters();
    renderSources();
    renderStats();
    renderLibrary();
    loadState();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
