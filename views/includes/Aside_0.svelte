<script>
	import { onMount } from "svelte";
	import icons from "../icons/index.js";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import Button from "#lib/components/Button.svelte";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import { normalizeDirPath } from "#lib/utils/files.js";

	import { PUBLIC_APP_HOST, isTauri } from "#lib/utils/api.js";
	const { tabManager, data, miscList, tabIcons, onDrivesChanged = async () => {} } = $props();
	let busyDrive = $state(null);
	let driveError = $state("");
	async function driveAction(e, drive, unmount = false) {
		if (busyDrive) return;
		if (drive.path && !unmount) return tabManager.openSidebarItem(e, { path: drive.path }, data.user?.home || "/");
		busyDrive = drive.deviceNode;
		driveError = "";
		try {
			const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/places`, { method: "POST", headers: {"Content-Type":"application/json"}, body: JSON.stringify({action: unmount ? "unmount-block" : "mount-block", device: drive.deviceNode}) });
			const json = await res.json();
			if (!res.ok) throw new Error(json.error || "Drive operation failed");
			await onDrivesChanged();
			const mounted = json.drives?.find(d => d.deviceNode === drive.deviceNode);
			if (!unmount && mounted?.path) tabManager.openSidebarItem({}, {path: mounted.path}, data.user?.home || "/");
		} catch (err) { driveError = err.message; }
		finally { busyDrive = null; }
	}

	let dragKey = $state(null);
	let dropKey = $state(null);
	let placesEl = $state(null);
	let dragOrigin = 0;
	let dragActive = $state(false);
	let suppressClick = false;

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

	function movePlace(fromKey, toKey) {
		if (!fromKey || !toKey || fromKey === toKey) return;
		const keys = placeItems.map((item) => item.key);
		const from = keys.indexOf(fromKey);
		const to = keys.indexOf(toKey);
		if (from < 0 || to < 0) return;
		const [moved] = keys.splice(from, 1);
		keys.splice(to, 0, moved);
		appConfig.set("places", { order: keys }, { debounce: 0, bumpVersion: true });
	}

	function removePlace(e, key) {
		e.stopPropagation();
		const cur = appConfig.values.places || { order: [], custom: [] };
		const custom = (cur.custom || []).filter((item) => item.key !== key);
		const order = (cur.order || []).filter((k) => k !== key);
		appConfig.set("places", { custom, order }, { debounce: 0, bumpVersion: true });
	}

	function placePointerDown(e, key) {
		if (e.button !== 0 || e.target.closest("[data-remove-place]")) return;
		dragKey = key;
		dropKey = key;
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
			for (const row of rows) {
				const rect = row.getBoundingClientRect();
				if (ev.clientY >= rect.top && ev.clientY <= rect.bottom) {
					best = row.dataset.placeKey;
					break;
				}
			}
			dropKey = best;
		};
		const up = () => {
			window.removeEventListener("pointermove", move);
			window.removeEventListener("pointerup", up);
			window.removeEventListener("pointercancel", up);
			document.body.style.cursor = "";
			document.body.style.userSelect = "";
			if (dragActive && dragKey && dropKey && dragKey !== dropKey) {
				movePlace(dragKey, dropKey);
			}
			dragKey = null;
			dropKey = null;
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

<div use:hoverScroll style:width={`${width}px`} class="max-h-[90.5vh] flex flex-col gap-4 text-sm ml-2 mb-2 shrink-0 min-w-0">
	<Button
		variant="raw"
		size="none"
		onclick={(e) => tabManager.openSidebarItem(e, { path: data.user.home }, data.user?.home || "/")}
		class="{tabManager.currentTabPath === data.user.home && tabManager.currentMode === 'files' ? 'bg-zinc-900 rounded-full' : 'rounded-xl bg-zinc-950 hover:bg-zinc-900'} px-4 py-2 flex items-center gap-4 min-w-0 cursor-pointer">
		<span class="size-5 shrink-0">
			{@html icons.material("home", "size-5 -mt-1", true) || icons.get("home", "size-5")}
		</span>
		<span class="capitalize truncate">Home</span>
	</Button>

	<div class="flex flex-col">
		<span class="text-zinc-400 pl-1">Places</span>
		<div bind:this={placesEl} class="flex flex-col gap-1 w-full mt-2">
			{#each placeItems as item (item.key)}
				{@const active = isPlaceActive(item.path)}
				{@const isDragging = dragActive && dragKey === item.key}
				{@const isTarget = dragActive && dropKey === item.key && dragKey !== item.key}
				<div
					data-place-key={item.key}
					onpointerdown={(e) => placePointerDown(e, item.key)}
					class="group relative flex items-center {active ? 'bg-zinc-900 rounded-full' : 'bg-zinc-950 rounded-sm first:rounded-t-xl last:rounded-b-xl hover:bg-zinc-900'} {isDragging ? 'opacity-50' : ''} {isTarget ? 'ring-1 ring-white/25' : ''} transition-colors">
					<Button
						variant="raw"
						size="none"
						onclick={(e) => {
							if (suppressClick) return;
							tabManager.openSidebarItem(e, { path: item.path }, data.user?.home || "/");
						}}
						class="grow min-w-0 px-4 py-2 flex items-center gap-4 cursor-pointer">
						<div class="size-5 shrink-0">
							{@html icons.material(item.icon, "size-5 -mt-0.5", true) || icons.material(item.name, "size-5 -mt-0.5", true) || icons.get(item.icon, "size-5")}
						</div>
						<span class="{item.custom ? '' : 'capitalize'} truncate">{item.name}</span>
					</Button>
					{#if item.custom}
						<Button
							variant="raw"
							size="none"
							data-remove-place
							aria-label={`Remove ${item.name} from Places`}
							title="Remove from Places"
							onclick={(e) => removePlace(e, item.key)}
							class="mr-2 p-1 rounded-md text-zinc-500 hover:text-white hover:bg-white/10 opacity-0 group-hover:opacity-100 transition-opacity shrink-0 cursor-pointer">
							{@html icons.get("x", "size-3")}
						</Button>
					{/if}
				</div>
			{/each}
		</div>
	</div>

	<div class="flex flex-col">
		<div class="flex items-center w-full justify-between gap-2 min-w-0">
			<span class="text-zinc-400 pl-1 truncate">Devices</span>
			<Button variant="raw" size="none" onclick={(e) => tabManager.openSidebarItem(e, { mode: "drives" }, data.user?.home || "/")} class="px-2 pl-2.5 py-1 text-xs rounded-full bg-zinc-950 hover:bg-zinc-900 flex items-center gap-1 shrink-0 cursor-pointer">
				<span class="capitalize truncate">All devices</span>
				{@html icons.get("arrowTop", "size-3 rotate-45")}
			</Button>
		</div>
		<div class="flex flex-col gap-1 w-full mt-2">
			{#if driveError}<span class="text-xs text-red-400 break-words">{driveError}</span>{/if}
			{#each data.drives.filter((d) => !d.hideFromUI) as drive}
				<div class="flex items-center gap-1 min-w-0">
				<Button variant="raw" size="none" disabled={busyDrive !== null} onclick={(e) => drive.path || isTauri ? driveAction(e, drive) : tabManager.openSidebarItem(e, {mode:"drives"}, data.user?.home || "/")} class="px-4 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950 hover:bg-zinc-900 flex items-center gap-4 min-w-0 cursor-pointer">
					<span class="shrink-0">
						{@html icons.material(drive?.detectedOS === "Windows" ? "windows" : "storage", "size-5 -mt-0.5", true) || icons.get(drive?.detectedOS === "Windows" ? "windows" : "sdcard", "size-5")}
					</span>
					<span class="truncate">{busyDrive === drive.deviceNode ? "Working..." : drive.display}</span>
				</Button>
				{#if isTauri && drive.isMounted && drive.mountpoints.every(p => p.startsWith("/run/media/") || p.startsWith("/media/") || p.startsWith("/mnt/"))}<Button variant="raw" size="none" title="Unmount" disabled={busyDrive !== null} onclick={(e) => driveAction(e, drive, true)} class="shrink-0 px-2">⏏</Button>{/if}
				</div>
			{/each}
			{#each data.mtp ?? [] as dev (dev.id)}
				<Button variant="raw" size="none" onclick={(e) => tabManager.openSidebarItem(e, dev.path ? { path: dev.path } : { mode: "drives" }, data.user?.home || "/")} class="px-4 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950 hover:bg-zinc-900 flex items-center gap-4 min-w-0 cursor-pointer">
					<span class="shrink-0">
						{@html icons.material("android", "size-5 -mt-0.5") || icons.get("android", "size-5")}
					</span>
					<span class="truncate">{dev.display}</span>
				</Button>
			{/each}
		</div>
	</div>

	<div class="flex flex-col">
		<span class="text-zinc-400 pl-1">Misc</span>
		<div class="flex flex-col gap-1 w-full mt-2">
			{#each miscList as item}
				<Button
					variant="raw"
					size="none"
					onclick={(e) => tabManager.openSidebarItem(e, { mode: item.id }, data.user?.home || "/")}
					class="{tabManager.currentMode === item.id ? 'rounded-full bg-zinc-900' : 'rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950 hover:bg-zinc-900'} px-4 py-2 flex items-center gap-4 min-w-0 cursor-pointer">
					<span class="shrink-0">
						{@html icons.get(tabIcons[item.id], "size-5")}
					</span>
					<span class="truncate">{item.label}</span>
				</Button>
			{/each}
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
