<script>
	import icons from "#lib/icons";
	import { PUBLIC_APP_HOST, isTauri, tauriInvoke } from "#lib/utils/api.js";
	import { onMount, tick } from "svelte";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import Checkbox from "#lib/components/Checkbox.svelte";
	import { formatBytes, formatDate, copyText } from "#lib/utils/format.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";
	import PageHeader from "#lib/components/PageHeader.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import Tabs from "#lib/components/Tabs.svelte";
	import { tabManager } from "#lib/utils/tabs.svelte.js";
	import { appConfig } from "#lib/utils/config.svelte.js";

	const indexingEnabled = $derived(appConfig.values.general?.indexEnabled ?? true);
	const GIB = 1024 ** 3;

	const CAT_ICONS = {
		node_modules: "code",
		js_caches: "code",
		build_outputs: "code",
		user_cache: "folder",
		git_meta: "code",
		python_venvs: "code",
		rust_targets: "code",
		containers_vms: "squareStack3",
		vm_disks: "drive",
		large_files: "textFile",
		old_files: "hourglass",
		gguf: "textFile",
		archives: "archive",
		large_videos: "videoPlay",
	};

	const VALID_ICONS = new Set([
		"code",
		"folder",
		"squareStack3",
		"drive",
		"textFile",
		"hourglass",
		"archive",
		"videoPlay",
		"image",
		"music",
		"picture",
		"terminal",
		"sdcard",
		"trash",
	]);

	function getCatIcon(cat) {
		if (cat?.id && CAT_ICONS[cat.id]) return CAT_ICONS[cat.id];
		if (cat?.icon && VALID_ICONS.has(cat.icon)) return cat.icon;
		return "folder";
	}

	const pageTabs = $derived(
		isTauri
			? [
					{ value: "overview", label: "Overview" },
					{ value: "cleanup", label: "Cleanup" },
					{ value: "duplicates", label: "Duplicates" },
					{ value: "apps", label: "Apps" },
				]
			: [
					{ value: "overview", label: "Overview" },
					{ value: "cleanup", label: "Cleanup" },
				],
	);

	let dupRoot = $state("");
	let dupMinKb = $state(10);
	let dupLoading = $state(false);
	let dupError = $state("");
	let dupData = $state(null);
	let dupSelected = $state(new Set());

	async function scanDuplicates() {
		if (!isTauri || dupLoading) return;
		dupLoading = true;
		dupError = "";
		dupSelected = new Set();
		try {
			dupData = await tauriInvoke("find_duplicates", {
				root: dupRoot.trim() || null,
				minSize: Math.max(1, Number(dupMinKb) || 10) * 1024,
				maxGroups: 200,
			});
		} catch (err) {
			dupError = err?.message || "Duplicate scan failed";
		} finally {
			dupLoading = false;
		}
	}

	function toggleDupSelect(path) {
		const next = new Set(dupSelected);
		if (next.has(path)) next.delete(path);
		else next.add(path);
		dupSelected = next;
	}

	function smartSelectDuplicates(strategy) {
		if (!dupData?.groups?.length) return;
		const next = new Set();
		for (const g of dupData.groups) {
			const files = [...(g.files || [])];
			if (files.length < 2) continue;
			if (strategy === "oldest") files.sort((a, b) => (a.modifiedAt || 0) - (b.modifiedAt || 0));
			else if (strategy === "newest") files.sort((a, b) => (b.modifiedAt || 0) - (a.modifiedAt || 0));
			else files.sort((a, b) => a.path.length - b.path.length);
			for (let i = 1; i < files.length; i++) next.add(files[i].path);
		}
		dupSelected = next;
	}

	function deleteSelectedDuplicates(permanent = false) {
		if (!dupData?.groups?.length || dupSelected.size === 0) return;
		const targets = [];
		for (const g of dupData.groups) {
			for (const f of g.files || []) {
				if (dupSelected.has(f.path)) targets.push({ path: f.path, size: f.size || g.size || 0 });
			}
		}
		if (!targets.length) return;
		pendingDeleteItems = targets;
		pendingDeletePermanent = permanent;
	}

	let activeTab = $state("overview");

	let stats = $state({
		disk: {
			totalGB: 0,
			freeGB: 0,
			usedGB: 0,
			homeGB: 0,
			homeFiles: 0,
		},
		mediaCategories: [],
		devCacheCategories: [],
		diskSegments: [],
	});
	let statsError = $state("");
	let statsLoading = $state(true);
	let liveDisk = $state(null);
	let clearingAppKey = $state(null);
	let indexExists = $state(true);

	function openIndexerSettings() {
		tabManager.openSidebarItem({}, { mode: "settings" });
		tabManager.patchUi({ section: "indexing" });
	}

	async function checkIndexStatus() {
		if (!isTauri) return;
		try {
			const res = await tauriInvoke("indexer_status");
			if (res && typeof res === "object") indexExists = Boolean(res.indexExists);
		} catch {}
	}

	const isIndexMissing = $derived(
		!statsLoading &&
			(!indexExists ||
				/not found|no such file|enoent|no index|missing/i.test(statsError || "") ||
				(!MEDIA_CATEGORIES.length && !DEV_CACHE_CATEGORIES.length && !(DISK.homeGB > 0))),
	);

	async function fetchLiveDisk() {
		if (!isTauri) return;
		try {
			const res = await tauriInvoke("disk_stats");
			if (res && typeof res === "object" && res.totalBytes > 0) liveDisk = res;
		} catch {}
	}

	let sortKey = $state("bytes");
	let sortDir = $state(-1);

	const DISK = $derived(stats.disk);
	const MEDIA_CATEGORIES = $derived(stats.mediaCategories);
	const DEV_CACHE_CATEGORIES = $derived(stats.devCacheCategories);
	const devCacheTotalBytes = $derived(DEV_CACHE_CATEGORIES.reduce((sum, item) => sum + (Number(item.bytes) || 0), 0));
	const mediaTotalBytes = $derived(MEDIA_CATEGORIES.reduce((sum, item) => sum + (Number(item.bytes) || 0), 0));
	const diskSegments = $derived(stats.diskSegments);

	const sortedDevCache = $derived(
		[...DEV_CACHE_CATEGORIES].sort((a, b) => {
			const valA = sortKey === "category" ? a.category.toLowerCase() : a[sortKey];
			const valB = sortKey === "category" ? b.category.toLowerCase() : b[sortKey];
			if (valA < valB) return -1 * sortDir;
			if (valA > valB) return 1 * sortDir;
			return 0;
		}),
	);

	function toggleSort(key) {
		if (sortKey === key) sortDir *= -1;
		else {
			sortKey = key;
			sortDir = key === "category" ? 1 : -1;
		}
	}

	let categories = $state([]);
	let selectedCategoryId = $state("node_modules");
	let items = $state([]);

	let loadingCategories = $state(true);
	let loadingItems = $state(false);
	let errorMsg = $state("");

	let searchQuery = $state("");
	let sortBy = $state("size");
	let sortDesc = $state(true);
	let selectedPaths = $state(new Set());

	let pendingDeleteItems = $state([]);
	let pendingDeletePermanent = $state(false);
	let deleting = $state(false);
	let deleteConfirmBtnEl = $state(null);
	let deleteCancelBtnEl = $state(null);

	$effect(() => {
		if (pendingDeleteItems.length === 0) return;
		tick().then(() => deleteConfirmBtnEl?.focus());
		const onKey = (e) => {
			if (e.key === "Enter" && document.activeElement !== deleteCancelBtnEl && !deleting) {
				e.preventDefault();
				confirmDelete();
			}
		};
		window.addEventListener("keydown", onKey);
		return () => window.removeEventListener("keydown", onKey);
	});
	let shiftHeld = $state(false);
	let hoveredDeletePath = $state(null);

	const activeCategory = $derived(categories.find((c) => c.id === selectedCategoryId) ?? null);

	const groupedCategories = $derived.by(() => {
		const groups = { Developer: [], Virtualization: [], Files: [] };
		for (const cat of categories) {
			if (!groups[cat.group]) groups[cat.group] = [];
			groups[cat.group].push(cat);
		}
		return Object.entries(groups).filter(([, list]) => list.length > 0);
	});

	const filteredItems = $derived.by(() => {
		const q = searchQuery.trim().toLowerCase();
		let list = q ? items.filter((item) => item.name.toLowerCase().includes(q) || item.path.toLowerCase().includes(q)) : [...items];

		list.sort((a, b) => {
			let cmp = 0;
			if (sortBy === "size") cmp = a.size - b.size;
			else if (sortBy === "mtimeMs") cmp = a.mtimeMs - b.mtimeMs;
			else cmp = a.name.localeCompare(b.name);
			return sortDesc ? -cmp : cmp;
		});

		return list;
	});

	const selectedItems = $derived(items.filter((i) => selectedPaths.has(i.path)));
	const selectedTotalBytes = $derived(selectedItems.reduce((sum, i) => sum + i.size, 0));
	const pendingDeleteTotalBytes = $derived(pendingDeleteItems.reduce((sum, i) => sum + i.size, 0));
	const allVisibleSelected = $derived(filteredItems.length > 0 && filteredItems.every((i) => selectedPaths.has(i.path)));

	let installedApps = $state([]);
	let appsLoading = $state(false);
	let appsError = $state("");
	let appSearch = $state("");
	let appSourceFilter = $state("all");
	let appExplicitOnly = $state(true);
	let appSortKey = $state("totalBytes");
	let appSortDir = $state(-1);
	let expandedAppId = $state(null);

	const appSources = $derived.by(() => {
		const set = new Set();
		for (const a of installedApps) {
			if (a.source) set.add(a.source);
		}
		return ["all", ...Array.from(set).sort()];
	});

	const filteredApps = $derived.by(() => {
		const q = appSearch.trim().toLowerCase();
		const list = installedApps.filter((a) => {
			if (appSourceFilter !== "all" && a.source !== appSourceFilter) return false;
			if (appExplicitOnly && (a.source === "pacman" || a.source === "yay" || a.source === "paru" || a.source === "aur") && !a.explicit) return false;
			if (q) {
				const hay = `${a.name || ""} ${a.pkgName || ""} ${a.repo || ""} ${a.description || ""} ${a.publisher || ""}`.toLowerCase();
				if (!hay.includes(q)) return false;
			}
			return true;
		});
		list.sort((a, b) => {
			if (appSortKey === "name" || appSortKey === "source" || appSortKey === "repo") {
				const va = String(a[appSortKey] || "").toLowerCase();
				const vb = String(b[appSortKey] || "").toLowerCase();
				return va.localeCompare(vb) * appSortDir;
			}
			const na = Number(a[appSortKey]) || 0;
			const nb = Number(b[appSortKey]) || 0;
			if (na !== nb) return (na - nb) * appSortDir;
			return String(a.name || "").localeCompare(String(b.name || ""));
		});
		return list;
	});

	const filteredAppsBytes = $derived(filteredApps.reduce((sum, a) => sum + (Number(a.totalBytes) || 0), 0));

	function toggleAppSort(key) {
		if (appSortKey === key) appSortDir *= -1;
		else {
			appSortKey = key;
			appSortDir = key === "name" || key === "source" || key === "repo" ? 1 : -1;
		}
	}

	async function fetchStats(refresh = false) {
		fetchLiveDisk();
		checkIndexStatus();
		statsLoading = true;
		statsError = "";
		try {
			if (isTauri) {
				stats = await tauriInvoke("stats_get", { refresh });
			} else {
				const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/stats${refresh ? "?refresh=1" : ""}`);
				if (!response.ok) throw new Error(`Stats request failed (${response.status})`);
				stats = await response.json();
			}
		} catch (error) {
			statsError = error.message;
		} finally {
			statsLoading = false;
		}
	}

	async function copyPkgName(e, pkgName) {
		e.stopPropagation();
		if (!pkgName) return;
		const ok = await copyText(pkgName);
		showAlert(ok ? `Copied "${pkgName}"` : "Failed to copy package name", 2200);
	}

	async function clearAppStorage(e, app, kind) {
		e.stopPropagation();
		const key = `${app.id}:${kind}`;
		if (clearingAppKey) return;
		clearingAppKey = key;
		try {
			const res = await tauriInvoke("app_clear_data", { id: app.id, kind });
			const freed = Number(res?.freedBytes) || 0;
			const count = res?.cleared?.length ?? 0;
			if (count > 0) {
				installedApps = installedApps.map((a) => {
					if (a.id !== app.id) return a;
					const nextCache = kind === "cache" ? 0 : a.cacheBytes || 0;
					const nextData = kind === "data" ? 0 : a.dataBytes || 0;
					const nextTotal = (a.installBytes || 0) + nextData + nextCache;
					return {
						...a,
						cacheBytes: nextCache,
						dataBytes: nextData,
						cachePaths: kind === "cache" ? [] : a.cachePaths,
						dataPaths: kind === "data" ? [] : a.dataPaths,
						totalBytes: nextTotal,
					};
				});
				showAlert(`Cleared ${app.name} ${kind} (${formatBytes(freed)})`, 3000);
			} else {
				showAlert(`No ${kind} folders found to clear for ${app.name}`, 2500);
			}
		} catch (err) {
			showAlert(err.message || `Failed to clear ${kind}`, 3500);
		} finally {
			clearingAppKey = null;
		}
	}

	async function fetchApps(refresh = false) {
		if (!isTauri) return;
		appsLoading = true;
		appsError = "";
		try {
			const res = await tauriInvoke("apps_storage_usage", { refresh });
			installedApps = Array.isArray(res?.apps) ? res.apps : [];
		} catch (err) {
			appsError = err.message;
		} finally {
			appsLoading = false;
		}
	}

	async function fetchCategories(refresh = false) {
		loadingCategories = true;
		errorMsg = "";
		try {
			let data;
			if (isTauri) {
				data = await tauriInvoke("manage_categories", { refresh });
			} else {
				const url = `${PUBLIC_APP_HOST}/api/v1/manage/categories${refresh ? "?refresh=1" : ""}`;
				const res = await fetch(url);
				if (!res.ok) throw new Error(`Categories request failed (${res.status})`);
				data = await res.json();
			}
			categories = data.categories ?? [];
			if (categories.length > 0 && !categories.some((c) => c.id === selectedCategoryId)) {
				selectedCategoryId = categories[0].id;
			}
		} catch (err) {
			errorMsg = err.message;
		} finally {
			loadingCategories = false;
		}
	}

	async function fetchItems(categoryId, refresh = false) {
		if (!categoryId) return;
		loadingItems = true;
		errorMsg = "";
		selectedPaths = new Set();
		try {
			let data;
			if (isTauri) {
				data = await tauriInvoke("manage_items", { category: categoryId });
			} else {
				const url = `${PUBLIC_APP_HOST}/api/v1/manage/items?category=${encodeURIComponent(categoryId)}${refresh ? "&refresh=1" : ""}`;
				const res = await fetch(url);
				if (!res.ok) throw new Error(`Items request failed (${res.status})`);
				data = await res.json();
			}
			items = data.items ?? [];
		} catch (err) {
			errorMsg = err.message;
			items = [];
		} finally {
			loadingItems = false;
		}
	}

	function selectCategory(id) {
		if (id === selectedCategoryId) return;
		selectedCategoryId = id;
		searchQuery = "";
		fetchItems(id);
	}

	function toggleManageSort(field) {
		if (sortBy === field) {
			sortDesc = !sortDesc;
		} else {
			sortBy = field;
			sortDesc = field !== "name";
		}
	}

	function toggleSelect(itemPath) {
		const next = new Set(selectedPaths);
		if (next.has(itemPath)) next.delete(itemPath);
		else next.add(itemPath);
		selectedPaths = next;
	}

	function toggleSelectAll() {
		if (allVisibleSelected) {
			selectedPaths = new Set();
		} else {
			selectedPaths = new Set(filteredItems.map((i) => i.path));
		}
	}

	function requestDelete(targetItems, event) {
		if (!targetItems || targetItems.length === 0) return;
		pendingDeletePermanent = Boolean(event?.shiftKey || shiftHeld);
		pendingDeleteItems = targetItems;
	}

	async function confirmDelete() {
		if (pendingDeleteItems.length === 0 || deleting) return;
		deleting = true;
		errorMsg = "";
		const permanent = pendingDeletePermanent;
		try {
			const pathsToDelete = pendingDeleteItems.map((i) => i.path);
			let result;
			if (isTauri) {
				result = await tauriInvoke("manage_delete", { paths: pathsToDelete, permanent });
			} else {
				const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/manage/delete`, {
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify({ paths: pathsToDelete, permanent }),
				});
				if (!res.ok) throw new Error(`Delete failed (${res.status})`);
				result = await res.json();
			}

			const deletedSet = new Set(result.deleted ?? []);
			const freedBytes = items.filter((i) => deletedSet.has(i.path)).reduce((sum, i) => sum + i.size, 0);

			items = items.filter((i) => !deletedSet.has(i.path));
			if (dupData?.groups?.length) {
				const groups = dupData.groups
					.map((g) => {
						const files = g.files.filter((f) => !deletedSet.has(f.path));
						return { ...g, files, wastedBytes: files.length > 1 ? g.size * (files.length - 1) : 0 };
					})
					.filter((g) => g.files.length > 1);
				dupData = {
					...dupData,
					groups,
					totalGroups: groups.length,
					totalWastedBytes: groups.reduce((s, g) => s + g.wastedBytes, 0),
				};
				const nextDup = new Set(dupSelected);
				for (const p of deletedSet) nextDup.delete(p);
				dupSelected = nextDup;
			}

			const nextSelected = new Set(selectedPaths);
			for (const p of deletedSet) nextSelected.delete(p);
			selectedPaths = nextSelected;

			categories = categories.map((c) => {
				if (c.id !== selectedCategoryId) return c;
				const nextBytes = Math.max(0, (c.totalBytes ?? c.size ?? 0) - freedBytes);
				return {
					...c,
					count: Math.max(0, (c.count ?? 0) - deletedSet.size),
					size: nextBytes,
					totalSize: nextBytes,
					totalBytes: nextBytes,
					sizeLabel: formatBytes(nextBytes),
				};
			});

			if (result.failed?.length > 0) {
				errorMsg = `Failed to delete ${result.failed.length} item(s).`;
			}
		} catch (err) {
			errorMsg = err.message;
		} finally {
			deleting = false;
			pendingDeleteItems = [];
			pendingDeletePermanent = false;
		}
	}

	function handleRefresh() {
		if (activeTab === "apps") {
			fetchApps(true);
		} else if (activeTab === "cleanup") {
			fetchCategories(true).then(() => fetchItems(selectedCategoryId, true));
		} else {
			fetchStats(true);
		}
	}

	onMount(() => {
		const onKey = (e) => {
			if (e.key === "Shift") shiftHeld = e.type === "keydown";
		};
		const onBlur = () => {
			shiftHeld = false;
			hoveredDeletePath = null;
		};
		window.addEventListener("keydown", onKey);
		window.addEventListener("keyup", onKey);
		window.addEventListener("blur", onBlur);

		fetchStats();
		fetchApps(false);
		fetchCategories().then(() => {
			if (selectedCategoryId) fetchItems(selectedCategoryId);
		});

		return () => {
			window.removeEventListener("keydown", onKey);
			window.removeEventListener("keyup", onKey);
			window.removeEventListener("blur", onBlur);
		};
	});
