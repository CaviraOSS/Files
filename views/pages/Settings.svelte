<script>
	import { PUBLIC_APP_NAME } from "$app/env/public";
	import { PUBLIC_APP_HOST } from "#lib/utils/api.js";
	import { onMount, untrack } from "svelte";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import { formatBytes, copyText as copyClip } from "#lib/utils/format.js";
	import { VIEW_OPTIONS, SORT_OPTIONS, SORT_ORDER, GROUP_OPTIONS, SEARCH_SCOPES } from "#lib/utils/options.js";
	import { appConfig, CONFIG_DEFAULTS } from "#lib/utils/config.svelte.js";
	import { tabManager } from "#lib/utils/tabs.svelte.js";
	import { updater } from "#lib/utils/updater.svelte.js";
	import { apiFetchFiles, apiGetDefaults, apiSetDefaultAppsList, apiListTerminals, apiListPackages, apiInstallPackage, normalizeDirPath, isWinPath } from "#lib/utils/files.js";
	import { isTauri, tauriInvoke, tauriListen } from "#lib/utils/api.js";
	import { KEYBIND_DEFS, DEFAULT_KEYBINDS, eventToCombo, formatKeybindTokens, findKeybindConflicts } from "#lib/utils/keybinds.js";
	import { THEME_DEFAULTS, THEME_FIELDS, BLUR_DEFAULTS, BLUR_FIELDS, ANIM_DEFAULTS, ANIM_FIELDS } from "#lib/utils/theme.js";
	import { SYNTAX_THEMES, SYNTAX_SAMPLE, readSavedSyntaxTheme, saveSyntaxTheme, highlightCode } from "#lib/utils/highlight.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";
	import PageHeader from "#lib/components/PageHeader.svelte";
	import Switch from "#lib/components/Switch.svelte";
	import Slider from "#lib/components/Slider.svelte";
	import Dropdown from "#lib/components/Dropdown.svelte";
	import Tabs from "#lib/components/Tabs.svelte";
	import Input from "#lib/components/Input.svelte";
	import AppAssociationsModal from "#lib/includes/Apps.svelte";
	import Button from "#lib/components/Button.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import ColorPicker from "#lib/components/ColorPicker.svelte";
	import DirPicker from "#lib/components/DirPicker.svelte";
	import icons from "#lib/icons";

	const API_BASE = PUBLIC_APP_HOST || "";

	let activeSection = $state(tabManager.getUi().section || "appearance");
	let lastUiSection = tabManager.getUi().section || "appearance";
	$effect(() => {
		if (tabManager.currentMode !== "settings") return;
		const req = tabManager.getUi().section;
		if (req && req !== lastUiSection) {
			lastUiSection = req;
			activeSection = req;
		}
	});
	$effect(() => {
		const sec = activeSection;
		if (tabManager.currentMode === "settings") {
			lastUiSection = sec;
			untrack(() => tabManager.patchUi({ section: sec }));
		}
	});
	let settingsQuery = $state("");
	let errorMsg = $state(null);
	let confirmResetAll = $state(false);
	let confirmUpdateModal = $state(false);
	let logsBoxEl = $state(null);
	let updateChannelItems = [
		{ value: "releases", label: "Releases" },
		{ value: "commits", label: "Commits" },
	];
	const showUpdatesSection = $derived(hit("updates", "updates version release commit channel check refresh auto update github actions artifact"));
	const showIndexingSection = $derived(hit("indexing", "index indexing analytics background silent cores threads cpu throttle pause cancel"));
	let indexState = $state({ status: "idle", files: 0, dirs: 0, bytes: 0, errors: 0, indexExists: false, indexSizeBytes: 0, lastIndexedAt: 0, cores: 4, error: "" });
	let indexLoaded = $state(false);

	async function loadIndexStatus() {
		if (!isTauri) { indexLoaded = true; return; }
		try {
			const res = await tauriInvoke("indexer_status");
			if (res && typeof res === "object") indexState = { ...indexState, ...res };
		} catch {}
		finally { indexLoaded = true; }
	}

	async function startIndexer() {
		if (!isTauri) return;
		errorMsg = null;
		try {
			const res = await tauriInvoke("indexer_start", {
				root: null,
				threads: appConfig.values.general.indexThreads ?? 2,
				delayMs: appConfig.values.general.indexDelayMs ?? 5,
			});
			if (res && typeof res === "object") indexState = { ...indexState, ...res };
		} catch (err) {
			notifyError(err, "Failed to start indexer");
		}
	}

	async function controlIndexer(action) {
		if (!isTauri) return;
		try {
			const res = await tauriInvoke("indexer_control", { action });
			if (res?.status) indexState = { ...indexState, status: res.status };
		} catch (err) {
			notifyError(err, `Failed to ${action} indexer`);
		}
	}
	let busyCache = $state(null);
	let copiedKey = $state(null);

	
	let capturingId = $state(null);

	
	let defaultsMap = $state({});
	let defaultsLoaded = $state(false);
	let newExtDraft = $state("");
	let modalOpen = $state(false);
	let modalExt = $state("");

	
	let homeDraft = $state("");
	let homeFocused = $state(false);
	let homeSuggestions = $state([]);
	let homeSuggestionIdx = $state(0);
	let showHomePicker = $state(false);

	const navGroups = [
		{
			label: "Preferences",
			items: [
				{ id: "appearance", label: "Appearance", icon: "sun" },
				{ id: "themes", label: "Themes", icon: "picture" },
				{ id: "colors", label: "Colors", icon: "starWand" },
				{ id: "effects", label: "Blur & motion", icon: "adjustments" },
				{ id: "files", label: "Files & view", icon: "folder" },
				{ id: "keybinds", label: "Keybinds", icon: "terminal" },
				{ id: "general", label: "General", icon: "preference" },
			],
		},
		{
			label: "System",
			items: [
				{ id: "associations", label: "Default apps", icon: "puzzle" },
				{ id: "plugins", label: "Plugins", icon: "download" },
				{ id: "indexing", label: "Indexing", icon: "search" },
				{ id: "updates", label: "Updates", icon: "rotate" },
				{ id: "storage", label: "Storage & cache", icon: "sdcard" },
				{ id: "about", label: "About", icon: "info" },
			],
		},
	];

	const sectionMeta = {
		appearance: { title: "Appearance", desc: "Interface scale, sidebar width, and window opacity." },
		themes: { title: "Themes", desc: "Manage installed themes, import theme packages, and choose syntax highlighting styles." },
		colors: { title: "Colors", desc: "Customize background, text, and status colors with opacity and transparency." },
		effects: { title: "Blur & motion", desc: "Control window blur, glass blur strengths, and transition speeds." },
		files: { title: "Files & view", desc: "Layout, sorting, grouping, visibility, and click behavior." },
		keybinds: { title: "Keybinds", desc: "Customize keyboard shortcuts. Click a shortcut to record a new combination." },
		general: { title: "General", desc: "Startup folder and confirmation prompts." },
		associations: { title: "Default apps", desc: "Manage default applications for file extensions." },
		plugins: { title: "Plugins", desc: "Optional system packages for drives, media previews, archives, and mobile devices." },
		indexing: { title: "Indexing", desc: "Control the background file indexer that powers storage analytics." },
		updates: { title: "Updates", desc: "Choose between stable releases and latest commits, check manually, and confirm before installing." },
		storage: { title: "Storage & cache", desc: "Inspect and clear cached thumbnails, diagnostics, and temporary files." },
		about: { title: "About", desc: "Runtime environment, locations, and reset options." },
	};

	const viewOptions = VIEW_OPTIONS;
	const sortByOptions = SORT_OPTIONS;
	const sortOrderItems = SORT_ORDER;
	const groupByOptions = GROUP_OPTIONS;
	const searchScopeOptions = SEARCH_SCOPES;

	const cacheItems = [
		{ id: "thumbnails", label: "Media thumbnails", desc: "Cached previews for images, videos, and audio covers", icon: "image", keywords: "preview cache images videos" },
		{ id: "smart", label: "Drive SMART cache", desc: "Stored disk health readings to avoid repeated prompts", icon: "drive", keywords: "disk health smartctl" },
		{ id: "mtp", label: "MTP temporary cache", desc: "Files pulled from MTP devices for reuse across actions", icon: "android", keywords: "phone android tmp usb" },
		{ id: "adb", label: "ADB temporary cache", desc: "Files pulled from ADB devices for reuse across actions", icon: "android", keywords: "phone android adb tmp usb" },
		{ id: "archives", label: "Archive temp files", desc: "Files extracted temporarily when opened inside archives", icon: "archive", keywords: "zip tar rar extracted temp" },
	];

	const totalCacheBytes = $derived(Object.values(appConfig.cache || {}).reduce((sum, entry) => sum + (entry?.bytes || 0), 0));
	const totalCacheFiles = $derived(Object.values(appConfig.cache || {}).reduce((sum, entry) => sum + (entry?.files || 0), 0));

	const keybindConflicts = $derived(findKeybindConflicts(appConfig.values.keybinds));
	const customKeybindCount = $derived(KEYBIND_DEFS.filter((d) => (appConfig.values.keybinds?.[d.id] ?? d.fallback) !== d.fallback).length);
	const customColorCount = $derived(THEME_FIELDS.filter((f) => (appConfig.values.theme?.[f.key] ?? THEME_DEFAULTS[f.key]).toLowerCase() !== THEME_DEFAULTS[f.key]).length);

	const qNorm = $derived(settingsQuery.trim().toLowerCase());
	const isSearching = $derived(Boolean(qNorm));

	const hit = (section, ...parts) => {
		if (!qNorm) return activeSection === section;
		return parts.some((p) => String(p || "").toLowerCase().includes(qNorm));
	};

	const groupedColors = $derived.by(() => {
		const map = new Map();
		for (const field of THEME_FIELDS) {
			const val = appConfig.values.theme?.[field.key] ?? THEME_DEFAULTS[field.key];
			if (!hit("colors", field.label, field.desc, field.group, field.key, val, "color theme palette")) continue;
			if (!map.has(field.group)) map.set(field.group, []);
			map.get(field.group).push(field);
		}
		return [...map];
	});

	const groupedKeybinds = $derived.by(() => {
		const map = new Map();
		for (const def of KEYBIND_DEFS) {
			const combo = appConfig.values.keybinds?.[def.id] ?? def.fallback;
			if (!hit("keybinds", def.label, def.desc, def.group, combo, "keybind shortcut hotkey")) continue;
			if (!map.has(def.group)) map.set(def.group, []);
			map.get(def.group).push(def);
		}
		return [...map];
	});

	const associationEntries = $derived.by(() => {
		const extNeedle = qNorm.replace(/^\./, "");
		return Object.entries(defaultsMap)
			.sort(([a], [b]) => a.localeCompare(b))
			.filter(([ext, list]) => {
				if (!qNorm) return true;
				if (ext.toLowerCase().includes(extNeedle) || "default apps association open with".includes(qNorm)) return true;
				return Array.isArray(list) && list.some((a) => a.name?.toLowerCase().includes(qNorm) || a.command?.toLowerCase().includes(qNorm));
			});
	});

	const filteredCacheItems = $derived(cacheItems.filter((item) => hit("storage", item.label, item.desc, item.keywords, "storage cache clear")));

	const showZoom = $derived(hit("appearance", "interface scale zoom text size ctrl"));
	const showSidebarWidth = $derived(hit("appearance", "sidebar width resize divider aside"));
	const showSidebarStyle = $derived(hit("appearance", "sidebar style layout aside classic tree"));
	const showWindowOpacity = $derived(hit("appearance", "window opacity transparency alpha tauri desktop"));
	const showModalOpacity = $derived(hit("appearance", "modal opacity transparency alpha dialog popup"));
	const showBrightness = $derived(hit("appearance", "brightness filter dim light exposure"));
	const showViewMode = $derived(hit("files", "default view mode layout list grid columns"));
	const showGridSize = $derived(hit("files", "grid item size thumbnail width card"));
	const showPerDirConfig = $derived(hit("files", "per directory folder config view sort group remember individual"));
	const showSortBy = $derived(hit("files", "sort by name modified created accessed size type extension permissions owner"));
	const showSortDir = $derived(hit("files", "sort direction order ascending descending"));
	const showGroupBy = $derived(hit("files", "group by initial letter type extension date created accessed size permissions owner"));
	const showFoldersFirst = $derived(hit("files", "folders first directories sort"));
	const showNaturalSort = $derived(hit("files", "natural sorting numeric order item 2 10"));
	const showHiddenLast = $derived(hit("files", "hidden files last sort dot"));
	const showHiddenOpt = $derived(hit("files", "hidden files visibility filesystem"));
	const showDotFiles = $derived(hit("files", "dot files dotfiles visibility"));
	const showFoldersOpt = $derived(hit("files", "folders directories visibility"));
	const showExtensions = $derived(hit("files", "file extensions suffix visibility"));
	const showThumbnails = $derived(hit("files", "thumbnails previews images videos audio"));
	const showApkIconsOpt = $derived(hit("files", "apk app icons android package logo"));
	const showHoverPreviews = $derived(hit("files", "hover previews video frame cycle"));
	const showLoopGifs = $derived(hit("files", "loop gifs animated play"));
	const showHiddenBadges = $derived(hit("files", "hidden badges indicator label"));
	const showDoubleClick = $derived(hit("files", "double click single click open interaction"));
	const showSearchBarOpt = $derived(hit("files", "show search bar toolbar expanded"));
	const showSearchScope = $derived(hit("files", "default search scope current folder subfolders"));
	const showStartupFolder = $derived(hit("general", "startup folder default home directory"));
	const showTerminalSection = $derived(hit("general", "terminal kitty alacritty konsole gnome foot wezterm ghostty xterm shell priority"));
	let terminalsList = $state([]);
	let terminalsLoaded = $state(false);

	const orderedTerminals = $derived.by(() => {
		const order = appConfig.values.general.terminalOrder || [];
		const rank = new Map(order.map((id, i) => [id, i]));
		return [...terminalsList].sort((a, b) => (rank.get(a.id) ?? 999) - (rank.get(b.id) ?? 999));
	});

	async function loadTerminals() {
		try {
			const res = await apiListTerminals();
			terminalsList = Array.isArray(res?.terminals) ? res.terminals : [];
		} catch {
			terminalsList = [];
		} finally {
			terminalsLoaded = true;
		}
	}

	function setPreferredTerminal(id) {
		const nextOrder = [id, ...orderedTerminals.map((t) => t.id).filter((x) => x !== id)];
		setGeneral({ preferredTerminal: id, terminalOrder: nextOrder }, { debounce: 0 });
		showAlert(id ? `Default terminal set to ${id}` : "Default terminal set to automatic", 2000);
	}

	function moveTerminal(id, dir) {
		const ids = orderedTerminals.map((t) => t.id);
		const idx = ids.indexOf(id);
		const target = idx + dir;
		if (idx < 0 || target < 0 || target >= ids.length) return;
		[ids[idx], ids[target]] = [ids[target], ids[idx]];
		setGeneral({ terminalOrder: ids, preferredTerminal: ids[0] || "" }, { debounce: 0 });
	}
	const showRestoreTabs = $derived(hit("general", "restore tabs launch session"));
	const showRecentFilesSetting = $derived(hit("general", "recent files home history xbel"));
	const showConfirmDelete = $derived(hit("general", "confirm permanent deletion trash prompt"));
	const showModalsNewWindow = $derived(hit("general", "open modals new window popout separate operations"));
	const showAutoHideOps = $derived(hit("general", "auto hide operations modal popup close finished complete"));
	const showPreferAdb = $derived(hit("general", "prefer adb over mtp android usb debugging"));
	const showSizeUnits = $derived(hit("general", "size unit metric megabyte megabit mebibyte mebibit si iec binary decimal bytes bits"));
	const sizeUnitOpts = [
		{ value: "iec", label: "MiB" },
		{ value: "si", label: "MB" },
		{ value: "bit-iec", label: "Mib" },
		{ value: "bit-si", label: "Mb" },
	];
	const showTrashModes = $derived(hit("general", "trash location device host mtp adb drives recycle bin"));
	const trashModeOpts = [
		{ value: "device", label: "Device trash" },
		{ value: "host", label: "Host trash" },
	];
	const showCacheTotal = $derived(hit("storage", "total cached data storage clear all"));
	const showLocations = $derived(hit("storage", "locations cache directory database directory path"));
	const showAboutCard = $derived(hit("about", PUBLIC_APP_NAME, "about app logo version"));
	const showEnvironment = $derived(hit("about", "environment platform architecture node hostname home database cache path"));
	const showResetAll = $derived(hit("about", "reset all settings defaults danger"));

	const filteredBlurFields = $derived(BLUR_FIELDS.filter((f) => hit("effects", f.label, f.desc, f.key, "blur backdrop glass window")));
	const filteredAnimFields = $derived(ANIM_FIELDS.filter((f) => hit("effects", f.label, f.desc, f.key, "animation motion transition speed duration")));
	const showBlurToggles = $derived(hit("effects", "enable blur window blur backdrop glass"));
	const showAnimToggles = $derived(hit("effects", "enable animations pulse motion reduced"));
	const hasBlurMatches = $derived(showBlurToggles || filteredBlurFields.length > 0);
	const hasAnimMatches = $derived(showAnimToggles || filteredAnimFields.length > 0);

	const hasAppearanceMatches = $derived(showZoom || showSidebarWidth || showSidebarStyle || showWindowOpacity || showModalOpacity || showBrightness);
	const hasLayoutMatches = $derived(showViewMode || showGridSize || showPerDirConfig);
	const hasSortMatches = $derived(showSortBy || showSortDir || showGroupBy || showFoldersFirst || showNaturalSort || showHiddenLast);
	const hasVisibilityMatches = $derived(showHiddenOpt || showDotFiles || showFoldersOpt || showExtensions || showThumbnails || showApkIconsOpt || showHoverPreviews || showLoopGifs || showHiddenBadges);
	const hasInteractionMatches = $derived(showDoubleClick || showSearchBarOpt || showSearchScope);
	const hasGeneralMatches = $derived(showStartupFolder || showRestoreTabs || showRecentFilesSetting || showConfirmDelete || showModalsNewWindow || showAutoHideOps || showPreferAdb || showSizeUnits || showTrashModes || showTerminalSection);
	let packagesData = $state({ os: "", detectedManager: "", managers: [], plugins: [] });
	let packagesLoaded = $state(false);
	let selectedPkgManager = $state("");
	let installingPkg = $state(null);
	let pkgStatus = $state({});

	const activePkgManager = $derived(selectedPkgManager || packagesData.detectedManager || packagesData.managers?.[0]?.id || "pacman");
	const managerOptions = $derived(
		(packagesData.managers || []).map((m) => ({
			value: m.id,
			label: m.detected ? `${m.label} · Detected` : m.label,
		}))
	);
	const isHostManagerSelected = $derived(Boolean((packagesData.managers || []).find((m) => m.id === activePkgManager)?.detected));
	const filteredPlugins = $derived(
		(packagesData.plugins || []).filter((p) =>
			hit(
				"plugins",
				p.name,
				p.id,
				p.feature,
				p.description,
				...(p.bins || []),
				...Object.values(p.packages || {}),
				...(p.providers || []).flatMap((pr) => [pr.name, pr.id, pr.description, ...(pr.bins || []), ...Object.values(pr.packages || {})]),
				"plugin package install dependencies"
			)
		)
	);
	const installedPluginCount = $derived((packagesData.plugins || []).filter((p) => p.installed).length);

	async function loadPackages() {
		try {
			const res = await apiListPackages();
			packagesData = {
				os: res?.os || "",
				detectedManager: res?.detectedManager || "",
				managers: Array.isArray(res?.managers) ? res.managers : [],
				plugins: Array.isArray(res?.plugins) ? res.plugins : [],
			};
			if (!selectedPkgManager && packagesData.detectedManager) selectedPkgManager = packagesData.detectedManager;
		} catch (err) {
			notifyError(err, "Failed to inspect plugins");
		} finally {
			packagesLoaded = true;
		}
	}

	async function installPlugin(plugin) {
		if (!plugin || installingPkg) return;
		installingPkg = plugin.id;
		pkgStatus = { ...pkgStatus, [plugin.id]: null };
		errorMsg = null;
		try {
			await apiInstallPackage(plugin.id, activePkgManager);
			showAlert(`${plugin.name} installed`, 3000);
			await loadPackages();
		} catch (err) {
			const msg = err?.message || `Failed to install ${plugin.name}`;
			pkgStatus = { ...pkgStatus, [plugin.id]: msg };
			showAlert(msg, 4500, "error");
		} finally {
			installingPkg = null;
		}
	}

	const hasStorageMatches = $derived(showCacheTotal || filteredCacheItems.length > 0 || showLocations);
	const hasAboutMatches = $derived(showAboutCard || showEnvironment || showResetAll);

	const totalSearchMatches = $derived(
		Number(hasAppearanceMatches) +
			groupedColors.length +
			Number(hasBlurMatches) +
			Number(hasAnimMatches) +
			Number(hasLayoutMatches || hasSortMatches || hasVisibilityMatches || hasInteractionMatches) +
			groupedKeybinds.length +
			Number(hasGeneralMatches) +
			associationEntries.length +
			filteredPlugins.length +
			Number(showIndexingSection) +
			Number(showUpdatesSection) +
			Number(hasStorageMatches) +
			Number(hasAboutMatches)
	);

	const rowCls = "rounded-sm first:rounded-t-2xl last:rounded-b-2xl bg-white/3 px-4 py-3 flex items-center justify-between gap-4";
	const colRowCls = "rounded-sm first:rounded-t-2xl last:rounded-b-2xl bg-white/3 px-4 py-3.5 flex flex-col gap-2.5";

	const notifyError = (err, fallback) => {
		const msg = err?.message || fallback;
		errorMsg = msg;
		showAlert(msg, 4500, "error");
	};

	function setThemeColor(key, val) {
		const clean = String(val || "").trim().toLowerCase();
		if (!clean) return;
		appConfig.set("theme", { [key]: clean }, { debounce: 120, bumpVersion: true });
	}

	function setBlur(patch, opts = {}) {
		appConfig.set("blur", patch, { debounce: 120, bumpVersion: true, ...opts });
	}

	function setAnim(patch, opts = {}) {
		appConfig.set("animations", patch, { debounce: 120, bumpVersion: true, ...opts });
	}

	async function resetEffects() {
		errorMsg = null;
		try {
			await Promise.all([appConfig.reset("blur"), appConfig.reset("animations")]);
			showAlert("Blur & motion reset to defaults", 2500);
		} catch (err) {
			notifyError(err, "Failed to reset blur & motion");
		}
	}

	const setAppearance = (patch, opts = {}) => appConfig.set("appearance", patch, { debounce: 180, bumpVersion: true, ...opts });
	const setFiles = (patch, opts = {}) => appConfig.set("files", patch, { debounce: 150, bumpVersion: true, ...opts });
	const setGeneral = (patch, opts = {}) => appConfig.set("general", patch, { debounce: 120, bumpVersion: true, ...opts });
	const setKeybind = (id, combo) => appConfig.set("keybinds", { [id]: combo }, { debounce: 0, bumpVersion: true });

	async function loadDefaults() {
		try {
			defaultsMap = (await apiGetDefaults()) || {};
			defaultsLoaded = true;
		} catch (err) {
			notifyError(err, "Failed to load default apps");
		}
	}

	async function refreshConfig() {
		errorMsg = null;
		try {
			await appConfig.load(true);
			homeDraft = appConfig.values.general.defaultHome || "";
		} catch (err) {
			notifyError(err, "Failed to load settings");
		}
	}

	async function resetSection(key) {
		errorMsg = null;
		capturingId = null;
		try {
			await appConfig.reset(key);
			if (key === "general") homeDraft = appConfig.values.general.defaultHome || "";
			showAlert(`${sectionMeta[key]?.title || "Settings"} reset to defaults`, 2500);
		} catch (err) {
			notifyError(err, "Failed to reset settings");
		}
	}

	async function resetEverything() {
		errorMsg = null;
		confirmResetAll = false;
		capturingId = null;
		try {
			await appConfig.reset();
			homeDraft = "";
			showAlert("All settings reset to defaults", 3000);
		} catch (err) {
			notifyError(err, "Failed to reset all settings");
		}
	}

	async function clearCache(target) {
		if (busyCache) return;
		busyCache = target;
		errorMsg = null;
		try {
			const res = await appConfig.clearCache(target);
			const freed = res?.cleared;
			const label = target === "all" ? "cache" : cacheItems.find((i) => i.id === target)?.label.toLowerCase() || target;
			showAlert(freed?.files ? `Cleared ${freed.files} ${freed.files === 1 ? "file" : "files"} (${formatBytes(freed.bytes)}) from ${label}` : `${label.charAt(0).toUpperCase() + label.slice(1)} is already empty`, 3000);
		} catch (err) {
			notifyError(err, "Failed to clear cache");
		} finally {
			busyCache = null;
		}
	}

	async function copyText(key, value) {
		if (!value) return;
		try {
			await copyClip(value);
			copiedKey = key;
			setTimeout(() => {
				if (copiedKey === key) copiedKey = null;
			}, 1500);
		} catch {}
	}

	function saveDefaultHome(val = homeDraft) {
		const trimmed = String(val || "").trim();
		const next = trimmed ? normalizeDirPath(trimmed) : "";
		homeDraft = next;
		setGeneral({ defaultHome: next }, { debounce: 0 });
		showAlert(next ? `Startup folder set to ${next}` : "Startup folder reset to system home", 2500);
	}

	function handleHomeKeydown(e) {
		if (e.key === "ArrowDown" && homeSuggestions.length) {
			e.preventDefault();
			homeSuggestionIdx = (homeSuggestionIdx + 1) % homeSuggestions.length;
		} else if (e.key === "ArrowUp" && homeSuggestions.length) {
			e.preventDefault();
			homeSuggestionIdx = (homeSuggestionIdx - 1 + homeSuggestions.length) % homeSuggestions.length;
		} else if (e.key === "Tab" && homeSuggestions.length) {
			e.preventDefault();
			homeDraft = `${homeSuggestions[homeSuggestionIdx].fullPath}/`;
		} else if (e.key === "Enter") {
			e.preventDefault();
			const pick = homeSuggestions[homeSuggestionIdx];
			const target = pick && !homeDraft.endsWith("/") && homeFocused ? pick.fullPath : homeDraft;
			homeFocused = false;
			saveDefaultHome(target);
		} else if (e.key === "Escape") {
			homeFocused = false;
		}
	}

	function openAssociationEditor(rawExt) {
		const clean = String(rawExt || "").trim().toLowerCase().replace(/^\./, "");
		if (!clean) return;
		modalExt = clean;
		modalOpen = true;
		newExtDraft = "";
	}

	async function removeAssociation(ext) {
		try {
			defaultsMap = await apiSetDefaultAppsList(ext, []);
			showAlert(`Removed default app for .${ext}`, 2500);
		} catch (err) {
			notifyError(err, "Failed to remove default app");
		}
	}

	$effect(() => {
		if (!capturingId) return;
		const id = capturingId;
		const onKey = (e) => {
			e.preventDefault();
			e.stopPropagation();
			if (e.key === "Escape") {
				capturingId = null;
				return;
			}
			const combo = eventToCombo(e);
			if (!combo) return;
			capturingId = null;
			setKeybind(id, combo);
			const def = KEYBIND_DEFS.find((d) => d.id === id);
			showAlert(`${def?.label || "Shortcut"} set to ${combo}`, 2000);
		};
		window.addEventListener("keydown", onKey, true);
		return () => window.removeEventListener("keydown", onKey, true);
	});

	$effect(() => {
		if (!homeFocused) {
			homeSuggestions = [];
			return;
		}
		const raw = homeDraft.trim().replace(/\\/g, "/");
		if (!raw.startsWith("/") && !isWinPath(raw)) {
			homeSuggestions = [];
			return;
		}
		const slash = raw.lastIndexOf("/");
		const parent = isWinPath(raw) ? (slash <= 2 ? `${raw.slice(0, 2)}/` : raw.slice(0, slash)) : (slash <= 0 ? "/" : raw.slice(0, slash));
		const query = raw.slice(slash + 1).toLowerCase();
		const controller = new AbortController();
		const timer = setTimeout(async () => {
			try {
				const entries = await apiFetchFiles(parent, controller.signal);
				if (controller.signal.aborted) return;
				homeSuggestions = entries
					.filter((item) => item.isDirectory && item.name.toLowerCase().startsWith(query))
					.sort((a, b) => a.name.localeCompare(b.name))
					.slice(0, 12)
					.map((item) => ({
						name: item.name,
						fullPath: parent.endsWith("/") ? `${parent}${item.name}` : `${parent}/${item.name}`,
					}));
				homeSuggestionIdx = 0;
			} catch {
				if (!controller.signal.aborted) homeSuggestions = [];
			}
		}, 120);
		return () => {
			clearTimeout(timer);
			controller.abort();
		};
	});

	$effect(() => {
		if ((activeSection === "associations" || isSearching) && !defaultsLoaded) loadDefaults();
	});

	$effect(() => {
		if ((activeSection === "plugins" || isSearching) && !packagesLoaded) loadPackages();
	});

	$effect(() => {
		if ((activeSection === "indexing" || isSearching) && !indexLoaded) loadIndexStatus();
	});

	$effect(() => {
		if (!isTauri || activeSection !== "indexing") return;
		let unlisten = null;
		let active = true;
		const timer = setInterval(() => {
			if (!active) return;
			if (["preparing", "running", "paused", "cancelling"].includes(indexState.status)) {
				loadIndexStatus();
			}
		}, 400);
		tauriListen("indexer:progress", (ev) => {
			if (!active || !ev?.payload) return;
			indexState = { ...indexState, ...ev.payload };
			if (["completed", "cancelled", "failed"].includes(ev.payload.status)) loadIndexStatus();
		}).then((fn) => {
			if (active) unlisten = fn;
			else fn();
		});
		return () => {
			active = false;
			clearInterval(timer);
			unlisten?.();
		};
	});

	$effect(() => {
		if (activeSection === "updates" && !updater.checkedAt && !updater.checking) {
			updater.check();
		}
	});

	$effect(() => {
		updater.logs.length;
		if (logsBoxEl) logsBoxEl.scrollTop = logsBoxEl.scrollHeight;
	});

	$effect(() => {
		if (!updater.currentCommit) updater.loadVersion();
	});

	async function runConfirmedUpdate() {
		confirmUpdateModal = false;
		try {
			const res = await updater.install();
			if (res?.openedBrowser) {
				showAlert("Opened download page in your browser", 3000);
			} else if (res?.installed) {
				showAlert(res.reused ? `Reused ${res.fileName} and updated /usr — restart app` : `Updated /usr from ${res.fileName} — restart app`, 5000);
			} else if (res?.path) {
				showAlert(res.reused ? `Using existing ${res.fileName} in Downloads` : `Downloaded ${res.fileName} to Downloads`, 4000);
			}
		} catch (err) {
			notifyError(err, "Failed to install update");
		}
	}

	let themesState = $state({ active: "default", themesDir: "", themes: [] });
	let themesLoaded = $state(false);
	let themeBusy = $state(false);
	let themePickerMode = $state(null);
	let syntaxThemeId = $state(readSavedSyntaxTheme());

	function chooseSyntaxTheme(id) {
		syntaxThemeId = id;
		saveSyntaxTheme(id);
	}

	async function loadThemesList() {
		if (!isTauri) {
			themesLoaded = true;
			return;
		}
		try {
			const res = await tauriInvoke("themes_list");
			if (res && typeof res === "object") themesState = res;
		} catch {}
		finally {
			themesLoaded = true;
		}
	}

	async function selectTheme(theme) {
		if (!isTauri || themeBusy) return;
		themeBusy = true;
		try {
			const res = await tauriInvoke("themes_set", { name: theme.id });
			if (res && typeof res === "object") themesState = res;
			if (theme.colors && typeof theme.colors === "object") {
				appConfig.set("theme", theme.colors, { debounce: 0, bumpVersion: true });
			} else if (theme.id === "default") {
				appConfig.reset("theme");
			}
			showAlert(`Switched theme to ${theme.name || theme.id}`, 2200);
		} catch (err) {
			notifyError(err, "Failed to switch theme");
		} finally {
			themeBusy = false;
		}
	}

	async function importThemeFromPath(src) {
		if (!isTauri || !src || themeBusy) return;
		themeBusy = true;
		try {
			const res = await tauriInvoke("themes_import", { sourcePath: src });
			if (res && typeof res === "object") themesState = res;
			showAlert("Theme imported", 2400);
		} catch (err) {
			notifyError(err, "Failed to import theme");
		} finally {
			themeBusy = false;
		}
	}

	async function removeTheme(name) {
		if (!isTauri || themeBusy) return;
		themeBusy = true;
		try {
			const res = await tauriInvoke("themes_delete", { name });
			if (res && typeof res === "object") themesState = res;
			showAlert(`Removed theme "${name}"`, 2200);
		} catch (err) {
			notifyError(err, "Failed to remove theme");
		} finally {
			themeBusy = false;
		}
	}

	onMount(() => {
		homeDraft = appConfig.values.general.defaultHome || "";
		refreshConfig();
		loadTerminals();
		loadThemesList();
	});
