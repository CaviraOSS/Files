<script>
	import { onMount, tick } from "svelte";
	import { SvelteMap, SvelteSet } from "svelte/reactivity";
	import icons from "../icons/index.js";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import Button from "#lib/components/Button.svelte";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import { normalizeDirPath, canAcceptDrop, dropToPath, apiFetchFiles, getItemFullPath } from "#lib/utils/files.js";
	import { formatDriveError } from "#lib/utils/format.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";
	import ErrorBanner from "#lib/components/ErrorBanner.svelte";
	import NtfsModal from "#lib/components/NtfsModal.svelte";
	import UnmountBusyModal from "#lib/components/UnmountBusyModal.svelte";

	import { apiPlacesPost, isTauri } from "#lib/utils/api.js";
	const { tabManager, data, miscList, tabIcons, onDrivesChanged = async () => {}, onOpenDriveProperties = () => {} } = $props();
	let busyDrive = $state(null);
	let driveError = $state(null);
	let busyPrompt = $state(null);
	let hoverDrive = $state(null);
	let hoverDrivePos = $state({ x: 0, y: 0 });
	let hoverDriveTimer = null;

	function fmtDriveBytes(b) {
		const n = Number(b || 0);
		if (!n) return "—";
		const units = ["B", "KB", "MB", "GB", "TB"];
		let i = 0;
		let v = n;
		while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
		return `${v.toFixed(v >= 10 || i === 0 ? 0 : 1)} ${units[i]}`;
	}

	function scheduleDriveTip(e, drive) {
		clearTimeout(hoverDriveTimer);
		const el = e.currentTarget;
		hoverDriveTimer = setTimeout(() => {
			if (!el?.isConnected) return;
			const rect = el.getBoundingClientRect();
			const pad = 10;
			const top = Math.max(pad, Math.min(rect.top, window.innerHeight - 160));
			hoverDrivePos = { x: rect.right + 10, y: top };
			hoverDrive = drive;
		}, 300);
	}

	function hideDriveTip() {
		clearTimeout(hoverDriveTimer);
		hoverDriveTimer = null;
		hoverDrive = null;
	}
	let dropHover = $state("");
	let springTimer = null;
	let springKey = "";

	function clearSpring() {
		clearTimeout(springTimer);
		springTimer = null;
		springKey = "";
	}

	function onTargetDragOver(e, key, destPath) {
		if (!destPath || !canAcceptDrop(e)) return;
		e.preventDefault();
		e.stopPropagation();
		if (e.dataTransfer) e.dataTransfer.dropEffect = e.ctrlKey || e.metaKey ? "move" : "copy";
		dropHover = key;
		if (springKey !== key) {
			clearSpring();
			springKey = key;
			springTimer = setTimeout(() => {
				if (dropHover === key) {
					clearSpring();
					tabManager.openSidebarItem({}, { path: destPath }, data.user?.home || "/");
				}
			}, 500);
		}
	}

	function onTargetDragLeave(e, key) {
		if (dropHover === key && !e.currentTarget?.contains?.(e.relatedTarget)) {
			dropHover = "";
			if (springKey === key) clearSpring();
		}
	}

	async function onTargetDrop(e, key, destPath) {
		clearSpring();
		dropHover = "";
		if (!destPath || !canAcceptDrop(e)) return;
		e.preventDefault();
		e.stopPropagation();
		try {
			const ok = await dropToPath(e, destPath);
			if (ok) showAlert(e.ctrlKey || e.metaKey ? "Moved to folder" : "Copied to folder", 2500);
		} catch (err) {
			showAlert(err?.message || "Failed to transfer files", 4000, "error");
		}
	}

	async function killBlockers(pids) {
		const drive = busyPrompt?.drive;
		if (!drive || busyDrive) return;
		busyDrive = drive.deviceNode;
		try {
			await apiPlacesPost({ action: "kill-blockers", device: drive.deviceNode, pids });
		} catch (err) {
			showAlert(err?.message || "Failed to stop processes", 4000, "error");
		} finally {
			busyDrive = null;
		}
		await driveAction({}, drive, true, true);
	}
	let ntfsPrompt = $state(null);
	let deviceMenu = $state(null);
	let deviceMenuEl = $state(null);
	let deviceMenuPos = $state({ x: 0, y: 0 });

	function canToggleBlock(drive) {
		if (!isTauri || drive?.hideFromUI) return false;
		const mps = Array.isArray(drive.mountpoints) ? drive.mountpoints : [];
		return mps.every((p) => p.startsWith("/run/media/") || p.startsWith("/media/") || p.startsWith("/mnt/"));
	}

	function openDeviceMenu(e, kind, item) {
		e.preventDefault();
		e.stopPropagation();
		deviceMenu = { kind, item, x: e.clientX, y: e.clientY };
		deviceMenuPos = { x: e.clientX, y: e.clientY };
		tick().then(() => {
			if (!deviceMenuEl || !deviceMenu) return;
			const rect = deviceMenuEl.getBoundingClientRect();
			const pad = 8;
			deviceMenuPos = {
				x: Math.max(pad, Math.min(deviceMenu.x, window.innerWidth - rect.width - pad)),
				y: Math.max(pad, Math.min(deviceMenu.y, window.innerHeight - rect.height - pad)),
			};
		});
	}

	function closeDeviceMenu() {
		deviceMenu = null;
	}

	const preferAdb = $derived(appConfig.values.general.preferAdb ?? true);
	const normKey = (v) => String(v || "").toLowerCase().replace(/[^a-z0-9]/g, "");

	const androidDevices = $derived.by(() => {
		const mtps = data.mtp ?? [];
		const adbs = data.adb ?? [];
		const usedAdb = new Set();
		const rows = [];
		for (const mtp of mtps) {
			const mUsb = String(mtp.usbPath || "").trim().toLowerCase();
			const mSerial = normKey(mtp.serial);
			const mNames = [mtp.model, mtp.display, mtp.name].map(normKey).filter((s) => s.length >= 3);
			const adb = adbs.find((a) => {
				if (usedAdb.has(a.id)) return false;
				const aUsb = String(a.usbPath || "").trim().toLowerCase();
				if (mUsb && aUsb && mUsb === aUsb) return true;
				const aSerial = normKey(a.serial);
				if (mSerial && aSerial && mSerial === aSerial) return true;
				const aNames = [a.model, a.display, a.name].map(normKey).filter((s) => s.length >= 3);
				return mNames.some((mn) => aNames.some((an) => mn === an || mn.includes(an) || an.includes(mn)));
			}) || null;
			if (adb) usedAdb.add(adb.id);
			const useAdb = Boolean(adb?.authorized && adb.path && (preferAdb || !mtp.path));
			const openPath = useAdb ? adb.path : (mtp.path || (adb?.authorized ? adb.path : null));
			rows.push({
				id: mtp.id,
				display: adb?.display || mtp.display,
				mtp,
				adb,
				mode: useAdb ? "adb" : (mtp.path ? "mtp" : (adb ? "adb" : "mtp")),
				openPath,
				mounted: Boolean(openPath),
				hint: useAdb ? adb.path : (mtp.path || (adb && !adb.authorized ? `ADB ${adb.state} — allow USB debugging` : "Not mounted")),
			});
		}
		for (const adb of adbs) {
			if (usedAdb.has(adb.id)) continue;
			rows.push({
				id: adb.id,
				display: adb.display,
				mtp: null,
				adb,
				mode: "adb",
				openPath: adb.authorized ? adb.path : null,
				mounted: Boolean(adb.authorized && adb.path),
				hint: adb.authorized ? adb.path : `ADB ${adb.state} — allow USB debugging`,
			});
		}
		return rows;
	});

	async function mtpToggle(dev) {
		if (!dev || busyDrive) return;
		busyDrive = dev.id;
		driveError = null;
		try {
			await apiPlacesPost({ action: dev.isMounted ? "unmount" : "mount", uri: dev.uri, path: dev.path });
			await onDrivesChanged().catch(() => {});
		} catch (err) {
			const info = formatDriveError(err, !dev.isMounted);
			driveError = { id: dev.id, ...info };
		} finally {
			busyDrive = null;
		}
	}

	$effect(() => {
		if (!deviceMenu) return;
		function onDown(e) {
			if (deviceMenuEl && !deviceMenuEl.contains(e.target)) closeDeviceMenu();
		}
		function onKey(e) {
			if (e.key === "Escape") closeDeviceMenu();
		}
		document.addEventListener("pointerdown", onDown);
		document.addEventListener("keydown", onKey);
		window.addEventListener("resize", closeDeviceMenu);
		return () => {
			document.removeEventListener("pointerdown", onDown);
			document.removeEventListener("keydown", onKey);
			window.removeEventListener("resize", closeDeviceMenu);
		};
	});
	async function driveAction(e, drive, unmount = false, force = false, ntfsMode = "") {
		if (busyDrive) return;
		if (!force && drive.path && !unmount) return tabManager.openSidebarItem(e, { path: drive.path }, data.user?.home || "/");
		busyDrive = drive.deviceNode;
		driveError = null;
		const mounts = [...new Set([...(drive.mountpoints || []), drive.path].filter(Boolean))];
		if (unmount && mounts.length) {
			window.dispatchEvent(new CustomEvent("drive:unmounting", { detail: { device: drive.deviceNode, mountpoints: mounts } }));
		}
		try {
			const json = await apiPlacesPost({ action: unmount ? "unmount-block" : "mount-block", device: drive.deviceNode, ...(ntfsMode ? { ntfsMode } : {}) });
			if (json?.ntfsBlocked) {
				ntfsPrompt = { ...json, drive };
				return;
			}
			if (json?.unmountBusy) {
				if (mounts.length) window.dispatchEvent(new CustomEvent("drive:unmount-failed", { detail: { device: drive.deviceNode, mountpoints: mounts } }));
				busyPrompt = { ...json, drive };
				return;
			}
			ntfsPrompt = null;
			busyPrompt = null;
			onDrivesChanged().catch(() => {});
			const mounted = json.drives?.find((d) => d.deviceNode === drive.deviceNode);
			const target = json.mountedPath || mounted?.path;
			if (!unmount && target) tabManager.openSidebarItem({}, { path: target }, data.user?.home || "/");
		} catch (err) {
			ntfsPrompt = null;
			busyPrompt = null;
			if (unmount && mounts.length) window.dispatchEvent(new CustomEvent("drive:unmount-failed", { detail: { device: drive.deviceNode, mountpoints: mounts } }));
			const info = formatDriveError(err, !unmount);
			driveError = { id: drive.deviceNode, ...info };
		} finally {
			busyDrive = null;
		}
	}

	let dragKey = $state(null);
	let dropKey = $state(null);
	let dropSide = $state("before");
	let placesEl = $state(null);
	let dragOrigin = 0;
	let dragActive = $state(false);
	let suppressClick = false;
	let placeMenu = $state(null);
	let placeMenuEl = $state(null);
	let placeMenuPos = $state({ x: 0, y: 0 });

	function closePlaceMenu() {
		placeMenu = null;
	}

	function openPlaceMenu(e, item) {
		e.preventDefault();
		e.stopPropagation();
		closeDeviceMenu();
		placeMenu = item;
		placeMenuPos = { x: e.clientX, y: e.clientY };
		tick().then(() => {
			if (!placeMenuEl || !placeMenu) return;
			const rect = placeMenuEl.getBoundingClientRect();
			const pad = 8;
			placeMenuPos = {
				x: Math.max(pad, Math.min(e.clientX, window.innerWidth - rect.width - pad)),
				y: Math.max(pad, Math.min(e.clientY, window.innerHeight - rect.height - pad)),
			};
		});
	}

	$effect(() => {
		if (!placeMenu) return;
		const onDown = (e) => {
			if (placeMenuEl && !placeMenuEl.contains(e.target)) closePlaceMenu();
		};
		const onKey = (e) => {
			if (e.key === "Escape") closePlaceMenu();
		};
		document.addEventListener("pointerdown", onDown);
		document.addEventListener("keydown", onKey);
		window.addEventListener("resize", closePlaceMenu);
		return () => {
			document.removeEventListener("pointerdown", onDown);
			document.removeEventListener("keydown", onKey);
			window.removeEventListener("resize", closePlaceMenu);
		};
	});

	const placeItems = $derived.by(() => {
		const defaults = Object.entries(data.places || {}).map(([key, val]) => ({
			key,
			name: key,
			path: val.path,
			icon: val.icon || "folder",
			custom: false,
		}));
		const custom = (appConfig.values.places?.custom || []).map((item) => ({
			key: item.key,
			name: item.name,
			path: item.path,
			icon: item.icon || "folder",
			custom: true,
		}));
		const all = [...defaults, ...custom];
		const order = appConfig.values.places?.order || [];
		const rank = new Map(order.map((k, idx) => [k, idx]));
		return all.sort((a, b) => {
			const ra = rank.has(a.key) ? rank.get(a.key) : Number.MAX_SAFE_INTEGER;
			const rb = rank.has(b.key) ? rank.get(b.key) : Number.MAX_SAFE_INTEGER;
			return ra - rb;
		});
	});

	function movePlace(fromKey, toKey, side = "before") {
		if (!fromKey || !toKey || fromKey === toKey) return;
		const keys = placeItems.map((item) => item.key);
		const from = keys.indexOf(fromKey);
		if (from < 0) return;
		const [moved] = keys.splice(from, 1);
		let to = keys.indexOf(toKey);
		if (to < 0) return;
		if (side === "after") to += 1;
		keys.splice(to, 0, moved);
		appConfig.set("places", { order: keys }, { debounce: 0, bumpVersion: true });
	}

	function removePlace(e, key) {
		e?.stopPropagation?.();
		const cur = appConfig.values.places || { order: [], custom: [] };
		const custom = (cur.custom || []).filter((item) => item.key !== key);
		const order = (cur.order || []).filter((k) => k !== key);
		appConfig.set("places", { custom, order }, { debounce: 0, bumpVersion: true });
	}

	function placePointerDown(e, key) {
		if (e.button !== 0 || e.target.closest("[data-remove-place]")) return;
		dragKey = key;
		dropKey = key;
		dropSide = "before";
		dragOrigin = e.clientY;
		dragActive = false;
		const move = (ev) => {
			if (!dragKey) return;
			if (!dragActive && Math.abs(ev.clientY - dragOrigin) > 5) {
				dragActive = true;
				suppressClick = true;
				document.body.style.cursor = "grabbing";
				document.body.style.userSelect = "none";
			}
			if (!dragActive || !placesEl) return;
			const rows = [...placesEl.querySelectorAll("[data-place-key]")];
			let best = dragKey;
			let side = "before";
			for (const row of rows) {
				const rect = row.getBoundingClientRect();
				if (ev.clientY >= rect.top && ev.clientY <= rect.bottom) {
					best = row.dataset.placeKey;
					side = ev.clientY < rect.top + rect.height / 2 ? "before" : "after";
					break;
				}
			}
			dropKey = best;
			dropSide = side;
		};
		const up = () => {
			window.removeEventListener("pointermove", move);
			window.removeEventListener("pointerup", up);
			window.removeEventListener("pointercancel", up);
			document.body.style.cursor = "";
			document.body.style.userSelect = "";
			if (dragActive && dragKey && dropKey && dragKey !== dropKey) {
				movePlace(dragKey, dropKey, dropSide);
			}
			dragKey = null;
			dropKey = null;
			dropSide = "before";
			dragActive = false;
			setTimeout(() => (suppressClick = false), 0);
		};
		window.addEventListener("pointermove", move);
		window.addEventListener("pointerup", up);
		window.addEventListener("pointercancel", up);
	}

	function isPlaceActive(placePath) {
		if (tabManager.currentMode !== "files") return false;
		const cur = normalizeDirPath(tabManager.currentTabPath || "/");
		const target = normalizeDirPath(placePath);
		return cur === target || (target !== "/" && cur.startsWith(`${target}/`));
	}

	const DEF = 256;
	const MIN = 160;
	const MAX = 600;
	const GAP = 360;

	let width = $state(DEF);
	let max = $state(MAX);
	let dragging = $state(false);
	let start = { x: 0, width: DEF };

	const clamp = (val) => Math.round(Math.min(max, Math.max(MIN, Number(val) || DEF)));
	const syncMax = () => {
		max = Math.max(MIN, Math.min(MAX, window.innerWidth - GAP));
		width = clamp(width);
	};

	const save = () => {
		appConfig.set("appearance", { sidebarWidth: width }, { debounce: 180 });
	};

	const set = (next, persist = false) => {
		width = clamp(next);
		if (persist) save();
	};

	const reset = () => set(DEF, true);

	$effect(() => {
		const target = appConfig.values.appearance.sidebarWidth;
		if (!dragging && Number.isFinite(target)) width = clamp(target);
	});

	function release() {
		if (!dragging) return;
		dragging = false;
		document.body.style.cursor = "";
		document.body.style.userSelect = "";
		save();
	}

	function onDown(e) {
		if (e.button !== 0) return;
		e.preventDefault();
		syncMax();
		dragging = true;
		start = { x: e.clientX, width };
		document.body.style.cursor = "col-resize";
		document.body.style.userSelect = "none";
		e.currentTarget.setPointerCapture(e.pointerId);
	}

	function onMove(e) {
		if (dragging) width = clamp(start.width + (e.clientX - start.x));
	}

	function onKey(e) {
		const step = e.shiftKey ? 48 : 16;
		if (e.key === "ArrowLeft") set(width - step, true);
		else if (e.key === "ArrowRight") set(width + step, true);
		else if (e.key === "Home") set(MIN, true);
		else if (e.key === "End") set(max, true);
		else return;
		e.preventDefault();
	}

	let sectionsOpen = $state({ places: true, drives: true, devices: true, misc: false });
	const expandedPaths = new SvelteSet();
	const treeCache = new SvelteMap();
	const treeLoading = new SvelteSet();

	function toggleSection(id) {
		sectionsOpen = { ...sectionsOpen, [id]: !sectionsOpen[id] };
	}

	async function loadTreeChildren(dirPath) {
		const norm = normalizeDirPath(dirPath);
		if (!norm || treeLoading.has(norm)) return;
		treeLoading.add(norm);
		try {
			const list = await apiFetchFiles(norm);
			const showHidden = Boolean(appConfig.values.files?.showHidden ?? true);
			const showDot = Boolean(appConfig.values.files?.showDotFiles ?? true);
			const dirs = (Array.isArray(list) ? list : [])
				.filter((item) => item?.isDirectory)
				.filter((item) => (showHidden || !item.isHidden) && (showDot || !item.name?.startsWith(".")))
				.sort((a, b) => String(a.name || "").localeCompare(String(b.name || ""), undefined, { numeric: true, sensitivity: "base" }))
				.map((item) => ({
					name: item.name,
					path: normalizeDirPath(getItemFullPath(item, norm)),
					isHidden: Boolean(item.isHidden || item.name?.startsWith(".")),
				}));
			treeCache.set(norm, dirs);
		} catch {
			treeCache.set(norm, []);
		} finally {
			treeLoading.delete(norm);
		}
	}

	async function toggleTreeNode(e, rawPath) {
		e?.stopPropagation?.();
		const norm = normalizeDirPath(rawPath);
		if (!norm) return;
		if (expandedPaths.has(norm)) {
			expandedPaths.delete(norm);
			return;
		}
		expandedPaths.add(norm);
		if (!treeCache.has(norm)) {
			await loadTreeChildren(norm);
		}
	}

	function isExactPathActive(targetPath) {
		if (tabManager.currentMode !== "files" || !targetPath) return false;
		return normalizeDirPath(tabManager.currentTabPath || "/") === normalizeDirPath(targetPath);
	}

	onMount(() => {
		syncMax();
		appConfig.hydrateLocal();
		width = clamp(appConfig.values.appearance.sidebarWidth);
		window.addEventListener("resize", syncMax);
		return () => {
			window.removeEventListener("resize", syncMax);
			release();
		};
	});