</script>

<main class="grow flex flex-col gap-1 pb-2 pr-2 min-w-0 select-none overflow-hidden">
	{#if !indexingEnabled}
		<div class="shrink-0 px-4 py-3 rounded-xl bg-amber-500/10 border border-amber-500/15 flex items-center justify-between gap-3 text-xs">
			<div class="flex items-center gap-2.5 min-w-0">
				<span class="text-amber-400 shrink-0">{@html icons.get("caution", "size-4")}</span>
				<div class="min-w-0">
					<span class="font-medium text-amber-100">File indexing is turned off.</span>
					<span class="text-amber-100/70 ml-1">Enable indexing in Settings → Indexing to keep storage analytics up to date.</span>
				</div>
			</div>
			<Button variant="pill" size="xs" onclick={openIndexerSettings} class="shrink-0 border border-white/10">Open Indexing</Button>
		</div>
	{/if}

	<PageHeader class="p-1 px-4" title="Storage Analytics" badge="/home" error={statsError ? `Storage stats unavailable: ${statsError}` : errorMsg}>
		<div class="flex items-center gap-3">
			<Tabs items={pageTabs} bind:value={activeTab} class="scale-80 origin-right" />
			<Button variant="icon" size="none" onclick={handleRefresh} title="Refresh current tab" class="p-2 rounded-full bg-white/5">
				{@html icons.get("rotate", "size-4")}
			</Button>
		</div>
	</PageHeader>

	{#if activeTab === "overview"}
		<div use:hoverScroll pr="4" class="grow bg-zinc-950/50 rounded-sm overflow-auto p-4 flex flex-col gap-6 min-w-0 min-h-0">
			{#if statsLoading && !MEDIA_CATEGORIES.length && !DEV_CACHE_CATEGORIES.length}
				<div class="w-full flex flex-col gap-3 shrink-0">
					<div class="w-full h-3 rounded-full bg-white/5 animate-pulse"></div>
					<div class="flex items-center gap-4">
						{#each Array(4) as _}
							<div class="h-3 w-24 rounded-full bg-white/5 animate-pulse"></div>
						{/each}
					</div>
				</div>
				<div class="flex flex-col gap-3 shrink-0">
					<div class="h-3 w-40 rounded-full bg-white/5 animate-pulse"></div>
					<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1 rounded-2xl overflow-hidden">
						{#each Array(6) as _}
							<div class="h-14 rounded-sm bg-white/5 animate-pulse"></div>
						{/each}
					</div>
				</div>
				<div class="flex flex-col gap-2 shrink-0">
					<div class="h-3 w-44 rounded-full bg-white/5 animate-pulse"></div>
					{#each Array(7) as _}
						<div class="h-10 rounded-xl bg-white/5 animate-pulse"></div>
					{/each}
				</div>
			{:else if isIndexMissing}
				<div class="m-auto max-w-md w-full rounded-2xl bg-white/3 border border-white/5 p-6 flex flex-col items-center text-center gap-4">
					<span class="size-12 rounded-full bg-white/5 border border-white/5 flex items-center justify-center text-zinc-300">
						{@html icons.get("search", "size-5")}
					</span>
					<div class="flex flex-col gap-1.5">
						<h3 class="text-sm font-medium text-zinc-100">No file index cache found</h3>
						<p class="text-xs text-zinc-400 leading-relaxed">
							Build a local file index in Settings → Indexing to view storage breakdowns, developer caches, and cleanup suggestions.
						</p>
					</div>
					<div class="flex items-center gap-2">
						<Button variant="pill-primary" size="sm" onclick={openIndexerSettings} class="border border-white/15 inline-flex items-center gap-1.5">
							<span>Open Indexing Settings</span>
							{@html icons.get("arrowTop", "size-3.5 rotate-45")}
						</Button>
						<Button variant="pill" size="sm" onclick={handleRefresh} class="border border-white/10">Retry</Button>
					</div>
				</div>
			{:else}
			<div class="w-full flex flex-col gap-3 shrink-0">
				<div class="w-full h-3 rounded-full bg-white/5 overflow-hidden flex gap-0.5 p-0.5">
					{#each diskSegments as seg}
						<div title={`${seg.label}: ${formatBytes(seg.gb * GIB)}`} style:width={`${DISK.totalGB > 0 ? (seg.gb / DISK.totalGB) * 100 : 0}%`} class="h-full first:rounded-l-full last:rounded-r-full {seg.color} transition-all"></div>
					{/each}
				</div>

				<div class="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-xs text-zinc-400">
					{#each diskSegments as seg}
						<div class="flex items-center gap-1.5">
							<span class="size-2 rounded-full {seg.color}"></span>
							<span>{seg.label}</span>
							<span class="text-zinc-500 tabular-nums">{formatBytes(seg.gb * GIB, 1)}</span>
						</div>
					{/each}
					<div class="flex items-center gap-1.5 ml-auto">
						<span class="size-2 rounded-full bg-white/10 border border-white/20"></span>
						<span>Free</span>
						<span class="text-zinc-300 tabular-nums">{formatBytes(DISK.freeGB * GIB)}</span>
					</div>
				</div>
			</div>

			<div class="flex flex-col gap-3 shrink-0">
				<div class="flex items-center justify-between px-1">
					<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">Media & Personal Files</span>
					<span class="text-xs text-zinc-500 tabular-nums">{formatBytes(mediaTotalBytes)} · {(((mediaTotalBytes / GIB) / (DISK.homeGB || 1)) * 100).toFixed(1)}% of /home</span>
				</div>

				<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1 rounded-2xl overflow-hidden">
					{#each MEDIA_CATEGORIES as item (item.id)}
						<Button variant="raw" size="none" class="flex items-center gap-4 px-4 py-2.5 rounded-sm bg-white/3 hover:bg-white/10 transition-colors text-left cursor-pointer">
							<span class="text-zinc-300 shrink-0">
								{@html icons.get(item.icon || "folder", "size-5")}
							</span>
							<div class="flex flex-col min-w-0">
								<span class="text-sm text-zinc-100 truncate">{item.label}</span>
								<div class="flex items-center gap-2">
									<span class="text-xs text-zinc-400 tabular-nums">{formatBytes(item.bytes || 0)}</span>
									<div class="size-1 bg-zinc-600 rounded-full"></div>
									<span class="text-xs text-zinc-400 tabular-nums">{item.files.toLocaleString("en-US")} files</span>
									<div class="size-1 bg-zinc-600 rounded-full"></div>
									<span class="text-xs text-zinc-400 tabular-nums">{item.dirs.toLocaleString("en-US")} dirs</span>
								</div>
							</div>
						</Button>
					{/each}
				</div>
			</div>

			<div class="flex flex-col gap-2.5 shrink-0">
				<div class="flex items-center justify-between px-1">
					<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">Caches & Developer Data</span>
					<span class="text-xs text-zinc-500 tabular-nums">{formatBytes(devCacheTotalBytes)} · {(((devCacheTotalBytes / GIB) / (DISK.homeGB || 1)) * 100).toFixed(1)}% of /home</span>
				</div>

				<table class="w-full text-left border-collapse text-sm">
					<thead class="sticky -top-4 z-10 bg-zinc-900/50 backdrop-blur-md text-xs tracking-wider text-zinc-400">
						<tr>
							<th class="py-2.5 pl-4 pr-2 font-medium w-2/5">
								<Button variant="raw" size="none" onclick={() => toggleSort("category")} class="hover:text-white cursor-pointer">
									Category {sortKey === "category" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
							<th class="py-2.5 px-3 font-medium">
								<Button variant="raw" size="none" onclick={() => toggleSort("bytes")} class="hover:text-white cursor-pointer">
									Size {sortKey === "bytes" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
							<th class="py-2.5 px-3 font-medium hidden sm:table-cell w-44">
								<Button variant="raw" size="none" onclick={() => toggleSort("pct")} class="hover:text-white cursor-pointer">
									% of /home {sortKey === "pct" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
							<th class="py-2.5 px-3 font-medium text-right hidden md:table-cell">
								<Button variant="raw" size="none" onclick={() => toggleSort("files")} class="hover:text-white cursor-pointer">
									Files {sortKey === "files" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
							<th class="py-2.5 pl-3 pr-4 font-medium text-right hidden lg:table-cell">
								<Button variant="raw" size="none" onclick={() => toggleSort("dirs")} class="hover:text-white cursor-pointer">
									Dirs {sortKey === "dirs" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
						</tr>
					</thead>
					<tbody class="divide-y divide-white/5">
						{#each sortedDevCache as row (row.category)}
							<tr class="hover:bg-white/5 transition-colors text-zinc-300">
								<td class="py-2.5 pl-4 pr-2 max-w-0">
									<div class="flex items-center gap-2.5 min-w-0">
										<span class="shrink-0 text-zinc-400">{@html icons.get("folder", "size-4")}</span>
										<span class="truncate text-zinc-200">{row.category}</span>
									</div>
								</td>
								<td class="py-2.5 px-3 text-xs text-zinc-200 whitespace-nowrap tabular-nums">
									{formatBytes(row.bytes || 0)}
								</td>
								<td class="py-2.5 px-3 hidden sm:table-cell">
									<div class="flex items-center gap-2.5">
										<div class="grow h-1.5 rounded-full bg-white/5 overflow-hidden">
											<div class="h-full rounded-full bg-white/40" style:width={`${Math.min(100, row.pct * 4)}%`}></div>
										</div>
										<span class="text-xs text-zinc-400 tabular-nums w-10 text-right">{row.pct.toFixed(1)}%</span>
									</div>
								</td>
								<td class="py-2.5 px-3 text-xs text-zinc-400 text-right whitespace-nowrap tabular-nums hidden md:table-cell">
									{row.files.toLocaleString("en-IN")}
								</td>
								<td class="py-2.5 pl-3 pr-4 text-xs text-zinc-500 text-right whitespace-nowrap tabular-nums hidden lg:table-cell">
									{row.dirs.toLocaleString("en-IN")}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
			{/if}
		</div>
	{:else if activeTab === "cleanup"}
		<div class="grow bg-zinc-950/50 rounded-sm overflow-hidden p-3 flex gap-1 min-w-0 min-h-0">
			<aside use:hoverScroll pr="2" class="w-72 shrink-0 bg-white/3 rounded-2xl p-3 flex flex-col gap-5 overflow-y-auto">
				{#if loadingCategories}
					<div class="flex flex-col gap-1">
						{#each Array(8) as _}
							<div class="h-10 shrink-0 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950 animate-pulse"></div>
						{/each}
					</div>
				{:else}
					{#each groupedCategories as [groupName, groupList]}
						<div class="flex flex-col text-sm">
							<span class="text-zinc-400 pl-1 text-xs uppercase tracking-wider">{groupName}</span>
							<div class="flex flex-col gap-1 w-full mt-2">
								{#each groupList as cat}
									{@const active = cat.id === selectedCategoryId}
									<Button variant="raw" size="none" onclick={() => selectCategory(cat.id)} class="px-3.5 py-2 flex items-center justify-between gap-2 transition cursor-pointer {active ? 'bg-zinc-900 rounded-full text-white' : 'hover:bg-zinc-900 text-zinc-300 rounded-xl'}">
										<div class="flex items-center gap-3 min-w-0">
											<div class="size-4 shrink-0 {active ? 'text-white' : 'text-zinc-400'}">
												{@html icons.get(getCatIcon(cat), "size-4")}
											</div>
											<span class="truncate text-sm">{cat.label}</span>
										</div>
										<span class="text-xs shrink-0 text-zinc-400 tabular-nums">
											{formatBytes(cat.totalBytes ?? cat.size ?? 0)}
										</span>
									</Button>
								{/each}
							</div>
						</div>
					{/each}
				{/if}
			</aside>

			<section class="relative bg-white/3 rounded-2xl flex flex-col min-w-0 w-full overflow-hidden">
				<div class="w-full p-4 border-b border-white/5 flex items-start justify-between gap-3 shrink-0">
					<div class="min-w-0">
						<h3 class="text-sm font-medium text-white flex items-center gap-2">
							{#if activeCategory}
								<span class="text-zinc-400">{@html icons.get(getCatIcon(activeCategory), "size-4")}</span>
							{/if}
							<span>{activeCategory?.label ?? "Select a category"}</span>
						</h3>
						{#if activeCategory?.description}
							<p class="text-xs text-zinc-400 mt-0.5">{activeCategory.description}</p>
						{/if}
						{#if activeCategory}
							<div class="flex items-center gap-1.5 mt-1 text-xs text-zinc-400 tabular-nums">
								<span>{(activeCategory.count ?? 0).toLocaleString()} items</span>
								<span>·</span>
								<span>{formatBytes(activeCategory.totalBytes ?? activeCategory.size ?? 0)}</span>
								<span class="text-zinc-600 ml-1">· Hold Shift + Delete to remove permanently</span>
							</div>
						{/if}
					</div>

					<div class="flex flex-col items-end w-fit shrink-0 gap-2.5">
						<input type="text" bind:value={searchQuery} placeholder="Filter by name or path..." class="w-60 bg-white/5 border border-white/10 rounded-full px-4 py-1.5 text-xs text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/30" />

						<div class="flex items-center gap-1 text-xs min-w-fit">
							<Button
								variant="raw"
								size="none"
								onclick={toggleSelectAll}
								disabled={filteredItems.length === 0}
								class="px-3 py-1 shrink-0 rounded-full {allVisibleSelected ? 'bg-white/10 text-zinc-200' : 'hover:bg-white/10 hover:text-zinc-300 text-zinc-400'} disabled:opacity-40 transition cursor-pointer">
								{allVisibleSelected ? "Unselect All" : "Select All"}
							</Button>
							<span class="text-zinc-600 px-1">|</span>
							<Button variant="raw" size="none" onclick={() => toggleManageSort("size")} class="px-3 py-1 flex items-center gap-1 rounded-full transition cursor-pointer {sortBy === 'size' ? 'bg-white/10 text-zinc-200 pr-2' : 'text-zinc-400 hover:bg-white/5'}">
								<span>Size</span>
								{@html icons.get("arrowTop", "size-3 shrink-0 " + (sortBy === "size" ? (sortDesc ? "rotate-180" : "") : "hidden"))}
							</Button>
							<Button variant="raw" size="none" onclick={() => toggleManageSort("mtimeMs")} class="px-3 py-1 flex items-center gap-1 rounded-full transition cursor-pointer {sortBy === 'mtimeMs' ? 'bg-white/10 text-zinc-200 pr-2' : 'text-zinc-400 hover:bg-white/5'}">
								<span>Modified</span>
								{@html icons.get("arrowTop", "size-3 shrink-0 " + (sortBy === "mtimeMs" ? (sortDesc ? "rotate-180" : "") : "hidden"))}
							</Button>
							<Button variant="raw" size="none" onclick={() => toggleManageSort("name")} class="px-3 py-1 flex items-center gap-1 rounded-full transition cursor-pointer {sortBy === 'name' ? 'bg-white/10 text-zinc-200 pr-2' : 'text-zinc-400 hover:bg-white/5'}">
								<span>Name</span>
								{@html icons.get("arrowTop", "size-3 shrink-0 " + (sortBy === "name" ? (sortDesc ? "rotate-180" : "") : "hidden"))}
							</Button>
						</div>
					</div>
				</div>

				<div class="relative grow overflow-y-auto p-2 pb-16 flex flex-col gap-1">
					{#if loadingItems}
						{#each Array(8) as _}
							<div class="h-12 shrink-0 rounded-xl bg-white/5 animate-pulse"></div>
						{/each}
					{:else if filteredItems.length === 0}
						<div class="grow flex flex-col items-center justify-center text-zinc-500 text-xs py-12">
							<p>No matching items found.</p>
						</div>
					{:else}
						{#each filteredItems as item (item.path)}
							{@const isSelected = selectedPaths.has(item.path)}
							{@const showPerm = shiftHeld && hoveredDeletePath === item.path}
							<div class="group relative shrink-0 overflow-hidden rounded-xl border transition {isSelected ? 'bg-white/10 border-white/5' : 'border-transparent hover:bg-white/5'}">
								<div class="relative px-3 py-2.5 flex items-center justify-between gap-3">
									<div class="flex items-center gap-3 min-w-0">
										<Checkbox checked={isSelected} onchange={() => toggleSelect(item.path)} class="size-3.5 shrink-0 rounded-xl" />
										<div class="min-w-0">
											<div class="flex items-center">
												<span class="text-sm text-zinc-200 truncate">{item.name}</span>
											</div>
											<div class="text-xs mt-0.5 text-zinc-500 truncate" title={item.path}>
												{item.parent}
											</div>
										</div>
									</div>

									<div class="flex items-center gap-2 shrink-0">
										{#if (item.isDir || item.isDirectory) && item.files}
											<span class="text-xs text-zinc-500 hidden sm:inline mr-1 tabular-nums">
												{item.files.toLocaleString()} files
											</span>
										{/if}
										<span class="text-xs text-zinc-500 hidden md:inline mr-1">
											{formatDate(item.mtimeMs)}
										</span>
										<span class="text-xs text-zinc-200 w-24 text-right mr-1 tabular-nums">
											{formatBytes(item.size)}
										</span>
										<Button
											variant="danger"
											size="none"
											onmouseenter={() => (hoveredDeletePath = item.path)}
											onmouseleave={() => { if (hoveredDeletePath === item.path) hoveredDeletePath = null; }}
											onclick={(e) => requestDelete([item], e)}
											title="Move to Trash (Shift+Click to delete permanently)"
											class="text-xs px-2.5 py-1 rounded-md whitespace-nowrap">
											{showPerm ? "Delete permanently" : "Delete"}
										</Button>
										<Button variant="default" size="none" onclick={() => tabManager.openInNewTab(item, item?.parent)} title="Open in new tab" class="text-xs px-2 py-1 rounded-md bg-zinc-500/10 hover:bg-zinc-500/25 text-zinc-400 hover:text-zinc-300">
											{@html icons.get("arrowTop", "size-4 rotate-45")}
										</Button>
									</div>
								</div>
							</div>
						{/each}
					{/if}
				</div>

				{#if selectedPaths.size > 0}
					<div class="absolute bottom-3 left-1/2 -translate-x-1/2 z-40 max-w-md w-full px-3">
						<div class="bg-black/60 border border-white/10 w-full backdrop-blur-md rounded-xl px-3 py-2 flex items-center justify-between gap-2 shadow-xl">
							<span class="text-xs text-zinc-300 truncate tabular-nums">
								{selectedPaths.size} selected ({formatBytes(selectedTotalBytes)})
							</span>
							<div class="flex items-center gap-1.5 shrink-0">
								<Button variant="default" size="xs" onclick={() => (selectedPaths = new Set())}>Clear</Button>
								<Button
									variant="danger"
									size="xs"
									onmouseenter={() => (hoveredDeletePath = "__bulk__")}
									onmouseleave={() => { if (hoveredDeletePath === "__bulk__") hoveredDeletePath = null; }}
									onclick={(e) => requestDelete(selectedItems, e)}
									title="Move selected to Trash (Shift+Click to delete permanently)"
									class="px-3 border border-red-500/30 whitespace-nowrap">
									{shiftHeld && hoveredDeletePath === "__bulk__" ? "Delete permanently" : "Move to Trash"}
								</Button>
							</div>
						</div>
					</div>
				{/if}
			</section>
		</div>
	{:else if activeTab === "duplicates" && isTauri}
		<div use:hoverScroll class="grow min-h-0 flex flex-col gap-3 bg-zinc-950/50 rounded-sm p-4">
			<div class="flex flex-wrap items-center justify-between gap-2">
				<div class="flex flex-wrap items-center gap-2 grow min-w-0">
					<input
						type="text"
						bind:value={dupRoot}
						placeholder="Folder to scan (default: home)"
						class="grow max-w-sm px-3 py-1.5 rounded-full bg-white/5 text-xs text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10" />
					<div class="flex items-center gap-1 text-xs text-zinc-400">
						<span>Min KB</span>
						<input type="number" min="1" bind:value={dupMinKb} class="w-16 px-2.5 py-1.5 rounded-full bg-white/5 text-zinc-100 outline-none focus:bg-white/10 tabular-nums" />
					</div>
					<Button variant="primary" size="xs" disabled={dupLoading} onclick={scanDuplicates}>
						{dupLoading ? "Scanning…" : "Scan duplicates"}
					</Button>
				</div>
				{#if dupData?.groups?.length}
					<div class="flex items-center gap-1.5 flex-wrap text-xs">
						<Button variant="ghost" size="xs" onclick={() => smartSelectDuplicates("oldest")}>Keep oldest</Button>
						<Button variant="ghost" size="xs" onclick={() => smartSelectDuplicates("newest")}>Keep newest</Button>
						<Button variant="ghost" size="xs" onclick={() => smartSelectDuplicates("shortest")}>Keep shortest</Button>
						<Button
							variant={shiftHeld ? "danger" : "default"}
							size="xs"
							disabled={dupSelected.size === 0}
							onclick={(e) => deleteSelectedDuplicates(e.shiftKey)}>
							{shiftHeld ? `Delete ${dupSelected.size} forever` : `Trash ${dupSelected.size}`}
						</Button>
					</div>
				{/if}
			</div>

			{#if dupError}
				<div class="px-3.5 py-2 rounded-xl bg-rose-500/12 border border-rose-500/20 text-xs text-rose-200">{dupError}</div>
			{/if}

			{#if dupLoading}
				<div class="flex flex-col gap-1">
					{#each Array(5) as _, i (i)}
						<div class="h-16 rounded-xl bg-white/3 animate-pulse"></div>
					{/each}
				</div>
			{:else if !dupData}
				<div class="grow flex flex-col items-center justify-center gap-2 py-14 text-center text-zinc-500 text-xs">
					<span class="size-10 rounded-full bg-white/5 flex items-center justify-center">{@html icons.get("copy", "size-5")}</span>
					<span class="text-zinc-300">Find exact duplicate files using SHA-256 hashing</span>
					<span class="text-zinc-500">Click "Scan duplicates" to analyze your folder safely in 3 stages (size → partial hash → full SHA-256).</span>
				</div>
			{:else if dupData.groups.length === 0}
				<div class="grow flex flex-col items-center justify-center gap-2 py-14 text-center text-zinc-500 text-xs">
					<span class="size-10 rounded-full bg-white/5 flex items-center justify-center">{@html icons.get("check", "size-5")}</span>
					<span class="text-zinc-200">No duplicate files found</span>
					<span class="tabular-nums">Scanned {dupData.scannedFiles.toLocaleString("en-US")} files</span>
				</div>
			{:else}
				<div class="flex items-center justify-between text-xs text-zinc-400 px-1 tabular-nums">
					<span>
						{dupData.totalGroups} duplicate groups · {dupData.scannedFiles.toLocaleString("en-US")} files
						<span class="text-zinc-500">({dupData.source === "index" ? "from index hashes" : "live scan — re-run indexer to cache hashes"})</span>
					</span>
					<span class="text-amber-300">{formatBytes(dupData.totalWastedBytes)} reclaimable</span>
				</div>
				<div class="flex flex-col gap-2">
					{#each dupData.groups as g (g.hash)}
						<div class="rounded-2xl bg-white/3 p-3 flex flex-col gap-1.5">
							<div class="flex items-center justify-between text-xs px-1 tabular-nums">
								<span class="text-zinc-200 font-medium">{g.files.length} copies · {formatBytes(g.size)} each</span>
								<span class="text-zinc-500">{formatBytes(g.wastedBytes)} wasted</span>
							</div>
							<div class="flex flex-col gap-0.5 rounded-xl overflow-hidden">
								{#each g.files as f (f.path)}
									{@const checked = dupSelected.has(f.path)}
									<div
										role="button"
										tabindex="0"
										onclick={() => toggleDupSelect(f.path)}
										onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); toggleDupSelect(f.path); } }}
										class="px-3 py-2 bg-white/3 hover:bg-white/8 flex items-center justify-between gap-3 text-xs cursor-pointer transition-colors {checked ? 'bg-white/10' : ''}">
										<div class="flex items-center gap-2.5 min-w-0">
											<Checkbox checked={checked} />
											<div class="flex flex-col min-w-0">
												<span class="text-zinc-100 truncate">{f.name}</span>
												<span class="text-[11px] text-zinc-500 truncate">{f.parentDir}</span>
											</div>
										</div>
										<span class="text-[11px] text-zinc-500 tabular-nums shrink-0">{f.modifiedAt ? formatDate(f.modifiedAt, true) : ""}</span>
									</div>
								{/each}
							</div>
						</div>
					{/each}
				</div>
			{/if}
		</div>
	{:else if activeTab === "apps" && isTauri}
		<div class="grow bg-zinc-950/50 rounded-sm overflow-hidden p-3 flex flex-col gap-3 min-w-0 min-h-0">
			<div class="flex flex-wrap items-center justify-between gap-2 px-1 shrink-0">
				<div class="flex items-center gap-2">
					<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">Installed Apps</span>
					<span class="text-xs text-zinc-500 tabular-nums">{filteredApps.length} shown · {formatBytes(filteredAppsBytes)}</span>
				</div>
				<div class="flex flex-wrap items-center gap-1.5">
					<input
						type="text"
						bind:value={appSearch}
						placeholder="Filter apps, repo, publisher..."
						class="w-56 bg-white/5 border border-white/10 rounded-full px-3 py-1 text-xs text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/30" />
					<div class="flex items-center gap-1">
						{#each appSources as src}
							<Button
								variant="raw"
								size="none"
								onclick={() => (appSourceFilter = src)}
								class="px-2.5 py-1 rounded-full text-xs capitalize transition cursor-pointer {appSourceFilter === src ? 'bg-white/10 text-zinc-100' : 'text-zinc-400 hover:bg-white/5'}">
								{src}
							</Button>
						{/each}
					</div>
					{#if installedApps.some((a) => a.source === "pacman" || a.source === "yay" || a.source === "paru" || a.source === "aur")}
						<Button
							variant="raw"
							size="none"
							onclick={() => (appExplicitOnly = !appExplicitOnly)}
							class="px-2.5 py-1 rounded-full text-xs transition cursor-pointer {appExplicitOnly ? 'bg-white/10 text-zinc-100' : 'text-zinc-400 hover:bg-white/5'}">
							Explicit only
						</Button>
					{/if}
				</div>
			</div>

			{#if appsError}
				<div class="px-4 py-2.5 rounded-xl bg-red-500/10 border border-red-500/20 text-xs text-red-200">{appsError}</div>
			{:else if appsLoading && installedApps.length === 0}
				<div class="flex flex-col gap-1">
					{#each Array(10) as _}
						<div class="h-11 rounded-xl bg-white/5 animate-pulse"></div>
					{/each}
				</div>
			{:else}
				<div class="grow rounded-2xl bg-white/3 overflow-auto min-h-0">
					<table class="w-full text-left border-collapse text-sm">
						<thead class="sticky top-0 z-10 bg-zinc-900/90 backdrop-blur-md text-xs tracking-wider text-zinc-400">
							<tr>
								<th class="py-2.5 pl-4 pr-2 font-medium w-2/5">
									<Button variant="raw" size="none" onclick={() => toggleAppSort("name")} class="hover:text-white cursor-pointer">
										App {appSortKey === "name" ? (appSortDir === 1 ? "↑" : "↓") : ""}
									</Button>
								</th>
								<th class="py-2.5 px-3 font-medium">
									<Button variant="raw" size="none" onclick={() => toggleAppSort("repo")} class="hover:text-white cursor-pointer">
										Source {appSortKey === "repo" ? (appSortDir === 1 ? "↑" : "↓") : ""}
									</Button>
								</th>
								<th class="py-2.5 px-3 font-medium text-right hidden md:table-cell">
									<Button variant="raw" size="none" onclick={() => toggleAppSort("installBytes")} class="hover:text-white cursor-pointer">
										Installed {appSortKey === "installBytes" ? (appSortDir === 1 ? "↑" : "↓") : ""}
									</Button>
								</th>
								<th class="py-2.5 px-3 font-medium text-right hidden sm:table-cell">
									<Button variant="raw" size="none" onclick={() => toggleAppSort("dataBytes")} class="hover:text-white cursor-pointer">
										Data & Cache {appSortKey === "dataBytes" ? (appSortDir === 1 ? "↑" : "↓") : ""}
									</Button>
								</th>
								<th class="py-2.5 pl-3 pr-4 font-medium text-right">
									<Button variant="raw" size="none" onclick={() => toggleAppSort("totalBytes")} class="hover:text-white cursor-pointer">
										Total {appSortKey === "totalBytes" ? (appSortDir === 1 ? "↑" : "↓") : ""}
									</Button>
								</th>
							</tr>
						</thead>
						<tbody class="divide-y divide-white/5">
							{#each filteredApps.slice(0, 300) as app (app.id)}
								{@const expanded = expandedAppId === app.id}
								<tr
									onclick={() => (expandedAppId = expanded ? null : app.id)}
									class="hover:bg-white/5 transition-colors text-zinc-300 cursor-pointer">
									<td class="py-2.5 pl-4 pr-2 max-w-0">
										<div class="flex flex-col min-w-0">
											<div class="flex items-center gap-2 min-w-0">
												<span class="truncate text-zinc-100 text-sm">{app.name}</span>
												{#if app.version}
													<span class="text-xs text-zinc-500 truncate shrink-0">{app.version}</span>
												{/if}
											</div>
											{#if app.description}
												<span class="text-xs text-zinc-500 truncate">{app.description}</span>
											{/if}
										</div>
									</td>
									<td class="py-2.5 px-3 whitespace-nowrap">
										<div class="flex items-center gap-1.5">
											<span class="text-xs text-zinc-300 capitalize">{app.source}</span>
											{#if app.repo}
												<span class="text-xs px-1.5 py-0.5 rounded bg-white/5 text-zinc-400">{app.repo}</span>
											{/if}
										</div>
									</td>
									<td class="py-2.5 px-3 text-xs text-zinc-400 text-right whitespace-nowrap tabular-nums hidden md:table-cell">{formatBytes(app.installBytes || 0)}</td>
									<td class="py-2.5 px-3 text-xs text-zinc-400 text-right whitespace-nowrap tabular-nums hidden sm:table-cell">{formatBytes((app.dataBytes || 0) + (app.cacheBytes || 0))}</td>
									<td class="py-2.5 pl-3 pr-4 text-xs text-zinc-100 font-medium text-right whitespace-nowrap tabular-nums">{formatBytes(app.totalBytes || 0)}</td>
								</tr>
								{#if expanded}
									<tr class="bg-white/2 text-xs text-zinc-400">
										<td colspan="5" class="px-4 py-3">
											<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-x-6 gap-y-2">
												{#if app.pkgName}
													<div>
														<span class="text-zinc-500">Package:</span>
														<button
															type="button"
															title="Click to copy package name"
															onclick={(e) => copyPkgName(e, app.pkgName)}
															class="ml-1 text-zinc-200 hover:text-white underline decoration-white/20 hover:decoration-white/60 underline-offset-2 cursor-pointer transition-colors">
															{app.pkgName}
														</button>
													</div>
												{/if}
												{#if app.repo}
													<div><span class="text-zinc-500">Repository:</span> <span class="text-zinc-200">{app.repo}</span></div>
												{/if}
												{#if app.publisher}
													<div><span class="text-zinc-500">Publisher:</span> <span class="text-zinc-200">{app.publisher}</span></div>
												{/if}
												{#if app.installDate}
													<div><span class="text-zinc-500">Installed:</span> <span class="text-zinc-200">{app.installDate}</span></div>
												{/if}
												{#if app.licenses}
													<div><span class="text-zinc-500">License:</span> <span class="text-zinc-200">{app.licenses}</span></div>
												{/if}
												<div><span class="text-zinc-500">Data:</span> <span class="text-zinc-200 tabular-nums">{formatBytes(app.dataBytes || 0)}</span></div>
												<div><span class="text-zinc-500">Cache:</span> <span class="text-zinc-200 tabular-nums">{formatBytes(app.cacheBytes || 0)}</span></div>
												{#if app.location}
													<div class="sm:col-span-2 truncate" title={app.location}><span class="text-zinc-500">Location:</span> <span class="text-zinc-200">{app.location}</span></div>
												{/if}
												{#if app.url}
													<div class="sm:col-span-2 truncate"><span class="text-zinc-500">URL:</span> <span class="text-zinc-300">{app.url}</span></div>
												{/if}
											</div>
											<div class="flex items-center gap-2 mt-3 pt-2.5 border-t border-white/5">
												<Button
													variant="default"
													size="xs"
													disabled={!(app.cachePaths?.length) || clearingAppKey !== null}
													onclick={(e) => clearAppStorage(e, app, "cache")}
													class="disabled:opacity-40">
													{clearingAppKey === `${app.id}:cache` ? "Clearing…" : `Clear cache (${formatBytes(app.cacheBytes || 0)})`}
												</Button>
												<Button
													variant="danger"
													size="xs"
													disabled={!(app.dataPaths?.length) || clearingAppKey !== null}
													onclick={(e) => clearAppStorage(e, app, "data")}
													class="disabled:opacity-40">
													{clearingAppKey === `${app.id}:data` ? "Clearing…" : `Clear data (${formatBytes(app.dataBytes || 0)})`}
												</Button>
											</div>
										</td>
									</tr>
								{/if}
							{/each}
							{#if filteredApps.length === 0}
								<tr>
									<td colspan="5" class="py-10 text-center text-xs text-zinc-500">No matching installed apps found.</td>
								</tr>
							{/if}
						</tbody>
					</table>
				</div>
			{/if}
		</div>
	{/if}

	<div class="w-full h-fit text-xs p-2 px-4 bg-zinc-950/50 rounded-b-2xl rounded-t-sm flex items-center justify-between text-zinc-400 tabular-nums shrink-0">
		{#if liveDisk && liveDisk.totalGB > 0}
			{@const livePct = ((liveDisk.usedGB / liveDisk.totalGB) * 100).toFixed(1)}
			<span>{liveDisk.mount || "/"} · {formatBytes(liveDisk.usedGB * GIB)} used ({livePct}% of {formatBytes(liveDisk.totalGB * GIB)})</span>
			<span>{formatBytes(liveDisk.freeGB * GIB)} free · {DISK.homeGB > 0 ? `${formatBytes(DISK.homeGB * GIB)} indexed in /home` : `${formatBytes(liveDisk.totalGB * GIB)} total`}</span>
		{:else}
			<span>/home · {formatBytes(DISK.homeGB * GIB)} used ({DISK.totalGB > 0 ? ((DISK.homeGB / DISK.totalGB) * 100).toFixed(1) : "0.0"}% of disk)</span>
			<span>{formatBytes(DISK.usedGB * GIB)} used · {formatBytes(DISK.freeGB * GIB)} available</span>
		{/if}
	</div>
</main>

{#if pendingDeleteItems.length > 0}
	<Modal
		size="md"
		z="z-50"
		title={pendingDeletePermanent ? "Permanently delete items?" : "Move items to Trash?"}
		subtitle={pendingDeletePermanent
			? `Permanently delete ${pendingDeleteItems.length} item(s), freeing ${formatBytes(pendingDeleteTotalBytes)}. This cannot be undone.`
			: `Move ${pendingDeleteItems.length} item(s) to Trash, freeing ${formatBytes(pendingDeleteTotalBytes)}.`}
		onClose={() => {
			pendingDeleteItems = [];
			pendingDeletePermanent = false;
		}}
		footerClass="grid grid-cols-2 gap-2">
		<div class="px-6 pb-5">
			<div class="max-h-40 overflow-y-auto bg-white/5 rounded-xl p-2.5 flex flex-col gap-1">
				{#each pendingDeleteItems as item}
					<div class="text-xs text-zinc-400 truncate">{item.path}</div>
				{/each}
			</div>
		</div>

		{#snippet footer()}
			<Button
				bind:ref={deleteCancelBtnEl}
				variant="default"
				size="none"
				onclick={() => {
					pendingDeleteItems = [];
					pendingDeletePermanent = false;
				}}
				disabled={deleting}
				class="w-full text-xs font-medium py-2 rounded-xl active:scale-[0.98]">
				Cancel
			</Button>
			<Button bind:ref={deleteConfirmBtnEl} variant="danger" size="none" onclick={confirmDelete} disabled={deleting} class="w-full text-xs font-medium py-2 rounded-xl active:scale-[0.98] ring-1 ring-red-400/50 focus:outline-none focus:ring-2 focus:ring-red-400/70">
				{#if deleting}
					{pendingDeletePermanent ? "Deleting…" : "Moving…"}
				{:else}
					{pendingDeletePermanent ? "Delete forever" : "Move to Trash"}
				{/if}
			</Button>
		{/snippet}
	</Modal>
{/if}