</script>

<main class="grow flex flex-col gap-1 pb-2 pr-2 min-w-0 select-none overflow-hidden">
	<PageHeader class="p-3 px-4" icon="cog" title="Settings" error={errorMsg} onDismissError={() => (errorMsg = null)}>
		{#if !isSearching && (activeSection === "appearance" || activeSection === "colors" || activeSection === "effects" || activeSection === "files" || activeSection === "general" || activeSection === "keybinds")}
			<Button variant="pill" size="xs" onclick={() => (activeSection === "effects" ? resetEffects() : resetSection(activeSection === "colors" ? "theme" : activeSection))} disabled={appConfig.saving}>
				{@html icons.get("rotateLeft", "size-3.5")}
				<span>Reset section</span>
			</Button>
		{:else if !isSearching && activeSection === "storage"}
			<Button variant="pill" size="xs" onclick={refreshConfig} disabled={appConfig.loading}>
				{@html icons.get("rotate", "size-3.5")}
				<span>Refresh</span>
			</Button>
		{/if}
	</PageHeader>

	<div class="grow flex gap-1 min-h-0 overflow-hidden">
		<aside use:hoverScroll class="w-72 shrink-0 bg-zinc-950/50 rounded-sm rounded-bl-2xl p-3 flex flex-col gap-4">
			{#each navGroups as group (group.label)}
				<div class="flex flex-col text-sm">
					<span class="text-zinc-400 pl-1">{group.label}</span>
					<div class="flex flex-col gap-1 w-full mt-2">
						{#each group.items as item (item.id)}
							{@const active = !isSearching && activeSection === item.id}
							<Button
								variant="nav"
								size="none"
								active={active}
								onclick={() => {
									settingsQuery = "";
									activeSection = item.id;
									capturingId = null;
									confirmResetAll = false;
								}}
								class="px-4 py-2 justify-between gap-2">
								<span class="flex items-center gap-3.5 min-w-0">
									<span class="size-5 shrink-0 flex items-center justify-center {active ? 'text-white' : 'text-zinc-400'}">
										{@html icons.get(item.icon, "size-5")}
									</span>
									<span class="truncate">{item.label}</span>
								</span>
								{#if item.id === "keybinds" && customKeybindCount > 0}
									<span class="text-xs px-1.5 py-0.5 rounded-full bg-white/10 text-zinc-300 tabular-nums shrink-0">{customKeybindCount}</span>
								{:else if item.id === "colors" && customColorCount > 0}
									<span class="text-xs px-1.5 py-0.5 rounded-full bg-white/10 text-zinc-300 tabular-nums shrink-0">{customColorCount}</span>
								{/if}
							</Button>
						{/each}
					</div>
				</div>
			{/each}

			<div class="mt-auto border-t border-white/5 pt-3 flex flex-col gap-1.5 text-xs">
				<div class="flex items-center justify-between gap-2">
					<span class="text-zinc-500">Version</span>
					<span class="text-xs text-zinc-300 tabular-nums truncate">
						v{updater.currentVersion}{#if updater.shortCommit} · {updater.shortCommit}{/if}
					</span>
				</div>
			</div>
		</aside>

		<section class="relative grow bg-zinc-950/50 rounded-sm rounded-br-2xl flex flex-col min-w-0 overflow-hidden">
			<div use:hoverScroll pr="4" class="grow min-h-0 overflow-y-auto p-4 flex flex-col gap-5">
				<div class="relative shrink-0">
					<Input title="Search settings" bind:value={settingsQuery} class="text-sm" />
					{#if settingsQuery}
						<Button
							variant="ghost"
							size="none"
							aria-label="Clear search"
							onclick={() => (settingsQuery = "")}
							class="absolute right-3 top-1/2 -translate-y-1/2 p-1.5 rounded-full bg-white/5 hover:bg-white/15">
							{@html icons.get("x", "size-3.5")}
						</Button>
					{/if}
				</div>

				{#if !isSearching}
					<div class="flex flex-col gap-0.5">
						<h3 class="text-sm font-medium text-white">{sectionMeta[activeSection].title}</h3>
						<p class="text-xs text-zinc-500">{sectionMeta[activeSection].desc}</p>
					</div>
				{:else if totalSearchMatches === 0}
					<p class="text-xs text-zinc-500 py-4">No settings match "{settingsQuery.trim()}".</p>
				{/if}

				{#if hasAppearanceMatches}
					<div class="flex flex-col gap-2">
						{#if isSearching}<span class="text-xs text-zinc-400">Appearance</span>{/if}
						<div class="flex flex-col gap-1">
							{#if showZoom}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-3">
										<div>
											<div class="text-sm text-zinc-200">Interface scale</div>
											<div class="text-xs text-zinc-500 mt-0.5">Scales text and controls across the app</div>
										</div>
										<span class="text-xs text-zinc-300 tabular-nums shrink-0">{Math.round(appConfig.values.appearance.zoom * 100)}%</span>
									</div>
									<Slider
										title="Interface scale"
										defaultValue={CONFIG_DEFAULTS.appearance.zoom}
										min={0.7}
										max={1.5}
										step={0.05}
										bind:value={() => appConfig.values.appearance.zoom, (v) => setAppearance({ zoom: v })} />
								</div>
							{/if}

							{#if showSidebarStyle}
								<div class={colRowCls}>
									<div>
										<div class="text-sm text-zinc-200">Sidebar style</div>
										<div class="text-xs text-zinc-500 mt-0.5">Choose between the classic grouped sidebar (Aside_0) and collapsible tree sidebar (Aside_1)</div>
									</div>
									<div class="w-fit">
										<Tabs
											items={[{ value: "classic", label: "Classic" }, { value: "tree", label: "Tree" }]}
											bind:value={() => appConfig.values.appearance.sidebarStyle || "classic", (v) => setAppearance({ sidebarStyle: v }, { debounce: 0 })} />
									</div>
								</div>
							{/if}

							{#if showSidebarWidth}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-3">
										<div>
											<div class="text-sm text-zinc-200">Sidebar width</div>
											<div class="text-xs text-zinc-500 mt-0.5">Drag the divider next to the sidebar or double-click to reset</div>
										</div>
										<span class="text-xs text-zinc-300 tabular-nums shrink-0">{appConfig.values.appearance.sidebarWidth}px</span>
									</div>
									<Slider
										title="Sidebar width"
										defaultValue={CONFIG_DEFAULTS.appearance.sidebarWidth}
										min={160}
										max={600}
										step={4}
										bind:value={() => appConfig.values.appearance.sidebarWidth, (v) => setAppearance({ sidebarWidth: v })} />
								</div>
							{/if}

							{#if showWindowOpacity}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-3">
										<div>
											<div class="text-sm text-zinc-200">Window opacity</div>
											<div class="text-xs text-zinc-500 mt-0.5">Adjusts background opacity in the desktop (Tauri) window</div>
										</div>
										<span class="text-xs text-zinc-300 tabular-nums shrink-0">{Math.round((appConfig.values.appearance.windowOpacity ?? CONFIG_DEFAULTS.appearance.windowOpacity) * 100)}%</span>
									</div>
									<Slider
										title="Window opacity"
										defaultValue={Math.round(CONFIG_DEFAULTS.appearance.windowOpacity * 100)}
										min={0}
										max={100}
										step={1}
										bind:value={() => Math.round((appConfig.values.appearance.windowOpacity ?? CONFIG_DEFAULTS.appearance.windowOpacity) * 100), (v) => setAppearance({ windowOpacity: v / 100 })} />
								</div>
							{/if}

							{#if showModalOpacity}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-3">
										<div>
											<div class="text-sm text-zinc-200">Modal opacity</div>
											<div class="text-xs text-zinc-500 mt-0.5">Adjusts background transparency for modals, popups, and floating dialogs</div>
										</div>
										<span class="text-xs text-zinc-300 tabular-nums shrink-0">{Math.round((appConfig.values.appearance.modalOpacity ?? CONFIG_DEFAULTS.appearance.modalOpacity) * 100)}%</span>
									</div>
									<Slider
										title="Modal opacity"
										defaultValue={Math.round(CONFIG_DEFAULTS.appearance.modalOpacity * 100)}
										min={0}
										max={100}
										step={1}
										bind:value={() => Math.round((appConfig.values.appearance.modalOpacity ?? CONFIG_DEFAULTS.appearance.modalOpacity) * 100), (v) => setAppearance({ modalOpacity: v / 100 })} />
								</div>
							{/if}

							{#if showBrightness}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-3">
										<div>
											<div class="text-sm text-zinc-200">Brightness</div>
											<div class="text-xs text-zinc-500 mt-0.5">Adjusts overall app brightness</div>
										</div>
										<span class="text-xs text-zinc-300 tabular-nums shrink-0">{appConfig.values.appearance.brightness ?? CONFIG_DEFAULTS.appearance.brightness}%</span>
									</div>
									<Slider
										title="Brightness"
										defaultValue={CONFIG_DEFAULTS.appearance.brightness}
										min={50}
										max={200}
										step={5}
										bind:value={() => appConfig.values.appearance.brightness ?? CONFIG_DEFAULTS.appearance.brightness, (v) => setAppearance({ brightness: v })} />
								</div>
							{/if}
						</div>
					</div>
				{/if}

				{#if groupedColors.length > 0}
					{#each groupedColors as [groupName, fields] (groupName)}
						<div class="flex flex-col gap-2">
							<span class="text-xs text-zinc-400">{isSearching ? `Colors · ${groupName}` : groupName}</span>
							<div class="flex flex-col gap-1">
								{#each fields as field (field.key)}
									{@const val = (appConfig.values.theme?.[field.key] ?? THEME_DEFAULTS[field.key]).toLowerCase()}
									<div class={rowCls}>
										<div class="min-w-0">
											<div class="text-sm text-zinc-200 truncate">{field.label}</div>
											<div class="text-xs text-zinc-500 mt-0.5">{field.desc}</div>
										</div>
										<ColorPicker
											value={val}
											defaultValue={THEME_DEFAULTS[field.key]}
											label={field.label}
											onchange={(next) => setThemeColor(field.key, next)} />
									</div>
								{/each}
							</div>
						</div>
					{/each}
				{/if}

				{#if hasBlurMatches}
					<div class="flex flex-col gap-2">
						<span class="text-xs text-zinc-400">{isSearching ? "Blur & motion · Blur" : "Blur"}</span>
						<div class="flex flex-col gap-1">
							{#if showBlurToggles}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Enable blur</div>
										<div class="text-xs text-zinc-500 mt-0.5">Apply backdrop blur to modals, menus, alerts, and overlays</div>
									</div>
									<Switch bind:checked={() => appConfig.values.blur.enabled, (v) => setBlur({ enabled: v }, { debounce: 0 })} />
								</div>
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Window blur</div>
										<div class="text-xs text-zinc-500 mt-0.5">Toggle native blur behind the desktop window (Windows/macOS/Hyprland). On Hyprland, blur strength uses decoration:blur:size in your compositor config.</div>
									</div>
									<Switch disabled={!appConfig.values.blur.enabled} bind:checked={() => appConfig.values.blur.windowEnabled, (v) => setBlur({ windowEnabled: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#each filteredBlurFields as field (field.key)}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-3">
										<div>
											<div class="text-sm text-zinc-200">{field.label}</div>
											<div class="text-xs text-zinc-500 mt-0.5">{field.desc}</div>
										</div>
										<span class="text-xs text-zinc-300 tabular-nums shrink-0">{appConfig.values.blur[field.key]}px</span>
									</div>
									<Slider
										title={field.label}
										defaultValue={BLUR_DEFAULTS[field.key]}
										min={field.min}
										max={field.max}
										step={field.step}
										bind:value={() => appConfig.values.blur[field.key], (v) => setBlur({ [field.key]: v })} />
								</div>
							{/each}
						</div>
					</div>
				{/if}

				{#if hasAnimMatches}
					<div class="flex flex-col gap-2">
						<span class="text-xs text-zinc-400">{isSearching ? "Blur & motion · Animations" : "Animations"}</span>
						<div class="flex flex-col gap-1">
							{#if showAnimToggles}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Enable animations</div>
										<div class="text-xs text-zinc-500 mt-0.5">Turn off to disable all transitions and motion</div>
									</div>
									<Switch bind:checked={() => appConfig.values.animations.enabled, (v) => setAnim({ enabled: v }, { debounce: 0 })} />
								</div>
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Pulse animations</div>
										<div class="text-xs text-zinc-500 mt-0.5">Loading skeletons and keybind capture indicator</div>
									</div>
									<Switch disabled={!appConfig.values.animations.enabled} bind:checked={() => appConfig.values.animations.pulse, (v) => setAnim({ pulse: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#each filteredAnimFields as field (field.key)}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-3">
										<div>
											<div class="text-sm text-zinc-200">{field.label}</div>
											<div class="text-xs text-zinc-500 mt-0.5">{field.desc}</div>
										</div>
										<span class="text-xs text-zinc-300 tabular-nums shrink-0">{appConfig.values.animations[field.key]}{field.unit}</span>
									</div>
									<Slider
										title={field.label}
										defaultValue={ANIM_DEFAULTS[field.key]}
										min={field.min}
										max={field.max}
										step={field.step}
										bind:value={() => appConfig.values.animations[field.key], (v) => setAnim({ [field.key]: v })} />
								</div>
							{/each}
						</div>
					</div>
				{/if}

				{#if hasLayoutMatches}
					<div class="flex flex-col gap-2">
						<span class="text-xs text-zinc-400">{isSearching ? "Files & view · Layout" : "Layout"}</span>
						<div class="flex flex-col gap-1">
							{#if showViewMode}
								<div class={colRowCls}>
									<span class="text-sm text-zinc-200">Default view mode</span>
									<div class="grid grid-cols-3 gap-2">
										{#each viewOptions as option (option.value)}
											{@const selected = appConfig.values.files.viewMode === option.value}
											<Button
												variant="raw"
												size="none"
												onclick={() => setFiles({ viewMode: option.value }, { debounce: 0 })}
												class="flex flex-col items-center gap-2 py-2.5 px-2 rounded-xl transition-colors cursor-pointer {selected ? 'bg-white/15 text-white' : 'bg-white/5 text-zinc-400 hover:bg-white/10 hover:text-zinc-200'}">
												{@html icons.get(option.icon, "size-5")}
												<span class="text-xs">{option.label}</span>
											</Button>
										{/each}
									</div>
								</div>
							{/if}

							{#if showGridSize}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-3">
										<div>
											<div class="text-sm text-zinc-200">Grid item size</div>
											<div class="text-xs text-zinc-500 mt-0.5">Minimum card width in grid view</div>
										</div>
										<span class="text-xs text-zinc-300 tabular-nums shrink-0">{appConfig.values.files.gridDisplaySize}px</span>
									</div>
									<Slider
										title="Grid item size"
										defaultValue={CONFIG_DEFAULTS.files.gridDisplaySize}
										min={120}
										max={500}
										step={10}
										bind:value={() => appConfig.values.files.gridDisplaySize, (v) => setFiles({ gridDisplaySize: v })} />
								</div>
							{/if}

							{#if showPerDirConfig}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Per-directory config</div>
										<div class="text-xs text-zinc-500 mt-0.5">Save view mode, grid size, sort, and group settings separately for each folder</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.perDirConfig, (v) => setFiles({ perDirConfig: v }, { debounce: 0 })} />
								</div>
							{/if}
						</div>
					</div>
				{/if}

				{#if hasSortMatches}
					<div class="flex flex-col gap-2">
						<span class="text-xs text-zinc-400">{isSearching ? "Files & view · Sorting & grouping" : "Sorting & grouping"}</span>
						<div class="flex flex-col gap-1">
							{#if showSortBy}
								<div class={colRowCls}>
									<div>
										<div class="text-sm text-zinc-200">Sort by</div>
										<div class="text-xs text-zinc-500 mt-0.5">Name, dates, size, type, extension, permissions, or owner</div>
									</div>
									<Dropdown
										options={sortByOptions}
										bind:selected={() => appConfig.values.files.sortKey, (v) => setFiles({ sortKey: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showSortDir}
								<div class={colRowCls}>
									<div>
										<div class="text-sm text-zinc-200">Sort direction</div>
										<div class="text-xs text-zinc-500 mt-0.5">Ascending or descending order</div>
									</div>
									<div class="w-fit">
										<Tabs
											items={sortOrderItems}
											bind:value={() => (appConfig.values.files.sortDir === -1 ? "desc" : "asc"), (v) => setFiles({ sortDir: v === "desc" ? -1 : 1 }, { debounce: 0 })} />
									</div>
								</div>
							{/if}

							{#if showGroupBy}
								<div class={colRowCls}>
									<div>
										<div class="text-sm text-zinc-200">Group by</div>
										<div class="text-xs text-zinc-500 mt-0.5">Organize items into sections by letter, type, extension, date, size, or permissions</div>
									</div>
									<Dropdown
										options={groupByOptions}
										bind:selected={() => appConfig.values.files.groupBy, (v) => setFiles({ groupBy: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showFoldersFirst}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Folders first</div>
										<div class="text-xs text-zinc-500 mt-0.5">Keep directories grouped above files</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.foldersFirst, (v) => setFiles({ foldersFirst: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showNaturalSort}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Natural sorting</div>
										<div class="text-xs text-zinc-500 mt-0.5">Order numbered names naturally (item 2 before item 10)</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.naturalSort, (v) => setFiles({ naturalSort: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showHiddenLast}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Hidden files last</div>
										<div class="text-xs text-zinc-500 mt-0.5">Place hidden and dot files after regular entries when sorting</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.hiddenLast, (v) => setFiles({ hiddenLast: v }, { debounce: 0 })} />
								</div>
							{/if}
						</div>
					</div>
				{/if}

				{#if hasVisibilityMatches}
					<div class="flex flex-col gap-2">
						<span class="text-xs text-zinc-400">{isSearching ? "Files & view · Visibility" : "Visibility & previews"}</span>
						<div class="flex flex-col gap-1">
							{#if showHiddenOpt}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Hidden files</div>
										<div class="text-xs text-zinc-500 mt-0.5">Show items marked hidden by the filesystem</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.showHidden, (v) => setFiles({ showHidden: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#if showDotFiles}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Dot files</div>
										<div class="text-xs text-zinc-500 mt-0.5">Show files and folders starting with a dot</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.showDotFiles, (v) => setFiles({ showDotFiles: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#if showFoldersOpt}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Folders</div>
										<div class="text-xs text-zinc-500 mt-0.5">Include directories in listings</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.showFolders, (v) => setFiles({ showFolders: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#if showExtensions}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">File extensions</div>
										<div class="text-xs text-zinc-500 mt-0.5">Display filename extensions in views</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.showExtensions, (v) => setFiles({ showExtensions: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#if showThumbnails}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Thumbnails</div>
										<div class="text-xs text-zinc-500 mt-0.5">Show previews for images, videos, and audio covers</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.showThumbnails, (v) => setFiles({ showThumbnails: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#if showApkIconsOpt}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">APK app icons</div>
										<div class="text-xs text-zinc-500 mt-0.5">Extract launcher icons from .apk files across local and device folders</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.showApkIcons ?? true, (v) => setFiles({ showApkIcons: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#if showHoverPreviews}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Hover previews</div>
										<div class="text-xs text-zinc-500 mt-0.5">Cycle video frames when hovering over thumbnails</div>
									</div>
									<Switch disabled={!appConfig.values.files.showThumbnails} bind:checked={() => appConfig.values.files.showHoverPreviews, (v) => setFiles({ showHoverPreviews: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#if showLoopGifs}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Loop GIFs</div>
										<div class="text-xs text-zinc-500 mt-0.5">Keep GIF thumbnails playing and looping</div>
									</div>
									<Switch disabled={!appConfig.values.files.showThumbnails} bind:checked={() => appConfig.values.files.loopGifs, (v) => setFiles({ loopGifs: v }, { debounce: 0 })} />
								</div>
							{/if}
							<div class={rowCls}>
								<div>
									<div class="text-sm text-zinc-200">Open media in built-in viewer</div>
									<div class="text-xs text-zinc-500 mt-0.5">Open supported images, videos, and audio inside the app instead of an external app</div>
								</div>
								<Switch bind:checked={() => appConfig.values.files.openMediaInApp ?? true, (v) => setFiles({ openMediaInApp: v }, { debounce: 0 })} />
							</div>
							{#if showHiddenBadges}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Hidden badges</div>
										<div class="text-xs text-zinc-500 mt-0.5">Display a badge on hidden items</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.showHiddenBadges, (v) => setFiles({ showHiddenBadges: v }, { debounce: 0 })} />
								</div>
							{/if}
						</div>
					</div>
				{/if}

				{#if hasInteractionMatches}
					<div class="flex flex-col gap-2">
						<span class="text-xs text-zinc-400">{isSearching ? "Files & view · Interaction & search" : "Interaction & search"}</span>
						<div class="flex flex-col gap-1">
							{#if showDoubleClick}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Double-click to open</div>
										<div class="text-xs text-zinc-500 mt-0.5">Turn off to open files and folders with a single click</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.doubleClickOpen, (v) => setFiles({ doubleClickOpen: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#if showSearchBarOpt}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Show search bar</div>
										<div class="text-xs text-zinc-500 mt-0.5">Keep the search toolbar expanded in Files</div>
									</div>
									<Switch bind:checked={() => appConfig.values.files.showSearch, (v) => setFiles({ showSearch: v }, { debounce: 0 })} />
								</div>
							{/if}
							{#if showSearchScope}
								<div class={colRowCls}>
									<div>
										<div class="text-sm text-zinc-200">Default search scope</div>
										<div class="text-xs text-zinc-500 mt-0.5">Search only the current folder or include subfolders</div>
									</div>
									<Dropdown
										options={searchScopeOptions}
										bind:selected={() => appConfig.values.files.searchScope, (v) => setFiles({ searchScope: v }, { debounce: 0 })} />
								</div>
							{/if}
						</div>
					</div>
				{/if}

				{#if groupedKeybinds.length > 0}
					{#each groupedKeybinds as [groupName, defs] (groupName)}
						<div class="flex flex-col gap-2">
							<span class="text-xs text-zinc-400">{isSearching ? `Keybinds · ${groupName}` : groupName}</span>
							<div class="flex flex-col gap-1">
								{#each defs as def (def.id)}
									{@const combo = appConfig.values.keybinds?.[def.id] ?? def.fallback}
									{@const isCustom = combo !== def.fallback}
									{@const isCapturing = capturingId === def.id}
									{@const conflict = keybindConflicts[def.id]}
									{@const tokens = formatKeybindTokens(combo)}
									<div class={rowCls}>
										<div class="min-w-0">
											<div class="flex flex-wrap items-center gap-2 min-w-0">
												<span class="text-sm text-zinc-200 truncate">{def.label}</span>
												{#if conflict}
													<span class="text-xs px-2 py-0.5 rounded-full bg-amber-400/15 text-amber-300 shrink-0">
														Conflicts with {conflict.join(", ")}
													</span>
												{/if}
											</div>
											<div class="text-xs text-zinc-500 mt-0.5">{def.desc}</div>
										</div>
										<div class="flex items-center gap-1.5 shrink-0">
											{#if isCapturing}
												<span class="px-3 py-1 rounded-full bg-white/15 text-xs text-white animate-pulse">Press keys…</span>
												<Button variant="default" size="xs" onclick={() => { setKeybind(def.id, ""); capturingId = null; }}>Clear</Button>
												<Button variant="default" size="xs" onclick={() => (capturingId = null)}>Cancel</Button>
											{:else}
												<Button
													variant="default"
													size="xs"
													onclick={() => (capturingId = def.id)}
													class="flex items-center gap-1">
													{#if tokens.length}
														{#each tokens as token}
															<span class="px-1.5 py-0.5 rounded-md bg-white/10 text-zinc-100 text-xs">{token}</span>
														{/each}
													{:else}
														<span class="text-zinc-500 px-1">Unbound</span>
													{/if}
												</Button>
												{#if isCustom}
													<Button
														variant="default"
														size="none"
														title="Reset to {DEFAULT_KEYBINDS[def.id]}"
														onclick={() => setKeybind(def.id, def.fallback)}
														class="p-1.5">
														{@html icons.get("rotateLeft", "size-3.5")}
													</Button>
												{/if}
											{/if}
										</div>
									</div>
								{/each}
							</div>
						</div>
					{/each}
				{/if}

				{#if hasGeneralMatches}
					<div class="flex flex-col gap-2">
						{#if isSearching}<span class="text-xs text-zinc-400">General</span>{/if}
						<div class="flex flex-col gap-1">
							{#if showStartupFolder}
								<div class={colRowCls}>
									<div class="flex items-start justify-between gap-3">
										<div>
											<label for="default-home-input" class="text-sm text-zinc-200">Startup folder</label>
											<div class="text-xs text-zinc-500 mt-0.5">Opened in new tabs and when no previous session exists. Leave blank for system home.</div>
										</div>
										{#if homeDraft}
											<Button variant="pill" size="xs" onclick={() => saveDefaultHome("")}>Use home</Button>
										{/if}
									</div>
									<div class="relative flex items-center gap-2">
										<input
											id="default-home-input"
											type="text"
											spellcheck="false"
											autocomplete="off"
											bind:value={homeDraft}
											placeholder={appConfig.info?.home || "/home/user"}
											onfocus={() => (homeFocused = true)}
											onblur={() => setTimeout(() => (homeFocused = false), 120)}
											onkeydown={handleHomeKeydown}
											class="min-w-0 grow px-3 py-2 rounded-xl bg-white/5 text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:bg-white/10 transition-colors" />
										<Button variant="default" size="md" onclick={() => (showHomePicker = true)} class="rounded-xl shrink-0">
											Browse
										</Button>
										<Button variant="primary" size="md" onclick={() => saveDefaultHome(homeDraft)} class="rounded-xl shrink-0">
											Save
										</Button>

										{#if homeFocused && homeSuggestions.length > 0}
											<div class="absolute z-40 left-0 right-16 top-full mt-1 p-1 bg-zinc-950/95 backdrop-blur-md border border-white/10 rounded-xl shadow-2xl max-h-56 overflow-y-auto">
												{#each homeSuggestions as suggestion, idx (suggestion.fullPath)}
													<Button
														variant="raw"
														size="none"
														onmouseenter={() => (homeSuggestionIdx = idx)}
														onmousedown={(e) => {
															e.preventDefault();
															homeDraft = `${suggestion.fullPath}/`;
														}}
														class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs flex items-center justify-between gap-2 cursor-pointer {idx === homeSuggestionIdx ? 'bg-white/10 text-white' : 'text-zinc-300 hover:bg-white/5'}">
														<span class="truncate">{suggestion.name}/</span>
														<span class="text-xs text-zinc-500 truncate">{suggestion.fullPath}</span>
													</Button>
												{/each}
											</div>
										{/if}
									</div>
								</div>
							{/if}

							{#if showRestoreTabs}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Restore tabs on launch</div>
										<div class="text-xs text-zinc-500 mt-0.5">Reopen previously active tabs when reloading</div>
									</div>
									<Switch bind:checked={() => appConfig.values.general.restoreTabs, (v) => setGeneral({ restoreTabs: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showRecentFilesSetting}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Show recent files on Home</div>
										<div class="text-xs text-zinc-500 mt-0.5">Display recently opened system files on the Home page</div>
									</div>
									<Switch bind:checked={() => Boolean(appConfig.values.general.showRecentFiles), (v) => setGeneral({ showRecentFiles: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showConfirmDelete}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Confirm permanent deletion</div>
										<div class="text-xs text-zinc-500 mt-0.5">Ask before permanently deleting files or emptying Trash</div>
									</div>
									<Switch bind:checked={() => appConfig.values.general.confirmPermanentDelete, (v) => setGeneral({ confirmPermanentDelete: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showModalsNewWindow}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Open modals in new windows</div>
										<div class="text-xs text-zinc-500 mt-0.5">Pop out dialogs and the operations window. On web, all modals open in separate browser windows.</div>
									</div>
									<Switch bind:checked={() => appConfig.values.general.modalsInNewWindow, (v) => setGeneral({ modalsInNewWindow: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showAutoHideOps}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Auto-hide operations modal</div>
										<div class="text-xs text-zinc-500 mt-0.5">Automatically close the operations popup or window when all transfers finish.</div>
									</div>
									<Switch bind:checked={() => appConfig.values.general.autoHideOpsModal ?? true, (v) => setGeneral({ autoHideOpsModal: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showPreferAdb}
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Prefer ADB over MTP</div>
										<div class="text-xs text-zinc-500 mt-0.5">Open Android devices using ADB when authorized for faster browsing and transfers. Right-click a device to choose ADB or MTP.</div>
									</div>
									<Switch bind:checked={() => appConfig.values.general.preferAdb ?? true, (v) => setGeneral({ preferAdb: v }, { debounce: 0 })} />
								</div>
							{/if}

							{#if showSizeUnits}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-4 flex-wrap">
										<div>
											<div class="text-sm text-zinc-200">Size units</div>
											<div class="text-xs text-zinc-500 mt-0.5 tabular-nums">
												Display file and disk sizes as binary/decimal bytes or bits (10 MB = {formatBytes(10_000_000)}).
											</div>
										</div>
										<Tabs
											items={sizeUnitOpts}
											value={appConfig.values.general.sizeUnit || "iec"}
											onchange={(val) => setGeneral({ sizeUnit: val }, { debounce: 0 })} />
									</div>
								</div>
							{/if}

							{#if showTrashModes}
								<div class={colRowCls}>
									<div>
										<div class="text-sm text-zinc-200">Trash destination</div>
										<div class="text-xs text-zinc-500 mt-0.5">Choose whether deleted items move to each device's trash folder or the host Trash.</div>
									</div>
									<div class="flex flex-col gap-2">
										{#each [
											{ key: "trashModeMtp", label: "MTP devices", desc: "Storage .Trash folder on the device or host Trash" },
											{ key: "trashModeAdb", label: "ADB devices", desc: "Storage .trash-storage folder on the device or host Trash" },
											{ key: "trashModeDrives", label: "External drives", desc: "Drive's .Trash folder or host Trash" },
										] as entry (entry.key)}
											<div class="flex items-center justify-between gap-3 py-1">
												<div class="min-w-0">
													<div class="text-xs text-zinc-200">{entry.label}</div>
													<div class="text-xs text-zinc-500">{entry.desc}</div>
												</div>
												<Tabs
													items={trashModeOpts}
													value={appConfig.values.general[entry.key] || "device"}
													onchange={(val) => setGeneral({ [entry.key]: val }, { debounce: 0 })} />
											</div>
										{/each}
									</div>
								</div>
							{/if}

							{#if showTerminalSection}
								<div class={colRowCls}>
									<div class="flex items-center justify-between gap-3">
										<div>
											<div class="text-sm text-zinc-200">Terminals</div>
											<div class="text-xs text-zinc-500 mt-0.5">Choose the default terminal and reorder priority for Open in Terminal</div>
										</div>
										<Button variant="pill" size="xs" onclick={loadTerminals}>Refresh</Button>
									</div>
									{#if !terminalsLoaded}
										<div class="text-xs text-zinc-500 py-2">Scanning installed terminals…</div>
									{:else if orderedTerminals.length === 0}
										<div class="text-xs text-zinc-500 py-2">No supported terminal emulators detected on PATH.</div>
									{:else}
										<div class="flex flex-col gap-1 mt-1">
											{#each orderedTerminals as term, i (term.id)}
												{@const isPref = (appConfig.values.general.preferredTerminal || "") === term.id || (!appConfig.values.general.preferredTerminal && i === 0)}
												<div class="px-3 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-white/5 flex items-center justify-between gap-3">
													<div class="min-w-0 flex items-center gap-2">
														<span class="text-xs text-zinc-500 tabular-nums w-4">{i + 1}</span>
														<div class="min-w-0">
															<div class="text-xs text-zinc-200 font-medium truncate">{term.name}</div>
															<div class="text-xs text-zinc-500 truncate">{term.bin}</div>
														</div>
													</div>
													<div class="flex items-center gap-1 shrink-0">
														<Button variant="icon-ghost" size="icon-xs" title="Move up" disabled={i === 0} onclick={() => moveTerminal(term.id, -1)}>
															{@html icons.get("arrowTop", "size-3")}
														</Button>
														<Button variant="icon-ghost" size="icon-xs" title="Move down" disabled={i === orderedTerminals.length - 1} onclick={() => moveTerminal(term.id, 1)}>
															{@html icons.get("arrowTop", "size-3 rotate-180")}
														</Button>
														<Button
															variant={isPref ? "pill-primary" : "pill"}
															size="xs"
															onclick={() => setPreferredTerminal(term.id)}>
															{isPref ? "Default" : "Set default"}
														</Button>
													</div>
												</div>
											{/each}
										</div>
									{/if}
								</div>
							{/if}
						</div>
					</div>
				{/if}

				{#if activeSection === "themes" || (isSearching && hit("themes", "theme import syntax highlighting colors code palette"))}
					<div class="flex flex-col gap-3">
						{#if isSearching}<span class="text-xs text-zinc-400">Themes</span>{/if}

						<div class="flex flex-col gap-2">
							<div class="flex items-center justify-between px-1">
								<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">Installed themes</span>
								<div class="flex items-center gap-1.5">
									{#if isTauri}
										<Button variant="default" size="xs" onclick={() => (themePickerMode = "dir")} class="inline-flex items-center gap-1.5">
											{@html icons.get("folder", "size-3.5")}
											<span>Import folder</span>
										</Button>
										<Button variant="default" size="xs" onclick={() => (themePickerMode = "file")} class="inline-flex items-center gap-1.5">
											{@html icons.get("upload", "size-3.5")}
											<span>Import .zip / .json</span>
										</Button>
										<Button variant="icon-ghost" size="icon-xs" title="Refresh themes" onclick={loadThemesList}>
											{@html icons.get("rotate", "size-3.5")}
										</Button>
									{/if}
								</div>
							</div>

							<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1 rounded-2xl overflow-hidden">
								{#each themesState.themes as th (th.id)}
									{@const isAct = themesState.active === th.id}
									<div class="px-4 py-3 flex items-center justify-between gap-3 transition-colors {isAct ? 'bg-white/12 text-white rounded-full' : 'rounded-sm bg-white/3 hover:bg-white/10 text-zinc-300'}">
										<Button variant="raw" size="none" onclick={() => selectTheme(th)} class="grow min-w-0 text-left flex items-center gap-3 cursor-pointer">
											<span class="size-7 rounded-lg bg-white/5 flex items-center justify-center shrink-0">
												{@html icons.get("picture", "size-4 text-zinc-300")}
											</span>
											<div class="flex flex-col min-w-0">
												<span class="text-sm font-medium truncate">{th.name || th.id}</span>
												<span class="text-xs text-zinc-500 truncate">{th.description || (th.builtin ? "Built-in" : "Imported")}</span>
											</div>
										</Button>
										<div class="flex items-center gap-1 shrink-0">
											{#if isAct}
												<span class="text-emerald-300">{@html icons.get("check", "size-4")}</span>
											{/if}
											{#if !th.builtin}
												<Button variant="icon-ghost" size="icon-xs" title="Remove theme" onclick={() => removeTheme(th.id)}>
													{@html icons.get("trash", "size-3.5")}
												</Button>
											{/if}
										</div>
									</div>
								{/each}
							</div>
						</div>

						<div class="flex flex-col gap-2">
							<span class="text-xs font-medium uppercase tracking-wider text-zinc-400 px-1">Syntax highlighting</span>
							<div class={colRowCls}>
								<div class="flex flex-wrap gap-1.5">
									{#each SYNTAX_THEMES as st (st.id)}
										<Button
											variant="raw"
											size="none"
											onclick={() => chooseSyntaxTheme(st.id)}
											class="px-3 py-1.5 rounded-full text-xs transition-colors cursor-pointer {syntaxThemeId === st.id ? 'bg-white/15 text-white' : 'bg-white/5 text-zinc-400 hover:bg-white/10 hover:text-zinc-200'}">
											{st.label}
										</Button>
									{/each}
								</div>
								<div class="mt-2 rounded-xl bg-black/40 p-3.5 overflow-x-auto">
									<pre class="text-xs leading-relaxed whitespace-pre">{@html highlightCode(SYNTAX_SAMPLE, "js", syntaxThemeId)}</pre>
								</div>
							</div>
						</div>
					</div>
				{/if}

				{#if activeSection === "associations" || (isSearching && associationEntries.length > 0)}
					<div class="flex flex-col gap-2">
						{#if isSearching}<span class="text-xs text-zinc-400">Default apps</span>{/if}
						{#if !isSearching}
							<form
								onsubmit={(e) => {
									e.preventDefault();
									openAssociationEditor(newExtDraft);
								}}
								class="flex items-center gap-2 mb-1">
								<input
									type="text"
									placeholder="Add extension (e.g. mp4, pdf, md)"
									bind:value={newExtDraft}
									class="min-w-0 grow px-3.5 py-2 rounded-xl bg-white/5 text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:bg-white/10 transition-colors" />
								<Button
									variant="primary"
									size="none"
									type="submit"
									disabled={!newExtDraft.trim()}
									class="px-3.5 py-2 rounded-xl text-xs flex items-center gap-1.5 shrink-0">
									{@html icons.get("plus", "size-3.5")}
									<span>Add</span>
								</Button>
							</form>
						{/if}

						{#if !defaultsLoaded}
							<div class="flex flex-col gap-1">
								{#each Array(4) as _}
									<div class="h-14 rounded-sm first:rounded-t-2xl last:rounded-b-2xl bg-white/3 animate-pulse"></div>
								{/each}
							</div>
						{:else if associationEntries.length === 0 && !isSearching}
							<p class="text-xs text-zinc-500 py-4">No custom file associations yet. Add an extension above.</p>
						{:else if associationEntries.length > 0}
							<div class="flex flex-col gap-1">
								{#each associationEntries as [ext, apps] (ext)}
									{@const list = Array.isArray(apps) ? apps : apps ? [apps] : []}
									{@const primary = list[0]}
									<div class={rowCls}>
										<div class="flex items-center gap-3 min-w-0">
											<span class="px-2.5 py-1 rounded-lg bg-white/5 text-xs font-medium text-zinc-100 shrink-0">.{ext}</span>
											<div class="min-w-0">
												<div class="text-sm text-zinc-200 truncate">{primary?.name || "System default"}</div>
												<div class="text-xs text-zinc-500 truncate">
													{primary?.command || "No command"}
													{#if list.length > 1}
														<span> · +{list.length - 1} fallback</span>
													{/if}
												</div>
											</div>
										</div>
										<div class="flex items-center gap-1.5 shrink-0">
											<Button variant="default" size="sm" onclick={() => openAssociationEditor(ext)} class="text-zinc-200">
												Edit
											</Button>
											<Button variant="default" size="none" aria-label={`Remove .${ext}`} title="Remove" onclick={() => removeAssociation(ext)} class="p-1.5 hover:bg-red-500/15 text-zinc-400 hover:text-red-300">
												{@html icons.get("trash", "size-3.5")}
											</Button>
										</div>
									</div>
								{/each}
							</div>
						{/if}
					</div>
				{/if}

				{#if activeSection === "plugins" || (isSearching && filteredPlugins.length > 0)}
					<div class="flex flex-col gap-3">
						{#if isSearching}<span class="text-xs text-zinc-400">Plugins</span>{/if}
						{#if !isSearching}
							<div class="rounded-2xl bg-white/3 px-4 py-3.5 flex flex-wrap items-center justify-between gap-3">
								<div class="min-w-0">
									<div class="flex items-center gap-2">
										<span class="text-xs text-zinc-400">System tools</span>
										{#if packagesLoaded}
											<span class="px-2 py-0.5 rounded-full bg-white/5 text-xs text-zinc-300 tabular-nums">
												{installedPluginCount}/{packagesData.plugins.length} ready
											</span>
										{/if}
									</div>
									<div class="text-sm text-zinc-200 mt-0.5">
										{#if packagesLoaded && packagesData.detectedManager}
											Detected package manager: <span class="text-white font-medium">{packagesData.detectedManager}</span>
										{:else if packagesLoaded}
											No supported package manager detected
										{:else}
											Checking system tools…
										{/if}
									</div>
								</div>
								<div class="flex items-center gap-2 shrink-0">
									{#if managerOptions.length > 0}
										<div class="w-52">
											<Dropdown
												options={managerOptions}
												selected={activePkgManager}
												searchable={true}
												searchPlaceholder="Filter package manager..."
												onSelect={(val) => (selectedPkgManager = val)} />
										</div>
									{/if}
									<Button variant="default" size="sm" onclick={loadPackages} title="Rescan installed tools" class="inline-flex items-center gap-1.5">
										{@html icons.get("rotate", "size-3.5")}
										<span>Refresh</span>
									</Button>
								</div>
							</div>
						{/if}

						{#if !packagesLoaded}
							<div class="flex flex-col gap-1">
								{#each Array(5) as _}
									<div class="h-24 rounded-sm first:rounded-t-2xl last:rounded-b-2xl bg-white/3 animate-pulse"></div>
								{/each}
							</div>
						{:else if filteredPlugins.length === 0 && !isSearching}
							<p class="text-xs text-zinc-500 py-4">No plugins available.</p>
						{:else if filteredPlugins.length > 0}
							<div class="flex flex-col gap-1">
								{#each filteredPlugins as plugin (plugin.id)}
									{@const hasProviders = Array.isArray(plugin.providers) && plugin.providers.length > 0 && !plugin.nativeBuiltin}
									{@const installedProvCount = hasProviders ? plugin.providers.filter((pr) => pr.installed).length : 0}
									{@const pkgName = plugin.packages?.[activePkgManager]}
									{@const cmd = plugin.commands?.[activePkgManager]}
									{@const note = pkgStatus[plugin.id]}
									<div class={colRowCls}>
										<div class="flex items-start justify-between gap-3">
											<div class="min-w-0">
												<div class="flex flex-wrap items-center gap-2">
													<span class="text-sm font-medium text-zinc-100">{plugin.name}</span>
													<span class="px-2 py-0.5 rounded-full bg-white/5 text-xs text-zinc-400">{plugin.feature}</span>
													{#if hasProviders}
														<span class="px-2 py-0.5 rounded-full bg-white/5 text-xs text-zinc-300 tabular-nums">
															{installedProvCount}/{plugin.providers.length} installed
														</span>
													{/if}
													{#if plugin.nativeBuiltin}
														<span class="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-xs">Built into OS</span>
													{:else if plugin.installed}
														<span class="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-xs">Installed</span>
													{:else}
														<span class="px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 text-xs">Missing</span>
													{/if}
												</div>
												<p class="text-xs text-zinc-400 mt-1 leading-relaxed">{plugin.description}</p>
												{#if !hasProviders && plugin.foundPath}
													<div class="text-xs text-zinc-500 mt-1 truncate" title={plugin.foundPath}>Detected at {plugin.foundPath}</div>
												{/if}
											</div>
											{#if !hasProviders && !plugin.installed && pkgName && isHostManagerSelected}
												<Button
													variant="pill-primary"
													size="sm"
													disabled={Boolean(installingPkg)}
													onclick={() => installPlugin(plugin)}
													class="shrink-0 bg-white/10 hover:bg-white/15">
													{@html icons.get("download", "size-3.5")}
													<span>{installingPkg === plugin.id ? "Installing…" : "Install"}</span>
												</Button>
											{:else if plugin.installed}
												<span class="text-xs text-emerald-400 flex items-center gap-1 shrink-0 pt-0.5">
													{@html icons.get("check", "size-3.5")}
													<span>Ready</span>
												</span>
											{/if}
										</div>

										{#if hasProviders}
											<div class="flex flex-col gap-1 mt-0.5">
												{#each plugin.providers as prov (prov.id)}
													{@const pPkg = prov.packages?.[activePkgManager]}
													{@const pCmd = prov.commands?.[activePkgManager]}
													{@const pNote = pkgStatus[prov.id]}
													<div class="rounded-sm first:rounded-t-xl last:rounded-b-xl bg-black/20 px-3 py-2.5 flex flex-col gap-2">
														<div class="flex items-start justify-between gap-3">
															<div class="min-w-0">
																<div class="flex flex-wrap items-center gap-2">
																	<span class="text-xs font-medium text-zinc-100">{prov.name}</span>
																	{#if prov.installed}
																		<span class="px-1.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-[11px]">Installed</span>
																	{:else}
																		<span class="px-1.5 py-0.5 rounded-full bg-white/5 text-zinc-400 text-[11px]">Not installed</span>
																	{/if}
																</div>
																{#if prov.description}
																	<p class="text-xs text-zinc-400 mt-0.5 leading-relaxed">{prov.description}</p>
																{/if}
																{#if prov.foundPath}
																	<div class="text-[11px] text-zinc-500 mt-0.5 truncate" title={prov.foundPath}>Detected at {prov.foundPath}</div>
																{/if}
															</div>
															{#if !prov.installed && pPkg && isHostManagerSelected}
																<Button
																	variant="pill-primary"
																	size="xs"
																	disabled={Boolean(installingPkg)}
																	onclick={() => installPlugin(prov)}
																	class="shrink-0 bg-white/10 hover:bg-white/15">
																	{@html icons.get("download", "size-3")}
																	<span>{installingPkg === prov.id ? "Installing…" : "Install"}</span>
																</Button>
															{:else if prov.installed}
																<span class="text-xs text-emerald-400 flex items-center gap-1 shrink-0 pt-0.5">
																	{@html icons.get("check", "size-3.5")}
																	<span>Ready</span>
																</span>
															{/if}
														</div>
														{#if pCmd}
															<div class="rounded-lg bg-black/25 px-2.5 py-1.5 flex items-center justify-between gap-3">
																<div class="text-xs text-zinc-200 select-all break-all min-w-0">{pCmd}</div>
																<Button
																	variant="default"
																	size="xs"
																	onclick={() => copyText(`plugin:${prov.id}`, pCmd)}
																	class="shrink-0 inline-flex items-center gap-1">
																	{@html icons.get(copiedKey === `plugin:${prov.id}` ? "check" : "copy", "size-3")}
																	<span>{copiedKey === `plugin:${prov.id}` ? "Copied" : "Copy"}</span>
																</Button>
															</div>
														{:else}
															<div class="text-xs text-zinc-500">No package mapped for {activePkgManager}.</div>
														{/if}
														{#if pNote}
															<div class="rounded-lg bg-red-500/10 px-2.5 py-1.5 text-xs text-red-300 select-all break-words">{pNote}</div>
														{/if}
													</div>
												{/each}
											</div>
										{:else if cmd}
											<div class="rounded-xl bg-black/25 px-3 py-2 flex items-center justify-between gap-3">
												<div class="text-xs text-zinc-200 select-all break-all min-w-0">{cmd}</div>
												<Button
													variant="default"
													size="xs"
													onclick={() => copyText(`plugin:${plugin.id}`, cmd)}
													class="shrink-0 inline-flex items-center gap-1">
													{@html icons.get(copiedKey === `plugin:${plugin.id}` ? "check" : "copy", "size-3")}
													<span>{copiedKey === `plugin:${plugin.id}` ? "Copied" : "Copy"}</span>
												</Button>
											</div>
										{:else if !plugin.nativeBuiltin}
											<div class="text-xs text-zinc-500">No package mapped for {activePkgManager}.</div>
										{/if}

										{#if note}
											<div class="rounded-xl bg-red-500/10 px-3 py-2 text-xs text-red-300 select-all break-words">{note}</div>
										{/if}
									</div>
								{/each}
							</div>
						{/if}
					</div>
				{/if}

				{#if activeSection === "indexing" || (isSearching && showIndexingSection)}
					<div class="flex flex-col gap-3">
						{#if isSearching}<span class="text-xs text-zinc-400">Indexing</span>{/if}
						<div class="flex flex-col gap-1">
							<div class={rowCls}>
								<div>
									<div class="text-sm text-zinc-200">Enable file indexing</div>
									<div class="text-xs text-zinc-500 mt-0.5">Builds the metadata index used by Analytics. Turning this off disables analytics reports.</div>
								</div>
								<Switch bind:checked={() => appConfig.values.general.indexEnabled ?? true, (v) => setGeneral({ indexEnabled: v }, { debounce: 0 })} />
							</div>
							<div class={rowCls}>
								<div>
									<div class="text-sm text-zinc-200">Silent background indexing</div>
									<div class="text-xs text-zinc-500 mt-0.5">Periodically refresh the index quietly in the background using throttled workers.</div>
								</div>
								<Switch bind:checked={() => appConfig.values.general.indexBackground ?? false, (v) => setGeneral({ indexBackground: v }, { debounce: 0 })} />
							</div>
							<div class={colRowCls}>
								<div class="flex items-center justify-between gap-3">
									<div>
										<div class="text-sm text-zinc-200">Background run interval</div>
										<div class="text-xs text-zinc-500 mt-0.5">How often the background indexer checks for modified directories.</div>
									</div>
									<span class="text-xs text-zinc-300 tabular-nums">{appConfig.values.general.indexIntervalMins ?? 30} min</span>
								</div>
								<Slider
									min={5}
									max={180}
									step={5}
									defaultValue={30}
									bind:value={() => appConfig.values.general.indexIntervalMins ?? 30, (v) => setGeneral({ indexIntervalMins: v }, { debounce: 100 })} />
							</div>
							<div class={colRowCls}>
								<div class="flex items-center justify-between gap-3">
									<div>
										<div class="text-sm text-zinc-200">Worker threads</div>
										<div class="text-xs text-zinc-500 mt-0.5">Higher values finish faster but use more CPU cores.</div>
									</div>
									<span class="text-xs text-zinc-300 tabular-nums">{appConfig.values.general.indexThreads ?? 2} / {indexState.cores || 4}</span>
								</div>
								<Slider
									min={1}
									max={Math.max(1, indexState.cores || 4)}
									step={1}
									defaultValue={2}
									bind:value={() => appConfig.values.general.indexThreads ?? 2, (v) => {
										setGeneral({ indexThreads: v }, { debounce: 100 });
										if (isTauri && ["running", "paused"].includes(indexState.status)) {
											tauriInvoke("indexer_tune", { threads: v, delayMs: null }).catch(() => {});
										}
									}} />
							</div>
							<div class={colRowCls}>
								<div class="flex items-center justify-between gap-3">
									<div>
										<div class="text-sm text-zinc-200">I/O throttle delay</div>
										<div class="text-xs text-zinc-500 mt-0.5">Pause between directories to reduce disk bandwidth pressure (0 ms = maximum speed).</div>
									</div>
									<span class="text-xs text-zinc-300 tabular-nums">{appConfig.values.general.indexDelayMs ?? 5} ms</span>
								</div>
								<Slider
									min={0}
									max={100}
									step={1}
									defaultValue={5}
									bind:value={() => appConfig.values.general.indexDelayMs ?? 5, (v) => {
										setGeneral({ indexDelayMs: v }, { debounce: 100 });
										if (isTauri && ["running", "paused"].includes(indexState.status)) {
											tauriInvoke("indexer_tune", { threads: null, delayMs: v }).catch(() => {});
										}
									}} />
							</div>
						</div>

						<div class="rounded-2xl bg-white/3 px-4 py-4 flex flex-col gap-3">
							<div class="flex flex-wrap items-center justify-between gap-3">
								<div class="min-w-0">
									<div class="flex items-center gap-2">
										<span class="text-sm font-medium text-zinc-100 capitalize">{indexState.status}</span>
										{#if indexState.indexExists}
											<span class="px-2 py-0.5 rounded-full bg-white/5 text-xs text-zinc-300 tabular-nums">{formatBytes(indexState.indexSizeBytes)}</span>
										{/if}
									</div>
									<div class="text-xs text-zinc-400 mt-1 tabular-nums">
										{(indexState.files || 0).toLocaleString()} files · {(indexState.dirs || 0).toLocaleString()} folders{#if indexState.reusedDirs} ({indexState.reusedDirs.toLocaleString()} unchanged){/if} · {formatBytes(indexState.bytes || 0)}
										{#if indexState.lastIndexedAt}
											· Updated {new Date(indexState.lastIndexedAt).toLocaleString()}
										{/if}
									</div>
								</div>
								<div class="flex items-center gap-2 shrink-0">
									{#if indexState.status === "running"}
										<Button variant="default" size="sm" onclick={() => controlIndexer("pause")}>Pause</Button>
										<Button variant="danger" size="sm" class="rounded-full" onclick={() => controlIndexer("cancel")}>Cancel</Button>
									{:else if indexState.status === "paused"}
										<Button variant="pill-primary" size="sm" onclick={() => controlIndexer("resume")} class="bg-white/10 hover:bg-white/15">Resume</Button>
										<Button variant="danger" size="sm" class="rounded-full" onclick={() => controlIndexer("cancel")}>Cancel</Button>
									{:else}
										<Button
											variant="pill-primary"
											size="sm"
											disabled={!isTauri || !(appConfig.values.general.indexEnabled ?? true)}
											onclick={startIndexer}
											class="bg-white/10 hover:bg-white/15">
											{@html icons.get("play", "size-3.5")}
											<span>Index now</span>
										</Button>
									{/if}
								</div>
							</div>
							{#if indexState.error}
								<div class="px-3.5 py-2.5 rounded-xl bg-red-500/10 border border-red-500/15 text-xs text-red-300 break-words">{indexState.error}</div>
							{/if}
						</div>
					</div>
				{/if}

				{#if activeSection === "updates" || (isSearching && showUpdatesSection)}
					<div class="flex flex-col gap-3">
						{#if isSearching}<span class="text-xs text-zinc-400">Updates</span>{/if}
						{#if isTauri && !updater.systemInstalled && updater.installOs === "linux"}
							<div class="flex flex-col gap-1">
								<div class={rowCls}>
									<div>
										<div class="text-sm text-zinc-200">Release channel</div>
										<div class="text-xs text-zinc-500 mt-0.5">Choose whether to install the latest versioned release or the nightly commit build.</div>
									</div>
									<Tabs
										items={updateChannelItems}
										value={appConfig.values.general.updateChannel || "releases"}
										onchange={(v) => {
											setGeneral({ updateChannel: v }, { debounce: 0 });
											updater.check(v);
										}} />
								</div>
							</div>

							<div class="rounded-2xl bg-white/3 px-4 py-4 flex flex-col gap-3">
								<div class="flex flex-wrap items-center justify-between gap-3">
									<div class="min-w-0">
										<div class="flex items-center gap-2">
											<span class="text-sm font-medium text-zinc-100">Install Cavira Files</span>
											<span class="px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 text-xs">Not installed in /usr/bin</span>
										</div>
										<div class="text-xs text-zinc-500 mt-1">
											Running portable v{updater.currentVersion}{#if updater.shortCommit} · {updater.shortCommit}{/if}. Install to <span class="text-zinc-300">/usr/bin/files</span> to enable in-app updates and desktop integration.
										</div>
									</div>
									<div class="flex items-center gap-2 shrink-0">
										<Button variant="default" size="sm" disabled={updater.checking} onclick={() => updater.check()} class="inline-flex items-center gap-1.5">
											{@html icons.get("rotate", updater.checking ? "size-3.5 animate-spin" : "size-3.5")}
											<span>Refresh</span>
										</Button>
										{#if updater.latest?.url}
											<Button
												variant="default"
												size="sm"
												onclick={() => updater.openUrl(updater.latest.run?.url || updater.latest.url).catch((e) => notifyError(e, "Failed to open browser"))}
												class="inline-flex items-center gap-1.5">
												{@html icons.get("urlLink", "size-3.5")}
												<span>Open release</span>
											</Button>
										{/if}
										{#if updater.needsRestart}
											<Button variant="pill-primary" size="sm" onclick={() => updater.restart().catch((e) => notifyError(e, "Failed to restart"))} class="bg-emerald-500/20 hover:bg-emerald-500/30 text-emerald-200">
												{@html icons.get("rotate", "size-3.5")}
												<span>Restart</span>
											</Button>
										{:else}
											<Button
												variant="pill-primary"
												size="sm"
												disabled={updater.installing || updater.checking || !updater.latest}
												onclick={() => updater.install().catch((e) => notifyError(e, "Failed to install"))}
												class="bg-white/10 hover:bg-white/15">
												{@html icons.get("download", "size-3.5")}
												<span>{updater.installing ? "Installing…" : "Install to /usr"}</span>
											</Button>
										{/if}
									</div>
								</div>

								{#if updater.latest}
									{@const pkgName = updater.latest.asset?.name || "files-x86_64.zst"}
									{@const appImageName = pkgName.replace(/\.zst$/i, ".appimage")}
									{@const appImageUrl = updater.latest.channel === "commits" ? `https://github.com/CaviraOSS/Files/releases/download/nightly/${appImageName}` : `https://github.com/CaviraOSS/Files/releases/download/${updater.latest.version}/${appImageName}`}
									<div class="border-t border-white/5 pt-3 flex flex-col gap-2 text-xs">
										<div class="flex flex-wrap items-center justify-between gap-2">
											<span class="text-zinc-400">System package: <span class="text-zinc-200">{pkgName}</span></span>
											<Button
												variant="default"
												size="xs"
												onclick={() => updater.openUrl(appImageUrl).catch((e) => notifyError(e, "Failed to open download"))}
												class="inline-flex items-center gap-1.5">
												{@html icons.get("download", "size-3")}
												<span>Download AppImage</span>
											</Button>
										</div>
										<div class="text-zinc-500">Installing extracts the package into <span class="text-zinc-300">/usr</span> after asking for administrator authorization.</div>
									</div>
								{/if}

								{#if updater.error}
									<div class="px-3.5 py-2.5 rounded-xl bg-red-500/10 border border-red-500/15 text-xs text-red-300 break-words select-text">{updater.error}</div>
								{/if}

								{#if updater.logs.length > 0}
									<div bind:this={logsBoxEl} class="rounded-xl bg-black/25 px-3 py-2 max-h-36 overflow-y-auto flex flex-col gap-1 text-xs select-text">
										{#each updater.logs as entry (entry.id)}
											<div class="flex items-start gap-2 min-w-0">
												<span class="text-zinc-500 shrink-0 tabular-nums">{entry.time}</span>
												<span class="min-w-0 break-words {entry.level === 'error' ? 'text-red-300' : 'text-zinc-300'}">{entry.msg}</span>
											</div>
										{/each}
									</div>
								{/if}
							</div>
						{:else}
						<div class="flex flex-col gap-1">
							<div class={rowCls}>
								<div>
									<div class="text-sm text-zinc-200">Update channel</div>
									<div class="text-xs text-zinc-500 mt-0.5">Releases tracks versioned builds. Commits tracks the latest build artifact on main.</div>
								</div>
								<Tabs
									items={updateChannelItems}
									value={appConfig.values.general.updateChannel || "releases"}
									onchange={(v) => {
										setGeneral({ updateChannel: v }, { debounce: 0 });
										updater.check(v);
									}} />
							</div>
							<div class={rowCls}>
								<div>
									<div class="text-sm text-zinc-200">Check for updates on launch</div>
									<div class="text-xs text-zinc-500 mt-0.5">Checks silently at startup and notifies you without installing automatically.</div>
								</div>
								<Switch bind:checked={() => appConfig.values.general.checkUpdatesOnBoot ?? true, (v) => setGeneral({ checkUpdatesOnBoot: v }, { debounce: 0 })} />
							</div>
							<div class={rowCls}>
								<div>
									<div class="text-sm text-zinc-200">Auto-update</div>
									<div class="text-xs text-zinc-500 mt-0.5">Automatically download and install available updates without asking.</div>
								</div>
								<Switch bind:checked={() => appConfig.values.general.autoUpdate ?? false, (v) => setGeneral({ autoUpdate: v }, { debounce: 0 })} />
							</div>
						</div>

						<div class="rounded-2xl bg-white/3 px-4 py-4 flex flex-col gap-3">
							<div class="flex flex-wrap items-center justify-between gap-3">
								<div class="min-w-0">
									<div class="flex items-center gap-2">
										<span class="text-xs text-zinc-400">Installed</span>
										<span class="px-2 py-0.5 rounded-full bg-white/5 text-xs text-zinc-200 tabular-nums">
										v{updater.currentVersion}{#if updater.shortCommit} · {updater.shortCommit}{/if}
									</span>
										{#if updater.checking}
											<span class="px-2 py-0.5 rounded-full bg-white/5 text-xs text-zinc-400">Checking…</span>
										{:else if updater.available}
											<span class="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-xs">Update available</span>
										{:else if updater.latest}
											<span class="px-2 py-0.5 rounded-full bg-white/5 text-xs text-zinc-300">Up to date</span>
										{/if}
									</div>
									{#if updater.checkedAt}
										<div class="text-xs text-zinc-500 mt-1">Last checked {new Date(updater.checkedAt).toLocaleTimeString()}</div>
									{/if}
								</div>
								<div class="flex items-center gap-2 shrink-0">
									<Button variant="default" size="sm" disabled={updater.checking} onclick={() => updater.check()} class="inline-flex items-center gap-1.5">
										{@html icons.get("rotate", updater.checking ? "size-3.5 animate-spin" : "size-3.5")}
										<span>Refresh</span>
									</Button>
									{#if updater.latest?.url}
										<Button
											variant="default"
											size="sm"
											onclick={() => updater.openUrl(updater.latest.run?.url || updater.latest.url).catch((e) => notifyError(e, "Failed to open browser"))}
											class="inline-flex items-center gap-1.5">
											{@html icons.get("urlLink", "size-3.5")}
											<span>Open in browser</span>
										</Button>
									{/if}
									{#if updater.needsRestart}
										<Button variant="pill-primary" size="sm" onclick={() => updater.restart().catch((e) => notifyError(e, "Failed to restart"))} class="bg-emerald-500/20 hover:bg-emerald-500/30 text-emerald-200">
											{@html icons.get("rotate", "size-3.5")}
											<span>Restart</span>
										</Button>
									{:else if updater.available && updater.latest}
										<Button variant="pill-primary" size="sm" disabled={updater.installing} onclick={() => (confirmUpdateModal = true)} class="bg-white/10 hover:bg-white/15">
											{@html icons.get("download", "size-3.5")}
											<span>{updater.installing ? "Downloading…" : "Update"}</span>
										</Button>
									{/if}
								</div>
							</div>

							{#if updater.error}
								<div class="px-3.5 py-2.5 rounded-xl bg-red-500/10 border border-red-500/15 text-xs text-red-300 break-words">{updater.error}</div>
							{/if}

							{#if updater.logs.length > 0}
								<div bind:this={logsBoxEl} class="rounded-xl bg-black/25 px-3 py-2 max-h-36 overflow-y-auto flex flex-col gap-1 text-xs select-text">
									{#each updater.logs as entry (entry.id)}
										<div class="flex items-start gap-2 min-w-0">
											<span class="text-zinc-500 shrink-0 tabular-nums">{entry.time}</span>
											<span class="min-w-0 break-words {entry.level === 'error' ? 'text-red-300' : 'text-zinc-300'}">{entry.msg}</span>
										</div>
									{/each}
								</div>
							{/if}

							{#if updater.latest?.channel === "releases"}
								<div class="border-t border-white/5 pt-3 flex flex-col gap-1.5 text-xs">
									<div class="flex items-center justify-between gap-3">
										<span class="text-sm font-medium text-zinc-100">Release {updater.latest.version}</span>
										{#if updater.latest.publishedAt}
											<span class="text-zinc-500 tabular-nums">{new Date(updater.latest.publishedAt).toLocaleDateString()}</span>
										{/if}
									</div>
									{#if updater.latest.asset}
										<div class="text-zinc-400">
											Package: <span class="text-zinc-200">{updater.latest.asset.name}</span>
											{#if updater.latest.asset.size}
												<span class="text-zinc-500"> · {formatBytes(updater.latest.asset.size)}</span>
											{/if}
										</div>
									{/if}
								</div>
							{:else if updater.latest?.channel === "commits"}
								<div class="border-t border-white/5 pt-3 flex flex-col gap-1.5 text-xs">
									<div class="flex items-center justify-between gap-3">
										<span class="text-sm font-medium text-zinc-100 truncate">{updater.latest.message || updater.latest.shortSha}</span>
										<span class="px-2 py-0.5 rounded-full bg-white/5 text-zinc-300 shrink-0 tabular-nums">{updater.latest.shortSha}</span>
									</div>
									<div class="text-zinc-400">
										{#if updater.latest.author}{updater.latest.author}{/if}
										{#if updater.latest.publishedAt} · {new Date(updater.latest.publishedAt).toLocaleString()}{/if}
									</div>
									{#if updater.latest.run}
										<div class="text-zinc-400">
											Workflow: <span class="text-zinc-200">{updater.latest.run.name}</span>
											<span class="text-zinc-500"> · {updater.latest.run.conclusion || updater.latest.run.status}</span>
										</div>
									{/if}
									{#if updater.latest.artifact}
										<div class="text-zinc-400">
											Artifact: <span class="text-zinc-200">{updater.latest.artifact.name}</span>
											{#if updater.latest.artifact.size}
												<span class="text-zinc-500"> · {formatBytes(updater.latest.artifact.size)}</span>
											{/if}
										</div>
									{:else}
										<div class="text-zinc-500">No build artifact ready for this platform yet.</div>
									{/if}
								</div>
							{/if}
						</div>
						{/if}
					</div>
				{/if}

				{#if confirmUpdateModal && updater.latest}
					<Modal
						size="sm"
						z="z-130"
						icon="download"
						title="Update Cavira Files?"
						subtitle={updater.latest.channel === "releases" ? `Version ${updater.latest.version}` : `Commit ${updater.latest.shortSha}`}
						bodyClass="px-6 pb-4 text-xs text-zinc-300 leading-relaxed"
						onClose={() => (confirmUpdateModal = false)}>
						{#if updater.latest.channel === "releases"}
							Download {updater.latest.asset?.name || updater.latest.version} from GitHub Releases? The installer will be saved to your Downloads folder and opened when ready.
						{:else}
							Download the latest nightly build for commit {updater.latest.shortSha}? The file will be saved to your Downloads folder and opened when ready.
						{/if}
						{#snippet footer()}
							<Button variant="pill" size="none" onclick={() => (confirmUpdateModal = false)} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
							<Button variant="pill-primary" size="none" onclick={runConfirmedUpdate} class="px-5 py-2 border border-white/15 text-xs">
								Download update
							</Button>
						{/snippet}
					</Modal>
				{/if}

				{#if hasStorageMatches}
					<div class="flex flex-col gap-3">
						{#if isSearching}<span class="text-xs text-zinc-400">Storage & cache</span>{/if}
						{#if showCacheTotal}
							<div class="rounded-2xl bg-white/3 px-4 py-3.5 flex items-center justify-between gap-4">
								<div class="min-w-0">
									<div class="text-xs text-zinc-400">Total cached data</div>
									<div class="flex items-baseline gap-2 mt-0.5 tabular-nums">
										<span class="text-xl font-medium text-white">{formatBytes(totalCacheBytes)}</span>
										<span class="text-xs text-zinc-500">{totalCacheFiles} {totalCacheFiles === 1 ? "file" : "files"}</span>
									</div>
								</div>
								<Button
									variant="pill-primary"
									size="none"
									disabled={Boolean(busyCache) || totalCacheFiles === 0}
									onclick={() => clearCache("all")}
									class="px-3.5 py-1.5 text-xs bg-white/10 hover:bg-white/15 shrink-0">
									{@html icons.get("trash", "size-3.5")}
									<span>{busyCache === "all" ? "Clearing…" : "Clear all"}</span>
								</Button>
							</div>
						{/if}

						{#if filteredCacheItems.length > 0}
							<div class="flex flex-col gap-1">
								{#each filteredCacheItems as item (item.id)}
									{@const stat = appConfig.cache?.[item.id]}
									<div class={rowCls}>
										<div class="flex items-start gap-3 min-w-0">
											<div class="size-8 rounded-lg bg-white/5 flex items-center justify-center text-zinc-300 shrink-0 mt-0.5">
												{@html icons.get(item.icon, "size-4")}
											</div>
											<div class="min-w-0">
												<div class="text-sm text-zinc-200">{item.label}</div>
												<div class="text-xs text-zinc-500 mt-0.5">{item.desc}</div>
												<div class="text-xs text-zinc-400 mt-1 tabular-nums">
													{stat ? `${formatBytes(stat.bytes)} · ${stat.files} ${stat.files === 1 ? "file" : "files"}` : "Calculating…"}
												</div>
											</div>
										</div>
										<Button
											variant="default"
											size="sm"
											disabled={Boolean(busyCache) || !stat?.files}
											onclick={() => clearCache(item.id)}
											class="shrink-0">
											{busyCache === item.id ? "Clearing…" : "Clear"}
										</Button>
									</div>
								{/each}
							</div>
						{/if}

						{#if showLocations && appConfig.info}
							<div class="flex flex-col gap-2 border-t border-white/5 pt-4">
								<span class="text-xs text-zinc-400">Locations</span>
								<div class="flex flex-col gap-1">
									{#each [
										{ id: "cacheDir", label: "Cache directory", val: appConfig.info.cacheDir },
										{ id: "dataDir", label: "Database directory", val: appConfig.info.dataDir },
									] as entry (entry.id)}
										<div class={rowCls}>
											<div class="min-w-0">
												<div class="text-xs text-zinc-500">{entry.label}</div>
												<div class="text-xs text-zinc-200 break-all mt-0.5">{entry.val}</div>
											</div>
											<Button variant="default" size="xs" onclick={() => copyText(entry.id, entry.val)} class="shrink-0">
												{copiedKey === entry.id ? "Copied" : "Copy"}
											</Button>
										</div>
									{/each}
								</div>
							</div>
						{/if}
					</div>
				{/if}

				{#if hasAboutMatches}
					<div class="flex flex-col gap-3">
						{#if isSearching}<span class="text-xs text-zinc-400">About</span>{/if}
						{#if showAboutCard}
							<div class="rounded-2xl bg-white/3 px-4 py-4 flex items-center justify-between gap-3.5">
								<div class="flex items-center gap-3.5 min-w-0">
									<img src={`${API_BASE}/favicon.svg`} alt={PUBLIC_APP_NAME} class="size-10 rounded-xl shrink-0 object-contain" />
									<div class="min-w-0">
										<div class="text-sm font-medium text-white truncate">{PUBLIC_APP_NAME}</div>
										<div class="text-xs text-zinc-400 mt-0.5">Desktop file explorer with archive browsing, ADB/MTP support, and drive management.</div>
									</div>
								</div>
								<Button
									variant="default"
									size="sm"
									onclick={() => updater.openUrl("https://github.com/CaviraOSS/Files").catch((e) => notifyError(e, "Failed to open GitHub"))}
									class="shrink-0 inline-flex items-center gap-1.5">
									{@html icons.get("urlLink", "size-3.5")}
									<span>GitHub</span>
								</Button>
							</div>
						{/if}

						{#if showEnvironment && appConfig.info}
							<div class="flex flex-col gap-2">
								<span class="text-xs text-zinc-400">Environment</span>
								<div class="flex flex-col gap-1">
									{#each [
										["Platform", appConfig.info.platform],
										["Architecture", appConfig.info.arch],
										["Runtime", appConfig.info.node],
										["Hostname", appConfig.info.hostname],
										["Home directory", appConfig.info.home],
										["Database path", appConfig.info.dataDir],
										["Cache path", appConfig.info.cacheDir],
									] as [label, value] (label)}
										<div class={rowCls}>
											<span class="text-xs text-zinc-400 shrink-0">{label}</span>
											<span class="text-xs text-zinc-200 text-right break-all tabular-nums">{value}</span>
										</div>
									{/each}
								</div>
							</div>
						{/if}

						{#if showResetAll}
							<div class="flex flex-col gap-2 border-t border-white/5 pt-4">
								<span class="text-xs text-zinc-400">Reset</span>
								<div class="rounded-2xl bg-white/3 px-4 py-3.5 flex items-center justify-between gap-4">
									<div class="min-w-0">
										<div class="text-sm text-zinc-200">Reset all settings</div>
										<div class="text-xs text-zinc-500 mt-0.5">Restores appearance, file view, keybinds, and general preferences. Quick Share and file associations are kept.</div>
									</div>
									{#if confirmResetAll}
										<div class="flex items-center gap-1.5 shrink-0">
											<Button variant="default" size="sm" onclick={() => (confirmResetAll = false)}>
												Cancel
											</Button>
											<Button variant="danger" size="sm" onclick={resetEverything} disabled={appConfig.saving} class="font-medium">
												Confirm reset
											</Button>
										</div>
									{:else}
										<Button variant="default" size="sm" onclick={() => (confirmResetAll = true)} class="hover:bg-red-500/15 hover:text-red-300 shrink-0">
											Reset all
										</Button>
									{/if}
								</div>
							</div>
						{/if}
					</div>
				{/if}
			</div>
		</section>
	</div>
	{#if themePickerMode}
		<DirPicker
			mode={themePickerMode}
			value={appConfig.values.general?.defaultHome || "/"}
			title={themePickerMode === "dir" ? "Import theme folder" : "Import theme package"}
			subtitle={themePickerMode === "dir" ? "Select a folder containing theme files." : "Select a .zip archive or .json color palette."}
			confirmLabel="Import theme"
			z="z-140"
			onSelect={(chosen) => {
				themePickerMode = null;
				importThemeFromPath(chosen);
			}}
			onClose={() => (themePickerMode = null)} />
	{/if}
</main>

{#if showHomePicker}
	<DirPicker
		title="Select startup folder"
		subtitle="Opened in new tabs and when no previous session exists."
		value={homeDraft || appConfig.info?.home || "/"}
		confirmLabel="Use folder"
		onSelect={(chosen) => saveDefaultHome(chosen)}
		onClose={() => (showHomePicker = false)} />
{/if}

<AppAssociationsModal
	bind:open={modalOpen}
	ext={modalExt}
	associatedApps={defaultsMap[modalExt] ?? []}
	onSaved={(updated) => {
		defaultsMap = updated || {};
		showAlert(`Saved default apps for .${modalExt}`, 2500);
	}} />