</script>

{#snippet treeRows(parentPath, depth)}
	{@const normParent = normalizeDirPath(parentPath)}
	{#if treeLoading.has(normParent)}
		<div style:padding-left={`${depth * 14 + 28}px`} class="py-1 pr-2 text-xs text-zinc-500">Loading...</div>
	{:else}
		{@const children = treeCache.get(normParent) || []}
		{#each children as node (node.path)}
			{@const isOpen = expandedPaths.has(node.path)}
			{@const active = isExactPathActive(node.path)}
			{@const dKey = `tree:${node.path}`}
			<div
				role="presentation"
				ondragover={(e) => onTargetDragOver(e, dKey, node.path)}
				ondragleave={(e) => onTargetDragLeave(e, dKey)}
				ondrop={(e) => onTargetDrop(e, dKey, node.path)}
				style:padding-left={`${depth * 14 + 6}px`}
				class="group relative flex items-center gap-0.5 pr-1.5 py-0.5 rounded-lg border {active ? 'bg-white/8 border-white/10 text-white' : 'border-transparent hover:bg-white/5 text-zinc-300 hover:text-zinc-100'} {dropHover === dKey ? 'ring-1 ring-white/20 bg-white/10' : ''} transition-colors">
				{#if active}
					<span class="pointer-events-none absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white"></span>
				{/if}
				<Button
					variant="raw"
					size="none"
					aria-label={isOpen ? `Collapse ${node.name}` : `Expand ${node.name}`}
					onclick={(e) => toggleTreeNode(e, node.path)}
					class="size-5 shrink-0 flex items-center justify-center rounded text-zinc-500 hover:text-zinc-200 cursor-pointer">
					{@html icons.get("chevronRight", `size-3 transition-transform duration-150 ${isOpen ? "rotate-90" : ""}`)}
				</Button>
				<Button
					variant="raw"
					size="none"
					title={node.path}
					onclick={(e) => tabManager.openSidebarItem(e, { path: node.path }, data.user?.home || "/")}
					class="grow min-w-0 py-1 flex items-center gap-2 text-left cursor-pointer {node.isHidden ? 'opacity-70' : ''}">
					<span class="size-4 shrink-0 flex items-center justify-center">
						{@html icons.material(node.name, "size-4 -mt-0.5", true) || icons.get("folder", "size-4 text-zinc-400")}
					</span>
					<span class="truncate text-xs">{node.name}</span>
				</Button>
			</div>
			{#if isOpen && depth < 6}
				{@render treeRows(node.path, depth + 1)}
			{/if}
		{/each}
	{/if}
{/snippet}

<div use:hoverScroll style:width={`${width}px`} class="max-h-[90.5vh] flex flex-col text-sm ml-2 mb-2 shrink-0 min-w-0 select-none">
	<div class="bg-zinc-950/50 border border-white/5 rounded-2xl p-2 flex flex-col gap-0.5 min-w-0">
		{#if true}
			{@const homeActive = tabManager.currentMode === "home"}
			<div class="relative">
				{#if homeActive}
					<span class="pointer-events-none absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white z-10"></span>
				{/if}
				<Button
					variant="raw"
					size="none"
					ondragover={(e) => onTargetDragOver(e, "home", data.user.home)}
					ondragleave={(e) => onTargetDragLeave(e, "home")}
					ondrop={(e) => onTargetDrop(e, "home", data.user.home)}
					onclick={(e) => tabManager.openSidebarItem(e, { mode: "home" }, data.user?.home || "/")}
					class="w-full px-3 py-1.5 rounded-lg border flex items-center gap-2.5 min-w-0 cursor-pointer transition-colors {homeActive ? 'bg-white/8 border-white/10 text-white' : 'border-transparent hover:bg-white/5 text-zinc-200'} {dropHover === 'home' ? 'ring-1 ring-white/20 bg-white/10' : ''}">
					<span class="size-4.5 shrink-0 flex items-center justify-center">
						{@html icons.material("home", "size-4.5 -mt-0.5", true) || icons.get("home", "size-4")}
					</span>
					<span class="font-medium truncate">Home</span>
				</Button>
			</div>
		{/if}

		<div class="mt-1 flex flex-col gap-0.5">
			<Button
				variant="raw"
				size="none"
				onclick={() => toggleSection("places")}
				class="w-full px-1.5 py-1.5 rounded-lg flex items-center gap-1.5 text-zinc-300 hover:bg-white/5 hover:text-white transition-colors cursor-pointer">
				<span class="size-4 shrink-0 flex items-center justify-center text-zinc-500">
					{@html icons.get("chevronRight", `size-3 transition-transform duration-150 ${sectionsOpen.places ? "rotate-90" : ""}`)}
				</span>
				<span class="size-4 shrink-0 flex items-center justify-center text-zinc-400">
					{@html icons.get("bookmark", "size-3.5")}
				</span>
				<span class="font-medium truncate">Places</span>
			</Button>

			{#if sectionsOpen.places}
				<div bind:this={placesEl} class="flex flex-col gap-0.5 pl-4">
					{#each placeItems as item (item.key)}
						{@const active = isPlaceActive(item.path)}
						{@const isDragging = dragActive && dragKey === item.key}
						{@const insertBefore = dragActive && dropKey === item.key && dragKey !== item.key && dropSide === "before"}
						{@const insertAfter = dragActive && dropKey === item.key && dragKey !== item.key && dropSide === "after"}
						<!-- svelte-ignore a11y_no_static_element_interactions -->
						<div
							data-place-key={item.key}
							onpointerdown={(e) => placePointerDown(e, item.key)}
							oncontextmenu={(e) => openPlaceMenu(e, item)}
							ondragover={(e) => onTargetDragOver(e, `place:${item.key}`, item.path)}
							ondragleave={(e) => onTargetDragLeave(e, `place:${item.key}`)}
							ondrop={(e) => onTargetDrop(e, `place:${item.key}`, item.path)}
							class="group relative flex items-center rounded-lg border {active ? 'bg-white/8 border-white/10 text-white' : 'border-transparent hover:bg-white/5 text-zinc-300 hover:text-zinc-100'} {isDragging ? 'opacity-50' : ''} {dropHover === `place:${item.key}` ? 'ring-1 ring-white/20 bg-white/10' : ''} transition-colors">
							{#if active}
								<span class="pointer-events-none absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white"></span>
							{/if}
							{#if insertBefore}
								<span class="pointer-events-none absolute -top-0.5 left-2 right-2 h-0.5 rounded-full bg-white/80 z-10"></span>
							{/if}
							{#if insertAfter}
								<span class="pointer-events-none absolute -bottom-0.5 left-2 right-2 h-0.5 rounded-full bg-white/80 z-10"></span>
							{/if}
							<Button
								variant="raw"
								size="none"
								onclick={(e) => {
									if (suppressClick) return;
									tabManager.openSidebarItem(e, { path: item.path }, data.user?.home || "/");
								}}
								class="grow min-w-0 px-2.5 py-1.5 flex items-center gap-2.5 text-left cursor-pointer">
								<span class="size-4 shrink-0 flex items-center justify-center">
									{@html icons.material(item.icon, "size-4 -mt-0.5", true) || icons.material(item.name, "size-4 -mt-0.5", true) || icons.get(item.icon, "size-4")}
								</span>
								<span class="{item.custom ? '' : 'capitalize'} truncate text-[13px]">{item.name}</span>
							</Button>
						</div>
					{/each}
				</div>
			{/if}
		</div>

		<div class="mt-1 flex flex-col gap-0.5">
			<div class="flex items-center gap-1 min-w-0">
				<Button
					variant="raw"
					size="none"
					onclick={() => toggleSection("drives")}
					class="grow min-w-0 px-1.5 py-1.5 rounded-lg flex items-center gap-1.5 text-zinc-300 hover:bg-white/5 hover:text-white transition-colors cursor-pointer">
					<span class="size-4 shrink-0 flex items-center justify-center text-zinc-500">
						{@html icons.get("chevronRight", `size-3 transition-transform duration-150 ${sectionsOpen.drives ? "rotate-90" : ""}`)}
					</span>
					<span class="size-4 shrink-0 flex items-center justify-center text-zinc-400">
						{@html icons.get("sdcard", "size-3.5")}
					</span>
					<span class="font-medium truncate">Drives</span>
				</Button>
				<Button
					variant="raw"
					size="none"
					title="Open Devices"
					onclick={(e) => tabManager.openSidebarItem(e, { mode: "drives" }, data.user?.home || "/")}
					class="px-3 py-0.5 rounded-full bg-white/5 hover:bg-white/10 text-zinc-400 hover:text-zinc-200 flex items-center gap-0.5 shrink-0 cursor-pointer transition-colors">
					<span>All</span>
					{@html icons.get("arrowTop", "size-3 rotate-45")}
				</Button>
			</div>

			{#if sectionsOpen.drives}
				<div class="flex flex-col gap-0.5 pl-2">
					{#each data.drives.filter((d) => !d.hideFromUI) as drive (drive.deviceNode)}
						{@const mounted = Boolean(drive.isMounted && drive.path)}
						{@const active = mounted && isExactPathActive(drive.path)}
						{@const isOpen = mounted && expandedPaths.has(normalizeDirPath(drive.path))}
						{@const showUnmount = canToggleBlock(drive) && drive.isMounted}
						{@const rowErr = driveError?.id === drive.deviceNode ? driveError : null}
						<div class="flex flex-col">
							<div
								role="presentation"
								oncontextmenu={(e) => openDeviceMenu(e, "drive", drive)}
								onmouseenter={(e) => scheduleDriveTip(e, drive)}
								onmouseleave={hideDriveTip}
								onpointerdown={hideDriveTip}
								ondragover={(e) => mounted && onTargetDragOver(e, `drive:${drive.deviceNode}`, drive.path)}
								ondragleave={(e) => onTargetDragLeave(e, `drive:${drive.deviceNode}`)}
								ondrop={(e) => mounted && onTargetDrop(e, `drive:${drive.deviceNode}`, drive.path)}
								class="group relative flex items-center gap-0.5 pr-1 py-0.5 rounded-lg border min-w-0 {active ? 'bg-white/8 border-white/10 text-white' : 'border-transparent hover:bg-white/5 text-zinc-300 hover:text-zinc-100'} {dropHover === `drive:${drive.deviceNode}` ? 'ring-1 ring-white/20 bg-white/10' : ''} transition-colors">
								{#if active}
									<span class="pointer-events-none absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white"></span>
								{/if}
								{#if mounted}
									<Button
										variant="raw"
										size="none"
										aria-label={isOpen ? `Collapse ${drive.display}` : `Expand ${drive.display}`}
										onclick={(e) => toggleTreeNode(e, drive.path)}
										class="size-5 shrink-0 flex items-center justify-center rounded text-zinc-500 hover:text-zinc-200 cursor-pointer">
										{@html icons.get("chevronRight", `size-3 transition-transform duration-150 ${isOpen ? "rotate-90" : ""}`)}
									</Button>
								{:else}
									<span class="size-5 shrink-0"></span>
								{/if}
								<Button
									variant="raw"
									size="none"
									disabled={busyDrive !== null}
									title={mounted ? drive.path : "Click to mount"}
									onclick={(e) => (drive.path || isTauri ? driveAction(e, drive) : tabManager.openSidebarItem(e, { mode: "drives" }, data.user?.home || "/"))}
									class="grow min-w-0 py-1 flex items-center gap-2 text-left cursor-pointer">
									<span class="size-4 shrink-0 flex items-center justify-center transition-all {mounted ? '' : 'grayscale opacity-50 group-hover:grayscale-0 group-hover:opacity-100'}">
										{@html icons.material(drive?.detectedOS === "Windows" ? "windows" : "storage", "size-4 -mt-0.5", true) || icons.get(drive?.detectedOS === "Windows" ? "windows" : "sdcard", "size-4")}
									</span>
									<span class="truncate text-[13px] transition-colors {mounted ? '' : 'text-zinc-500 group-hover:text-zinc-200'}">{busyDrive === drive.deviceNode ? "Working..." : drive.display}</span>
								</Button>
								{#if showUnmount}
									<Button
										variant="raw"
										size="none"
										title="Unmount"
										aria-label={`Unmount ${drive.display}`}
										disabled={busyDrive !== null}
										onclick={(e) => {
											e.stopPropagation();
											driveAction(e, drive, true, true);
										}}
										class="p-1 rounded-md text-zinc-500 hover:text-white hover:bg-white/10 transition-colors shrink-0 cursor-pointer disabled:opacity-40">
										{@html icons.get("unmount", "size-3.5")}
									</Button>
								{:else if !mounted}
									{@html icons.get("notMounted", "size-3.5 mr-1 shrink-0 text-zinc-500/80 group-hover:text-zinc-300 transition-colors")}
								{/if}
							</div>
							{#if rowErr}
								<ErrorBanner compact title="" error={rowErr.message} raw={rowErr.raw} onDismiss={() => (driveError = null)} class="mt-0.5 rounded-lg bg-red-500/8" />
							{/if}
							{#if isOpen}
								<div class="flex flex-col gap-0.5 mt-0.5">
									{@render treeRows(drive.path, 1)}
								</div>
							{/if}
						</div>
					{/each}
				</div>
			{/if}
		</div>

		{#if androidDevices.length > 0}
			<div class="mt-1 flex flex-col gap-0.5">
				<Button
					variant="raw"
					size="none"
					onclick={() => toggleSection("devices")}
					class="w-full px-1.5 py-1.5 rounded-lg flex items-center gap-1.5 text-zinc-300 hover:bg-white/5 hover:text-white transition-colors cursor-pointer">
					<span class="size-4 shrink-0 flex items-center justify-center text-zinc-500">
						{@html icons.get("chevronRight", `size-3 transition-transform duration-150 ${sectionsOpen.devices ? "rotate-90" : ""}`)}
					</span>
					<span class="size-4 shrink-0 flex items-center justify-center text-zinc-400">
						{@html icons.get("android", "size-3.5")}
					</span>
					<span class="font-medium truncate">Devices</span>
				</Button>

				{#if sectionsOpen.devices}
					<div class="flex flex-col gap-0.5 pl-2">
						{#each androidDevices as dev (dev.id)}
							{@const curTab = tabManager.currentTabPath || ""}
							{@const inAdb = tabManager.currentMode === "files" && Boolean(dev.adb?.path && (curTab === dev.adb.path || curTab.startsWith(`${dev.adb.path}/`)))}
							{@const inMtp = tabManager.currentMode === "files" && Boolean(dev.mtp?.path && (curTab === dev.mtp.path || curTab.startsWith(`${dev.mtp.path}/`)))}
							{@const active = inAdb || inMtp}
							{@const displayMode = inMtp ? "mtp" : inAdb ? "adb" : dev.mode}
							{@const mounted = dev.mounted}
							{@const isOpen = mounted && dev.openPath && expandedPaths.has(normalizeDirPath(dev.openPath))}
							{@const rowErr = driveError?.id === dev.id || (dev.mtp && driveError?.id === dev.mtp.id) ? driveError : null}
							<div class="flex flex-col">
								<div
									role="presentation"
									oncontextmenu={(e) => openDeviceMenu(e, "android", dev)}
									class="group relative flex items-center gap-0.5 pr-1.5 py-0.5 rounded-lg border min-w-0 {active ? 'bg-white/8 border-white/10 text-white' : 'border-transparent hover:bg-white/5 text-zinc-300 hover:text-zinc-100'} transition-colors">
									{#if active}
										<span class="pointer-events-none absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white"></span>
									{/if}
									{#if mounted && dev.openPath}
										<Button
											variant="raw"
											size="none"
											aria-label={isOpen ? `Collapse ${dev.display}` : `Expand ${dev.display}`}
											onclick={(e) => toggleTreeNode(e, dev.openPath)}
											class="size-5 shrink-0 flex items-center justify-center rounded text-zinc-500 hover:text-zinc-200 cursor-pointer">
											{@html icons.get("chevronRight", `size-3 transition-transform duration-150 ${isOpen ? "rotate-90" : ""}`)}
										</Button>
									{:else}
										<span class="size-5 shrink-0"></span>
									{/if}
									<Button
										variant="raw"
										size="none"
										title={dev.hint}
										onclick={(e) => tabManager.openSidebarItem(e, dev.openPath ? { path: dev.openPath } : { mode: "drives" }, data.user?.home || "/")}
										class="grow min-w-0 py-1 flex items-center gap-2 text-left cursor-pointer">
										<span class="size-4 shrink-0 flex items-center justify-center transition-all {mounted ? '' : 'grayscale opacity-50 group-hover:grayscale-0 group-hover:opacity-100'}">
											{@html icons.material("android", "size-4 -mt-0.5") || icons.get("android", "size-4")}
										</span>
										<span class="truncate text-[13px] transition-colors {mounted ? '' : 'text-zinc-500 group-hover:text-zinc-200'}">{busyDrive === dev.id ? "Working..." : dev.display}</span>
									</Button>
									{#if dev.mtp?.isMounted && dev.mtp.uri && !dev.mtp.uri.startsWith("kmtp://")}
										<Button
											variant="raw"
											size="none"
											title="Unmount"
											aria-label={`Unmount ${dev.display}`}
											disabled={busyDrive !== null}
											onclick={(e) => {
												e.stopPropagation();
												mtpToggle(dev.mtp);
											}}
											class="p-1 rounded-md text-zinc-500 hover:text-white hover:bg-white/10 transition-colors shrink-0 cursor-pointer disabled:opacity-40">
											{@html icons.get("unmount", "size-3.5")}
										</Button>
									{:else if mounted}
										<span class="text-[11px] uppercase tracking-wide text-zinc-500 shrink-0">{displayMode}</span>
									{:else}
										<span title={dev.hint} class="size-1.5 rounded-full border border-zinc-500/80 shrink-0 group-hover:border-zinc-300 transition-colors"></span>
									{/if}
								</div>
								{#if rowErr}
									<ErrorBanner compact title="" error={rowErr.message} raw={rowErr.raw} onDismiss={() => (driveError = null)} class="mt-0.5 rounded-lg bg-red-500/8" />
								{/if}
								{#if isOpen && dev.openPath}
									<div class="flex flex-col gap-0.5 mt-0.5">
										{@render treeRows(dev.openPath, 1)}
									</div>
								{/if}
							</div>
						{/each}
					</div>
				{/if}
			</div>
		{/if}

		<div class="mt-1 flex flex-col gap-0.5">
			<Button
				variant="raw"
				size="none"
				onclick={() => toggleSection("misc")}
				class="w-full px-1.5 py-1.5 rounded-lg flex items-center gap-1.5 text-zinc-300 hover:bg-white/5 hover:text-white transition-colors cursor-pointer">
				<span class="size-4 shrink-0 flex items-center justify-center text-zinc-500">
					{@html icons.get("chevronRight", `size-3 transition-transform duration-150 ${sectionsOpen.misc ? "rotate-90" : ""}`)}
				</span>
				<span class="size-4 shrink-0 flex items-center justify-center text-zinc-400">
					{@html icons.get("preference", "size-3.5")}
				</span>
				<span class="font-medium truncate">More</span>
			</Button>

			{#if sectionsOpen.misc}
				<div class="flex flex-col gap-0.5 pl-4">
					{#each miscList as item (item.id)}
						{@const active = tabManager.currentMode === item.id}
						<div class="relative">
							{#if active}
								<span class="pointer-events-none absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white z-10"></span>
							{/if}
							<Button
								variant="raw"
								size="none"
								onclick={(e) => tabManager.openSidebarItem(e, { mode: item.id }, data.user?.home || "/")}
								class="w-full px-2.5 py-1.5 rounded-lg border flex items-center gap-2.5 min-w-0 text-left cursor-pointer transition-colors {active ? 'bg-white/8 border-white/10 text-white' : 'border-transparent hover:bg-white/5 text-zinc-300 hover:text-zinc-100'}">
								<span class="size-4 shrink-0 flex items-center justify-center text-zinc-400">
									{@html icons.get(tabIcons[item.id], "size-4")}
								</span>
								<span class="truncate text-[13px]">{item.label}</span>
							</Button>
						</div>
					{/each}
				</div>
			{/if}
		</div>
	</div>
</div>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
	role="separator"
	aria-orientation="vertical"
	aria-label="Resize sidebar"
	aria-valuemin={MIN}
	aria-valuemax={max}
	aria-valuenow={width}
	tabindex="0"
	title="Drag to resize · Double-click to reset"
	onpointerdown={onDown}
	onpointermove={onMove}
	onpointerup={release}
	onpointercancel={release}
	ondblclick={reset}
	onkeydown={onKey}
	class="group w-2 mb-2 shrink-0 self-stretch flex items-center justify-center cursor-col-resize touch-none select-none outline-none">
	<div class="h-full w-0.5 rounded-full transition-colors duration-150 {dragging ? 'bg-zinc-400' : 'bg-transparent group-hover:bg-zinc-600/80 group-focus-visible:bg-zinc-400'}"></div>
</div>

<NtfsModal
	info={ntfsPrompt}
	busy={busyDrive !== null}
	onChoose={(mode) => {
		const drive = ntfsPrompt?.drive;
		if (drive) driveAction({}, drive, false, true, mode);
	}}
	onClose={() => (ntfsPrompt = null)} />

<UnmountBusyModal
	info={busyPrompt}
	busy={busyDrive !== null}
	onKillAll={killBlockers}
	onRetry={() => {
		const drive = busyPrompt?.drive;
		if (drive) driveAction({}, drive, true, true);
	}}
	onClose={() => (busyPrompt = null)} />

{#if hoverDrive}
	{@const usedBytes = hoverDrive.fsUsedBytes ?? hoverDrive.usedBytes ?? null}
	{@const availBytes = hoverDrive.fsAvailBytes ?? hoverDrive.availableBytes ?? null}
	{@const totalBytes = hoverDrive.sizeBytes ?? null}
	{@const rawPct = hoverDrive.fsUsePercent ?? hoverDrive.usePercent ?? (totalBytes > 0 && usedBytes != null ? (usedBytes / totalBytes) * 100 : null)}
	{@const usedPct = rawPct != null ? Number(String(rawPct).replace("%", "")) : null}
	<div
		role="tooltip"
		style:left={`${hoverDrivePos.x}px`}
		style:top={`${hoverDrivePos.y}px`}
		class="fixed z-140 w-64 px-3.5 py-3 rounded-xl bg-black/60 backdrop-blur-xl border border-white/5 shadow-2xl pointer-events-none select-none text-xs flex flex-col gap-2">
		<div class="flex items-center justify-between gap-2 min-w-0">
			<span class="text-sm font-medium text-white truncate">{hoverDrive.display}</span>
			{#if hoverDrive.fsType}
				<span class="px-1.5 py-0.5 rounded bg-white/5 text-zinc-400 uppercase shrink-0">{hoverDrive.fsType}</span>
			{/if}
		</div>
		<div class="text-zinc-400 truncate">{hoverDrive.path || "Not mounted"}</div>
		{#if hoverDrive.isMounted && (usedBytes != null || (usedPct != null && Number.isFinite(usedPct)))}
			<div class="flex flex-col gap-1.5">
				{#if usedPct != null && Number.isFinite(usedPct)}
					<div class="w-full h-1.5 rounded-full bg-white/10 overflow-hidden">
						<div class="h-full rounded-full bg-white/70" style:width={`${Math.max(0, Math.min(100, usedPct))}%`}></div>
					</div>
				{/if}
				<div class="flex items-center justify-between gap-2 text-zinc-300 tabular-nums">
					<span>{usedPct != null && Number.isFinite(usedPct) ? `${usedPct.toFixed(1).replace(/\.0$/, "")}% used` : "Used"}</span>
					<span>{hoverDrive.fsUsed || fmtDriveBytes(usedBytes)} / {hoverDrive.size || fmtDriveBytes(totalBytes)}</span>
				</div>
				<div class="flex items-center justify-between gap-2 text-zinc-400 tabular-nums">
					<span>Available</span>
					<span class="text-zinc-200">{hoverDrive.fsAvail || fmtDriveBytes(availBytes)}</span>
				</div>
			</div>
		{:else}
			<div class="flex items-center justify-between gap-2 text-zinc-400 tabular-nums">
				<span>Total size</span>
				<span class="text-zinc-200">{hoverDrive.size || fmtDriveBytes(totalBytes)}</span>
			</div>
		{/if}
		{#if hoverDrive.deviceNode}
			<div class="text-zinc-500 truncate">{hoverDrive.deviceNode}</div>
		{/if}
	</div>
{/if}

{#if placeMenu}
	{@const pItem = placeMenu}
	<div
		bind:this={placeMenuEl}
		role="menu"
		tabindex="-1"
		oncontextmenu={(e) => e.preventDefault()}
		style:left={`${placeMenuPos.x}px`}
		style:top={`${placeMenuPos.y}px`}
		class="fixed z-50 w-52 bg-zinc-950/95 backdrop-blur-md border border-white/10 rounded-xl shadow-2xl py-1.5 px-1.25 flex flex-col gap-0.5 text-xs select-none">
		<Button
			variant="menu"
			size="none"
			role="menuitem"
			onclick={(e) => {
				closePlaceMenu();
				tabManager.openSidebarItem(e, { path: pItem.path }, data.user?.home || "/");
			}}
			class="px-2.5 py-1.5">
			<span class="shrink-0 text-zinc-400">{@html icons.get("folder", "size-3.5")}</span>
			<span class="truncate">Open</span>
		</Button>
		<Button
			variant="menu"
			size="none"
			role="menuitem"
			onclick={() => {
				closePlaceMenu();
				tabManager.openInNewTab({ path: pItem.path, name: pItem.name, isDirectory: true }, pItem.path);
			}}
			class="px-2.5 py-1.5">
			<span class="shrink-0 text-zinc-400">{@html icons.get("plus", "size-3.5")}</span>
			<span class="truncate">Open in new tab</span>
		</Button>
		<Button
			variant="menu"
			size="none"
			role="menuitem"
			onclick={() => {
				closePlaceMenu();
				const detail = { path: pItem.path, name: pItem.name, isDirectory: true, isFile: false };
				if (tabManager.currentMode !== "files") {
					window.__pendingDetailsItem = detail;
					tabManager.openSidebarItem({}, { path: pItem.path }, data.user?.home || "/");
				} else {
					window.dispatchEvent(new CustomEvent("details:open", { detail }));
				}
			}}
			class="px-2.5 py-1.5">
			<span class="shrink-0 text-zinc-400">{@html icons.get("info", "size-3.5")}</span>
			<span class="truncate">Directory details</span>
		</Button>
		{#if pItem.custom}
			<div class="my-1 border-t border-white/10"></div>
			<Button
				variant="menu"
				size="none"
				role="menuitem"
				onclick={(e) => {
					closePlaceMenu();
					removePlace(e, pItem.key);
				}}
				class="px-2.5 py-1.5 text-red-400 hover:bg-red-500/15 hover:text-red-300">
				<span class="shrink-0">{@html icons.get("trash", "size-3.5")}</span>
				<span class="truncate">Remove from Places</span>
			</Button>
		{/if}
	</div>
{/if}

{#if deviceMenu}
	{@const isAndroid = deviceMenu.kind === "android"}
	{@const target = deviceMenu.item}
	{@const mtpDev = isAndroid ? target.mtp : null}
	{@const adbDev = isAndroid ? target.adb : null}
	{@const canMountToggle = isAndroid ? Boolean(mtpDev?.uri && !mtpDev.uri.startsWith("kmtp://")) : canToggleBlock(target)}
	{@const defaultPath = isAndroid ? target.openPath : target.path}
	{@const hasPath = Boolean(defaultPath)}
	<div
		bind:this={deviceMenuEl}
		role="menu"
		tabindex="-1"
		oncontextmenu={(e) => e.preventDefault()}
		style:left={`${deviceMenuPos.x}px`}
		style:top={`${deviceMenuPos.y}px`}
		class="fixed z-50 w-52 bg-zinc-950/95 backdrop-blur-md border border-white/10 rounded-xl shadow-2xl py-1.5 px-1.25 flex flex-col gap-0.5 text-xs select-none">
		{#if isAndroid}
			{#if adbDev}
				<Button
					variant="menu"
					size="none"
					role="menuitem"
					disabled={!adbDev.authorized || !adbDev.path}
					title={adbDev.authorized ? adbDev.path : `ADB ${adbDev.state} — allow USB debugging on device`}
					onclick={(e) => {
						const p = adbDev.path;
						closeDeviceMenu();
						if (p) tabManager.openSidebarItem(e, { path: p }, data.user?.home || "/");
					}}
					class="px-2.5 py-1.5">
					<span class="shrink-0 text-zinc-400">{@html icons.get("android", "size-3.5")}</span>
					<span class="truncate">{adbDev.authorized ? "Open via ADB" : `ADB (${adbDev.state})`}</span>
				</Button>
			{/if}
			{#if mtpDev}
				<Button
					variant="menu"
					size="none"
					role="menuitem"
					disabled={!mtpDev.path}
					onclick={(e) => {
						const p = mtpDev.path;
						closeDeviceMenu();
						if (p) tabManager.openSidebarItem(e, { path: p }, data.user?.home || "/");
					}}
					class="px-2.5 py-1.5">
					<span class="shrink-0 text-zinc-400">{@html icons.get("sdcard", "size-3.5")}</span>
					<span class="truncate">Open via MTP</span>
				</Button>
			{/if}
			<div class="my-1 border-t border-white/10"></div>
		{/if}
		{#if canMountToggle}
			<Button
				variant="menu"
				size="none"
				role="menuitem"
				disabled={busyDrive !== null}
				onclick={(e) => {
					const item = isAndroid ? mtpDev : target;
					closeDeviceMenu();
					if (isAndroid) mtpToggle(item);
					else driveAction(e, item, Boolean(item.isMounted), true);
				}}
				class="px-2.5 py-1.5">
				<span class="shrink-0 text-zinc-400">{@html icons.get("unmount", (isAndroid ? mtpDev?.isMounted : target.isMounted) ? "size-3.5" : "size-3.5 rotate-180")}</span>
				<span class="truncate">{(isAndroid ? mtpDev?.isMounted : target.isMounted) ? "Unmount" : "Mount"}</span>
			</Button>
		{/if}
		<Button
			variant="menu"
			size="none"
			role="menuitem"
			disabled={!hasPath}
			onclick={() => {
				closeDeviceMenu();
				if (defaultPath) tabManager.addTab(defaultPath, "files");
			}}
			class="px-2.5 py-1.5">
			<span class="shrink-0 text-zinc-400">{@html icons.get("urlLink", "size-3.5")}</span>
			<span class="truncate">Open in new tab</span>
		</Button>
		<div class="my-1 border-t border-white/10"></div>
		<Button
			variant="menu"
			size="none"
			role="menuitem"
			onclick={() => {
				const id = isAndroid ? (mtpDev?.id || adbDev?.id || target.id) : target.deviceNode;
				closeDeviceMenu();
				onOpenDriveProperties(id);
			}}
			class="px-2.5 py-1.5">
			<span class="shrink-0 text-zinc-400">{@html icons.get("info", "size-3.5")}</span>
			<span class="truncate">Properties</span>
		</Button>
	</div>
{/if}
