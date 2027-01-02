<script module>
	const tabFilesCache = new Map();
	const dirFilesCache = new Map();
	const sortedFilesCache = new WeakMap();
	function filesListSig(list) {
		if (!Array.isArray(list) || !list.length) return "0";
		const first = list[0];
		const last = list[list.length - 1];
		return `${list.length}|${first?.path || first?.name}|${first?.modifiedAt || ""}|${first?.size || 0}|${last?.path || last?.name}|${last?.modifiedAt || ""}|${last?.size || 0}`;
	}
</script>

<script>
	import { tick, untrack } from "svelte";
	import { PUBLIC_APP_HOST, isTauri, tauriInvoke, tauriListen } from "#lib/utils/api.js";
	import ContextMenu from "#lib/includes/ClickMenu.svelte";
	import Checkbox from "#lib/components/Checkbox.svelte";
	import Dropdown from "#lib/components/Dropdown.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import ErrorBanner from "#lib/components/ErrorBanner.svelte";
	import ExplorerToolbar from "./Files/Toolbar.svelte";
	import ExplorerViewport from "./Files/Viewport.svelte";
	import DetailsSidebar from "./Files/Details.svelte";
	const loadDirPicker = () => import("#lib/components/DirPicker.svelte");
	const loadAppAssociationsModal = () => import("#lib/includes/Apps.svelte");
	const loadMediaViewer = () => import("#lib/components/MediaViewer.svelte");
	const loadQuickshareModal = () => import("#lib/includes/Quickshare.svelte");
	const loadBatchRenameModal = () => import("#lib/components/BatchRenameModal.svelte");
	const loadCreateArchiveModal = () => import("#lib/components/CreateArchiveModal.svelte");
	const loadCompareModal = () => import("#lib/components/CompareModal.svelte");
	const loadQuickLookModal = () => import("#lib/components/QuickLookModal.svelte");
	import { terminalStore } from "#lib/utils/terminalStore.svelte.js";
	import Terminal from "#lib/components/Terminal.svelte";
	import { tagsStore } from "#lib/utils/tags.svelte.js";
	import { parseSearchQuery, matchesSearchItem } from "#lib/utils/searchFilter.js";
	import { isVideoFile, isPlaylistFile } from "#lib/utils/media.js";
	import { tabManager } from "#lib/utils/tabs.svelte.js";
	import { getRecentApps, recordRecentApp } from "#lib/utils/recentApps.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";
	import icons from "#lib/icons";
	import {
		normalizeDirPath,
		getItemFullPath,
		getFileExtension,
		getArchiveVirtualPath,
		isArchiveFile,
		isSupportedImage,
		isAudioFile,
		isMtpPath,
		isRemotePath,
		clearActiveDrag,
		formatSize,
		formatDate,
		compareItems,
		apiFetchFiles,
		apiSearchFiles,
		apiGetGitInfo,
		apiFsAction,
		apiArchiveExport,
		apiGetFsSummary,
		apiDirSizeStart,
		apiOpenWithApp,
		apiOpenMtpFile,
		apiOpenWithTerminal,
		apiUploadFiles,
		apiDownloadUrls,
		getUniqueFilename,
		apiSaveFileContent,
		apiCopyToOsClipboard,
		apiGetDefaults,
		apiSuggestConflictName,
	} from "#lib/utils/files.js";
	import { activeOperationCount } from "#lib/utils/operations.js";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import { DEFAULT_KEYBINDS, matchesKeybind } from "#lib/utils/keybinds.js";

	let { directory = $bindable("/"), filePath = $bindable(null), isFocused = true, canClosePanel = false, onClosePanel = () => {}, mtpDevices = [], adbDevices = [], onOpenInTab = () => {} } = $props();

	let files = $state([]);
	let isLoading = $state(false);
	let errorMsg = $state("");
	const reportError = (msg) => {
		const text = msg || "Something went wrong";
		errorMsg = text;
		showAlert(text, 5000, "error");
	};
	const inTrash = $derived(/(?:^|\/)(?:Trash\/files|\.Trash(?:-\d+)?\/files|\.trash-storage)(?:\/|$)/.test(normalizeDirPath(directory)));
	const atTrashRoot = $derived(/(?:^|\/)(?:Trash\/files|\.Trash(?:-\d+)?\/files|\.trash-storage)$/.test(normalizeDirPath(directory)));
	const trashSig = $derived(inTrash && !isLoading ? `${normalizeDirPath(directory)}|${files.length}` : "");
	let lastTrashSig = "";
	let trashStats = $state(null);
	let trashFilter = $state("all");
	let trashSources = $state([]);
	let extraTrashItems = $state([]);

	const visibleTrashSources = $derived.by(() => {
		const map = new Map();
		if (atTrashRoot) {
			map.set("local", { id: "local", label: "This device", path: normalizeDirPath(directory) });
			for (const src of trashSources) map.set(src.id, src);
		}
		return [...map.values()];
	});

	async function loadExtraTrashSources() {
		if (!atTrashRoot) {
			trashSources = [];
			extraTrashItems = [];
			return;
		}
		const foundSources = [];
		const foundItems = [];
		const pushSource = async (id, label, trashPath) => {
			try {
				const list = await apiFetchFiles(trashPath);
				if (!Array.isArray(list)) return;
				foundSources.push({ id, label, path: trashPath });
				for (const row of list) {
					if (row.name === ".info") continue;
					foundItems.push({ ...row, trashSourceId: id, trashSourceLabel: label });
				}
			} catch {}
		};
		const tasks = [];
		for (const d of mtpDevices || []) {
			if (d.protocol === "adb" && d.serial) {
				tasks.push(pushSource(`adb:${d.serial}`, `${d.name || d.model || d.serial} (ADB)`, `/adb/${d.serial}/Internal storage/.trash-storage`));
			} else if (d.id) {
				tasks.push(pushSource(`mtp:${d.id}`, `${d.name || d.model || d.id} (MTP)`, `/mtp/${d.id}/Internal shared storage/.Trash`));
			}
		}
		await Promise.allSettled(tasks);
		trashSources = foundSources;
		extraTrashItems = foundItems;
	}
	let lastSummarySig = "";
	const summaryCache = new Map();
	let viewMode = $state("grid");
	let showHidden = $state(true);
	let showDotFiles = $state(true);
	let showFolders = $state(true);
	let showExtensions = $state(true);
	let showThumbnails = $state(true);
	let showApkIcons = $state(true);
	let showHoverPreviews = $state(true);
	let loopGifs = $state(false);
	let showHiddenBadges = $state(true);
	let sortKey = $state("name");
	let sortDir = $state(1);
	let foldersFirst = $state(true);
	let naturalSort = $state(true);
	let hiddenLast = $state(false);
	let doubleClickOpen = $state(true);
	let groupBy = $state("none");
	let searchQuery = $state("");
	let findWhere = $state("here");
	let searchInNames = $state(true);
	let searchInContent = $state(false);
	let searchResults = $state(null);
	let searchLoading = $state(false);
	let viewPrefsLoaded = $state(false);
	let showAsPills = $state(true);

	let history = $state(["/"]);
	let historyIndex = $state(0);
	let isHistoryNav = false;

	let lastUiTabId = null;
	let pendingScrollRestore = null;
	let lastLoadedDir = null;
	let showCommandBar = $state(true);
	let contextMenuRef = $state(null);

	function restoreTabScroll(top, left) {
		if (!Number.isFinite(top) && !Number.isFinite(left)) return;
		const apply = () => {
			if (viewportRef?.syncScroll) viewportRef.syncScroll(top, left);
			else if (explorerEl) {
				if (Number.isFinite(top)) explorerEl.scrollTop = top;
				if (Number.isFinite(left)) explorerEl.scrollLeft = left;
			}
		};
		apply();
		tick().then(apply);
	}

	$effect(() => {
		const el = explorerEl;
		if (!el) return;
		let raf = 0;
		const onScroll = () => {
			if (raf) return;
			raf = requestAnimationFrame(() => {
				raf = 0;
				const id = tabManager.currentTabId;
				if (tabManager.currentMode !== "files" || id !== lastUiTabId) return;
				tabManager.patchUi({ scrollTop: el.scrollTop, scrollLeft: el.scrollLeft }, id);
			});
		};
		el.addEventListener("scroll", onScroll, { passive: true });
		return () => {
			el.removeEventListener("scroll", onScroll);
			if (raf) cancelAnimationFrame(raf);
		};
	});

	$effect(() => {
		const id = tabManager.currentTabId;
		if (tabManager.currentMode !== "files" || id === lastUiTabId) return;
		lastUiTabId = id;
		untrack(() => {
			const ui = tabManager.getUi(id);
			if (typeof ui.showDetails === "boolean") showDetails = ui.showDetails;
			if (Array.isArray(ui.selectedKeys)) selectedKeys = new Set(ui.selectedKeys);
			else selectedKeys = new Set();
			focusedKey = ui.focusedKey ?? null;
			anchorKey = ui.anchorKey ?? focusedKey ?? null;
			if (typeof ui.searchQuery === "string") searchQuery = ui.searchQuery;
			if (typeof ui.showSearch === "boolean") showSearch = ui.showSearch;
			if (Array.isArray(ui.history) && ui.history.length) {
				history = ui.history;
				historyIndex = Math.min(ui.history.length - 1, Math.max(0, Number(ui.historyIndex) || 0));
			} else {
				const d = normalizeDirPath(directory);
				history = [d];
				historyIndex = 0;
			}
			const cached = tabFilesCache.get(id);
			const curDir = normalizeDirPath(directory);
			if (cached && cached.dir === curDir && Array.isArray(cached.files)) {
				files = cached.files;
				isLoading = false;
				lastLoadedDir = curDir;
			} else {
				lastLoadedDir = null;
			}
			pendingScrollRestore = { top: ui.scrollTop ?? 0, left: ui.scrollLeft ?? 0 };
			restoreTabScroll(pendingScrollRestore.top, pendingScrollRestore.left);
		});
	});

	$effect(() => {
		const id = tabManager.currentTabId;
		const patch = {
			showDetails,
			focusedKey,
			anchorKey,
			selectedKeys: [...selectedKeys].slice(0, 200),
			searchQuery,
			showSearch,
			history: history.slice(-50),
			historyIndex,
		};
		if (tabManager.currentMode !== "files" || id !== lastUiTabId) return;
		untrack(() => tabManager.patchUi(patch, id));
	});

	let selectedKeys = $state(new Set());
	let focusedKey = $state(null);
	let anchorKey = $state(null);
	let showDetails = $state(false);
	let detailsOverrideItem = $state(null);
	let viewerItem = $state(null);
	let openMediaInApp = $state(true);
	let undoStack = [];
	let redoStack = [];
	let historyBusy = false;

	function pushUndo(entry) {
		if (!entry || historyBusy) return;
		undoStack.push(entry);
		if (undoStack.length > 50) undoStack.shift();
		redoStack = [];
	}

	function joinDirPath(dir, name) {
		const sep = dir.includes("\\") && !dir.includes("/") ? "\\" : "/";
		return dir === "/" ? `/${name}` : `${dir.replace(/[\\/]+$/, "")}${sep}${name}`;
	}

	function parentDirOf(p) {
		const norm = normalizeDirPath(p);
		const net = /^(sftp|ftps|ftp|scp|smb|s3|webdavs|webdav):\/\/([^/]+)(\/.*)?$/i.exec(norm);
		if (net) {
			const prefix = `${net[1].toLowerCase()}://${net[2]}`;
			const rest = (net[3] || "/").replace(/\/+$/, "");
			const idx = rest.lastIndexOf("/");
			return idx <= 0 ? `${prefix}/` : `${prefix}${rest.slice(0, idx)}`;
		}
		if (norm === "/" || /^[A-Za-z]:\/$/.test(norm)) return norm;
		const idx = norm.lastIndexOf("/");
		if (idx <= 0) return "/";
		if (idx === 2 && /^[A-Za-z]:\//.test(norm)) return norm.slice(0, 3);
		return norm.slice(0, idx);
	}

	function baseNameOf(p) {
		return String(p || "").replace(/[\\/]+$/, "").split(/[\\/]/).at(-1) || "";
	}

	async function performUndo() {
		if (historyBusy) return;
		const entry = undoStack.pop();
		if (!entry) {
			showAlert("Nothing to undo", 1800);
			return;
		}
		historyBusy = true;
		try {
			if (entry.type === "rename") {
				await apiFsAction({ action: "rename", path: entry.newPath, name: entry.oldName });
				if (normalizeDirPath(directory) === normalizeDirPath(entry.dir)) {
					await loadDirectory(directory);
					revealKeys([entry.oldPath]);
				}
				showAlert(`Undid rename to "${entry.oldName}"`, 2000);
			} else if (entry.type === "batch-rename") {
				const rev = entry.pairs.map((p) => ({ from: p.to, to: p.from }));
				await tauriInvoke("batch_rename", { items: rev });
				if (normalizeDirPath(directory) === normalizeDirPath(entry.dir)) {
					await loadDirectory(directory);
					revealKeys(entry.pairs.map((p) => p.from));
				}
				showAlert(`Undid batch rename of ${entry.pairs.length} item${entry.pairs.length === 1 ? "" : "s"}`, 2200);
			} else if (entry.type === "create") {
				await apiFsAction({ action: "trash", paths: [entry.path] });
				if (normalizeDirPath(directory) === normalizeDirPath(entry.dir)) patchRemovePaths([entry.path]);
				showAlert(`Undid create "${entry.name}"`, 2000);
			} else if (entry.type === "trash") {
				await apiFsAction({ action: "restore", paths: entry.paths });
				if (normalizeDirPath(directory) === normalizeDirPath(entry.dir)) {
					await loadDirectory(directory);
					revealKeys(entry.paths);
				}
				showAlert(entry.paths.length === 1 ? `Restored "${baseNameOf(entry.paths[0])}"` : `Restored ${entry.paths.length} items`, 2200);
			} else if (entry.type === "move") {
				const groups = new Map();
				for (const m of entry.moves) {
					if (!groups.has(m.fromDir)) groups.set(m.fromDir, []);
					groups.get(m.fromDir).push(m.to);
				}
				for (const [dest, srcPaths] of groups) {
					await apiFsAction({ action: "move", paths: srcPaths, destPath: dest });
				}
				await loadDirectory(directory);
				showAlert(entry.moves.length === 1 ? `Undid move "${baseNameOf(entry.moves[0].from)}"` : `Undid move of ${entry.moves.length} items`, 2200);
			} else if (entry.type === "copy") {
				const dsts = entry.copies.map((c) => c.dst);
				await apiFsAction({ action: "trash", paths: dsts });
				if (dsts.some((p) => normalizeDirPath(parentDirOf(p)) === normalizeDirPath(directory))) patchRemovePaths(dsts);
				showAlert(dsts.length === 1 ? `Undid copy "${baseNameOf(dsts[0])}"` : `Undid copy of ${dsts.length} items`, 2200);
			}
			redoStack.push(entry);
		} catch (err) {
			undoStack.push(entry);
			reportError(err.message || "Undo failed");
		} finally {
			historyBusy = false;
		}
	}

	async function performRedo() {
		if (historyBusy) return;
		const entry = redoStack.pop();
		if (!entry) {
			showAlert("Nothing to redo", 1800);
			return;
		}
		historyBusy = true;
		try {
			if (entry.type === "rename") {
				await apiFsAction({ action: "rename", path: entry.oldPath, name: entry.newName });
				if (normalizeDirPath(directory) === normalizeDirPath(entry.dir)) {
					await loadDirectory(directory);
					revealKeys([entry.newPath]);
				}
				showAlert(`Redid rename to "${entry.newName}"`, 2000);
			} else if (entry.type === "batch-rename") {
				await tauriInvoke("batch_rename", { items: entry.pairs });
				if (normalizeDirPath(directory) === normalizeDirPath(entry.dir)) {
					await loadDirectory(directory);
					revealKeys(entry.pairs.map((p) => p.to));
				}
				showAlert(`Redid batch rename of ${entry.pairs.length} item${entry.pairs.length === 1 ? "" : "s"}`, 2200);
			} else if (entry.type === "create") {
				await apiFsAction({ action: entry.isDir ? "new-folder" : "new-file", path: entry.dir, name: entry.name });
				if (normalizeDirPath(directory) === normalizeDirPath(entry.dir)) {
					await loadDirectory(directory);
					revealKeys([entry.path]);
				}
				showAlert(`Redid create "${entry.name}"`, 2000);
			} else if (entry.type === "trash") {
				await apiFsAction({ action: "trash", paths: entry.paths });
				if (normalizeDirPath(directory) === normalizeDirPath(entry.dir)) patchRemovePaths(entry.paths);
				showAlert(entry.paths.length === 1 ? `Moved "${baseNameOf(entry.paths[0])}" to Trash` : `Moved ${entry.paths.length} items to Trash`, 2200);
			} else if (entry.type === "move") {
				const groups = new Map();
				for (const m of entry.moves) {
					if (!groups.has(m.toDir)) groups.set(m.toDir, []);
					groups.get(m.toDir).push(m.from);
				}
				for (const [dest, srcPaths] of groups) {
					await apiFsAction({ action: "move", paths: srcPaths, destPath: dest });
				}
				await loadDirectory(directory);
				showAlert(entry.moves.length === 1 ? `Redid move "${baseNameOf(entry.moves[0].to)}"` : `Redid move of ${entry.moves.length} items`, 2200);
			} else if (entry.type === "copy") {
				const groups = new Map();
				for (const c of entry.copies) {
					if (!groups.has(c.toDir)) groups.set(c.toDir, []);
					groups.get(c.toDir).push(c.src);
				}
				for (const [dest, srcPaths] of groups) {
					await apiFsAction({ action: "copy", paths: srcPaths, destPath: dest });
				}
				await loadDirectory(directory);
				showAlert(entry.copies.length === 1 ? `Redid copy "${baseNameOf(entry.copies[0].dst)}"` : `Redid copy of ${entry.copies.length} items`, 2200);
			}
			undoStack.push(entry);
		} catch (err) {
			redoStack.push(entry);
			reportError(err.message || "Redo failed");
		} finally {
			historyBusy = false;
		}
	}

	function revealKeys(keys) {
		const list = (keys || []).filter(Boolean);
		if (!list.length) return;
		detailsOverrideItem = null;
		selectedKeys = new Set(list);
		focusedKey = list[0];
		anchorKey = list[0];
		tick().then(() => {
			viewportRef?.scrollToKey(list[0]);
		});
	}

	function patchRemovePaths(paths) {
		const rem = new Set((paths || []).map((p) => normalizeDirPath(p)));
		if (!rem.size) return;
		files = files.filter((f) => !rem.has(normalizeDirPath(getItemFullPath(f, directory))));
		const nextSel = new Set([...selectedKeys].filter((k) => !rem.has(normalizeDirPath(k))));
		selectedKeys = nextSel;
		if (focusedKey && rem.has(normalizeDirPath(focusedKey))) {
			focusedKey = [...nextSel][0] ?? null;
		}
		if (detailsOverrideItem && rem.has(normalizeDirPath(detailsOverrideItem.path || ""))) {
			detailsOverrideItem = null;
		}
	}

	function patchRenameItem(item, newName) {
		const oldPath = getItemFullPath(item, directory);
		const sep = oldPath.includes("\\") && !oldPath.includes("/") ? "\\" : "/";
		const newPath = directory === "/" ? `/${newName}` : `${directory.replace(/[\\/]+$/, "")}${sep}${newName}`;
		const ext = item.isDirectory ? "" : newName.includes(".") ? `.${newName.split(".").pop().toLowerCase()}` : "";
		files = files.map((f) => {
			if (normalizeDirPath(getItemFullPath(f, directory)) !== normalizeDirPath(oldPath)) return f;
			return { ...f, name: newName, path: newPath, extension: ext, isHidden: newName.startsWith(".") };
		});
		revealKeys([newPath]);
	}

	function patchCreatedItem(name, isDir) {
		const sep = directory.includes("\\") && !directory.includes("/") ? "\\" : "/";
		const fullPath = directory === "/" ? `/${name}` : `${directory.replace(/[\\/]+$/, "")}${sep}${name}`;
		const existing = files.find((f) => normalizeDirPath(getItemFullPath(f, directory)) === normalizeDirPath(fullPath));
		if (!existing) {
			const now = new Date().toISOString();
			files = [
				...files,
				{
					name,
					path: fullPath,
					isDirectory: Boolean(isDir),
					isFile: !isDir,
					isSymbolicLink: false,
					size: 0,
					extension: isDir ? "" : name.includes(".") ? `.${name.split(".").pop().toLowerCase()}` : "",
					isHidden: name.startsWith("."),
					createdAt: now,
					modifiedAt: now,
					accessedAt: now,
				},
			];
		}
		revealKeys([fullPath]);
	}

	function openDirProperties(dirPath = directory, dirName = "") {
		const clean = normalizeDirPath(dirPath || directory);
		const label = dirName || (clean === "/" ? "/" : clean.split(/[\\/]/).filter(Boolean).at(-1) || clean);
		detailsOverrideItem = {
			name: label,
			path: clean,
			isDirectory: true,
			isFile: false,
			isSymbolicLink: false,
			size: 0,
			extension: "",
			isHidden: label.startsWith("."),
		};
		showDetails = true;
	}

	let clipboard = $state(null);
	let contextMenu = $state(null);
	let defaultAppsMap = $state({});
	let showAppModal = $state(false);
	let batchRenameItems = $state(null);
	let createArchivePaths = $state(null);
	let showCompareModal = $state(false);
	let quickLookItem = $state(null);
	let extractPasswordPrompt = $state(null);
	let extractPasswordValue = $state("");
	let extractPasswordError = $state("");
	let extractPasswordBusy = $state(false);
	let archiveUnlockPrompt = $state(null);
	let archiveUnlockValue = $state("");
	let archiveUnlockError = $state("");
	let archiveUnlockBusy = $state(false);
	let netUnlockPrompt = $state(null);
	let netUnlockValue = $state("");
	let netUnlockError = $state("");
	let netUnlockBusy = $state(false);

	function parseNetHostId(dir) {
		const s = String(dir || "").trim();
		const uri = /^(?:sftp|ftps|ftp|scp|smb|s3|webdavs|webdav):\/\/([^/]+)/i.exec(s);
		if (uri) return uri[1];
		const legacy = /^\/net\/([^/]+)/.exec(s);
		return legacy ? legacy[1] : null;
	}

	async function runNetUnlock() {
		if (!isTauri || !netUnlockPrompt || netUnlockBusy) return;
		netUnlockBusy = true;
		netUnlockError = "";
		const { hostId, targetDir } = netUnlockPrompt;
		try {
			await tauriInvoke("network_hosts_unlock", {
				id: hostId,
				password: netUnlockValue,
			});
			netUnlockPrompt = null;
			netUnlockValue = "";
			await loadDirectory(targetDir);
		} catch (err) {
			const msg = String(err?.message || err || "");
			netUnlockError = msg.includes("AUTH_REQUIRED") ? "Incorrect credentials. Please try again." : msg || "Failed to connect.";
		} finally {
			netUnlockBusy = false;
		}
	}

	function parseArchiveTarget(dir) {
		const m = String(dir || "").match(/^(.*?(?:\.tar\.gz|\.tgz|\.tar\.xz|\.txz|\.tar\.bz2|\.tbz2|\.tar|\.gz|\.gzip|\.iso|\.zip|\.apk|\.jar|\.7z|\.rar))!(?:\/(.*))?$/i);
		return m ? { archivePath: m[1], entryPath: m[2] || "" } : null;
	}

	async function runArchiveUnlock() {
		if (!isTauri || !archiveUnlockPrompt || archiveUnlockBusy) return;
		archiveUnlockBusy = true;
		archiveUnlockError = "";
		const { archivePath, targetDir } = archiveUnlockPrompt;
		try {
			await tauriInvoke("archive_unlock", {
				file: archivePath,
				password: archiveUnlockValue,
			});
			archiveUnlockPrompt = null;
			archiveUnlockValue = "";
			await loadDirectory(targetDir);
		} catch (err) {
			const msg = String(err?.message || err || "");
			if (msg.includes("WRONG_PASSWORD")) {
				archiveUnlockError = "Incorrect password. Please try again.";
			} else {
				archiveUnlockError = msg || "Failed to unlock archive.";
			}
		} finally {
			archiveUnlockBusy = false;
		}
	}

	async function maybePromptEncryptedExtract(targetPaths, mode = "folder", destOverride = null) {
		if (!isTauri || !targetPaths?.length) return false;
		if (targetPaths.length === 1) {
			const file = targetPaths[0];
			try {
				const enc = await tauriInvoke("archive_is_encrypted", { file });
				if (enc) {
					const name = file.split(/[\\/]/).filter(Boolean).at(-1) || file;
					const stem = name.replace(/\.(zip|7z|rar|tar\.gz|tgz|tar\.xz|txz|tar\.zst|tar\.bz2|tar)$/i, "") || "Extracted";
					const dest = destOverride || (mode === "here" ? parentDirOf(file) : joinDirPath(parentDirOf(file), stem));
					extractPasswordValue = "";
					extractPasswordError = "";
					extractPasswordPrompt = { file, name, dest };
					return true;
				}
			} catch {}
		}
		return false;
	}

	async function runExtractFlow(targetPaths, mode = "smart", destOverride = null) {
		if (!targetPaths?.length) return;
		const prompted = await maybePromptEncryptedExtract(targetPaths, mode, destOverride);
		if (prompted) return;
		try {
			await apiFsAction({ action: "extract", paths: targetPaths, mode, ...(destOverride ? { destPath: destOverride } : {}) });
			loadDirectory(directory);
		} catch (err) {
			const msg = String(err?.message || "");
			if (/password|encrypt/i.test(msg) && targetPaths.length === 1) {
				const file = targetPaths[0];
				const name = file.split(/[\\/]/).filter(Boolean).at(-1) || file;
				const stem = name.replace(/\.(zip|7z|rar|tar\.gz|tgz|tar\.xz|txz|tar\.zst|tar\.bz2|tar)$/i, "") || "Extracted";
				extractPasswordValue = "";
				extractPasswordError = "This archive is encrypted. Enter the password to extract.";
				extractPasswordPrompt = { file, name, dest: destOverride || joinDirPath(parentDirOf(file), stem) };
				return;
			}
			reportError(msg);
		}
	}

	async function runPasswordExtract(file, destDir, pw = "") {
		if (!isTauri || extractPasswordBusy) return;
		extractPasswordBusy = true;
		extractPasswordError = "";
		try {
			await tauriInvoke("archive_extract_password", {
				file,
				dest: destDir,
				password: pw || null,
			});
			showAlert(`Extracted ${baseNameOf(file)}`, 2400);
			extractPasswordPrompt = null;
			extractPasswordValue = "";
			loadDirectory(directory);
		} catch (err) {
			const msg = String(err?.message || err || "");
			if (msg.includes("WRONG_PASSWORD")) {
				extractPasswordError = "Incorrect password. Please try again.";
			} else if (msg.includes("PASSWORD_REQUIRED")) {
				extractPasswordError = "This archive is encrypted. Enter the password to extract.";
			} else {
				extractPasswordError = msg || "Extraction failed.";
			}
		} finally {
			extractPasswordBusy = false;
		}
	}

	$effect(() => {
		if (!tagsStore.loaded) tagsStore.load();
	});
	let pasteDialog = $state(null);
	let transferConflict = $state(null);
	let conflictName = $state("");
	let conflictSuggestionError = $state("");
	let applyConflictToAll = $state(false);
	let pendingPermanentDelete = $state(null);
	let permDeleteBtnEl = $state(null);
	let permCancelBtnEl = $state(null);
	$effect(() => {
		if (!pendingPermanentDelete) return;
		tick().then(() => permDeleteBtnEl?.focus());
	});
	let archiveExport = $state(null);
	let showExportPicker = $state(false);
	let archiveDestination = $state("");
	let archiveExportStatus = $state("");
	let archiveExportError = $state("");
	let archiveExporting = $state(false);
	let extractToPaths = $state(null);
	let selectedSummary = $state(null);
	let pendingWatchRefresh = $state(false);
	let unmountSuspended = $state(false);
	let refreshGateVersion = $state(0);

	let toolbarRef = $state(null);
	let viewportRef = $state(null);
	let detailsRef = $state(null);
	let searchInputEl = $state(null);
	let pathInputEl = $state(null);
	let showSearch = $state(false);
	let explorerEl = $state(null);
	let pasteInputEl = $state(null);
	let gridCols = $state(4);
	let lastClick = null;
	let focusRefreshTimer = null;
	let typeaheadQuery = "";
	let typeaheadAt = 0;
	let sharePaths = $state([]);
	let showShareModal = $state(false);
	let gitInfo = $state(null);
	let showGitPopup = $state(false);
	let gitPopupEl = $state(null);
	let gitBtnEl = $state(null);
	let copiedGit = $state(null);
	let gitBusy = $state(null);

	function handleShare(paths) {
		sharePaths = paths;
		showShareModal = true;
	}

	async function runGitAction(cmd, extra = {}) {
		if (!gitInfo || gitBusy) return;
		gitBusy = cmd || "refresh";
		try {
			const updated = await apiGetGitInfo(directory, undefined, cmd ? { cmd, ...extra } : {});
			gitInfo = updated?.isRepo ? updated : null;
			if (updated?.actionMessage) showAlert(updated.actionMessage, 3000);
			if (cmd === "pull" || cmd === "checkout") await loadDirectory(directory);
		} catch (err) {
			reportError(err.message);
		} finally {
			gitBusy = null;
		}
	}

	async function copyGitText(key, value) {
		if (!value) return;
		try {
			await navigator.clipboard.writeText(value);
			copiedGit = key;
			setTimeout(() => {
				if (copiedGit === key) copiedGit = null;
			}, 1500);
		} catch (err) {
			reportError(err.message);
		}
	}

	$effect(() => {
		const dir = normalizeDirPath(directory);
		if (getArchiveVirtualPath(dir) || isRemotePath(dir)) {
			gitInfo = null;
			showGitPopup = false;
			return;
		}
		const controller = new AbortController();
		apiGetGitInfo(dir, controller.signal)
			.then((info) => {
				if (controller.signal.aborted) return;
				gitInfo = info?.isRepo ? info : null;
				if (!gitInfo) showGitPopup = false;
			})
			.catch(() => {
				if (!controller.signal.aborted) {
					gitInfo = null;
					showGitPopup = false;
				}
			});
		return () => controller.abort();
	});

	$effect(() => {
		if (!showGitPopup) return;
		const onDown = (e) => {
			if (!gitPopupEl?.contains(e.target) && !gitBtnEl?.contains(e.target)) showGitPopup = false;
		};
		const onKey = (e) => {
			if (e.key === "Escape") showGitPopup = false;
		};
		document.addEventListener("pointerdown", onDown);
		document.addEventListener("keydown", onKey);
		return () => {
			document.removeEventListener("pointerdown", onDown);
			document.removeEventListener("keydown", onKey);
		};
	});

	const BACK_NAV_KEYS = new Set(["BrowserBack", "XF86Back", "GoBack"]);
	const FORWARD_NAV_KEYS = new Set(["BrowserForward", "XF86Forward", "GoForward"]);

	const parsedSearch = $derived(searchQuery.trim() ? parseSearchQuery(searchQuery.trim()) : null);
	const useRemoteSearch = $derived(
		Boolean(searchQuery.trim()) &&
			!parsedSearch?.hasFilters &&
			!archiveDirectory &&
			(findWhere === "all" || searchInContent),
	);

	const PER_DIR_KEY = "files:perDirConfig";
	const VALID_VIEWS = ["list", "grid", "columns"];
	const VALID_SORTS = ["name", "modified", "created", "accessed", "size", "type", "extension", "permissions", "owner"];
	const VALID_GROUPS = ["none", "name", "type", "extension", "date", "created", "accessed", "size", "permissions", "owner"];
	let perDirAppliedDir = "";
	let perDirActive = false;

	function readPerDirMap() {
		try {
			const raw = localStorage.getItem(PER_DIR_KEY);
			const parsed = raw ? JSON.parse(raw) : null;
			return parsed && typeof parsed === "object" ? parsed : {};
		} catch {
			return {};
		}
	}

	function writePerDirMap(map) {
		try {
			localStorage.setItem(PER_DIR_KEY, JSON.stringify(map));
		} catch {}
	}

	function applyFilesPrefs(saved) {
		if (!saved || typeof saved !== "object") return;
		if (VALID_VIEWS.includes(saved.viewMode)) viewMode = saved.viewMode;
		if (typeof saved.showHidden === "boolean") showHidden = saved.showHidden;
		if (typeof saved.showDotFiles === "boolean") showDotFiles = saved.showDotFiles;
		if (typeof saved.showFolders === "boolean") showFolders = saved.showFolders;
		if (typeof saved.showExtensions === "boolean") showExtensions = saved.showExtensions;
		if (typeof saved.showThumbnails === "boolean") showThumbnails = saved.showThumbnails;
		if (typeof saved.showApkIcons === "boolean") showApkIcons = saved.showApkIcons;
		if (typeof saved.showHoverPreviews === "boolean") showHoverPreviews = saved.showHoverPreviews;
		if (typeof saved.loopGifs === "boolean") loopGifs = saved.loopGifs;
		if (typeof saved.showHiddenBadges === "boolean") showHiddenBadges = saved.showHiddenBadges;
		if (VALID_SORTS.includes(saved.sortKey)) sortKey = saved.sortKey;
		if (saved.sortDir === 1 || saved.sortDir === -1) sortDir = saved.sortDir;
		if (typeof saved.foldersFirst === "boolean") foldersFirst = saved.foldersFirst;
		if (typeof saved.naturalSort === "boolean") naturalSort = saved.naturalSort;
		if (typeof saved.hiddenLast === "boolean") hiddenLast = saved.hiddenLast;
		if (typeof saved.doubleClickOpen === "boolean") doubleClickOpen = saved.doubleClickOpen;
		if (typeof saved.openMediaInApp === "boolean") openMediaInApp = saved.openMediaInApp;
		if (VALID_GROUPS.includes(saved.groupBy)) groupBy = saved.groupBy;
		if (typeof saved.showSearch === "boolean") showSearch = saved.showSearch;
		if (typeof saved.showCommandBar === "boolean") showCommandBar = saved.showCommandBar;
		if (["here", "all"].includes(saved.searchScope)) findWhere = saved.searchScope;
		if (Number.isFinite(saved.gridDisplaySize)) gridDisplaySize = Math.min(500, Math.max(120, saved.gridDisplaySize));
	}

	$effect(() => {
		appConfig.hydrateLocal();
		appConfig.version;
		const usePerDir = Boolean(appConfig.values.files?.perDirConfig);
		const dirKey = normalizeDirPath(directory);
		const base = appConfig.values.files;
		if (usePerDir) {
			const map = readPerDirMap();
			const entry = map[dirKey];
			perDirAppliedDir = dirKey;
			perDirActive = true;
			applyFilesPrefs(entry ? { ...base, ...entry } : base);
		} else {
			perDirAppliedDir = "";
			perDirActive = false;
			applyFilesPrefs(base);
		}
		viewPrefsLoaded = true;
	});

	$effect(() => {
		if (!viewPrefsLoaded) return;
		const patch = {
			viewMode,
			showHidden,
			showDotFiles,
			showFolders,
			showExtensions,
			showThumbnails,
			showApkIcons,
			showHoverPreviews,
			loopGifs,
			showHiddenBadges,
			sortKey,
			sortDir,
			foldersFirst,
			naturalSort,
			hiddenLast,
			doubleClickOpen,
			openMediaInApp,
			groupBy,
			showSearch,
			showCommandBar,
			searchScope: findWhere,
			gridDisplaySize,
		};
		const usePerDir = Boolean(appConfig.values.files?.perDirConfig);
		const dirKey = normalizeDirPath(directory);
		if (usePerDir) {
			if (!perDirActive || perDirAppliedDir !== dirKey) return;
			const base = appConfig.values.files || {};
			const map = readPerDirMap();
			const differs = Object.keys(patch).some((k) => patch[k] !== base[k]);
			if (!differs && !map[dirKey]) return;
			if (!differs && map[dirKey]) {
				delete map[dirKey];
				writePerDirMap(map);
				return;
			}
			map[dirKey] = patch;
			writePerDirMap(map);
			return;
		}
		appConfig.set("files", patch, { debounce: 250 });
	});

	$effect(() => {
		const q = searchQuery.trim();
		if (!useRemoteSearch || !q) {
			searchResults = null;
			searchLoading = false;
			return;
		}
		if (!searchInNames && !searchInContent) {
			searchResults = [];
			searchLoading = false;
			return;
		}
		const controller = new AbortController();
		searchLoading = true;
		const timer = setTimeout(async () => {
			try {
				searchResults = await apiSearchFiles({ dir: directory, query: q, recursive: findWhere === "all", names: searchInNames, content: searchInContent, hidden: showHidden && showDotFiles }, controller.signal);
			} catch (err) {
				if (err.name !== "AbortError") {
					reportError(err.message);
					searchResults = [];
				}
			} finally {
				if (!controller.signal.aborted) searchLoading = false;
			}
		}, 220);
		return () => {
			clearTimeout(timer);
			controller.abort();
		};
	});

	const visibleFiles = $derived.by(() => {
		const q = searchQuery.trim();
		const source = useRemoteSearch ? (searchResults ?? []) : files;
		return source.filter((f) => {
			const isDot = f.name?.startsWith(".");
			if (!showDotFiles && isDot) return false;
			if (!showHidden && (f.isHidden || isDot)) return false;
			if (!showFolders && f.isDirectory) return false;
			if (!useRemoteSearch && q) {
				if (!searchInNames && !parsedSearch?.hasFilters) return false;
				if (!matchesSearchItem(f, parsedSearch, { tagsForPath: (p) => tagsStore.forPath(p || getItemFullPath(f, directory)) })) return false;
			}
			return true;
		});
	});

	const sortOpts = $derived({ naturalSort, hiddenLast });
	const viewResult = $derived.by(() => {
		const q = searchQuery.trim().toLowerCase();
		const canCache = !useRemoteSearch && !q;
		const cacheKey = `${showDotFiles ? 1 : 0}|${showHidden ? 1 : 0}|${showFolders ? 1 : 0}|${foldersFirst ? 1 : 0}|${sortKey}|${sortDir}|${naturalSort ? 1 : 0}|${hiddenLast ? 1 : 0}`;
		if (canCache) {
			const hit = sortedFilesCache.get(files);
			if (hit && hit.key === cacheKey) return hit;
		}
		let folderCount = 0;
		let fileCount = 0;
		let totalSize = 0;
		let sorted;
		if (!foldersFirst) {
			sorted = [...visibleFiles].sort((a, b) => compareItems(a, b, sortKey, sortDir, sortOpts));
			for (const f of visibleFiles) {
				if (f.isDirectory) folderCount++;
				else {
					fileCount++;
					totalSize += f.size || 0;
				}
			}
		} else {
			const dirs = [];
			const regs = [];
			for (const f of visibleFiles) {
				if (f.isDirectory) {
					dirs.push(f);
					folderCount++;
				} else {
					regs.push(f);
					fileCount++;
					totalSize += f.size || 0;
				}
			}
			dirs.sort((a, b) => compareItems(a, b, sortKey, sortDir, sortOpts));
			regs.sort((a, b) => compareItems(a, b, sortKey, sortDir, sortOpts));
			sorted = [...dirs, ...regs];
		}
		const result = {
			key: cacheKey,
			items: sorted,
			stats: { folders: folderCount, fileCount, totalSize: formatSize(totalSize) },
		};
		if (canCache && files && typeof files === "object") {
			sortedFilesCache.set(files, result);
		}
		return result;
	});
	const allItems = $derived.by(() => {
		const base = viewResult.items;
		const tf = tagsStore.activeFilter;
		if (!tf) return base;
		return base.filter((i) => tagsStore.forPath(getItemFullPath(i, directory)).includes(tf));
	});
	const stats = $derived(viewResult.stats);
	const selectedItems = $derived(allItems.filter((i) => selectedKeys.has(i.path || i.name)));
	const focusedItem = $derived(focusedKey ? (allItems.find((f) => (f.path || f.name) === focusedKey) ?? null) : null);
	const focusedExt = $derived(focusedItem && !focusedItem.isDirectory ? getFileExtension(focusedItem) : "");
	const archiveDirectory = $derived(getArchiveVirtualPath(directory));

	let lastDropSig = "";
	let lastDropAt = 0;

	function showDropMenuOnce(drop) {
		const list = drop?.paths || drop?.urls || [];
		const sig = `${drop?.targetType}|${normalizeDirPath(drop?.destPath || directory)}|${list.join("\n")}`;
		const now = Date.now();
		if (sig === lastDropSig && now - lastDropAt < 500) return;
		lastDropSig = sig;
		lastDropAt = now;
		contextMenu = drop;
	}

	$effect(() => {
		if (!isTauri) return;
		let unlisten = null;
		let active = true;
		tauriListen("native-file-drop", (ev) => {
			if (!active || !explorerEl) return;
			const payload = ev?.payload || {};
			const paths = Array.isArray(payload.paths) ? payload.paths.filter((p) => typeof p === "string" && p) : [];
			if (!paths.length) return;
			const dpr = window.devicePixelRatio || 1;
			let x = Number(payload.x ?? 0);
			let y = Number(payload.y ?? 0);
			const rect = explorerEl.getBoundingClientRect();
			const inside = (px, py) => px >= rect.left && px <= rect.right && py >= rect.top && py <= rect.bottom;
			if (!inside(x, y) && inside(x / dpr, y / dpr)) {
				x /= dpr;
				y /= dpr;
			}
			if (!inside(x, y)) return;
			let destPath = directory;
			const targetEl = document.elementFromPoint(x, y)?.closest?.("[data-item-key]");
			const hitKey = targetEl?.dataset?.itemKey;
			if (hitKey) {
				const hitItem = allItems.find((i) => (i.path || i.name) === hitKey);
				if (hitItem?.isDirectory) {
					destPath = getItemFullPath(hitItem, directory);
				}
			}
			const filtered = paths.filter((src) => {
				const cs = normalizeDirPath(src);
				const cd = normalizeDirPath(destPath);
				if (cs === cd) return false;
				const sep = cs.includes("\\") && !cs.includes("/") ? "\\" : "/";
				const nd = cd.endsWith(sep) ? cd : `${cd}${sep}`;
				return !nd.startsWith(cs.endsWith(sep) ? cs : `${cs}${sep}`);
			});
			clearActiveDrag();
			if (!filtered.length) return;
			showDropMenuOnce({ targetType: "drop", paths: filtered, destPath, x, y });
		}).then((fn) => {
			if (active) unlisten = fn;
			else fn();
		});
		return () => {
			active = false;
			unlisten?.();
		};
	});

	$effect(() => {
		apiGetDefaults()
			.then((d) => (defaultAppsMap = d))
			.catch((err) => reportError(err.message));
	});

	$effect(() => {
		const dir = normalizeDirPath(directory);
		const tabId = tabManager.currentTabId;
		if (!isHistoryNav && history[historyIndex] !== dir) {
			history = [...history.slice(0, historyIndex + 1), dir];
			historyIndex = history.length - 1;
		}
		isHistoryNav = false;
		const cached = tabFilesCache.get(tabId);
		if (lastLoadedDir === dir && cached && cached.dir === dir) {
			if (pendingScrollRestore) {
				restoreTabScroll(pendingScrollRestore.top, pendingScrollRestore.left);
				pendingScrollRestore = null;
			}
			return;
		}
		const controller = new AbortController();
		if (lastLoadedDir !== null && lastLoadedDir !== dir) {
			searchQuery = "";
		}
		lastLoadedDir = dir;
		loadDirectory(dir, controller.signal, tabId);
		return () => controller.abort();
	});

	$effect(() => {
		if (allItems.length > 0 && (!focusedKey || !allItems.some((i) => (i.path || i.name) === focusedKey))) {
			selectSingle(allItems[0].path || allItems[0].name);
		} else if (allItems.length === 0) {
			focusedKey = null;
			anchorKey = null;
			selectedKeys = new Set();
		}
	});

	$effect(() => {
		const sig = trashSig;
		if (!inTrash) {
			lastTrashSig = "";
			trashStats = null;
			return;
		}
		if (!sig || sig === lastTrashSig) return;
		lastTrashSig = sig;
		const dir = normalizeDirPath(directory);
		if (atTrashRoot) loadExtraTrashSources();
		if (files.length === 0) {
			trashStats = { loading: false, totalBytes: 0, totalFiles: 0, totalDirs: 0 };
			return;
		}
		const id = `trash-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
		trashStats = trashStats
			? { ...trashStats, loading: true }
			: { loading: true, totalBytes: 0, totalFiles: 0, totalDirs: 0 };
		let active = true;
		const stop = apiDirSizeStart(id, dir, (ev) => {
			if (!active) return;
			if (ev.status === "completed") {
				trashStats = {
					loading: false,
					totalBytes: ev.totalBytes || 0,
					totalFiles: ev.totalFiles || 0,
					totalDirs: ev.totalDirs || 0,
				};
			} else if (ev.status === "running" || ev.status === "paused") {
				trashStats = {
					loading: true,
					totalBytes: ev.totalBytes || 0,
					totalFiles: ev.totalFiles || 0,
					totalDirs: ev.totalDirs || 0,
				};
			} else if (ev.status === "failed") {
				trashStats = { loading: false, error: true, totalBytes: 0, totalFiles: 0, totalDirs: 0 };
			}
		});
		return () => {
			active = false;
			stop();
		};
	});

	$effect(() => {
		const selectedFiles = selectedItems.filter((item) => !item.isDirectory);
		const selectedDirectories = selectedItems.filter((item) => item.isDirectory);
		const browsingArchive = Boolean(getArchiveVirtualPath(directory));
		const dirPaths = browsingArchive ? [] : selectedDirectories.map((item) => getItemFullPath(item, directory));
		const fileSize = selectedFiles.reduce((total, item) => total + (item.size || 0), 0);
		if (!selectedFiles.length && !selectedDirectories.length) {
			lastSummarySig = "";
			selectedSummary = null;
			return;
		}
		const dirKey = dirPaths.join("\0");
		const sig = `${selectedFiles.length}|${fileSize}|${dirKey}|${browsingArchive}`;
		if (sig === lastSummarySig && selectedSummary) return;
		lastSummarySig = sig;
		if (!dirPaths.length) {
			selectedSummary = {
				loading: false,
				hasFiles: selectedFiles.length > 0,
				hasDirectories: false,
				size: fileSize,
				contents: 0,
			};
			return;
		}
		if (summaryCache.has(dirKey)) {
			selectedSummary = {
				loading: false,
				hasFiles: selectedFiles.length > 0,
				hasDirectories: true,
				size: fileSize,
				contents: summaryCache.get(dirKey),
			};
			return;
		}
		selectedSummary = {
			loading: true,
			hasFiles: selectedFiles.length > 0,
			hasDirectories: true,
			size: fileSize,
			contents: 0,
		};

		const controller = new AbortController();
		apiGetFsSummary(dirPaths, controller.signal)
			.then((summaries) => {
				if (controller.signal.aborted) return;
				const contents = summaries.reduce((total, item) => total + item.contents, 0);
				summaryCache.set(dirKey, contents);
				if (summaryCache.size > 64) {
					const oldestKey = summaryCache.keys().next().value;
					if (oldestKey !== undefined) summaryCache.delete(oldestKey);
				}
				selectedSummary = {
					loading: false,
					hasFiles: selectedFiles.length > 0,
					hasDirectories: true,
					size: fileSize,
					contents,
				};
			})
			.catch((err) => {
				if (!controller.signal.aborted) {
					selectedSummary = {
						loading: false,
						hasFiles: selectedFiles.length > 0,
						hasDirectories: true,
						size: fileSize,
						error: err.message,
					};
				}
			});
		return () => controller.abort();
	});

	$effect(() => {
		if (filePath && normalizeDirPath(directory) !== normalizeDirPath(filePath.slice(0, filePath.lastIndexOf("/")) || "/")) {
			filePath = null;
		}
		if (!filePath) {
			showDetails = false;
			return;
		}
		const item = allItems.find((entry) => getItemFullPath(entry, directory) === filePath);
		if (!item) {
			showDetails = false;
			return;
		}
		selectSingle(item.path || item.name);
		showDetails = true;
	});

	$effect(() => {
		window.addEventListener("keydown", handleGlobalKeydown);
		
		window.addEventListener("mousedown", handleNavMouseDown, { capture: true });
		window.addEventListener("paste", handleGlobalPaste);
		return () => {
			window.removeEventListener("keydown", handleGlobalKeydown);
			
			window.removeEventListener("mousedown", handleNavMouseDown, { capture: true });
			window.removeEventListener("paste", handleGlobalPaste);
		};
	});

	$effect(() => {
		const isUnder = (p, m) => {
			const pn = normalizeDirPath(p).replace(/\/+$/, "");
			const mn = normalizeDirPath(m).replace(/\/+$/, "");
			return Boolean(mn) && (pn === mn || pn.startsWith(`${mn}/`));
		};
		const onUnmounting = (ev) => {
			const mounts = ev?.detail?.mountpoints || [];
			if (mounts.some((m) => isUnder(directory, m))) unmountSuspended = true;
		};
		const onUnmountFailed = (ev) => {
			const mounts = ev?.detail?.mountpoints || [];
			if (!mounts.length || mounts.some((m) => isUnder(directory, m))) unmountSuspended = false;
		};
		const onOpenDetailsEvt = (ev) => {
			if (!isFocused) return;
			const d = ev?.detail;
			if (!d?.path) return;
			openDirProperties(d.path, d.name || "");
		};
		if (isFocused && window.__pendingDetailsItem?.path) {
			const pending = window.__pendingDetailsItem;
			window.__pendingDetailsItem = null;
			openDirProperties(pending.path, pending.name || "");
		}
		window.addEventListener("drive:unmounting", onUnmounting);
		window.addEventListener("drive:unmount-failed", onUnmountFailed);
		window.addEventListener("details:open", onOpenDetailsEvt);
		return () => {
			window.removeEventListener("drive:unmounting", onUnmounting);
			window.removeEventListener("drive:unmount-failed", onUnmountFailed);
			window.removeEventListener("details:open", onOpenDetailsEvt);
		};
	});

	$effect(() => {
		const watchedDirectory = normalizeDirPath(directory);
		if (unmountSuspended || getArchiveVirtualPath(watchedDirectory) || /^\/mtp(?:\/|$)/.test(watchedDirectory)) return;
		let debounce;
		const onChange = () => {
			clearTimeout(debounce);
			debounce = setTimeout(() => (pendingWatchRefresh = true), 120);
		};
		if (isTauri) {
			const id = `watch-${Math.random().toString(36).slice(2)}`;
			let unlisten = null;
			let active = true;
			tauriListen(`files-watch:${id}`, onChange).then((fn) => {
				if (active) unlisten = fn;
				else fn();
			});
			tauriInvoke("files_watch_start", { id, dir: watchedDirectory }).catch(() => {});
			return () => {
				active = false;
				clearTimeout(debounce);
				unlisten?.();
				tauriInvoke("files_watch_stop", { id }).catch(() => {});
			};
		}
		const source = new EventSource(`${PUBLIC_APP_HOST}/api/v1/files?dir=${encodeURIComponent(watchedDirectory)}&watch=1`);
		source.addEventListener("change", onChange);
		return () => {
			clearTimeout(debounce);
			source.close();
		};
	});

	$effect(() => {
		window.addEventListener("focusin", handleRefreshFocusChange);
		window.addEventListener("focusout", handleRefreshFocusChange);
		return () => {
			window.removeEventListener("focusin", handleRefreshFocusChange);
			window.removeEventListener("focusout", handleRefreshFocusChange);
			clearTimeout(focusRefreshTimer);
		};
	});

	$effect(() => {
		refreshGateVersion;
		if (!pendingWatchRefresh || shouldDeferWatchRefresh()) return;
		const watchedDirectory = normalizeDirPath(directory);
		const timeout = setTimeout(async () => {
			if (shouldDeferWatchRefresh()) return;
			pendingWatchRefresh = false;
			try {
				const updatedFiles = await apiFetchFiles(watchedDirectory);
				if (watchedDirectory !== normalizeDirPath(directory)) return;
				if (shouldDeferWatchRefresh()) {
					pendingWatchRefresh = true;
					return;
				}
				files = updatedFiles;
			} catch (err) {
				if (shouldDeferWatchRefresh()) {
					pendingWatchRefresh = true;
					return;
				}
				reportError(err.message);
			}
		}, 180);
		return () => clearTimeout(timeout);
	});

	async function loadDirectory(dir, signal, tabId = tabManager.currentTabId) {
		const norm = normalizeDirPath(dir);
		const tabCached = tabFilesCache.get(tabId);
		const dirCached = dirFilesCache.get(norm);
		const cachedFiles = tabCached && tabCached.dir === norm && Array.isArray(tabCached.files) ? tabCached.files : Array.isArray(dirCached) ? dirCached : null;
		const hasCache = Boolean(cachedFiles);
		if (hasCache) {
			files = cachedFiles;
			isLoading = false;
			if (pendingScrollRestore) {
				restoreTabScroll(pendingScrollRestore.top, pendingScrollRestore.left);
				pendingScrollRestore = null;
			}
		} else {
			isLoading = true;
		}
		try {
			const next = await apiFetchFiles(dir, signal);
			if (!signal?.aborted) {
				if (!hasCache || filesListSig(next) !== filesListSig(cachedFiles)) {
					files = next;
				}
				tabFilesCache.delete(tabId);
				tabFilesCache.set(tabId, { dir: norm, files: next });
				while (tabFilesCache.size > 6) {
					const oldest = tabFilesCache.keys().next().value;
					if (oldest === undefined) break;
					tabFilesCache.delete(oldest);
				}
				dirFilesCache.delete(norm);
				dirFilesCache.set(norm, next);
				while (dirFilesCache.size > 6) {
					const oldest = dirFilesCache.keys().next().value;
					if (oldest === undefined) break;
					dirFilesCache.delete(oldest);
				}
				if (pendingScrollRestore) {
					restoreTabScroll(pendingScrollRestore.top, pendingScrollRestore.left);
					pendingScrollRestore = null;
				}
			}
		} catch (err) {
			if (err.name !== "AbortError") {
				const msg = String(err?.message || err || "");
				const parsedArch = parseArchiveTarget(dir);
				const netHostId = parseNetHostId(dir);
				if (netHostId && msg.includes("AUTH_REQUIRED")) {
					netUnlockValue = "";
					netUnlockError = "";
					netUnlockPrompt = { hostId: netHostId, targetDir: dir };
					if (!hasCache) files = [];
				} else if (parsedArch && (msg.includes("PASSWORD_REQUIRED") || msg.includes("WRONG_PASSWORD"))) {
					archiveUnlockValue = "";
					archiveUnlockError = msg.includes("WRONG_PASSWORD") ? "Incorrect password. Please try again." : "";
					archiveUnlockPrompt = {
						archivePath: parsedArch.archivePath,
						targetDir: dir,
						name: baseNameOf(parsedArch.archivePath),
					};
					if (!hasCache) files = [];
				} else {
					reportError(err.message);
					if (!hasCache) files = [];
				}
			}
		} finally {
			if (!signal?.aborted) isLoading = false;
		}
	}

	function handleRefreshFocusChange() {
		clearTimeout(focusRefreshTimer);
		focusRefreshTimer = setTimeout(() => {
			focusRefreshTimer = null;
			refreshGateVersion++;
		}, 0);
	}

	function shouldDeferWatchRefresh() {
		const active = document.activeElement;
		return (
			isLoading || $activeOperationCount > 0 || contextMenu || pasteDialog || transferConflict || pendingPermanentDelete || showAppModal || Boolean(document.querySelector('[aria-modal="true"], dialog[open]')) || Boolean(active?.matches?.("input, textarea, select, [contenteditable='true']"))
		);
	}

	function requestPermanentDelete(paths) {
		if (!paths?.length) return;
		pendingPermanentDelete = [...paths];
		if (!appConfig.values.general.confirmPermanentDelete) {
			confirmPermanentDelete();
		}
	}

	async function confirmPermanentDelete() {
		const paths = pendingPermanentDelete;
		if (!paths?.length) return;
		pendingPermanentDelete = null;
		try {
			await apiFsAction({ action: "delete-permanent", paths });
			patchRemovePaths(paths);
		} catch (err) {
			reportError(err.message);
		}
	}

	async function handleDropItems({ action, paths, urls, destPath, conflictResolution, conflictChoices }) {
		if (action === "copy-url") {
			const text = (urls || []).join("\n");
			if (text) {
				await navigator.clipboard?.writeText(text).catch(() => {});
				showAlert(urls.length > 1 ? "URLs copied to clipboard" : "URL copied to clipboard", 2000);
			}
			return { skipped: [] };
		}
		if (action === "download" || action === "download-open") {
			try {
				const targetDir = destPath || directory;
				const result = await apiDownloadUrls({ urls, destPath: targetDir });
				const cleanDest = normalizeDirPath(targetDir);
				const cleanCur = normalizeDirPath(directory);
				const downloaded = Array.isArray(result?.files) ? result.files : [];
				if (cleanDest === cleanCur) {
					await loadDirectory(directory);
					if (downloaded.length) {
						const present = downloaded.filter((k) => files.some((f) => normalizeDirPath(getItemFullPath(f, directory)) === normalizeDirPath(k)));
						if (present.length) revealKeys(present);
					}
				}
				if (downloaded.length) {
					showAlert(downloaded.length > 1 ? `Downloaded ${downloaded.length} files` : `Downloaded ${downloaded[0].split(/[\\/]/).at(-1)}`, 2500);
					if (action === "download-open") {
						await apiOpenWithApp(downloaded[0], null).catch((err) => reportError(err.message));
					}
				}
				return { skipped: [] };
			} catch (err) {
				reportError(err.message);
				return false;
			}
		}
		try {
			const result = await apiFsAction({ action, paths, destPath, conflictResolution, conflictChoices });
			const cleanDest = normalizeDirPath(destPath || directory);
			const cleanCur = normalizeDirPath(directory);
			const skippedSet = new Set(result.skipped ?? []);
			if (cleanDest === cleanCur) {
				await loadDirectory(directory);
				const sep = cleanCur.includes("\\") && !cleanCur.includes("/") ? "\\" : "/";
				const movedKeys = (paths || [])
					.filter((p) => !skippedSet.has(p))
					.map((p) => {
						const name = conflictChoices?.[p]?.name || p.split(/[\\/]/).filter(Boolean).at(-1) || "";
						return name ? (cleanCur === "/" ? `/${name}` : `${cleanCur.replace(/[\\/]+$/, "")}${sep}${name}`) : "";
					})
					.filter(Boolean);
				if (movedKeys.length) {
					const present = movedKeys.filter((k) => files.some((f) => normalizeDirPath(getItemFullPath(f, directory)) === normalizeDirPath(k)));
					if (present.length) revealKeys(present);
				}
			} else if (action === "move") {
				patchRemovePaths((paths || []).filter((p) => !skippedSet.has(p)));
			}
			const applied = (paths || []).filter((p) => !skippedSet.has(p));
			if (applied.length && (action === "move" || action === "copy")) {
				if (action === "move") {
					const moves = applied
						.map((from) => {
							const name = conflictChoices?.[from]?.name || baseNameOf(from);
							const to = joinDirPath(cleanDest, name);
							return { from, to, fromDir: parentDirOf(from), toDir: cleanDest };
						})
						.filter((m) => normalizeDirPath(m.from) !== normalizeDirPath(m.to));
					if (moves.length) pushUndo({ type: "move", moves });
				} else {
					const copies = applied
						.map((src) => {
							const name = conflictChoices?.[src]?.name || baseNameOf(src);
							const dst = joinDirPath(cleanDest, name);
							return { src, dst, toDir: cleanDest };
						})
						.filter((c) => normalizeDirPath(c.src) !== normalizeDirPath(c.dst));
					if (copies.length) pushUndo({ type: "copy", copies });
				}
			}
			return { skipped: result.skipped ?? [] };
		} catch (err) {
			if (err.status === 409 && Array.isArray(err.data?.conflicts)) {
				transferConflict = { action, paths, destPath, conflicts: err.data.conflicts, conflictChoices: conflictChoices ?? {} };
				conflictName = err.data.conflicts[0]?.suggestedName ?? err.data.conflicts[0]?.name ?? "";
				conflictSuggestionError = "";
				applyConflictToAll = false;
				return false;
			}
			reportError(err.message);
			return false;
		}
	}

	async function suggestConflictName() {
		const conflict = transferConflict?.conflicts[0];
		if (!conflict) return;
		try {
			conflictName = await apiSuggestConflictName(transferConflict.destPath, conflictName || conflict.name, conflict.sourceIsDirectory);
			conflictSuggestionError = "";
		} catch (error) {
			conflictSuggestionError = error.message;
		}
	}

	async function resolveTransferConflict(conflictResolution) {
		if (!transferConflict) return;
		const { action, paths, destPath, conflicts, conflictChoices } = transferConflict;
		if (conflictResolution === "rename" && !conflictName.trim()) return;
		const choices = { ...conflictChoices };
		for (const conflict of applyConflictToAll ? conflicts : conflicts.slice(0, 1)) {
			choices[conflict.sourcePath] = {
				resolution: conflictResolution,
				...(conflictResolution === "rename" ? { name: conflictName.trim() } : {}),
			};
		}
		transferConflict = null;
		await handleDropItems({ action, paths, destPath, conflictChoices: choices });
	}

	function selectSingle(key) {
		detailsOverrideItem = null;
		selectedKeys = new Set([key]);
		focusedKey = key;
		anchorKey = key;
	}

	function openItem(item) {
		if (!item) return;
		const fullPath = getItemFullPath(item, directory);
		if (!archiveDirectory && isArchiveFile(item)) {
			directory = `${fullPath}!`;
			filePath = null;
		} else if (item.isDirectory) {
			directory = fullPath;
			filePath = null;
		} else if (
			(appConfig.values.files?.openMediaInApp ?? openMediaInApp) &&
			(isSupportedImage(item) || (isVideoFile(item) && !isMtpPath(fullPath)) || isAudioFile(item) || (isPlaylistFile(item) && !isMtpPath(fullPath)))
		) {
			viewerItem = item;
		} else if (isRemotePath(fullPath)) {
			apiOpenMtpFile(fullPath, null).catch((e) => reportError(e.message));
		} else apiOpenWithApp(fullPath, null).catch((e) => reportError(e.message));
	}

	function requestArchiveExport(paths = null) {
		const archive = paths?.length ? getArchiveVirtualPath(paths[0]) : archiveDirectory;
		if (!archive) return;
		const selections = paths?.map((entryPath) => getArchiveVirtualPath(entryPath));
		if (selections?.some((selection) => !selection || selection.archivePath !== archive.archivePath)) {
			reportError("Selected items must come from the same archive");
			return;
		}
		archiveExport = {
			archivePath: archive.archivePath,
			entries: selections ? selections.map((selection) => selection.entryPath) : null,
		};
		const separator = Math.max(archive.archivePath.lastIndexOf("/"), archive.archivePath.lastIndexOf("\\"));
		archiveDestination = separator === 2 && /^[a-z]:[\\/]/i.test(archive.archivePath) ? archive.archivePath.slice(0, 3) : separator >= 0 ? archive.archivePath.slice(0, separator) || "/" : ".";
		archiveExportStatus = "";
		archiveExportError = "";
	}

	async function submitArchiveExport() {
		if (!archiveExport || !archiveDestination.trim()) return;
		archiveExporting = true;
		archiveExportError = "";
		try {
			const result = await apiArchiveExport(archiveExport.archivePath, archiveExport.entries, archiveDestination.trim());
			showAlert(`Exported ${result.exported} ${result.exported === 1 ? "entry" : "entries"}.`, 3000);
			archiveExportStatus = "";
			showExportPicker = false;
			archiveExport = null;
		} catch (error) {
			archiveExportError = error.message;
		} finally {
			archiveExporting = false;
		}
	}

	function handleItemClick(e, item, itemKey) {
		e.stopPropagation();
		if (e.altKey) {
			e.preventDefault();
			lastClick = null;
			selectSingle(itemKey);
			showDetails = !showDetails;
			return;
		}
		const now = Date.now();
		if (!doubleClickOpen && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
			lastClick = null;
			selectSingle(itemKey);
			openItem(item);
			return;
		}
		if (lastClick?.key === itemKey && now - lastClick.time <= 300 && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
			lastClick = null;
			openItem(item);
			return;
		}
		lastClick = { key: itemKey, time: now };

		if (e.shiftKey && anchorKey) {
			const idxA = allItems.findIndex((i) => (i.path || i.name) === anchorKey);
			const idxB = allItems.findIndex((i) => (i.path || i.name) === itemKey);
			if (idxA !== -1 && idxB !== -1) {
				const [s, en] = idxA < idxB ? [idxA, idxB] : [idxB, idxA];
				const next = e.ctrlKey || e.metaKey ? new Set(selectedKeys) : new Set();
				for (let i = s; i <= en; i++) next.add(allItems[i].path || allItems[i].name);
				selectedKeys = next;
				focusedKey = itemKey;
				return;
			}
		}
		if (e.ctrlKey || e.metaKey) {
			const next = new Set(selectedKeys);
			if (next.has(itemKey)) next.delete(itemKey);
			else next.add(itemKey);
			selectedKeys = next;
			focusedKey = itemKey;
			anchorKey = itemKey;
			return;
		}
		selectSingle(itemKey);
	}

	function handleItemDoubleClick(e, item) {
		if ((e.ctrlKey || e.metaKey) && item.isDirectory) {
			e.preventDefault();
			e.stopPropagation();
			onOpenInTab(item, directory);
		}
	}

	function openContextMenu(e, targetType, item = null) {
		e.preventDefault();
		e.stopPropagation();
		if (item) {
			const key = item.path || item.name;
			if (!selectedKeys.has(key)) selectSingle(key);
			else focusedKey = key;
		}
		contextMenu = { x: e.clientX, y: e.clientY, targetType, item };
	}

	async function copySelected(mode = "copy") {
		const paths = selectedItems.map((i) => getItemFullPath(i, directory));
		if (!paths.length) return;
		clipboard = { mode, paths };
		if (mode === "copy") {
			try {
				await apiCopyToOsClipboard(paths);
			} catch (err) {
				reportError(err.message);
			}
		}
	}

	async function openPasteDialog(type, content, ext = "txt") {
		const filename = getUniqueFilename(files, "pasted", type === "image" ? ext : "txt");
		pasteDialog = { type, filename, content, previewUrl: type === "image" ? URL.createObjectURL(content) : null };
		await tick();
		pasteInputEl?.focus();
		pasteInputEl?.select();
	}

	function closePasteDialog() {
		if (pasteDialog?.previewUrl) URL.revokeObjectURL(pasteDialog.previewUrl);
		pasteDialog = null;
	}

	async function submitPasteDialog() {
		if (!pasteDialog?.filename.trim()) return;
		const { filename, content } = pasteDialog;
		closePasteDialog();
		try {
			await apiSaveFileContent(directory, filename.trim(), content);
			loadDirectory(directory);
		} catch (err) {
			reportError(err.message);
		}
	}

	async function handleGlobalPaste(e) {
		if (!isFocused) return;
		const el = e.target;
		if (transferConflict || pendingPermanentDelete || showAppModal || (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable))) return;
		e.preventDefault();

		const items = Array.from(e.clipboardData?.items ?? []);
		const imageItem = items.find((i) => i.type.startsWith("image/"));
		if (imageItem) {
			const blob = imageItem.getAsFile();
			if (blob) return openPasteDialog("image", blob, imageItem.type.split("/")[1]?.replace("jpeg", "jpg") || "png");
		}
		if (clipboard?.paths?.length) {
			const transferred = await handleDropItems({
				action: clipboard.mode === "cut" ? "move" : "copy",
				paths: clipboard.paths,
				destPath: directory,
			});
			if (transferred && clipboard.mode === "cut") {
				clipboard = transferred.skipped.length ? { ...clipboard, paths: clipboard.paths.filter((path) => transferred.skipped.includes(path)) } : null;
			}
			return;
		}
		const text = e.clipboardData?.getData("text/plain");
		if (text) await openPasteDialog("text", text, "txt");
	}

	async function handleItemMiddleClick(e, item, itemKey) {
		if (!item || item.isDirectory) return;
		selectSingle(itemKey);
		const ext = getFileExtension(item);
		const pref = defaultAppsMap[ext];
		const defs = Array.isArray(pref) ? pref : pref ? [pref] : [];
		const defaultId = defs[0]?.id;
		const seen = new Set(defaultId ? [defaultId] : []);
		const alternates = [...defs.slice(1), ...getRecentApps(ext)].filter((a) => a && a.id && !seen.has(a.id) && seen.add(a.id));
		const app = alternates[e.shiftKey ? 1 : 0];
		if (!app) {
			showAlert(e.shiftKey ? "No second alternate app for this file type" : "No alternate app for this file type", 2500);
			return;
		}
		try {
			await apiOpenWithApp(getItemFullPath(item, directory), app);
			if (ext) recordRecentApp(ext, app);
		} catch (err) {
			reportError(err.message);
		}
	}

	async function focusSearchBar() {
		if (!showSearch) {
			showSearch = true;
			await tick();
			searchInputEl?.focus();
			searchInputEl?.select();
			return;
		}
		if (document.activeElement !== searchInputEl) {
			searchInputEl?.focus();
			searchInputEl?.select();
			return;
		}
		showSearch = false;
		searchQuery = "";
	}

	function handleGlobalKeydown(e) {
		if (!isFocused) return;
		const el = e.target;
		if (pendingPermanentDelete) {
			if (e.key === "Escape") {
				e.preventDefault();
				pendingPermanentDelete = null;
				return;
			}
			if (e.key === "Enter" && el !== permCancelBtnEl) {
				e.preventDefault();
				confirmPermanentDelete();
				return;
			}
		}
		const binds = appConfig.values.keybinds || DEFAULT_KEYBINDS;
		const hit = (id) => matchesKeybind(e, binds[id] ?? DEFAULT_KEYBINDS[id]);
		if (!pasteDialog && !transferConflict && !pendingPermanentDelete && !showAppModal && !contextMenu) {
			if (hit("toggleSearch")) {
				e.preventDefault();
				focusSearchBar();
				return;
			}
			if (hit("openTerminal") || (e.key === "F4" && e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey)) {
				if (e.key === "F4" && !e.shiftKey) return;
				e.preventDefault();
				const isWin = typeof navigator !== "undefined" && /win/i.test(navigator.userAgent || "");
				if (isWin && (isRemotePath(directory) || archiveDirectory)) return;
				apiOpenWithTerminal(directory).catch((err) => reportError(err.message));
				return;
			}
		}
		if (pasteDialog || transferConflict || pendingPermanentDelete || showAppModal || contextMenu || !showAsPills || (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable))) return;
		const mod = e.ctrlKey || e.metaKey;
		if (!mod && !e.altKey && e.key.length === 1 && e.key.trim()) {
			const char = e.key.toLocaleLowerCase();
			const now = Date.now();
			typeaheadQuery = now - typeaheadAt > 700 || (typeaheadQuery.length === 1 && typeaheadQuery === char) ? char : typeaheadQuery + char;
			typeaheadAt = now;
			const start = allItems.findIndex((item) => (item.path || item.name) === focusedKey);
			for (let offset = 1; offset <= allItems.length; offset++) {
				const index = (Math.max(start, -1) + offset) % allItems.length;
				if (allItems[index].name.toLocaleLowerCase().startsWith(typeaheadQuery)) {
					const key = allItems[index].path || allItems[index].name;
					selectSingle(key);
					viewportRef?.scrollToKey(key);
					e.preventDefault();
					return;
				}
			}
			typeaheadQuery = char;
			typeaheadAt = now;
			const match = allItems.find((item) => item.name.toLocaleLowerCase().startsWith(char));
			if (match) {
				const key = match.path || match.name;
				selectSingle(key);
				viewportRef?.scrollToKey(key);
				e.preventDefault();
				return;
			}
		}

		if (hit("focusPath") || hit("editPath")) {
			e.preventDefault();
			if (showAsPills) toolbarRef?.openPathEditor();
			return;
		}
		if (hit("refresh")) {
			e.preventDefault();
			loadDirectory(directory);
			return;
		}
		if (hit("toggleDetails")) {
			e.preventDefault();
			showDetails = !showDetails;
			return;
		}
		if ((hit("navBack") || BACK_NAV_KEYS.has(e.key) || BACK_NAV_KEYS.has(e.code)) && historyIndex > 0) {
			e.preventDefault();
			navigateHistory(-1);
			return;
		}
		if ((hit("navForward") || FORWARD_NAV_KEYS.has(e.key) || FORWARD_NAV_KEYS.has(e.code)) && historyIndex < history.length - 1) {
			e.preventDefault();
			navigateHistory(1);
			return;
		}
		if (hit("selectAll")) {
			e.preventDefault();
			selectedKeys = new Set(allItems.map((i) => i.path || i.name));
			return;
		}
		if (hit("newFolder") && !archiveDirectory && !inTrash) {
			e.preventDefault();
			contextMenuRef?.runPrompt("new-folder");
			return;
		}
		if (hit("rename") && !archiveDirectory && !inTrash) {
			if (selectedItems.length > 1) {
				e.preventDefault();
				batchRenameItems = selectedItems;
				return;
			}
			if (selectedItems.length === 1) {
				e.preventDefault();
				contextMenuRef?.runPrompt("rename", selectedItems[0]);
				return;
			}
		}
		if (e.key === " " && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey && !viewerItem && !batchRenameItems && !createArchivePaths && !showCompareModal) {
			if (quickLookItem) {
				e.preventDefault();
				quickLookItem = null;
				return;
			}
			if (focusedItem) {
				e.preventDefault();
				quickLookItem = focusedItem;
				return;
			}
		}
		if (hit("undo")) {
			e.preventDefault();
			performUndo();
			return;
		}
		if (hit("redo") || ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === "z")) {
			e.preventDefault();
			performRedo();
			return;
		}
		if (hit("copy")) {
			e.preventDefault();
			copySelected("copy");
			return;
		}
		if (hit("cut")) {
			e.preventDefault();
			copySelected("cut");
			return;
		}
		if (hit("toggleHidden")) {
			e.preventDefault();
			showHidden = !showHidden;
			return;
		}
		if (hit("viewList")) {
			e.preventDefault();
			viewMode = "list";
			return;
		}
		if (hit("viewGrid")) {
			e.preventDefault();
			viewMode = "grid";
			return;
		}
		if (hit("viewColumns")) {
			e.preventDefault();
			viewMode = "columns";
			return;
		}
		if (hit("navUp") && directory !== "/") {
			e.preventDefault();
			const parts = directory.split("/").filter(Boolean);
			parts.pop();
			directory = parts.length ? "/" + parts.join("/") : "/";
			return;
		}
		if (hit("openItem") && focusedItem) {
			e.preventDefault();
			openItem(focusedItem);
			return;
		}
		if (hit("deletePermanent") && selectedItems.length) {
			e.preventDefault();
			requestPermanentDelete(selectedItems.map((i) => getItemFullPath(i, directory)));
			return;
		}
		if (hit("trash") && selectedItems.length) {
			e.preventDefault();
			const paths = selectedItems.map((i) => getItemFullPath(i, directory));
			if (inTrash) requestPermanentDelete(paths);
			else {
				apiFsAction({ action: "trash", paths })
					.then(() => {
						patchRemovePaths(paths);
						pushUndo({ type: "trash", paths, dir: directory });
					})
					.catch((err) => reportError(err.message));
			}
			return;
		}
		if (["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(e.key) && allItems.length) {
			e.preventDefault();
			const idx = Math.max(
				0,
				allItems.findIndex((i) => (i.path || i.name) === focusedKey),
			);
			const step = viewMode === "grid" ? gridCols : 1;
			let nextIdx = idx;
			if (e.key === "ArrowRight") nextIdx = Math.min(allItems.length - 1, idx + 1);
			if (e.key === "ArrowLeft") nextIdx = Math.max(0, idx - 1);
			if (e.key === "ArrowDown") nextIdx = Math.min(allItems.length - 1, idx + step);
			if (e.key === "ArrowUp") nextIdx = Math.max(0, idx - step);

			const targetKey = allItems[nextIdx].path || allItems[nextIdx].name;
			if (e.shiftKey && anchorKey) {
				const aIdx = allItems.findIndex((i) => (i.path || i.name) === anchorKey);
				const [s, en] = aIdx < nextIdx ? [aIdx, nextIdx] : [nextIdx, aIdx];
				selectedKeys = new Set(allItems.slice(s, en + 1).map((i) => i.path || i.name));
				focusedKey = targetKey;
			} else {
				selectSingle(targetKey);
			}
			viewportRef?.scrollToKey(targetKey);
		}
	}

	function navigateHistory(direction) {
		const nextIndex = historyIndex + direction;
		if (nextIndex < 0 || nextIndex >= history.length) return;
		isHistoryNav = true;
		historyIndex = nextIndex;
		directory = history[nextIndex];
	}

	function handleNavMouseDown(e) {
		if (e.button !== 3 && e.button !== 4) return;

		const direction = e.button === 3 ? -1 : 1;
		const el = e.target instanceof Element ? e.target : null;
		const blockedByUi = pasteDialog || transferConflict || pendingPermanentDelete || showAppModal || !showAsPills || Boolean(el?.closest('input, textarea, select, [contenteditable="true"]'));

		if (blockedByUi) return;

		e.preventDefault();
		e.stopPropagation();

		const canGoBack = direction < 0 && historyIndex > 0;
		const canGoForward = direction > 0 && historyIndex < history.length - 1;

		if (canGoBack || canGoForward) {
			navigateHistory(direction);
		}
	}

	function handleCommandBar(cmd) {
		const paths = selectedItems.map((i) => getItemFullPath(i, directory));
		switch (cmd) {
			case "new-folder":
				contextMenuRef?.runPrompt("new-folder");
				break;
			case "new-file":
				contextMenuRef?.runPrompt("new-file");
				break;
			case "rename":
				if (selectedItems.length > 1) batchRenameItems = selectedItems;
				else if (selectedItems.length === 1) contextMenuRef?.runPrompt("rename", selectedItems[0]);
				break;
			case "copy":
				if (paths.length) copySelected("copy");
				break;
			case "cut":
				if (paths.length) copySelected("cut");
				break;
			case "paste":
				if (clipboard?.paths?.length) {
					handleDropItems({ action: clipboard.mode === "cut" ? "move" : "copy", paths: clipboard.paths, destPath: directory }).then((res) => {
						if (res && clipboard?.mode === "cut") {
							clipboard = res.skipped?.length ? { ...clipboard, paths: clipboard.paths.filter((p) => res.skipped.includes(p)) } : null;
						}
					});
				}
				break;
			case "share":
				if (paths.length) handleShare(paths);
				break;
			case "delete":
				if (!paths.length) return;
				if (inTrash) requestPermanentDelete(paths);
				else apiFsAction({ action: "trash", paths }).then(() => {
					patchRemovePaths(paths);
					pushUndo({ type: "trash", paths, dir: directory });
				}).catch((err) => reportError(err.message));
				break;
			case "delete-permanent":
				if (paths.length) requestPermanentDelete(paths);
				break;
			case "compress":
				if (paths.length) apiFsAction({ action: "compress", paths }).then(() => loadDirectory(directory)).catch((err) => reportError(err.message));
				break;
			case "compress-advanced":
				if (paths.length) createArchivePaths = paths;
				break;
			case "compare":
				showCompareModal = true;
				break;
			case "extract":
			case "extract-smart":
				if (paths.length) runExtractFlow(paths, "smart");
				break;
			case "extract-here":
				if (paths.length) runExtractFlow(paths, "here");
				break;
			case "extract-to":
				if (paths.length) extractToPaths = paths;
				break;
			case "select-all":
				selectedKeys = new Set(allItems.map((i) => i.path || i.name));
				break;
		}
	}

	let gridDisplaySize = $state(150);
</script>

<ContextMenu
	bind:this={contextMenuRef}
	bind:menu={contextMenu}
	bind:directory
	bind:clipboard
	bind:showHidden
	{defaultAppsMap}
	{selectedItems}
	{canClosePanel}
	{onClosePanel}
	onRefresh={() => loadDirectory(directory)}
	onDropAction={handleDropItems}
	onConfirmPermanentDelete={requestPermanentDelete}
	onOpenDetails={(item) => {
		detailsOverrideItem = null;
		selectSingle(item.path || item.name);
		showDetails = true;
	}}
	onOpenDirDetails={() => openDirProperties(directory)}
	onItemCreated={(name, isDir) => {
		patchCreatedItem(name, isDir);
		pushUndo({ type: "create", dir: directory, path: joinDirPath(directory, name), name, isDir: Boolean(isDir) });
	}}
	onItemRenamed={(item, newName) => {
		const oldPath = getItemFullPath(item, directory);
		const oldName = item.name;
		const newPath = joinDirPath(directory, newName);
		patchRenameItem(item, newName);
		if (oldName !== newName) pushUndo({ type: "rename", dir: directory, oldPath, newPath, oldName, newName });
	}}
	onItemsRemoved={(paths) => {
		patchRemovePaths(paths);
		if (!inTrash && paths?.length) pushUndo({ type: "trash", paths, dir: directory });
	}}
	onTriggerChecksum={(item) => {
		selectSingle(item.path || item.name);
		showDetails = true;
		tick().then(() => detailsRef?.computeAllChecksums());
	}}
	onOpenAppAssociations={(item) => {
		selectSingle(item.path || item.name);
		showAppModal = true;
	}}
	onExportArchiveEntries={requestArchiveExport}
	onSelectAll={() => (selectedKeys = new Set(allItems.map((i) => i.path || i.name)))}
	onDefaultsChanged={(updated) => (defaultAppsMap = updated)}
	onShare={handleShare}
	onQuickLook={(item) => (quickLookItem = item)}
	onBatchRename={(items) => (batchRenameItems = items)}
	onCompressAdvanced={(paths) => (createArchivePaths = paths)}
	onExtractAuto={(paths, mode) => maybePromptEncryptedExtract(paths, mode)}
	onCompare={() => (showCompareModal = true)}
	onError={reportError} />

<main class="relative grow flex flex-col gap-1 pb-2 pr-2 min-w-0 select-none">
	{#if showShareModal}
		{#await loadQuickshareModal() then { default: QuickshareModal }}
			<QuickshareModal
				fileContext={sharePaths}
				onClose={() => {
					showShareModal = false;
					sharePaths = [];
				}} />
		{/await}
	{/if}

	<ExplorerToolbar
		bind:this={toolbarRef}
		bind:directory
		bind:viewMode
		bind:showDetails
		bind:searchQuery
		bind:showAsPills
		bind:showHidden
		bind:showDotFiles
		bind:showFolders
		bind:showExtensions
		bind:showThumbnails
		bind:showApkIcons
		bind:showHoverPreviews
		bind:loopGifs
		bind:showHiddenBadges
		bind:sortKey
		bind:sortDir
		bind:foldersFirst
		bind:naturalSort
		bind:hiddenLast
		bind:groupBy
		bind:findWhere
		bind:searchInNames
		bind:searchInContent
		bind:searchInputEl
		bind:pathInputEl
		bind:showSearch
		bind:showCommandBar
		bind:gridDisplaySize
		selectedCount={selectedItems.length}
		canCopy={selectedItems.length > 0 && !archiveDirectory}
		canCut={selectedItems.length > 0 && !archiveDirectory && !inTrash}
		canPaste={Boolean(clipboard?.paths?.length) && !archiveDirectory && !inTrash}
		canRename={selectedItems.length === 1 && !archiveDirectory && !inTrash}
		canShare={selectedItems.length > 0 && !archiveDirectory && !inTrash}
		canDelete={selectedItems.length > 0 && !archiveDirectory}
		canCompress={selectedItems.length > 0 && !archiveDirectory && !inTrash && selectedItems.every((i) => !isArchiveFile(i))}
		canExtract={selectedItems.length > 0 && !archiveDirectory && selectedItems.every(isArchiveFile)}
		{inTrash}
		inArchive={Boolean(archiveDirectory)}
		onCommand={handleCommandBar}
		{mtpDevices}
		{adbDevices}
		{files}
		canGoBack={historyIndex > 0}
		canGoForward={historyIndex < history.length - 1}
		{history}
		{historyIndex}
		onHistoryJump={(idx) => {
			if (idx < 0 || idx >= history.length) return;
			isHistoryNav = true;
			historyIndex = idx;
			directory = history[idx];
		}}
		onBack={() => {
			isHistoryNav = true;
			directory = history[--historyIndex];
		}}
		onForward={() => {
			isHistoryNav = true;
			directory = history[++historyIndex];
		}}
		onUp={() => {
			const p = directory.split("/").filter(Boolean);
			p.pop();
			directory = p.length ? "/" + p.join("/") : "/";
		}} />

	<ErrorBanner error={errorMsg} onDismiss={() => (errorMsg = "")} />

	{#if archiveDirectory}
		<div class="shrink-0 flex items-center justify-between gap-3 px-3 py-2 rounded-sm bg-amber-400/10 text-xs">
			<div class="flex items-center gap-2 min-w-0">
				<span class="text-amber-300 shrink-0">{@html icons.get("archive", "size-4")}</span>
				<span class="text-amber-100 font-medium shrink-0">Archived file</span>
				<span class="text-amber-100/60 truncate">{archiveDirectory.archivePath.split(/[\\/]/).at(-1)}</span>
			</div>
			<Button variant="raw" size="none" onclick={() => requestArchiveExport()} class="shrink-0 px-2.5 py-1 rounded-lg bg-amber-300/10 hover:bg-amber-300/20 text-amber-100 transition-colors cursor-pointer">Export all...</Button>
		</div>
	{:else if inTrash}
		{@const count = allItems.length}
		{@const totalFiles = trashStats?.totalFiles ?? 0}
		{@const totalDirs = trashStats?.totalDirs ?? 0}
		<div class="shrink-0 flex items-center justify-between gap-3 px-3 py-2 rounded-sm bg-red-500/10 text-xs">
			<div class="flex items-center gap-2 min-w-0">
				<span class="text-red-300 shrink-0">{@html icons.get("trash", "size-4")}</span>
				<span class="text-red-100 font-medium shrink-0">Trash</span>
				<span class="text-red-100/70 truncate tabular-nums">
					{#if count === 0}
						Empty
					{:else if trashStats?.loading}
						Calculating… ({totalFiles} {totalFiles === 1 ? "file" : "files"}, {totalDirs} {totalDirs === 1 ? "folder" : "folders"} · {formatSize(trashStats.totalBytes)})
					{:else if trashStats && !trashStats.error}
						{totalFiles} {totalFiles === 1 ? "file" : "files"}, {totalDirs} {totalDirs === 1 ? "folder" : "folders"} · {formatSize(trashStats.totalBytes)}
					{:else}
						{count} {count === 1 ? "item" : "items"}
					{/if}
				</span>
			</div>
			{#if atTrashRoot}
				<Button
					variant="raw"
					size="none"
					disabled={count === 0}
					onclick={() => requestPermanentDelete(allItems.map((i) => getItemFullPath(i, directory)))}
					class="shrink-0 px-2.5 py-1 rounded-lg bg-red-400/10 hover:bg-red-400/20 text-red-100 transition-colors cursor-pointer disabled:opacity-40 disabled:pointer-events-none">
					Clear trash
				</Button>
			{/if}
		</div>
		{#if atTrashRoot && visibleTrashSources.length > 0}
			<div class="shrink-0 flex items-center gap-1.5 px-3 py-1.5 rounded-sm bg-zinc-950/50 overflow-x-auto scrollbar-none text-xs">
				<span class="text-zinc-500 shrink-0 mr-1">Devices</span>
				<Button
					variant="pill"
					size="xs"
					active={trashFilter === "all"}
					onclick={() => (trashFilter = "all")}
					class="shrink-0">
					All ({files.length + extraTrashItems.length})
				</Button>
				{#each visibleTrashSources as src (src.id)}
					{@const srcCount = src.id === "local" ? files.length : extraTrashItems.filter((i) => i.trashSourceId === src.id).length}
					<Button
						variant="pill"
						size="xs"
						active={trashFilter === src.id}
						onclick={() => {
							trashFilter = src.id;
							if (src.path && normalizeDirPath(src.path) !== normalizeDirPath(directory)) {
								directory = src.path;
							}
						}}
						class="shrink-0">
						{src.label} ({srcCount})
					</Button>
				{/each}
			</div>
		{/if}
	{/if}

	{#if tagsStore.activeFilter}
		<div class="shrink-0 flex items-center gap-2 px-3 py-1.5 rounded-sm bg-zinc-950/50 text-xs">
			<span class="size-2.5 rounded-full" style:background-color={tagsStore.colorOf(tagsStore.activeFilter)}></span>
			<span class="text-zinc-300">Filtering by tag: <span class="text-white font-medium">{tagsStore.labelOf(tagsStore.activeFilter)}</span></span>
			<Button variant="ghost" size="xs" onclick={() => (tagsStore.activeFilter = null)}>Clear filter</Button>
		</div>
	{/if}

	<div class="grow flex gap-2 min-h-0 overflow-hidden">
		<ExplorerViewport
			bind:this={viewportRef}
			{directory}
			{viewMode}
			{allItems}
			isLoading={isLoading || searchLoading}
			{searchQuery}
			{sortKey}
			{sortDir}
			{groupBy}
			{showExtensions}
			{showThumbnails}
			{showApkIcons}
			{showHoverPreviews}
			{loopGifs}
			{showHiddenBadges}
			{gridDisplaySize}
			bind:selectedKeys
			bind:focusedKey
			bind:gridCols
			bind:explorerEl
			onItemClick={handleItemClick}
			onItemDoubleClick={handleItemDoubleClick}
			onItemMiddleClick={handleItemMiddleClick}
			onContextMenu={openContextMenu}
			onToggleSort={(k) => {
				if (sortKey === k) sortDir *= -1;
				else {
					sortKey = k;
					sortDir = 1;
				}
			}}
			onFileDrop={async (dropped) => {
				if (dropped?.length) {
					try {
						await apiUploadFiles(directory, dropped);
						loadDirectory(directory);
					} catch (err) {
						reportError(err.message);
					}
				}
			}}
			onDropItems={handleDropItems}
			onDropMenu={showDropMenuOnce} />

		{#if showDetails && (detailsOverrideItem || focusedItem)}
			{@const dItem = detailsOverrideItem || focusedItem}
			{@const dDir = detailsOverrideItem ? (detailsOverrideItem.path.split(/[\\/]/).slice(0, -1).join("/") || "/") : directory}
			<DetailsSidebar bind:this={detailsRef} item={dItem} directory={dDir} {showApkIcons} viewerOpen={Boolean(viewerItem)} bind:defaultAppsMap onClose={() => { showDetails = false; detailsOverrideItem = null; }} onOpenAppModal={() => (showAppModal = true)} onOpenFile={openItem} />
		{/if}
	</div>

	{#if viewerItem}
		{#await loadMediaViewer() then { default: MediaViewer }}
			<MediaViewer
				bind:item={viewerItem}
				items={allItems}
				{directory}
				onClose={() => (viewerItem = null)}
				onNavigate={(next) => selectSingle(next.path || next.name)} />
		{/await}
	{/if}

	{#if quickLookItem}
		{#await loadQuickLookModal() then { default: QuickLookModal }}
			<QuickLookModal
				bind:item={quickLookItem}
				items={allItems}
				{directory}
				onClose={() => (quickLookItem = null)}
				onNavigate={(next) => selectSingle(next.path || next.name)}
				onOpenFull={(target) => openItem(target)} />
		{/await}
	{/if}

	{#if batchRenameItems?.length}
		{#await loadBatchRenameModal() then { default: BatchRenameModal }}
			<BatchRenameModal
				items={batchRenameItems}
				{directory}
				onClose={() => (batchRenameItems = null)}
				onRenamed={(pairs) => {
					if (Array.isArray(pairs) && pairs.length) {
						pushUndo({ type: "batch-rename", dir: directory, pairs });
					}
					loadDirectory(directory);
					if (Array.isArray(pairs) && pairs.length) {
						revealKeys(pairs.map((p) => p.to));
					}
				}} />
		{/await}
	{/if}

	{#if extractPasswordPrompt}
		<Modal
			size="md"
			z="z-130"
			icon="lock"
			title="Extract encrypted archive"
			subtitle={extractPasswordPrompt.name}
			footerClass="justify-end gap-2"
			onClose={() => (extractPasswordPrompt = null)}>
			<form
				id="extract-pw-form"
				onsubmit={(e) => {
					e.preventDefault();
					runPasswordExtract(extractPasswordPrompt.file, extractPasswordPrompt.dest, extractPasswordValue);
				}}
				class="px-6 pb-5 flex flex-col gap-3 text-xs select-none">
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-400">Archive password</span>
					<input
						type="password"
						bind:value={extractPasswordValue}
						placeholder="Enter password"
						class="w-full px-3.5 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
				{#if extractPasswordError}
					<div class="px-3.5 py-2 rounded-xl bg-rose-500/12 border border-rose-500/20 text-rose-200">{extractPasswordError}</div>
				{/if}
			</form>
			{#snippet footer()}
				<Button variant="pill" size="none" disabled={extractPasswordBusy} onclick={() => (extractPasswordPrompt = null)} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
				<Button variant="pill-primary" size="none" type="submit" form="extract-pw-form" disabled={extractPasswordBusy} class="px-5 py-2 border border-white/15 text-xs">
					{extractPasswordBusy ? "Extracting…" : "Extract"}
				</Button>
			{/snippet}
		</Modal>
	{/if}

	{#if netUnlockPrompt}
		<Modal
			size="md"
			z="z-130"
			icon="lock"
			title="Authentication required"
			subtitle="Enter password for {netUnlockPrompt.hostId}"
			footerClass="justify-end gap-2"
			onClose={() => {
				netUnlockPrompt = null;
				netUnlockValue = "";
				netUnlockError = "";
			}}>
			<form
				id="net-unlock-form"
				onsubmit={(e) => {
					e.preventDefault();
					runNetUnlock();
				}}
				class="px-6 pb-5 flex flex-col gap-3 text-xs select-none">
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-400">Password</span>
					<input
						type="password"
						bind:value={netUnlockValue}
						placeholder="Enter password"
						class="w-full px-3.5 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
				{#if netUnlockError}
					<div class="px-3.5 py-2 rounded-xl bg-rose-500/12 border border-rose-500/20 text-rose-200">{netUnlockError}</div>
				{/if}
			</form>
			{#snippet footer()}
				<Button
					variant="pill"
					size="none"
					disabled={netUnlockBusy}
					onclick={() => {
						netUnlockPrompt = null;
						netUnlockValue = "";
						netUnlockError = "";
					}}
					class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">
					Cancel
				</Button>
				<Button variant="pill-primary" size="none" type="submit" form="net-unlock-form" disabled={netUnlockBusy} class="px-5 py-2 border border-white/15 text-xs">
					{netUnlockBusy ? "Connecting…" : "Connect"}
				</Button>
			{/snippet}
		</Modal>
	{/if}

	{#if archiveUnlockPrompt}
		<Modal
			size="md"
			z="z-130"
			icon="lock"
			title="Unlock encrypted archive"
			subtitle={archiveUnlockPrompt.name}
			footerClass="justify-end gap-2"
			onClose={() => {
				archiveUnlockPrompt = null;
				archiveUnlockValue = "";
				archiveUnlockError = "";
			}}>
			<form
				id="archive-unlock-form"
				onsubmit={(e) => {
					e.preventDefault();
					runArchiveUnlock();
				}}
				class="px-6 pb-5 flex flex-col gap-3 text-xs select-none">
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-400">Archive password</span>
					<input
						type="password"
						bind:value={archiveUnlockValue}
						placeholder="Enter password to browse"
						class="w-full px-3.5 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
				{#if archiveUnlockError}
					<div class="px-3.5 py-2 rounded-xl bg-rose-500/12 border border-rose-500/20 text-rose-200">{archiveUnlockError}</div>
				{/if}
			</form>
			{#snippet footer()}
				<Button
					variant="pill"
					size="none"
					disabled={archiveUnlockBusy}
					onclick={() => {
						archiveUnlockPrompt = null;
						archiveUnlockValue = "";
						archiveUnlockError = "";
					}}
					class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">
					Cancel
				</Button>
				<Button variant="pill-primary" size="none" type="submit" form="archive-unlock-form" disabled={archiveUnlockBusy || !archiveUnlockValue} class="px-5 py-2 border border-white/15 text-xs">
					{archiveUnlockBusy ? "Unlocking…" : "Unlock"}
				</Button>
			{/snippet}
		</Modal>
	{/if}

	{#if createArchivePaths?.length}
		{#await loadCreateArchiveModal() then { default: CreateArchiveModal }}
			<CreateArchiveModal
				paths={createArchivePaths}
				{directory}
				onClose={() => (createArchivePaths = null)}
				onCreated={() => loadDirectory(directory)} />
		{/await}
	{/if}

	{#if showCompareModal}
		{@const panels = tabManager.activePanels}
		{@const otherPanel = panels.length > 1 ? panels.find((p) => normalizeDirPath(p.path) !== normalizeDirPath(directory)) : null}
		{#await loadCompareModal() then { default: CompareModal }}
			<CompareModal
				initialLeft={directory}
				initialRight={otherPanel?.path || directory}
				onClose={() => (showCompareModal = false)}
				onChanged={() => loadDirectory(directory)} />
		{/await}
	{/if}

	{#if pasteDialog}
		<Modal
			size="md"
			z="z-110"
			title={pasteDialog.type === "image" ? "Save pasted image" : "Create text file from clipboard"}
			onClose={closePasteDialog}>
			<form
				onsubmit={(e) => {
					e.preventDefault();
					submitPasteDialog();
				}}
				class="px-6 pb-5 flex flex-col gap-3 text-sm">
				{#if pasteDialog.type === "image" && pasteDialog.previewUrl}
					<img src={pasteDialog.previewUrl} alt="Pasted preview" class="max-h-48 w-full object-contain rounded-xl bg-white/5" />
				{:else if pasteDialog.type === "text"}
					<pre class="max-h-32 overflow-auto p-2.5 rounded-xl bg-white/5 text-xs text-zinc-400 font-sans whitespace-pre-wrap">{pasteDialog.content.slice(0, 400)}</pre>
				{/if}
				<input bind:this={pasteInputEl} type="text" bind:value={pasteDialog.filename} class="w-full px-3 py-2 rounded-xl bg-white/5 text-zinc-100 focus:outline-none focus:bg-white/10 text-xs transition-colors" />
				<div class="flex justify-end gap-2 text-xs">
					<Button variant="default" size="sm" onclick={closePasteDialog}>Cancel</Button>
					<Button variant="primary" size="sm" type="submit">Save file</Button>
				</div>
			</form>
		</Modal>
	{/if}

	{#if transferConflict}
		{@const current = transferConflict.conflicts[0]}
		{@const remaining = transferConflict.conflicts.length - 1}
		{@const isDir = Boolean(current?.sourceIsDirectory)}
		{@const trimmedName = conflictName.trim()}
		{@const renameDisabledForBatch = applyConflictToAll && remaining > 0}
		{@const canRename = Boolean(trimmedName) && trimmedName !== current?.name && !renameDisabledForBatch}

		<Modal
			size="md"
			z="z-120"
			icon="caution"
			iconClass="text-amber-400"
			iconWrapClass="bg-amber-500/10 border-amber-500/20"
			title={isDir ? "Folder already exists" : "File already exists"}
			subtitle="Choose how to resolve the conflict for the selected {isDir ? 'folder' : 'file'}."
			badge={remaining > 0 ? `+${remaining} more` : ""}
			class="text-xs"
			onClose={() => (transferConflict = null)}>
			<p class="mb-4 px-6 text-zinc-400 leading-relaxed">
				<span class="text-zinc-200 break-all">{current?.name}</span>
				already exists in
				<span class="text-zinc-300 break-all">{transferConflict.destPath}</span>.
			</p>

			<div class="pb-3 px-4">
				<div class="p-3 rounded-xl bg-white/3 flex flex-col gap-2">
					<div class="flex items-center justify-between gap-2">
						<span class="font-medium text-zinc-200">Keep both (rename)</span>
						{#if renameDisabledForBatch}
							<span class="text-xs text-zinc-500">Single item only</span>
						{:else if trimmedName === current?.name}
							<span class="text-xs text-zinc-500">Edit name or click Suggest</span>
						{/if}
					</div>

					<div class="flex items-center gap-1.5">
						<input
							bind:value={conflictName}
							aria-label="New name"
							disabled={renameDisabledForBatch}
							onkeydown={(e) => {
								if (e.key === "Enter" && canRename) {
									e.preventDefault();
									resolveTransferConflict("rename");
								}
							}}
							class="min-w-0 grow px-2.5 py-1.5 rounded-lg bg-white/5 text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:bg-white/10 disabled:opacity-40 text-xs transition-colors" />
						<Button
							variant="default"
							size="xs"
							disabled={renameDisabledForBatch}
							onclick={suggestConflictName}
							title="Auto-increment name"
							class="shrink-0 py-1.5 disabled:pointer-events-none">
							Suggest
						</Button>
						<Button variant="primary" size="sm" disabled={!canRename} onclick={() => resolveTransferConflict("rename")} class="shrink-0 disabled:opacity-35 disabled:pointer-events-none">
							Rename
						</Button>
					</div>
					{#if conflictSuggestionError}
						<div class="text-xs text-zinc-400">{conflictSuggestionError}</div>
					{/if}
				</div>
			</div>

			<div class="px-3 pb-3 flex flex-col gap-0.5">
				{#if transferConflict.action !== "link" && transferConflict.action !== "urlLink"}
					<Button variant="raw" size="none" onclick={() => resolveTransferConflict("write")} class="w-full px-3 py-2 rounded-lg flex items-center justify-between gap-3 text-left text-zinc-300 hover:bg-white/10 hover:text-white transition-colors cursor-pointer group">
						<div class="flex items-center gap-2.5 min-w-0">
							{@html icons.get("backwardItem", "size-4")}
							<div class="min-w-0">
								<div class="text-zinc-200 group-hover:text-white">{isDir ? "Merge folders" : "Write into destination"}</div>
								<div class="text-xs text-zinc-500">{isDir ? "Combine contents into the existing folder" : "Write into existing target"}</div>
							</div>
						</div>
						<span class="text-xs text-zinc-500 shrink-0">Merge</span>
					</Button>
				{/if}

				<Button variant="raw" size="none" onclick={() => resolveTransferConflict("replace")} class="w-full px-3 py-2 rounded-lg flex items-center justify-between gap-3 text-left text-red-400/90 hover:bg-red-500/15 hover:text-red-400 transition-colors cursor-pointer group">
					<div class="flex items-center gap-2.5 min-w-0">
						{@html icons.get("rotate", "size-4")}
						<div class="min-w-0">
							<div>Replace existing</div>
							<div class="text-xs text-zinc-500 group-hover:text-red-300/70">Overwrite the destination {isDir ? "folder" : "file"}</div>
						</div>
					</div>
					<span class="text-xs text-zinc-500 group-hover:text-red-300/80 shrink-0">Overwrite</span>
				</Button>

				<Button variant="raw" size="none" onclick={() => resolveTransferConflict("skip")} class="w-full px-3 py-2 rounded-lg flex items-center justify-between gap-3 text-left text-zinc-300 hover:bg-white/10 hover:text-white transition-colors cursor-pointer group">
					<div class="flex items-center gap-2.5 min-w-0">
						{@html icons.get("boxArrowTop", "size-4 rotate-90")}
						<div class="min-w-0">
							<div class="text-zinc-200 group-hover:text-white">
								{applyConflictToAll && remaining > 0 ? "Skip all conflicting items" : "Skip this item"}
							</div>
							<div class="text-xs text-zinc-500">Leave existing {isDir ? "folder" : "file"} untouched</div>
						</div>
					</div>
					<span class="text-xs text-zinc-500 shrink-0">Skip</span>
				</Button>
			</div>

			{#snippet footer()}
				{#if remaining > 0}
					<Checkbox bind:checked={applyConflictToAll} size="sm" class="text-xs text-zinc-300">
						Apply to all ({remaining} remaining)
					</Checkbox>
				{:else}
					<span></span>
				{/if}

				<Button variant="default" size="sm" onclick={() => (transferConflict = null)}>Cancel</Button>
			{/snippet}
		</Modal>
	{/if}

	{#if pendingPermanentDelete}
		<Modal
			size="sm"
			z="z-130"
			title="Delete permanently?"
			subtitle="This cannot be undone. {pendingPermanentDelete.length} {pendingPermanentDelete.length === 1 ? 'item' : 'items'} will be permanently deleted."
			onClose={() => (pendingPermanentDelete = null)}
			footerClass="justify-end gap-2 text-xs">
			<ul use:hoverScroll class="px-6 pb-4 max-h-28 overflow-auto text-xs text-zinc-300">
				{#each pendingPermanentDelete as itemPath (itemPath)}
					<li class="truncate py-0.5">{itemPath.split(/[\\/]/).filter(Boolean).at(-1) || itemPath}</li>
				{/each}
			</ul>
			{#snippet footer()}
				<Button bind:ref={permCancelBtnEl} variant="default" size="sm" onclick={() => (pendingPermanentDelete = null)}>Cancel</Button>
				<Button bind:ref={permDeleteBtnEl} variant="danger" size="sm" onclick={confirmPermanentDelete} class="font-medium ring-1 ring-red-400/50 focus:outline-none focus:ring-2 focus:ring-red-400/70">Delete permanently</Button>
			{/snippet}
		</Modal>
	{/if}

	{#if showAppModal}
		{#await loadAppAssociationsModal() then { default: AppAssociationsModal }}
			<AppAssociationsModal
				bind:open={showAppModal}
				ext={focusedExt}
				filePath={focusedItem ? getItemFullPath(focusedItem, directory) : ""}
				associatedApps={Array.isArray(defaultAppsMap[focusedExt]) ? defaultAppsMap[focusedExt] : defaultAppsMap[focusedExt] ? [defaultAppsMap[focusedExt]] : []}
				onSaved={(updated) => (defaultAppsMap = updated)}
				onError={reportError} />
		{/await}
	{/if}

	{#if archiveExport}
		<Modal
			size="md"
			z="z-[120]"
			closeOnEsc={!showExportPicker}
			ariaLabel="Export archive contents"
			title={archiveExport.entries ? "Export selected archive items" : "Export archive contents"}
			subtitle={archiveExport.archivePath.split(/[\\/]/).at(-1)}
			onClose={() => (archiveExport = null)}>
			<form
				onsubmit={(event) => {
					event.preventDefault();
					submitArchiveExport();
				}}
				class="px-6 pb-5 flex flex-col gap-3 text-sm">
				<label class="flex flex-col gap-1.5 text-xs text-zinc-400">
					Destination folder path
					<div class="flex items-center gap-2">
						<input type="text" bind:value={archiveDestination} placeholder="/path/to/folder" class="min-w-0 grow px-3 py-2 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:bg-white/10 transition-colors" />
						<Button variant="default" size="md" onclick={() => (showExportPicker = true)} class="rounded-xl shrink-0">Browse</Button>
					</div>
				</label>
				{#if archiveExportError}
					<p class="text-xs text-red-300">{archiveExportError}</p>
				{:else if archiveExportStatus}
					<p class="text-xs text-emerald-300">{archiveExportStatus}</p>
				{/if}
				<div class="flex justify-end gap-2 text-xs">
					<Button variant="default" size="sm" onclick={() => (archiveExport = null)}>Close</Button>
					<Button variant="primary" size="sm" type="submit" disabled={archiveExporting || !archiveDestination.trim()}>
						{archiveExporting ? "Exporting…" : "Export"}
					</Button>
				</div>
			</form>
		</Modal>
	{/if}

	{#if extractToPaths}
		{#await loadDirPicker() then { default: DirPicker }}
			<DirPicker
				value={directory}
				title="Extract archive to..."
				subtitle="Choose a folder to extract the selected archive(s) into."
				confirmLabel="Extract here"
				onSelect={(chosen) => {
					const targets = extractToPaths;
					extractToPaths = null;
					if (chosen && targets?.length) {
						runExtractFlow(targets, "smart", chosen);
					}
				}}
				onClose={() => (extractToPaths = null)} />
		{/await}
	{/if}

	{#if archiveExport && showExportPicker}
		{#await loadDirPicker() then { default: DirPicker }}
			<DirPicker
				title="Select export destination"
				subtitle={archiveExport.archivePath.split(/[\\/]/).at(-1)}
				value={archiveDestination}
				confirmLabel="Use folder"
				onSelect={(chosen) => (archiveDestination = chosen)}
				onClose={() => (showExportPicker = false)} />
		{/await}
	{/if}

	{#if terminalStore.dockOpen && (!canClosePanel || isFocused)}
		<Terminal cwd={directory} onClose={() => (terminalStore.dockOpen = false)} />
	{/if}

	<div class="relative w-full h-fit text-xs p-2 px-4 bg-zinc-950/50 rounded-b-2xl rounded-t-sm flex items-center justify-between gap-3 text-zinc-400">
		<span class="truncate min-w-0">
			{#if selectedKeys.size === 0}
				{directory}
			{:else if selectedKeys.size > 0}
				{selectedKeys.size} selected
				{#if selectedSummary}
					{#if selectedSummary.hasFiles}
						• {formatSize(selectedSummary.size)}
					{/if}
					{#if selectedSummary.loading}
						• Calculating folder contents…
					{:else if selectedSummary.error}
						• Folder contents unavailable
					{:else if selectedSummary.hasDirectories}
						• Contents: {selectedSummary.contents} items
					{/if}
					{#if selectedSummary.hasFiles && selectedKeys.size === 1}
						• {selectedItems[0]?.name}
					{/if}
				{/if}
			{/if}
		</span>

		<div class="flex items-center gap-3 shrink-0">
			{#if gitInfo}
				<Button
					variant="pill"
					size="none"
					bind:ref={gitBtnEl}
					active={showGitPopup}
					aria-expanded={showGitPopup}
					title="Git repository details"
					onclick={() => (showGitPopup = !showGitPopup)}
					class="px-2 py-0.5">
					<span class="shrink-0">{@html icons.get("git", "size-3.5")}</span>
					<span class="font-medium max-w-32 truncate">{gitInfo.branch}</span>
					{#if gitInfo.shortHash}
						<span class="text-zinc-500">#{gitInfo.shortHash}</span>
					{/if}
					{#if gitInfo.dirty?.total > 0}
						<span class="text-amber-300 tabular-nums" title={`${gitInfo.dirty.total} uncommitted changes`}>*{gitInfo.dirty.total}</span>
					{/if}
					{#if gitInfo.ahead > 0}
						<span class="text-zinc-400 tabular-nums">↑{gitInfo.ahead}</span>
					{/if}
					{#if gitInfo.behind > 0}
						<span class="text-zinc-400 tabular-nums">↓{gitInfo.behind}</span>
					{/if}
				</Button>
			{/if}
			<span class="shrink-0">{stats.folders} {stats.folders === 1 ? "folder" : "folders"} {stats.fileCount && stats.fileCount !== 0 ? `, ${stats.fileCount} ${stats.fileCount === 1 ? "file" : "files"} (${stats.totalSize})` : ""}</span>
		</div>

		{#if showGitPopup && gitInfo}
			<Modal
				mode="popup"
				bind:panelEl={gitPopupEl}
				ariaLabel="Git repository details"
				icon="git"
				title={gitInfo.branch}
				badge={gitInfo.tag || ""}
				badgeClass="bg-white/10 text-zinc-300"
				subtitle={`${gitInfo.name}${gitInfo.upstream ? ` • ${gitInfo.upstream}` : ""}`}
				class="absolute bottom-full right-2 mb-2 w-88 max-w-[calc(100vw-1rem)] z-40 select-text"
				bodyClass="px-4 pb-4 gap-3.5"
				onClose={() => (showGitPopup = false)}>
				{#snippet headerActions()}
					<Button
						variant="icon"
						size="icon-sm"
						disabled={Boolean(gitBusy)}
						onclick={() => runGitAction(null)}
						title="Refresh status">
						{@html icons.get("rotateLeft", "size-3.5")}
					</Button>
				{/snippet}

				<div class="grid grid-cols-3 gap-1">
					<Button
						variant="default"
						size="none"
						disabled={Boolean(gitBusy) || !gitInfo.remotes?.length}
						onclick={() => runGitAction("fetch")}
						class="py-1.5 px-2 rounded-l-xl rounded-r-sm text-zinc-200 flex items-center justify-center gap-1.5">
						{@html icons.get("rotate", "size-3.5 text-zinc-400")}
						<span>{gitBusy === "fetch" ? "Fetching…" : "Fetch"}</span>
					</Button>
					<Button
						variant="default"
						size="none"
						disabled={Boolean(gitBusy) || !gitInfo.remotes?.length || gitInfo.detached}
						onclick={() => runGitAction("pull")}
						class="py-1.5 px-2 rounded-sm text-zinc-200 flex items-center justify-center gap-1.5">
						{@html icons.get("download", "size-3.5 text-zinc-400")}
						<span>{gitBusy === "pull" ? "Pulling…" : "Pull"}</span>
					</Button>
					<Button
						variant="default"
						size="none"
						disabled={Boolean(gitBusy) || !gitInfo.remotes?.length || gitInfo.detached}
						onclick={() => runGitAction("push")}
						class="py-1.5 px-2 rounded-r-xl rounded-l-sm text-zinc-200 flex items-center justify-center gap-1.5">
						{@html icons.get("upload", "size-3.5 text-zinc-400")}
						<span>{gitBusy === "push" ? "Pushing…" : "Push"}</span>
					</Button>
				</div>

				{#if !gitInfo.detached && gitInfo.branches?.length > 1}
					<div class="flex items-center gap-2">
						<span class="text-zinc-500 shrink-0">Branch</span>
						<Dropdown options={gitInfo.branches} selected={gitInfo.branch} searchable={gitInfo.branches.length > 6} searchPlaceholder="Search branches…" onSelect={(branch) => branch !== gitInfo.branch && runGitAction("checkout", { branch })} />
					</div>
				{/if}

				<div class="flex flex-col gap-0.5">
					<div class="px-3.5 py-2.5 pr-2.5 rounded-t-xl rounded-b-sm bg-white/5 flex flex-col min-w-0">
						<div class="flex items-start justify-between gap-2">
							<span class="text-xs text-zinc-500">Latest commit</span>
							{#if gitInfo.hash}
								<Button variant="default" size="none" onclick={() => copyGitText("hash", gitInfo.hash)} class="text-xs px-2 py-0.5 tabular-nums shrink-0" title="Copy full commit hash">
									{copiedGit === "hash" ? "Copied" : `#${gitInfo.shortHash}`}
								</Button>
							{/if}
						</div>
						<div class="text-zinc-100 font-medium leading-snug -mt-px truncate" title={gitInfo.subject}>
							{gitInfo.subject}
						</div>
						{#if gitInfo.body}
							<div class="text-xs text-zinc-400 whitespace-pre-wrap line-clamp-3">{gitInfo.body}</div>
						{/if}
					</div>
					{#if gitInfo.author}
						<div class="px-3.5 py-2 rounded-b-xl rounded-t-sm bg-white/5 flex flex-col gap-0.5 min-w-0">
							<div class="flex flex-col min-w-0 gap-0.5">
								<span class="text-zinc-200 truncate"><span class="text-zinc-400">Author:</span> {gitInfo.author}</span>
								{#if gitInfo.email}
									<span class="text-xs text-zinc-500 break-all" title={gitInfo.email}>{gitInfo.email}</span>
								{/if}
							</div>
						</div>
					{/if}
				</div>

				<div class="flex flex-col gap-0.5">
					<div class="px-3.5 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-white/5 flex items-center justify-between gap-3">
						<span class="text-zinc-500 shrink-0">Working tree</span>
						<span class="tabular-nums text-right truncate {gitInfo.dirty?.total > 0 ? 'text-amber-300' : 'text-emerald-300'}">
							{#if gitInfo.dirty?.total > 0}
								{[
									gitInfo.dirty.staged ? `${gitInfo.dirty.staged} staged` : "",
									gitInfo.dirty.modified ? `${gitInfo.dirty.modified} modified` : "",
									gitInfo.dirty.untracked ? `${gitInfo.dirty.untracked} untracked` : "",
									gitInfo.dirty.conflicts ? `${gitInfo.dirty.conflicts} conflicts` : "",
								]
									.filter(Boolean)
									.join(" • ")}
							{:else}
								Clean
							{/if}
						</span>
					</div>
					<div class="px-3.5 py-2 pr-2.5 rounded-sm bg-white/5 flex flex-col min-w-0">
						<div class="flex items-center justify-between w-full">
							<span class="text-zinc-500 shrink-0">Committed at</span>
							{#if gitInfo.date}
								<span class="text-xs text-zinc-300 tabular-nums">{gitInfo.relativeDate} • {formatDate(gitInfo.date)}</span>
							{/if}
						</div>
					</div>
					<div class="px-3.5 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-white/5 flex items-center justify-between gap-3">
						<span class="text-zinc-500 shrink-0">History</span>
						<span class="text-zinc-300 tabular-nums">
							{gitInfo.commitCount}
							{gitInfo.commitCount === 1 ? "commit" : "commits "}{#if gitInfo.stashCount > 0} • {gitInfo.stashCount} {gitInfo.stashCount === 1 ? "stash" : "stashes"}{/if}
						</span>
					</div>
					{#if gitInfo.ahead > 0 || gitInfo.behind > 0}
						<div class="px-3.5 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-white/5 flex items-center justify-between gap-3">
							<span class="text-zinc-500 shrink-0">Sync</span>
							<span class="text-zinc-300 tabular-nums">↑{gitInfo.ahead} ahead • ↓{gitInfo.behind} behind</span>
						</div>
					{/if}
					{#each gitInfo.remotes ?? [] as remote (remote.name)}
						{@const url = remote.fetch || remote.push}
						<div class="px-3.5 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-white/5 flex items-center justify-between gap-3 min-w-0">
							<span class="text-zinc-500 shrink-0 capitalize">{remote.name}</span>
							<Button variant="raw" size="none" onclick={() => copyGitText(`remote:${remote.name}`, url)} class="text-xs text-zinc-300 hover:text-white truncate min-w-0 text-right transition-colors cursor-pointer" title={`Copy ${url}`}>
								{copiedGit === `remote:${remote.name}` ? "Copied" : url.replace(/^(?:https?:\/\/|git@)/, "").replace(/\.git$/, "")}
							</Button>
						</div>
					{/each}
					<div class="px-3.5 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-white/5 flex items-center justify-between gap-3 min-w-0">
						<span class="text-zinc-500 shrink-0">Root</span>
						<Button variant="raw" size="none" onclick={() => copyGitText("root", gitInfo.root)} class="text-xs text-zinc-400 hover:text-zinc-200 truncate min-w-0 text-right transition-colors cursor-pointer" title={gitInfo.root}>
							{copiedGit === "root" ? "Copied" : gitInfo.root}
						</Button>
					</div>
				</div>

				<div class="flex items-center gap-1.5">
					<Button
						variant="default"
						size="sm"
						onclick={() => apiOpenWithTerminal(gitInfo.root).catch((err) => reportError(err.message))}
						class="grow flex items-center justify-center gap-1.5">
						{@html icons.get("terminal", "size-3.5")}
						<span>Open in terminal</span>
					</Button>
					<Button variant="default" size="sm" onclick={() => copyGitText("root-btn", gitInfo.root)} class="flex items-center justify-center gap-1.5">
						{@html icons.get("copy", "size-3.5")}
						<span>{copiedGit === "root-btn" ? "Copied" : "Copy path"}</span>
					</Button>
				</div>
			</Modal>
		{/if}
	</div>
</main>
