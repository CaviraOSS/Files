<script>
	import icons from "#lib/icons";
	import { PUBLIC_APP_HOST, isTauri, tauriInvoke } from "#lib/utils/api.js";
	import { onMount } from "svelte";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import Checkbox from "#lib/components/Checkbox.svelte";
	import { formatBytes, formatDate } from "#lib/utils/format.js";
	import PageHeader from "#lib/components/PageHeader.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import { tabManager } from "#lib/utils/tabs.svelte.js";
	import { appConfig } from "#lib/utils/config.svelte.js";

	const indexingEnabled = $derived(appConfig.values.general?.indexEnabled ?? true);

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
	let liveDisk = $state(null);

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
	const devCacheTotalGB = $derived(DEV_CACHE_CATEGORIES.reduce((sum, item) => sum + item.bytes / 1024 ** 3, 0));
	const mediaTotalGB = $derived(MEDIA_CATEGORIES.reduce((sum, item) => sum + item.bytes / 1024 ** 3, 0));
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
	let deleting = $state(false);

	const activeCategory = $derived(categories.find((c) => c.id === selectedCategoryId) ?? null);

	const groupedCategories = $derived.by(() => {
		const groups = { Developer: [], Files: [] };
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

	const maxItemSize = $derived(filteredItems.length > 0 ? Math.max(...filteredItems.map((i) => i.size), 1) : 1);

	const selectedItems = $derived(items.filter((i) => selectedPaths.has(i.path)));

	const selectedTotalBytes = $derived(selectedItems.reduce((sum, i) => sum + i.size, 0));

	const pendingDeleteTotalBytes = $derived(pendingDeleteItems.reduce((sum, i) => sum + i.size, 0));

	const allVisibleSelected = $derived(filteredItems.length > 0 && filteredItems.every((i) => selectedPaths.has(i.path)));

	async function fetchStats() {
		fetchLiveDisk();
		statsError = "";
		try {
			if (isTauri) {
				stats = await tauriInvoke("stats_get");
			} else {
				const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/stats`);
				if (!response.ok) throw new Error(`Stats request failed (${response.status})`);
				stats = await response.json();
			}
		} catch (error) {
			statsError = error.message;
		}
	}

	async function fetchCategories(refresh = false) {
		loadingCategories = true;
		errorMsg = "";
		try {
			let data;
			if (isTauri) {
				data = await tauriInvoke("manage_categories");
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

	function requestDelete(targetItems) {
		if (!targetItems || targetItems.length === 0) return;
		pendingDeleteItems = targetItems;
	}

	async function confirmDelete() {
		if (pendingDeleteItems.length === 0 || deleting) return;
		deleting = true;
		errorMsg = "";
		try {
			const pathsToDelete = pendingDeleteItems.map((i) => i.path);
			let result;
			if (isTauri) {
				result = await tauriInvoke("manage_delete", { paths: pathsToDelete });
			} else {
				const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/manage/delete`, {
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify({ paths: pathsToDelete }),
				});
				if (!res.ok) throw new Error(`Delete failed (${res.status})`);
				result = await res.json();
			}

			const deletedSet = new Set(result.deleted ?? []);
			const freedBytes = items.filter((i) => deletedSet.has(i.path)).reduce((sum, i) => sum + i.size, 0);

			items = items.filter((i) => !deletedSet.has(i.path));

			const nextSelected = new Set(selectedPaths);
			for (const p of deletedSet) nextSelected.delete(p);
			selectedPaths = nextSelected;

			categories = categories.map((c) => {
				if (c.id !== selectedCategoryId) return c;
				const nextBytes = Math.max(0, c.totalBytes - freedBytes);
				return {
					...c,
					count: Math.max(0, c.count - deletedSet.size),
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
		}
	}

	onMount(async () => {
		fetchStats();
		await fetchCategories();
		if (selectedCategoryId) {
			await fetchItems(selectedCategoryId);
		}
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
			<Button variant="pill" size="xs" onclick={() => tabManager.openSidebarItem({}, { mode: "settings" })} class="shrink-0 border border-white/10">Open Settings</Button>
		</div>
	{/if}
	<PageHeader class="p-3 px-4" title="Storage Overview" badge="/home" error={statsError ? `Storage stats unavailable: ${statsError}` : errorMsg}>
		<div class="flex items-center gap-3">
			<div class="text-xs text-zinc-400 tabular-nums">
				<span class="text-zinc-200 font-medium">{DISK.freeGB.toFixed(2)} GB free</span>
				<span> of {DISK.totalGB.toFixed(2)} GB · </span>
				<span class="text-zinc-300">{DISK.homeGB.toFixed(2)} GB</span>
				<span> across {DISK.homeFiles.toLocaleString("en-IN")} files</span>
			</div>
			<Button
				variant="icon-ghost"
				size="none"
				onclick={() => {
					fetchStats();
					fetchCategories(true);
					fetchItems(selectedCategoryId, true);
				}}
				class="p-2 bg-white/5">
				{@html icons.get("rotate", "size-4")}
			</Button>
		</div>
	</PageHeader>

	<div use:hoverScroll pr="4" class="grow bg-zinc-950/50 rounded-sm overflow-auto p-4 flex flex-col gap-6 min-w-0 min-h-0">
		<div class="w-full flex flex-col gap-3 shrink-0">
			<div class="w-full h-3 rounded-full bg-white/5 overflow-hidden flex gap-0.5 p-0.5">
				{#each diskSegments as seg}
					<div title={`${seg.label}: ${seg.gb.toFixed(2)} GB`} style:width={`${(seg.gb / DISK.totalGB) * 100}%`} class="h-full first:rounded-l-full last:rounded-r-full {seg.color} transition-all"></div>
				{/each}
			</div>

			<div class="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-xs text-zinc-400">
				{#each diskSegments as seg}
					<div class="flex items-center gap-1.5">
						<span class="size-2 rounded-full {seg.color}"></span>
						<span>{seg.label}</span>
						<span class="text-zinc-500 tabular-nums">{seg.gb.toFixed(1)} GB</span>
					</div>
				{/each}
				<div class="flex items-center gap-1.5 ml-auto">
					<span class="size-2 rounded-full bg-white/10 border border-white/20"></span>
					<span>Free</span>
					<span class="text-zinc-300 tabular-nums">{DISK.freeGB.toFixed(2)} GB</span>
				</div>
			</div>
		</div>
		<div class="flex flex-col gap-3 shrink-0">
			<div class="flex items-center justify-between px-1">
				<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">Media & Personal Files</span>
				<span class="text-xs text-zinc-500 tabular-nums">{mediaTotalGB.toFixed(2)} GB · {((mediaTotalGB / (DISK.homeGB || 1)) * 100).toFixed(1)}% of /home</span>
			</div>

			<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1 rounded-2xl overflow-hidden">
				{#each MEDIA_CATEGORIES as item (item.id)}
					<Button variant="raw" size="none" class="flex items-center gap-4 px-4 py-2.5 rounded-sm bg-white/3 hover:bg-white/10 transition-colors text-left cursor-pointer">
						<span class="text-zinc-300 shrink-0">
							{@html icons.get(item.icon, "size-5")}
						</span>
						<div class="flex flex-col min-w-0">
							<span class="text-sm text-zinc-100 truncate">{item.label}</span>
							<div class="flex items-center gap-2">
								<span class="text-xs text-zinc-400 tabular-nums">{item.sizeLabel}</span>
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
				<span class="text-xs text-zinc-500 tabular-nums">{devCacheTotalGB.toFixed(2)} GB · {((devCacheTotalGB / (DISK.homeGB || 1)) * 100).toFixed(1)}% of /home</span>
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
								{row.sizeLabel}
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

		<div class="flex gap-1 min-h-128 max-h-[75vh] pt-4 shrink-0 overflow-hidden">
			<aside use:hoverScroll pr="2" class="w-72 shrink-0 bg-white/3 rounded-2xl p-3 flex flex-col gap-5">
				{#if loadingCategories}
					<div class="flex flex-col gap-1">
						{#each Array(8) as _}
							<div class="h-10 shrink-0 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950 animate-pulse"></div>
						{/each}
					</div>
				{:else}
					{#each groupedCategories as [groupName, groupList]}
						<div class="flex flex-col text-sm">
							<span class="text-zinc-400 pl-1">{groupName}</span>
							<div class="flex flex-col gap-1 w-full mt-2">
								{#each groupList as cat}
									{@const active = cat.id === selectedCategoryId}
									<Button variant="raw" size="none" onclick={() => selectCategory(cat.id)} class="px-4 py-2 flex items-center justify-between gap-3 transition cursor-pointer {active ? 'bg-zinc-900 rounded-full text-white' : 'hover:bg-zinc-900 text-zinc-300 rounded-xl'}">
										<div class="flex items-center gap-4 min-w-0">
											<div class="size-5 shrink-0 {active ? 'text-white' : 'text-zinc-400'}">
												{@html icons.get(cat.icon || "folder", "size-5")}
											</div>
											<span class="truncate text-sm">{cat.label}</span>
										</div>
										<span class="text-xs shrink-0 text-zinc-400">
											{cat.sizeLabel}
										</span>
									</Button>
								{/each}
							</div>
						</div>
					{/each}
				{/if}
			</aside>

			<section class="relative bg-white/3 rounded-2xl flex flex-col justify-end items-center min-w-0 w-full overflow-hidden">
				<div class="w-full p-4 border-b border-white/5 flex items-start justify-between gap-3">
					<div class="flex flex-wrap items-center justify-between gap-2 w-fit">
						<div>
							<h3 class="text-sm font-medium text-white">
								{activeCategory?.label ?? "Select a category"}
							</h3>
							{#if activeCategory?.description}
								<p class="text-xs text-zinc-400 mt-0.5">{activeCategory.description}</p>
							{/if}
							<div class="flex items-center mt-1 w-fit">
								{#if activeCategory?.count !== undefined}
									<p class="text-xs text-zinc-400 mt-0.5">{activeCategory.count} items</p>
								{/if}
								{#if activeCategory?.sizeLabel !== undefined}
									<p class="text-xs text-zinc-400 mt-0.5">, {activeCategory.sizeLabel}</p>
								{/if}
							</div>
						</div>
					</div>

					<div class="flex flex-col items-end w-fit shrink-0 gap-3">
						<input type="text" bind:value={searchQuery} placeholder="Filter by name or path..." class="w-full max-w-sm bg-white/5 border border-white/10 rounded-full px-4 py-1.5 text-xs text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/30" />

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

				<div class="relative w-full h-full overflow-y-auto p-2 pt-0 pb-16 flex flex-col gap-1.5">
					{#if loadingItems}
						{#each Array(8) as _}
							<div class="h-12 shrink-0 rounded-xl bg-white/5 animate-pulse"></div>
						{/each}
					{:else if filteredItems.length === 0}
						<div class="grow flex flex-col items-center justify-center text-zinc-500 text-xs py-12">
							<p>No matching {activeCategory?.type === "dir" ? "folders" : "files"} found.</p>
						</div>
					{:else}
						{#each filteredItems as item (item.path)}
							{@const isSelected = selectedPaths.has(item.path)}
							{@const barPct = Math.max(2, (item.size / maxItemSize) * 100)}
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
										{#if item.isDir && item.files}
											<span class="text-xs text-zinc-500 hidden sm:inline mr-1">
												{item.files.toLocaleString()} files
											</span>
										{/if}
										<span class="text-xs text-zinc-500 hidden sm:inline mr-1">
											{formatDate(item.mtimeMs)}
										</span>
										<span class="text-xs text-zinc-200 w-20 text-right mr-1">
											{formatBytes(item.size)}
										</span>
										<Button variant="danger" size="none" onclick={() => requestDelete([item])} title="Delete item" class="text-xs px-2 py-1 rounded-md">Delete</Button>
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
					<div class="absolute z-40 pb-2 max-w-96 w-full">
						<div class="bg-black/50 border border-white/10 relative max-w-96 w-full shrink-0 backdrop-blur-md rounded-xl px-2 pr-1.5 pl-3 py-2 pointer-events-auto flex items-center justify-between gap-2 shadow-xl">
							<span class="text-xs text-zinc-300 truncate">
								{selectedPaths.size} selected ({formatBytes(selectedTotalBytes)})
							</span>
							<div class="flex items-center gap-1.5 shrink-0">
								<Button variant="default" size="xs" onclick={() => (selectedPaths = new Set())}>Clear</Button>
								<Button variant="danger" size="xs" onclick={() => requestDelete(selectedItems)} class="px-3 border border-red-500/30">Move to Trash</Button>
							</div>
						</div>
					</div>
				{/if}
			</section>
		</div>
	</div>

	<div class="w-full h-fit text-xs p-2 px-4 bg-zinc-950/50 rounded-b-2xl rounded-t-sm flex items-center justify-between text-zinc-400 tabular-nums shrink-0">
		{#if liveDisk && liveDisk.totalGB > 0}
			{@const livePct = ((liveDisk.usedGB / liveDisk.totalGB) * 100).toFixed(1)}
			<span>{liveDisk.mount || "/"} · {liveDisk.usedGB.toFixed(2)} GB used ({livePct}% of {liveDisk.totalGB.toFixed(2)} GB)</span>
			<span>{liveDisk.freeGB.toFixed(2)} GB free · {DISK.homeGB > 0 ? `${DISK.homeGB.toFixed(2)} GB indexed in /home` : `${liveDisk.totalGB.toFixed(2)} GB total`}</span>
		{:else}
			<span>/home · {DISK.homeGB.toFixed(2)} GB used ({DISK.totalGB > 0 ? ((DISK.homeGB / DISK.totalGB) * 100).toFixed(1) : "0.0"}% of disk)</span>
			<span>{DISK.usedGB.toFixed(2)} GB used · {DISK.freeGB.toFixed(2)} GB available</span>
		{/if}
	</div>
</main>

{#if pendingDeleteItems.length > 0}
	<Modal
		size="md"
		z="z-50"
		title="Permanently delete items?"
		subtitle="Remove {pendingDeleteItems.length} item(s), freeing {formatBytes(pendingDeleteTotalBytes)}. This cannot be undone."
		onClose={() => (pendingDeleteItems = [])}
		footerClass="grid grid-cols-2 gap-2">
		<div class="px-6 pb-5">
			<div class="max-h-40 overflow-y-auto bg-white/5 rounded-xl p-2.5 flex flex-col gap-1">
				{#each pendingDeleteItems as item}
					<div class="text-xs text-zinc-400 truncate">{item.path}</div>
				{/each}
			</div>
		</div>

		{#snippet footer()}
			<Button variant="default" size="none" onclick={() => (pendingDeleteItems = [])} disabled={deleting} class="w-full text-xs font-medium py-2 rounded-xl active:scale-[0.98]">
				Cancel
			</Button>
			<Button variant="danger" size="none" onclick={confirmDelete} disabled={deleting} class="w-full text-xs font-medium py-2 rounded-xl active:scale-[0.98]">
				{deleting ? "Deleting…" : "Delete forever"}
			</Button>
		{/snippet}
	</Modal>
{/if}
