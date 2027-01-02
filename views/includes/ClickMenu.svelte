<script>
	import { tick } from "svelte";
	import icons from "#lib/icons";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import { tagsStore } from "#lib/utils/tags.svelte.js";
	import { DEFAULT_KEYBINDS } from "#lib/utils/keybinds.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";
	import { getRecentApps, recordRecentApp } from "#lib/utils/recentApps.js";
	import { getItemFullPath, getFileExtension, getArchiveVirtualPath, isArchiveFile, isExecutableFile, isRemotePath, apiFsAction, apiOpenWithApp, apiRunExecutable, apiCleanMetadata, apiOpenMtpFile, apiOpenWithTerminal, apiUploadFiles, apiCopyToOsClipboard, apiSetDefaultApp, normalizeDirPath } from "#lib/utils/files.js";

	let {
		menu = $bindable(null),
		directory = $bindable("/"),
		clipboard = $bindable(null),
		showHidden = $bindable(true),
		selectedItems = [],
		defaultAppsMap = {},
		canClosePanel = false,
		onClosePanel = () => {},
		onRefresh = () => {},
		onDropAction = () => {},
		onConfirmPermanentDelete = () => {},
		onOpenDetails = () => {},
		onOpenDirDetails = () => {},
		onItemCreated = () => {},
		onItemRenamed = () => {},
		onItemsRemoved = () => {},
		onTriggerChecksum = () => {},
		onOpenAppAssociations = () => {},
		onExportArchiveEntries = () => {},
		onSelectAll = () => {},
		onDefaultsChanged = () => {},
		onShare = () => {},
		onQuickLook = () => {},
		onBatchRename = () => {},
		onCompressAdvanced = () => {},
		onExtractAuto = () => {},
		onCompare = () => {},
		onError = () => {},
	} = $props();

	let menuEl = $state(null);
	let submenuEl = $state(null);
	let openWithAnchorEl = $state(null);
	let adjustedPos = $state({ x: 0, y: 0 });
	let submenuPos = $state({ x: 0, y: 0 });
	let activeIndex = $state(-1);

	let shiftHeld = $state(false);
	let hoveringDelete = $state(false);

	let showOpenWith = $state(false);
	let openWithApps = $state([]);
	let loadingOpenWith = $state(false);
	let openWithCache = {};

	let uploadInputEl = $state(null);
	let promptState = $state(null);
	let promptInputEl = $state(null);
	let binaryApp = $state(null);
	let binaryAppPath = $state("");
	let savingBinaryApp = $state(false);

	const isBulk = $derived(menu && (menu.targetType === "file" || menu.targetType === "folder") && selectedItems.length > 1);
	const defaultApp = $derived.by(() => {
		if (!menu || isBulk || menu.targetType !== "file" || !menu.item) return null;
		const ext = getFileExtension(menu.item);
		const pref = defaultAppsMap[ext];
		const list = Array.isArray(pref) ? pref : pref ? [pref] : [];
		return list[0] || null;
	});
	const openLabel = $derived(defaultApp ? `Open with ${defaultApp.name}` : "Open");
	const archiveDirectory = $derived(getArchiveVirtualPath(directory));
	const cleanDir = $derived(directory.replace(/\/+$/, ""));
	const inTrashRoot = $derived(/(?:^|\/)Trash\/files$/.test(cleanDir));
	const inTrash = $derived(inTrashRoot || /\/Trash\/files\//.test(cleanDir));
	const isWindowsHost = typeof navigator !== "undefined" && /win/i.test(navigator.userAgent || "");
	const canOpenTerminal = (targetPath) => !isWindowsHost || (!isRemotePath(targetPath) && !getArchiveVirtualPath(targetPath));
	const terminalShortcut = $derived(appConfig.values.keybinds?.openTerminal ?? DEFAULT_KEYBINDS.openTerminal);
	const newFolderShortcut = $derived(appConfig.values.keybinds?.newFolder ?? DEFAULT_KEYBINDS.newFolder);
	const renameShortcut = $derived(appConfig.values.keybinds?.rename ?? DEFAULT_KEYBINDS.rename);

	const menuGroups = $derived.by(() => {
		if (!menu) return [];

		if (menu.targetType === "drop-url") {
			return [
				[
					{ id: "drop-download", dropAction: "download", label: menu.inFolder ? "Download into this folder" : "Download here", icon: "download" },
					{ id: "drop-download-open", dropAction: "download-open", label: "Download and open", icon: "urlLink" },
					{ id: "drop-copy-url", dropAction: "copy-url", label: (menu.urls?.length || 0) > 1 ? "Copy URLs" : "Copy URL", icon: "copy" },
					{ id: "drop-cancel", label: "Cancel", icon: "x" },
				],
			];
		}

		if (menu.targetType === "drop") {
			return [
				[
					{ id: "drop-copy", dropAction: "copy", label: "Copy here", icon: "copy", shortcut: "Shift" },
					{ id: "drop-move", dropAction: "move", label: "Move here", icon: "folder", shortcut: "Ctrl" },
					{ id: "drop-link", dropAction: "link", label: "Link here", icon: "urlLink", shortcut: "Ctrl+Shift" },
					{ id: "drop-move-into", dropAction: "move", label: "Move into this folder", icon: "folder" },
					{ id: "drop-cancel", label: "Cancel", icon: "x" },
				],
			];
		}

		if (archiveDirectory) {
			if (isBulk) return [[{ id: "archive-export", label: `Export ${selectedItems.length} selected`, icon: "download" }]];
			if (menu.targetType === "folder") {
				return [
					[
						{ id: "open", label: "Open", icon: "folder", shortcut: "Enter" },
						{ id: "archive-export", label: "Export folder...", icon: "download" },
					],
				];
			}
			if (menu.targetType === "file") {
				return [
					[
						{ id: "open", label: defaultApp ? `Open with ${defaultApp.name} (temp)` : "Open (temp)", icon: "urlLink", shortcut: "Enter" },
						{ id: "open-with", label: "Open with", icon: "monitor", hasSubmenu: true },
					],
					[{ id: "archive-export", label: "Export file...", icon: "download" }],
				];
			}
			return [[{ id: "archive-export-all", label: "Export archive contents...", icon: "download" }]];
		}

		const isPinned = (p) => {
			const target = normalizeDirPath(p);
			return (appConfig.values.places?.custom ?? []).some((item) => normalizeDirPath(item.path) === target);
		};

		if (isBulk) {
			const count = selectedItems.length;
			const groups = [
				[
					{ id: "copy", label: `Copy ${count} items`, icon: "copy", shortcut: "Ctrl+C" },
					{ id: "cut", label: `Cut ${count} items`, icon: "scissors", shortcut: "Ctrl+X" },
					{ id: "duplicate", label: `Duplicate ${count} items`, icon: "squareStack3" },
					{ id: "copy-path", label: "Copy paths", icon: "urlLink" },
				],
			];
			if (selectedItems.every(isArchiveFile)) {
				groups.push([{ id: "extract", label: `Extract ${count} archives`, icon: "archive" }]);
			} else if (selectedItems.every((item) => !isArchiveFile(item))) {
				groups.push([
					{ id: "compress", label: "Compress to ZIP", icon: "archive" },
					{ id: "compress-advanced", label: "Compress with options…", icon: "archive" },
				]);
			}
			if (!inTrash && !archiveDirectory) {
				groups.push([{ id: "batch-rename", label: `Batch rename ${count} items…`, icon: "edit", shortcut: renameShortcut }]);
			}
			if (inTrashRoot) {
				groups.push([
					{ id: "restore", label: `Restore ${count} items`, icon: "rotateLeft" },
					{ id: "delete-permanent", label: `Delete ${count} items permanently`, icon: "trash", shortcut: "Shift+Del", isDelete: true },
				]);
			} else if (!inTrash) {
				groups.push([{ id: "delete", label: `Move ${count} items to Trash`, icon: "trash", shortcut: "Del", isDelete: true }]);
			}
			return groups;
		}

		if (menu.targetType === "folder") {
			const folderPath = menu.item ? getItemFullPath(menu.item, directory) : directory;
			const pinned = isPinned(folderPath);
			const footer = [{ id: "details", label: "Directory details", icon: "info", shortcut: "Alt+Enter" }];
			if (inTrashRoot) {
				footer.push(
					{ id: "restore", label: "Restore", icon: "rotateLeft" },
					{ id: "delete-permanent", label: "Delete permanently", icon: "trash", shortcut: "Shift+Del", isDelete: true },
				);
			} else if (!inTrash) footer.push({ id: "delete", label: "Move to Trash", icon: "trash", shortcut: "Del", isDelete: true });
			if (canClosePanel) {
				footer.push(
					{ id: "compare", label: "Compare with other panel", icon: "columns" },
					{ id: "close-panel", label: "Close panel", icon: "x", shortcut: "Ctrl+Shift+W" },
				);
			}
			const actions = [
				{ id: "copy", label: "Copy", icon: "copy", shortcut: "Ctrl+C" },
				{ id: "cut", label: "Cut", icon: "scissors", shortcut: "Ctrl+X" },
				{ id: "copy-path", label: "Copy path", icon: "urlLink" },
			];
			if (canOpenTerminal(folderPath)) actions.push({ id: "terminal", label: "Open in Terminal", icon: "terminal", shortcut: terminalShortcut });
			if (!inTrash && !isRemotePath(folderPath)) {
				actions.push({ id: "toggle-place", label: pinned ? "Remove from Places" : "Add to Places", icon: "folder" });
			}
			return [
				[
					{ id: "open", label: "Open", icon: "folder", shortcut: "Enter" },
					{ id: "open-with", label: "Open with", icon: "monitor", hasSubmenu: true },
				],
				actions,
				[
					{ id: "rename", label: "Rename", icon: "edit", shortcut: renameShortcut },
					{ id: "compress", label: "Compress to ZIP", icon: "archive" },
					{ id: "compress-advanced", label: "Compress with options…", icon: "archive" },
				],
				footer,
			];
		}

		if (menu.targetType === "file") {
			const archived = isArchiveFile(menu.item);
			const executable = isExecutableFile(menu.item);
			const footer = [{ id: "details", label: "File details", icon: "info", shortcut: "Alt+Enter" }];
			if (inTrashRoot) {
				footer.push(
					{ id: "restore", label: "Restore", icon: "rotateLeft" },
					{ id: "delete-permanent", label: "Delete permanently", icon: "trash", shortcut: "Shift+Del", isDelete: true },
				);
			} else if (!inTrash) footer.push({ id: "delete", label: "Move to Trash", icon: "trash", shortcut: "Del", isDelete: true });
			if (canClosePanel) {
				footer.push(
					{ id: "compare", label: "Compare with other panel", icon: "columns" },
					{ id: "close-panel", label: "Close panel", icon: "x", shortcut: "Ctrl+Shift+W" },
				);
			}
			const openGroup = [];
			if (executable && !inTrash && !isRemotePath(getItemFullPath(menu.item, directory))) {
				openGroup.push({ id: "run-executable", label: "Execute", icon: "play" });
			}
			openGroup.push(
				{ id: "quick-look", label: "Quick Look", icon: "search", shortcut: "Space" },
				{ id: "open", label: openLabel, icon: "urlLink", shortcut: "Enter" },
				{ id: "open-with", label: "Open with", icon: "monitor", hasSubmenu: true },
				{ id: "share", label: "Share", icon: "send" },
			);
			return [
				openGroup,
				[
					{ id: "copy", label: "Copy", icon: "copy", shortcut: "Ctrl+C" },
					{ id: "cut", label: "Cut", icon: "scissors", shortcut: "Ctrl+X" },
					{ id: "duplicate", label: "Duplicate", icon: "squareStack3" },
					{ id: "copy-path", label: "Copy path", icon: "urlLink" },
				],
				[
					{ id: "rename", label: "Rename", icon: "edit", shortcut: renameShortcut },
					archived ? { id: "extract", label: "Extract to folder", icon: "archive" } : { id: "compress", label: "Compress to ZIP", icon: "archive" },
					...(!archived ? [{ id: "compress-advanced", label: "Compress with options…", icon: "archive" }] : []),
					...(!inTrash && !archiveDirectory && !isRemotePath(getItemFullPath(menu.item, directory)) ? [{ id: "clean-metadata", label: "Clean metadata", icon: "shieldKey" }] : []),
					{ id: "checksum", label: "Calculate checksums", icon: "shieldKey" },
				],
				footer,
			];
		}

		const dirPinned = isPinned(directory);
		const emptyExtras = [
			{ id: "select-all", label: "Select all", icon: "check", shortcut: "Ctrl+A" },
			{ id: "copy-dir-path", label: "Copy directory path", icon: "urlLink" },
		];
		if (!inTrash && !isRemotePath(directory)) {
			emptyExtras.push({ id: "toggle-place", label: dirPinned ? "Remove from Places" : "Add to Places", icon: "folder" });
		}
		emptyExtras.push({ id: "dir-details", label: "Directory details", icon: "info", shortcut: "Alt+Enter" });
		if (canClosePanel) {
			emptyExtras.push(
				{ id: "compare", label: "Compare with other panel", icon: "columns" },
				{ id: "close-panel", label: "Close panel", icon: "x", shortcut: "Ctrl+Shift+W" },
			);
		}
		return [
			[
				{ id: "new-folder", label: "New folder", icon: "folder", shortcut: newFolderShortcut },
				{ id: "new-file", label: "New file", icon: "textFile" },
			],
			[
				{ id: "paste", label: "Paste here", icon: "clipboard", shortcut: "Ctrl+V", disabled: !clipboard?.paths?.length },
				{ id: "refresh", label: "Refresh", icon: "rotateLeft", shortcut: "F5" },
				...(canOpenTerminal(directory) ? [{ id: "terminal", label: "Open in Terminal", icon: "terminal", shortcut: terminalShortcut }] : []),
			],
			emptyExtras,
		];
	});

	const flatItems = $derived(menuGroups.flat().filter((item) => !item.disabled));

	$effect(() => {
		if (!menu || isBulk || (menu.targetType !== "file" && menu.targetType !== "folder") || !menu.item) {
			showOpenWith = false;
			openWithApps = [];
			loadingOpenWith = false;
			return;
		}
		const ext = menu.targetType === "folder" ? "directory" : getFileExtension(menu.item);
		const pref = defaultAppsMap[ext];
		const defs = Array.isArray(pref) ? pref : pref ? [pref] : [];
		const defaultId = defs[0]?.id;
		const recent = getRecentApps(ext);
		const seen = new Set(defaultId ? [defaultId] : []);
		openWithApps = [...defs.slice(1), ...recent].filter((a) => a && a.id && !seen.has(a.id) && seen.add(a.id));
		loadingOpenWith = false;
	});

	$effect(() => {
		if (!showOpenWith || !openWithAnchorEl || !submenuEl) return;
		openWithApps.length;
		loadingOpenWith;
		adjustedPos.x;
		adjustedPos.y;
		tick().then(() => {
			if (!openWithAnchorEl || !submenuEl || !showOpenWith) return;
			const anchor = openWithAnchorEl.getBoundingClientRect();
			const submenu = submenuEl.getBoundingClientRect();
			const pad = 8;
			let x = anchor.right + 4;
			if (x + submenu.width > window.innerWidth - pad) x = anchor.left - submenu.width - 4;
			x = Math.max(pad, Math.min(x, window.innerWidth - submenu.width - pad));
			const y = Math.max(pad, Math.min(anchor.top, window.innerHeight - submenu.height - pad));
			submenuPos = { x, y };
		});
	});

	$effect(() => {
		if (!menu) return;
		activeIndex = -1;
		showOpenWith = false;
		openWithAnchorEl = null;
		hoveringDelete = false;
		adjustedPos = { x: menu.x, y: menu.y };

		tick().then(() => {
			if (!menuEl || !menu) return;
			const rect = menuEl.getBoundingClientRect();
			const pad = 8;
			let x = menu.x;
			let y = menu.y;
			if (x + rect.width > window.innerWidth - pad) x = Math.max(pad, window.innerWidth - rect.width - pad);
			if (y + rect.height > window.innerHeight - pad) y = Math.max(pad, window.innerHeight - rect.height - pad);
			adjustedPos = { x, y };
		});
	});

	$effect(() => {
		if (!menu) {
			shiftHeld = false;
			hoveringDelete = false;
			return;
		}

		function handlePointerDown(e) {
			if (menuEl && !menuEl.contains(e.target) && !submenuEl?.contains(e.target)) close();
		}

		let dropCtrlHeld = false;
		let dropShiftHeld = false;

		function handleKeyDown(e) {
			if (menu?.targetType === "drop") {
				if (e.key === "Control" || e.key === "Meta" || e.ctrlKey || e.metaKey) dropCtrlHeld = true;
				if (e.key === "Shift" || e.shiftKey) dropShiftHeld = true;
			}
			if (e.key === "Shift") shiftHeld = true;
			if (e.key === "Escape") {
				e.preventDefault();
				close();
			} else if (e.key === "ArrowDown") {
				e.preventDefault();
				if (flatItems.length > 0) activeIndex = (activeIndex + 1) % flatItems.length;
			} else if (e.key === "ArrowUp") {
				e.preventDefault();
				if (flatItems.length > 0) activeIndex = (activeIndex - 1 + flatItems.length) % flatItems.length;
			} else if (e.key === "ArrowRight" && flatItems[activeIndex]?.id === "open-with") {
				e.preventDefault();
				showOpenWith = true;
				openWithAnchorEl = menuEl?.querySelector('[data-menu-action="open-with"]') ?? null;
			} else if (e.key === "ArrowLeft" && showOpenWith) {
				e.preventDefault();
				showOpenWith = false;
			} else if (e.key === "Enter" && activeIndex >= 0 && flatItems[activeIndex]) {
				e.preventDefault();
				trigger(flatItems[activeIndex], null, e.shiftKey);
			}
		}

		function handleKeyUp(e) {
			if (menu?.targetType === "drop" && ["Shift", "Control", "Meta"].includes(e.key)) {
				if (e.key === "Shift") dropShiftHeld = true;
				if (e.key === "Control" || e.key === "Meta") dropCtrlHeld = true;
				const action = dropCtrlHeld && dropShiftHeld ? "link" : dropCtrlHeld ? "move" : dropShiftHeld ? "copy" : null;
				dropCtrlHeld = false;
				dropShiftHeld = false;
				if (action) {
					e.preventDefault();
					trigger({ id: `drop-${action}`, dropAction: action });
				}
			}
			if (e.key === "Shift") shiftHeld = false;
		}

		document.addEventListener("pointerdown", handlePointerDown);
		document.addEventListener("keydown", handleKeyDown);
		document.addEventListener("keyup", handleKeyUp);
		window.addEventListener("resize", close);

		return () => {
			document.removeEventListener("pointerdown", handlePointerDown);
			document.removeEventListener("keydown", handleKeyDown);
			document.removeEventListener("keyup", handleKeyUp);
			window.removeEventListener("resize", close);
		};
	});

	function close() {
		menu = null;
		showOpenWith = false;
		hoveringDelete = false;
	}

	export function runPrompt(action, item = null) {
		if (action === "new-folder") openPrompt("new-folder", "New folder", "Folder name", "New Folder");
		else if (action === "new-file") openPrompt("new-file", "New file", "File name", "untitled.txt");
		else if (action === "rename" && item) openPrompt("rename", "Rename", "New name", item.name, item);
	}

	function splitExt(name, isDir = false) {
		if (!name || isDir) return { stem: name || "", ext: "", dot: -1 };
		const dot = name.lastIndexOf(".");
		if (dot <= 0) return { stem: name, ext: "", dot: -1 };
		return { stem: name.slice(0, dot), ext: name.slice(dot), dot };
	}

	const renameExtWarning = $derived.by(() => {
		if (!promptState || promptState.action !== "rename" || promptState.isDir || !promptState.origExt) return "";
		const nextName = String(promptState.value || "").trim();
		if (!nextName) return "";
		const { ext: nextExt } = splitExt(nextName, false);
		if (nextExt.toLowerCase() === promptState.origExt.toLowerCase()) return "";
		if (!nextExt) return `Removing the "${promptState.origExt}" extension may prevent this file from opening properly.`;
		return `Changing the extension from "${promptState.origExt}" to "${nextExt}" may make this file unusable.`;
	});

	async function openPrompt(action, title, placeholder, defaultValue = "", item = null) {
		const isDir = Boolean(item?.isDirectory);
		const { ext: origExt, dot } = action === "rename" ? splitExt(defaultValue, isDir) : { ext: "", dot: -1 };
		promptState = { action, title, placeholder, value: defaultValue, item, isDir, origExt };
		await tick();
		promptInputEl?.focus();
		if (action === "rename" && !isDir && dot > 0) {
			promptInputEl?.setSelectionRange(0, dot);
		} else {
			promptInputEl?.select();
		}
	}

	async function submitPrompt() {
		if (!promptState || !promptState.value.trim()) return;
		const { action, value, item } = promptState;
		const cleanName = value.trim();
		promptState = null;

		try {
			if (action === "new-folder" || action === "new-file") {
				await apiFsAction({ action, path: directory, name: cleanName });
				onItemCreated(cleanName, action === "new-folder");
			} else if (action === "rename" && item) {
				await apiFsAction({ action: "rename", path: getItemFullPath(item, directory), name: cleanName });
				onItemRenamed(item, cleanName);
			} else {
				onRefresh();
			}
		} catch (err) {
			onError(err.message);
		}
	}

	async function handleUploadChange(e) {
		const files = e.currentTarget.files;
		if (!files?.length) return;
		try {
			await apiUploadFiles(directory, files);
			onRefresh();
		} catch (err) {
			onError(err.message);
		} finally {
			e.currentTarget.value = "";
		}
	}

	async function trigger(actionItem, specificApp = null, isShiftClick = false) {
		if (actionItem.disabled) return;
		if (actionItem.id === "open-with" && !specificApp) {
			showOpenWith = true;
			return;
		}

		const item = menu?.item ?? null;
		const targets = isBulk ? selectedItems : item ? [item] : [];
		const targetPaths = targets.map((t) => getItemFullPath(t, directory));
		const fullPath = item ? getItemFullPath(item, directory) : directory;
		const permanent = isShiftClick || shiftHeld;
		const dropMenu = menu?.targetType === "drop" || menu?.targetType === "drop-url";
		const dropPaths = menu?.paths ?? [];
		const dropUrls = menu?.urls ?? [];
		const dropDestPath = menu?.destPath;
		close();

		try {
			if (dropMenu) {
				if (actionItem.dropAction) {
					await onDropAction({ action: actionItem.dropAction, paths: dropPaths, urls: dropUrls, destPath: dropDestPath });
				}
				return;
			}

			switch (actionItem.id) {
				case "run-executable":
					if (item) await apiRunExecutable(fullPath);
					break;
				case "open":
					if (item?.isDirectory) directory = fullPath;
					else if (!archiveDirectory && isArchiveFile(item)) directory = `${fullPath}!`;
					else if (item && isRemotePath(fullPath)) await apiOpenMtpFile(fullPath, null);
					else if (item) await apiOpenWithApp(fullPath, null);
					break;

				case "open-with-app":
					if (item && specificApp) recordRecentApp(getFileExtension(item), specificApp);
					if (item && isRemotePath(fullPath)) await apiOpenMtpFile(fullPath, specificApp || null);
					else if (item) await apiOpenWithApp(fullPath, specificApp || null);
					break;
				case "share":
					if (targetPaths.length) onShare(targetPaths, targets);
					break;
				case "terminal":
					await apiOpenWithTerminal(fullPath);
					break;
				case "copy":
				case "cut":
					if (targetPaths.length) {
						clipboard = { mode: actionItem.id, paths: targetPaths };
						if (actionItem.id === "copy") await apiCopyToOsClipboard(targetPaths);
					}
					break;

				case "paste":
					if (clipboard?.paths?.length) {
						const transferred = await onDropAction({
							action: clipboard.mode === "cut" ? "move" : "copy",
							paths: clipboard.paths,
							destPath: directory,
						});
						if (transferred && clipboard.mode === "cut") {
							clipboard = transferred.skipped.length ? { ...clipboard, paths: clipboard.paths.filter((path) => transferred.skipped.includes(path)) } : null;
						}
					}
					break;

				case "duplicate":
					if (targetPaths.length) {
						await apiFsAction({ action: "duplicate", paths: targetPaths });
						onRefresh();
					}
					break;

				case "compress":
					if (targetPaths.length) {
						await apiFsAction({ action: "compress", paths: targetPaths });
						onRefresh();
					}
					break;

				case "extract":
					if (targetPaths.length) {
						const handled = await onExtractAuto(targetPaths, "folder");
						if (!handled) {
							await apiFsAction({ action: "extract", paths: targetPaths });
							onRefresh();
						}
					}
					break;

				case "archive-export":
					if (targetPaths.length) onExportArchiveEntries(targetPaths);
					break;

				case "archive-export-all":
					onExportArchiveEntries();
					break;

				case "restore":
					if (targetPaths.length) {
						await apiFsAction({ action: "restore", paths: targetPaths });
						onRefresh();
					}
					break;

				case "delete-permanent":
					if (targetPaths.length) onConfirmPermanentDelete(targetPaths);
					break;

				case "toggle-place": {
					const target = normalizeDirPath(item?.isDirectory ? fullPath : directory);
					const cur = appConfig.values.places || { order: [], custom: [] };
					const custom = [...(cur.custom || [])];
					const order = [...(cur.order || [])];
					const idx = custom.findIndex((p) => normalizeDirPath(p.path) === target);
					if (idx >= 0) {
						const removed = custom.splice(idx, 1)[0];
						const nextOrder = order.filter((k) => k !== removed.key);
						appConfig.set("places", { custom, order: nextOrder }, { debounce: 0, bumpVersion: true });
						showAlert(`Removed "${removed.name}" from Places`, 2200);
					} else {
						const key = `custom:${target}`;
						const name = target === "/" ? "/" : target.split("/").filter(Boolean).at(-1) || target;
						custom.push({ key, name, path: target, icon: "folder" });
						if (!order.includes(key)) order.push(key);
						appConfig.set("places", { custom, order }, { debounce: 0, bumpVersion: true });
						showAlert(`Added "${name}" to Places`, 2200);
					}
					break;
				}

				case "delete":
					if (targetPaths.length) {
						if (permanent) {
							onConfirmPermanentDelete(targetPaths);
						} else {
							await apiFsAction({ action: "trash", paths: targetPaths });
							onItemsRemoved(targetPaths);
						}
					}
					break;

				case "new-folder":
					await openPrompt("new-folder", "New Folder", "Folder name", "Untitled Folder");
					break;

				case "new-file":
					await openPrompt("new-file", "New File", "File name", "untitled.txt");
					break;

				case "rename":
					if (item) await openPrompt("rename", `Rename "${item.name}"`, "New name", item.name, item);
					break;

				case "batch-rename":
					onBatchRename(selectedItems);
					break;

				case "compress-advanced":
					if (targetPaths.length) onCompressAdvanced(targetPaths);
					break;

				case "quick-look":
					if (item) onQuickLook(item);
					break;

				case "upload":
					uploadInputEl?.click();
					break;

				case "copy-path":
					if (targetPaths.length) await navigator.clipboard.writeText(targetPaths.join("\n"));
					break;

				case "copy-dir-path":
					await navigator.clipboard.writeText(directory);
					break;

				case "details":
					if (item) onOpenDetails(item);
					break;

				case "dir-details":
					onOpenDirDetails();
					break;

				case "compare":
					onCompare();
					break;

				case "close-panel":
					onClosePanel();
					break;

				case "clean-metadata":
					if (item) {
						const res = await apiCleanMetadata(getItemFullPath(item, directory));
						const outName = res?.name || (res?.path ? res.path.split(/[\\/]/).at(-1) : "");
						showAlert(outName ? `Cleaned metadata → ${outName}` : "Metadata cleaned", 3000);
						if (outName) onItemCreated(outName, false);
						else onRefresh();
					}
					break;

				case "checksum":
					if (item) onTriggerChecksum(item);
					break;

				case "refresh":
					onRefresh();
					break;

				case "select-all":
					onSelectAll();
					break;

				case "toggle-hidden":
					showHidden = !showHidden;
					break;
			}
		} catch (err) {
			onError(err.message);
		}
	}

	async function launchBinaryApp(saveDefault = false) {
		if (!binaryApp || !binaryAppPath.trim()) return;
		const command = binaryAppPath.trim();
		const app = { id: `binary:${command}`, name: command.split(/[\\/]/).at(-1) || command, command, binary: true };
		savingBinaryApp = true;
		try {
			await apiOpenWithApp(binaryApp.path, app);
			if (saveDefault && binaryApp.ext) onDefaultsChanged(await apiSetDefaultApp(binaryApp.ext, app));
			binaryApp = null;
		} catch (error) {
			onError(error.message);
		} finally {
			savingBinaryApp = false;
		}
	}
</script>

<input bind:this={uploadInputEl} type="file" multiple class="hidden" onchange={handleUploadChange} />

{#if menu}
	<div bind:this={menuEl} role="menu" tabindex="-1" oncontextmenu={(e) => e.preventDefault()} style:left={`${adjustedPos.x}px`} style:top={`${adjustedPos.y}px`} class="fixed z-50 w-56 bg-zinc-950/95 backdrop-blur-md border border-white/10 rounded-xl shadow-2xl py-1.5 text-xs select-none">
		{#each menuGroups as group, groupIdx}
			{#if groupIdx > 0}
				<div class="my-1 border-t border-white/10"></div>
			{/if}

			<div class="px-1.25 flex flex-col gap-0.5">
				{#each group as actionItem (actionItem.id)}
					{@const enabledIdx = flatItems.findIndex((i) => i.id === actionItem.id)}
					{@const isHighlighted = enabledIdx !== -1 && enabledIdx === activeIndex}
					{@const isPermanentDelete = actionItem.id === "delete" && hoveringDelete && shiftHeld}
					<div class="relative">
						<Button
							variant="raw"
							size="none"
							role="menuitem"
							data-menu-action={actionItem.id}
							disabled={actionItem.disabled}
							onmouseenter={(e) => {
								if (!actionItem.disabled) {
									activeIndex = enabledIdx;
									showOpenWith = actionItem.id === "open-with";
									if (actionItem.id === "open-with") openWithAnchorEl = e.currentTarget;
									hoveringDelete = Boolean(actionItem.isDelete);
								}
							}}
							onmouseleave={() => {
								if (actionItem.isDelete) hoveringDelete = false;
							}}
							onclick={(e) => trigger(actionItem, null, e.shiftKey)}
							class="w-full px-2.5 py-1.5 rounded-lg flex items-center justify-between gap-3 text-left transition-colors cursor-pointer
								{actionItem.disabled
								? 'text-zinc-600 cursor-not-allowed'
								: isPermanentDelete
									? 'bg-red-600 text-white font-medium'
									: actionItem.isDelete
										? isHighlighted
											? 'bg-red-500/15 text-red-400'
											: 'text-red-400/90 hover:bg-red-500/15 hover:text-red-400'
										: isHighlighted
											? 'bg-white/10 text-white'
											: 'text-zinc-300 hover:bg-white/10 hover:text-white'}">
							<div class="flex items-center gap-2.5 min-w-0">
								<span class="shrink-0 size-3.5 {actionItem.disabled ? 'text-zinc-600' : isPermanentDelete ? 'text-white' : actionItem.isDelete ? 'text-red-400' : 'text-zinc-400'}">
									{@html icons.get(actionItem.icon, "size-3.5")}
								</span>
								<span class="truncate">
									{isPermanentDelete ? "Delete permanently" : actionItem.label}
								</span>
							</div>

							{#if actionItem.hasSubmenu}
								<span class="text-zinc-500 shrink-0">▸</span>
							{:else if actionItem.shortcut}
								<span class="text-xs shrink-0 {isPermanentDelete ? 'text-red-100' : 'text-zinc-500'}">
									{isPermanentDelete ? "Shift+Del" : actionItem.shortcut}
								</span>
							{/if}
						</Button>
					</div>
				{/each}
			</div>
		{/each}
		{#if !inTrash && !archiveDirectory && (menu.targetType === "file" || menu.targetType === "folder" || isBulk)}
			{@const tagTargets = isBulk ? selectedItems.map((i) => getItemFullPath(i, directory)) : menu.item ? [getItemFullPath(menu.item, directory)] : []}
			{@const activeTags = tagTargets.length === 1 ? tagsStore.forPath(tagTargets[0]) : []}
			{#if tagTargets.length > 0}
				<div class="my-1 border-t border-white/10"></div>
				<div class="px-2.5 py-1.5 flex items-center justify-between gap-1.5">
					<div class="flex items-center gap-1.5 flex-wrap">
						{#each tagsStore.palette as tag (tag.id)}
							{@const has = activeTags.includes(tag.id)}
							<button
								type="button"
								title={tag.label}
								aria-label={`Tag ${tag.label}`}
								onclick={() => {
									tagsStore.toggle(tagTargets, tag.id).catch(() => {});
								}}
								class="size-4 rounded-full transition-transform hover:scale-115 cursor-pointer {has ? 'ring-2 ring-white/80 ring-offset-1 ring-offset-zinc-950' : ''}"
								style:background-color={tag.color}></button>
						{/each}
					</div>
					{#if activeTags.length > 0}
						<button
							type="button"
							title="Clear tags"
							onclick={() => tagsStore.clear(tagTargets).catch(() => {})}
							class="text-[10px] text-zinc-500 hover:text-zinc-200 cursor-pointer shrink-0">
							Clear
						</button>
					{/if}
				</div>
			{/if}
		{/if}
	</div>
{/if}

{#if menu && showOpenWith}
	<div
		bind:this={submenuEl}
		role="menu"
		style:left={`${submenuPos.x}px`}
		style:top={`${submenuPos.y}px`}
		class="fixed text-xs w-52 max-w-[calc(100vw-16px)] max-h-[calc(100vh-16px)] overflow-y-auto bg-zinc-950/95 backdrop-blur-md border border-white/10 rounded-xl shadow-2xl py-1.5 px-1.25 flex flex-col gap-0.5 z-[60]">
		{#if loadingOpenWith}
			<div class="px-2.5 py-1.5 text-zinc-500">Finding apps...</div>
		{:else if openWithApps.length === 0}
			<div class="px-2.5 py-1.5 text-zinc-500">No recent apps</div>
		{/if}
		{#each openWithApps as app, idx (app.id)}
			<Button
				variant="menu"
				size="none"
				onclick={() => trigger({ id: "open-with-app" }, app)}
				onauxclick={(e) => {
					if (e.button === 1) {
						e.preventDefault();
						trigger({ id: "open-with-app" }, app);
					}
				}}
				class="px-2.5 py-1.5 justify-between gap-2">
				<span class="flex items-center gap-2 min-w-0">
					<span class="shrink-0 text-zinc-400">
						{@html icons.get("urlLink", "size-3.5")}
					</span>
					<span class="truncate">{app.name}</span>
				</span>
				{#if idx === 0}
					<span class="text-xs text-zinc-500 shrink-0">Middle</span>
				{:else if idx === 1}
					<span class="text-xs text-zinc-500 shrink-0">Shift+Mid</span>
				{/if}
			</Button>
		{/each}
		<div class="my-1 border-t border-white/10"></div>
		<Button variant="menu" size="none" onclick={() => trigger({ id: "open-with-app" }, null)} class="px-2.5 py-1.5 text-zinc-400">System Default</Button>
		<Button
			variant="menu"
			size="none"
			onclick={() => {
				const target = menu?.item;
				close();
				if (target) onOpenAppAssociations(target);
			}}
			class="px-2.5 py-1.5">
			Other app...
		</Button>
	</div>
{/if}

{#if binaryApp}
	<Modal
		size="sm"
		z="z-110"
		title="Open with a binary"
		subtitle="Enter the full path to an application binary."
		onClose={() => (binaryApp = null)}>
		<form
			onsubmit={(event) => {
				event.preventDefault();
				launchBinaryApp(false);
			}}
			class="px-6 pb-5 flex flex-col gap-3 text-sm">
			<input
				type="text"
				placeholder="/path/to/application"
				bind:value={binaryAppPath}
				class="w-full px-3 py-2 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:bg-white/10 text-xs transition-colors" />
			<div class="flex flex-wrap justify-end gap-2 text-xs">
				<Button variant="default" size="sm" onclick={() => (binaryApp = null)}>Cancel</Button>
				<Button variant="default" size="sm" type="submit" disabled={savingBinaryApp || !binaryAppPath.trim()} class="bg-white/10 hover:bg-white/15 text-zinc-200">Open once</Button>
				<Button variant="primary" size="sm" disabled={savingBinaryApp || !binaryAppPath.trim() || !binaryApp.ext} onclick={() => launchBinaryApp(true)}>
					{savingBinaryApp ? "Opening…" : "Save as default & open"}
				</Button>
			</div>
		</form>
	</Modal>
{/if}

{#if promptState}
	<Modal
		size="sm"
		z="z-110"
		title={promptState.title}
		onClose={() => (promptState = null)}>
		<form
			onsubmit={(e) => {
				e.preventDefault();
				submitPrompt();
			}}
			class="px-6 pb-5 flex flex-col gap-3 text-sm">
			<input
				bind:this={promptInputEl}
				type="text"
				placeholder={promptState.placeholder}
				bind:value={promptState.value}
				class="w-full px-3 py-2 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:bg-white/10 text-xs transition-colors" />
			{#if renameExtWarning}
				<div class="rounded-xl bg-amber-500/10 border border-amber-500/20 px-3 py-2 text-xs text-amber-200 flex items-start gap-2 leading-relaxed">
					<span class="shrink-0 mt-0.5 text-amber-300">{@html icons.get("caution", "size-3.5")}</span>
					<span>{renameExtWarning}</span>
				</div>
			{/if}
			<div class="flex justify-end gap-2 text-xs">
				<Button variant="default" size="sm" onclick={() => (promptState = null)}>Cancel</Button>
				<Button variant="primary" size="sm" type="submit">Confirm</Button>
			</div>
		</form>
	</Modal>
{/if}
