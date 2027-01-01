<script>
	import { tick } from "svelte";
	import { normalizeDirPath, apiFetchFiles, isMtpPath, isAdbPath, isWinPath } from "#lib/utils/files.js";
	import icons from "#lib/icons/index.js";
	import Switch from "#lib/components/Switch.svelte";
	import Dropdown from "#lib/components/Dropdown.svelte";
	import { scrollHorizontal } from "#lib/utils/scroll.js";
	import Slider from "#lib/components/Slider.svelte";
	import Tabs from "#lib/components/Tabs.svelte";
	import Button from "#lib/components/Button.svelte";
	import SplitButton from "#lib/components/SplitButton.svelte";
	import { VIEW_OPTIONS, SORT_OPTIONS, GROUP_OPTIONS } from "#lib/utils/options.js";

	let {
		directory = $bindable("/"),
		viewMode = $bindable("grid"),
		showDetails = $bindable(false),
		searchQuery = $bindable(""),
		showAsPills = $bindable(true),
		showHidden = $bindable(true),
		showDotFiles = $bindable(true),
		showFolders = $bindable(true),
		showExtensions = $bindable(true),
		showThumbnails = $bindable(true),
		showApkIcons = $bindable(true),
		showHoverPreviews = $bindable(true),
		loopGifs = $bindable(false),
		showHiddenBadges = $bindable(true),
		sortKey = $bindable("name"),
		sortDir = $bindable(1),
		foldersFirst = $bindable(true),
		naturalSort = $bindable(true),
		hiddenLast = $bindable(false),
		groupBy = $bindable("none"),
		findWhere = $bindable("here"),
		searchInNames = $bindable(true),
		searchInContent = $bindable(false),
		mtpDevices = [],
		adbDevices = [],
		files = [],
		canGoBack = false,
		canGoForward = false,
		history = [],
		historyIndex = 0,
		onBack = () => {},
		onForward = () => {},
		onUp = () => {},
		onHistoryJump = () => {},
		searchInputEl = $bindable(null),
		pathInputEl = $bindable(null),
		showSearch = $bindable(true),
		showCommandBar = $bindable(true),
		gridDisplaySize = $bindable(150),
		selectedCount = 0,
		canCopy = false,
		canCut = false,
		canPaste = false,
		canRename = false,
		canShare = false,
		canDelete = false,
		canCompress = false,
		canExtract = false,
		inTrash = false,
		inArchive = false,
		onCommand = () => {},
	} = $props();

	let pathDraft = $state("/");
	let pathBarEl = $state(null);
	let pillsEl = $state(null);
	let dropdownEl = $state(null);

	$effect(() => {
		showAsPills;
		crumbs.length;
		directory;
		if (!showAsPills || !pillsEl) return;
		tick().then(() => {
			if (pillsEl) pillsEl.scrollLeft = pillsEl.scrollWidth;
		});
	});
	let adjustmentsEl = $state(null);
	let adjustmentsBtnEl = $state(null);
	let filterEl = $state(null);
	let filterBtnEl = $state(null);
	let suggestionIndex = $state(0);
	let dirCache = $state({});
	let showFilterOptions = $state(false);
	let showAdjustments = $state(false);
	let currentTab = $state("General");
	let historyMenu = $state(null);
	let historyMenuEl = $state(null);

	function openHistoryMenu(e) {
		if (!Array.isArray(history) || !history.length) return;
		e.preventDefault();
		e.stopPropagation();
		historyMenu = {
			x: Math.min(window.innerWidth - 280, Math.max(8, e.clientX)),
			y: Math.min(window.innerHeight - 280, Math.max(8, e.clientY + 6)),
		};
	}

	function historyLabel(p) {
		const clean = String(p || "/").replace(/\/+$/, "");
		if (!clean) return "/";
		return clean.split("/").filter(Boolean).at(-1) || "/";
	}

	$effect(() => {
		if (!historyMenu) return;
		const onDown = (ev) => {
			if (!historyMenuEl?.contains(ev.target)) historyMenu = null;
		};
		const onKey = (ev) => {
			if (ev.key === "Escape") historyMenu = null;
		};
		window.addEventListener("pointerdown", onDown, true);
		window.addEventListener("keydown", onKey);
		return () => {
			window.removeEventListener("pointerdown", onDown, true);
			window.removeEventListener("keydown", onKey);
		};
	});

	const mtpLabel = (id) => mtpDevices.find((d) => d.id === id)?.display || id;
	const adbLabel = (serial) => adbDevices.find((d) => d.serial === serial)?.display || serial;

	const crumbs = $derived.by(() => {
		const clean = normalizeDirPath(directory);
		if (isMtpPath(clean)) {
			const parts = clean.slice("/mtp".length).split("/").filter(Boolean);
			const list = [{ label: "mtp:", path: "/mtp" }];
			let acc = "/mtp";
			for (let i = 0; i < parts.length; i++) {
				acc += `/${parts[i]}`;
				list.push({ label: i === 0 ? mtpLabel(parts[i]) : parts[i], path: acc });
			}
			return list;
		}
		if (isAdbPath(clean)) {
			const parts = clean.slice("/adb".length).split("/").filter(Boolean);
			const list = [{ label: "adb:", path: "/adb" }];
			let acc = "/adb";
			for (let i = 0; i < parts.length; i++) {
				acc += `/${parts[i]}`;
				list.push({ label: i === 0 ? adbLabel(parts[i]) : parts[i], path: acc });
			}
			return list;
		}
		if (isWinPath(clean)) {
			const parts = clean.split("/").filter(Boolean);
			const root = `${parts[0]}/`;
			const list = [{ label: parts[0], path: root }];
			let acc = parts[0];
			for (let i = 1; i < parts.length; i++) {
				acc += `/${parts[i]}`;
				list.push({ label: parts[i], path: acc });
			}
			return list;
		}
		const segs = ["/", ...directory.split("/").filter(Boolean)];
		return segs.map((label, i) => ({
			label,
			path: i === 0 ? "/" : "/" + segs.slice(1, i + 1).join("/"),
		}));
	});

	function toDisplayPath(dir) {
		const clean = normalizeDirPath(dir);
		if (isAdbPath(clean)) {
			const parts = clean.slice("/adb".length).split("/").filter(Boolean);
			if (!parts.length) return "adb:/";
			return `adb:/${[adbLabel(parts[0]), ...parts.slice(1)].join("/")}/`;
		}
		if (isWinPath(clean)) return clean.endsWith("/") ? clean : `${clean}/`;
		if (!isMtpPath(clean)) return clean === "/" ? "/" : `${clean}/`;
		const parts = clean.slice("/mtp".length).split("/").filter(Boolean);
		if (!parts.length) return "mtp:/";
		return `mtp:/${[mtpLabel(parts[0]), ...parts.slice(1)].join("/")}/`;
	}

	function fromDisplayPath(raw) {
		const text = String(raw || "").trim();
		if (/^adb:\/?/i.test(text)) {
			const parts = text
				.replace(/^adb:\/*/i, "")
				.split("/")
				.filter(Boolean);
			if (!parts.length) return "/adb";
			const hit = adbDevices.find((d) => d.display === parts[0] || d.serial === parts[0]);
			parts[0] = hit?.serial || parts[0];
			return normalizeDirPath(`/adb/${parts.join("/")}`);
		}
		if (/^mtp:\/?/i.test(text)) {
			const parts = text
				.replace(/^mtp:\/*/i, "")
				.split("/")
				.filter(Boolean);
			if (!parts.length) return "/mtp";
			const hit = mtpDevices.find((d) => d.display === parts[0] || d.id === parts[0]);
			parts[0] = hit?.id || parts[0];
			return normalizeDirPath(`/mtp/${parts.join("/")}`);
		}
		return normalizeDirPath(text);
	}

	const parsedDraft = $derived.by(() => {
		const trimmed = pathDraft.trim().replace(/\\/g, "/");
		const isRem = /^(?:mtp|adb):/i.test(trimmed);
		const raw = isRem ? fromDisplayPath(trimmed) + (trimmed.endsWith("/") ? "/" : "") : isWinPath(trimmed) || trimmed.startsWith("/") ? trimmed : "/" + trimmed;
		const lastSlash = raw.lastIndexOf("/");
		if (isWinPath(raw)) {
			const root = `${raw.slice(0, 2)}/`;
			return {
				parent: lastSlash <= 2 ? root : raw.slice(0, lastSlash),
				query: raw.slice(lastSlash + 1).toLowerCase(),
			};
		}
		return {
			parent: lastSlash <= 0 ? "/" : raw.slice(0, lastSlash),
			query: raw.slice(lastSlash + 1).toLowerCase(),
		};
	});

	const pathSuggestions = $derived.by(() => {
		if (showAsPills) return [];
		const { parent, query } = parsedDraft;
		const entries = dirCache[parent] ?? (parent === directory ? files : []);
		return entries
			.filter((item) => item.isDirectory && item.name.toLowerCase().startsWith(query))
			.sort((a, b) => a.name.localeCompare(b.name))
			.map((item) => ({
				name: item.name,
				fullPath: parent.endsWith("/") ? `${parent}${item.name}` : `${parent}/${item.name}`,
			}));
	});

	$effect(() => {
		pathSuggestions.length;
		suggestionIndex = 0;
	});

	$effect(() => {
		if (showAsPills) {
			if (Object.keys(dirCache).length) dirCache = {};
			return;
		}
		const { parent } = parsedDraft;
		if (dirCache[parent]) return;
		const controller = new AbortController();
		const timer = setTimeout(async () => {
			try {
				const list = await apiFetchFiles(parent, controller.signal);
				dirCache = { ...dirCache, [parent]: list };
			} catch {
				if (!controller.signal.aborted) dirCache = { ...dirCache, [parent]: [] };
			}
		}, 120);
		return () => {
			clearTimeout(timer);
			controller.abort();
		};
	});

	$effect(() => {
		if (showAsPills && !showAdjustments && !showFilterOptions) return;
		const onDown = (e) => {
			if (!showAsPills && pathBarEl && !pathBarEl.contains(e.target)) showAsPills = true;
			if (showAdjustments && !adjustmentsEl?.contains(e.target) && !adjustmentsBtnEl?.contains(e.target)) showAdjustments = false;
			if (showFilterOptions && !filterEl?.contains(e.target) && !filterBtnEl?.contains(e.target)) showFilterOptions = false;
		};
		const onKey = (e) => {
			if (e.key !== "Escape") return;
			if (showAdjustments) showAdjustments = false;
			if (showFilterOptions) showFilterOptions = false;
		};
		document.addEventListener("pointerdown", onDown);
		document.addEventListener("keydown", onKey);
		return () => {
			document.removeEventListener("pointerdown", onDown);
			document.removeEventListener("keydown", onKey);
		};
	});

	let lastPointer = { x: -1, y: -1 };
	function onSuggestionPointerMove(e, idx) {
		if (e.clientX === lastPointer.x && e.clientY === lastPointer.y) return;
		lastPointer = { x: e.clientX, y: e.clientY };
		suggestionIndex = idx;
	}

	async function scrollSuggestionIntoView(index) {
		await tick();
		if (!dropdownEl) return;

		const el = dropdownEl.querySelector(`[data-suggestion-index="${index}"]`);
		if (!el) return;

		const padding = 4;
		const containerRect = dropdownEl.getBoundingClientRect();
		const itemRect = el.getBoundingClientRect();

		let nextTop = dropdownEl.scrollTop;
		if (itemRect.top < containerRect.top + padding) {
			nextTop += itemRect.top - (containerRect.top + padding);
		} else if (itemRect.bottom > containerRect.bottom - padding) {
			nextTop += itemRect.bottom - (containerRect.bottom - padding);
		} else {
			return;
		}

		dropdownEl.scrollTop = Math.max(0, nextTop);
	}

	export async function openPathEditor() {
		pathDraft = toDisplayPath(directory);
		showAsPills = false;
		await tick();
		pathInputEl?.focus();
		pathInputEl?.setSelectionRange(pathDraft.length, pathDraft.length);
	}

	function handlePathKeydown(e) {
		if (e.key === "Escape") {
			e.preventDefault();
			showAsPills = true;
		} else if (e.key === "ArrowDown" && pathSuggestions.length) {
			e.preventDefault();
			suggestionIndex = (suggestionIndex + 1) % pathSuggestions.length;
			scrollSuggestionIntoView(suggestionIndex);
		} else if (e.key === "ArrowUp" && pathSuggestions.length) {
			e.preventDefault();
			suggestionIndex = (suggestionIndex - 1 + pathSuggestions.length) % pathSuggestions.length;
			scrollSuggestionIntoView(suggestionIndex);
		} else if (e.key === "Tab" && pathSuggestions.length) {
			e.preventDefault();
			pathDraft = `${pathSuggestions[suggestionIndex].fullPath}/`;
		} else if (e.key === "Enter") {
			e.preventDefault();
			const active = pathSuggestions[suggestionIndex];
			const target = active && !pathDraft.endsWith("/") ? active.fullPath : pathDraft;
			directory = fromDisplayPath(target);
			showAsPills = true;
		}
	}

	const viewOptions = VIEW_OPTIONS;
	const sortByOptions = SORT_OPTIONS;
	const groupByOptions = GROUP_OPTIONS;
</script>

<div bind:this={pathBarEl} class="relative z-20 w-full flex items-center gap-1 text-sm">
	<div class="flex items-center gap-0.5 bg-zinc-950/50 rounded-tl-2xl rounded-bl-sm rounded-r-sm p-1.5 shrink-0 h-fit">
		<Button variant="icon-ghost" size="none" title="Back (Alt+← · Right-click for history)" disabled={!canGoBack} onclick={onBack} oncontextmenu={openHistoryMenu} class="p-2 disabled:opacity-30">
			{@html icons.get("arrowTop", "size-4 -rotate-90")}
		</Button>
		<Button variant="icon-ghost" size="none" title="Forward (Alt+→ · Right-click for history)" disabled={!canGoForward} onclick={onForward} oncontextmenu={openHistoryMenu} class="p-2 disabled:opacity-30">
			{@html icons.get("arrowTop", "size-4 rotate-90")}
		</Button>
		<Button variant="icon-ghost" size="none" title="Up (Backspace · Right-click for history)" disabled={directory === "/"} onclick={onUp} oncontextmenu={openHistoryMenu} class="p-2 disabled:opacity-30">
			{@html icons.get("arrowTop", "size-4")}
		</Button>
	</div>

	{#if historyMenu}
		<div
			bind:this={historyMenuEl}
			style:left="{historyMenu.x}px"
			style:top="{historyMenu.y}px"
			class="fixed z-[150] w-72 max-h-72 overflow-y-auto p-1.5 rounded-2xl bg-zinc-950/92 backdrop-blur-xl border border-white/10 shadow-2xl flex flex-col gap-0.5 text-xs select-none">
			<div class="px-2.5 py-1 text-[11px] text-zinc-500 font-medium">Tab history</div>
			{#each history.map((path, idx) => ({ path, idx })).reverse() as entry (`${entry.idx}:${entry.path}`)}
				<Button
					variant="raw"
					size="none"
					onclick={() => {
						historyMenu = null;
						onHistoryJump(entry.idx);
					}}
					class="w-full px-2.5 py-1.5 rounded-lg flex flex-col items-start text-left transition-colors cursor-pointer {entry.idx === historyIndex ? 'bg-white/15 text-white' : 'text-zinc-300 hover:bg-white/10'}">
					<span class="truncate w-full font-medium">{historyLabel(entry.path)}</span>
					<span class="truncate w-full text-[11px] text-zinc-500">{entry.path}</span>
				</Button>
			{/each}
		</div>
	{/if}

	<!-- svelte-ignore a11y_click_events_have_key_events -->
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div onclick={() => showAsPills && openPathEditor()} class="relative grow min-w-0 bg-zinc-950/50 rounded-sm flex items-center justify-between gap-2 p-2 transition-colors border {showAsPills ? 'border-transparent cursor-text hover:bg-zinc-950/70' : 'border-white/10 rounded-t-xl bg-zinc-950/80'}">
		{#if showAsPills}
			<div bind:this={pillsEl} use:scrollHorizontal class="flex items-center gap-0.5 overflow-x-auto scrollbar-none scrollbar-thumb-transparent">
				{#each crumbs as crumb, index (crumb.path)}
					<Button
						variant="raw"
						size="none"
						onclick={(e) => {
							e.stopPropagation();
							directory = crumb.path;
						}}
						class="{index === crumbs.length - 1 ? 'rounded-full bg-white/15 text-white' : 'rounded-sm bg-white/5 text-zinc-300 hover:bg-white/10 first:rounded-l-xl'} px-3 py-1 transition-colors shrink-0 cursor-pointer">
						{crumb.label}
					</Button>
				{/each}
			</div>
		{:else}
			<input bind:this={pathInputEl} type="text" spellcheck="false" autocomplete="off" bind:value={pathDraft} onkeydown={handlePathKeydown} class="w-full bg-transparent border-none focus:outline-none text-zinc-100 text-sm py-1" />

			{#if !showAsPills && pathSuggestions.length > 0}
				<div bind:this={dropdownEl} class="absolute scale-x-[100.12%] -mt-0.5 left-0 right-0 top-full p-1 bg-zinc-950/95 backdrop-blur-md border border-white/10 rounded-xl rounded-t-none shadow-2xl max-h-[236px] overflow-y-auto">
					{#each pathSuggestions as s, idx (s.fullPath)}
						<Button
							variant="raw"
							size="none"
							data-suggestion-index={idx}
							onpointermove={(e) => onSuggestionPointerMove(e, idx)}
							onmousedown={(e) => {
								e.preventDefault();
								directory = s.fullPath;
								showAsPills = true;
							}}
							class="w-full px-3 py-1.5 rounded-lg flex items-center justify-between text-xs cursor-pointer {idx === suggestionIndex ? 'bg-white/10 text-white' : 'text-zinc-300'}">
							<span class="truncate">{s.name}/</span>
							<span class="text-xs text-zinc-500 truncate">{s.fullPath}</span>
						</Button>
					{/each}
				</div>
			{/if}
		{/if}
	</div>

	<div class="relative flex items-center gap-1 bg-zinc-950/50 rounded-tr-2xl rounded-br-sm rounded-l-sm p-1.5 shrink-0">
		<Button
			variant="icon-ghost"
			size="none"
			active={showSearch}
			title="Toggle Search"
			onclick={() => {
				showSearch = !showSearch;
				if (!showSearch) searchQuery = "";
			}}
			class="p-2 text-xs">
			{@html icons.get("search", "size-4")}
		</Button>
		<Button variant="icon-ghost" size="none" bind:ref={adjustmentsBtnEl} active={showAdjustments} title="Show Adjustments" aria-expanded={showAdjustments} onclick={() => (showAdjustments = !showAdjustments)} class="p-2 text-xs">
			{@html icons.get("preference", "size-4")}
		</Button>
		<Button variant="icon-ghost" size="none" active={showDetails} title="Toggle Details (Alt+Enter)" onclick={() => (showDetails = !showDetails)} class="p-2 text-xs">
			{@html icons.get("info", "size-4")}
		</Button>
	</div>
	{#if showAdjustments}
		<div bind:this={adjustmentsEl} class="absolute rounded-xl text-xs right-0 top-full max-w-80 w-full mt-1 p-2 bg-black/50 backdrop-blur-xl border border-white/5 shadow-xl shadow-black z-40">
			<Tabs bind:value={currentTab} items={["General", "Sort", "Group"]} />
			<div class="mt-2 p-2">
				{#if currentTab === "General"}
					<span class="text-sm font-medium text-zinc-400">Layout</span>
					<div class="grid grid-cols-3 gap-2 mt-2 mb-4">
						{#each viewOptions as option}
							<Button variant="raw" size="none" onclick={() => (viewMode = option.text)} class="flex flex-col items-center gap-2 p-2 pt-3 rounded-xl transition-colors cursor-pointer {viewMode === option.text ? 'bg-white/15 text-zinc-200' : 'bg-white/5 hover:bg-white/10'}">
								{@html icons.get(option.icon, "size-6")}
								<span class="capitalize">{option.text}</span>
							</Button>
						{/each}
					</div>
					<span class="text-sm font-medium text-zinc-400">Grid Display Size</span>
					<Slider bind:value={gridDisplaySize} defaultValue={150} min={120} max={500} step={10} class="mt-1 text-sm" />
					<div class="flex flex-col gap-3 mt-4">
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Hidden files</span>
							<Switch bind:checked={showHidden} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Dot files</span>
							<Switch bind:checked={showDotFiles} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Folders</span>
							<Switch bind:checked={showFolders} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">File extensions</span>
							<Switch bind:checked={showExtensions} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Thumbnails</span>
							<Switch bind:checked={showThumbnails} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">APK app icons</span>
							<Switch bind:checked={showApkIcons} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Hover previews</span>
							<Switch bind:checked={showHoverPreviews} disabled={!showThumbnails} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Loop GIFs</span>
							<Switch bind:checked={loopGifs} disabled={!showThumbnails} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Hidden badges</span>
							<Switch bind:checked={showHiddenBadges} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Command bar</span>
							<Switch bind:checked={showCommandBar} />
						</div>
					</div>
				{:else if currentTab === "Sort"}
					<span class="text-sm font-medium text-zinc-400">Sort by</span>
					<Dropdown bind:selected={sortKey} options={sortByOptions} class="mt-1 mb-4" />
					<span class="text-sm font-medium text-zinc-400">Order</span>
					<div class="grid grid-cols-2 gap-2 mt-2 mb-4">
						<Button variant="raw" size="none" onclick={() => (sortDir = 1)} class="py-2 rounded-xl transition-colors cursor-pointer {sortDir === 1 ? 'bg-white/15 text-white' : 'bg-white/5 text-zinc-400 hover:bg-white/10'}">Ascending</Button>
						<Button variant="raw" size="none" onclick={() => (sortDir = -1)} class="py-2 rounded-xl transition-colors cursor-pointer {sortDir === -1 ? 'bg-white/15 text-white' : 'bg-white/5 text-zinc-400 hover:bg-white/10'}">Descending</Button>
					</div>
					<div class="flex flex-col gap-3">
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Folders first</span>
							<Switch bind:checked={foldersFirst} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Natural sorting</span>
							<Switch bind:checked={naturalSort} />
						</div>
						<div class="flex items-center justify-between">
							<span class="text-sm text-zinc-400">Hidden files last</span>
							<Switch bind:checked={hiddenLast} />
						</div>
					</div>
				{:else if currentTab === "Group"}
					<span class="text-sm font-medium text-zinc-400">Group by</span>
					<Dropdown bind:selected={groupBy} options={groupByOptions} class="mt-1 mb-2" />
					<p class="text-xs text-zinc-500">Organize items into collapsible-free sections by category.</p>
				{/if}
			</div>
		</div>
	{/if}
</div>
{#if showSearch}
	<div class="w-full flex items-center gap-2 relative p-1.5 bg-zinc-950/50 rounded-sm">
		<Button variant="pill" size="none" onclick={() => (findWhere = findWhere === "here" ? "all" : "here")} class="min-w-fit p-2 px-4 text-xs">
			{#if findWhere === "here"}
				Search here
			{:else}
				Search subfolders
			{/if}
		</Button>
		<input
			bind:this={searchInputEl}
			type="text"
			placeholder="Search (Ctrl+F)"
			bind:value={searchQuery}
			onkeydown={(e) => e.key === "Escape" && ((searchQuery = ""), e.currentTarget.blur())}
			class="px-2.5 py-2 w-full transition-all bg-white/5 rounded-lg text-xs text-zinc-200 placeholder:text-zinc-500 outline-none" />
		<Button variant="icon-ghost" size="none" bind:ref={filterBtnEl} active={showFilterOptions} title="Toggle Filter Options" aria-expanded={showFilterOptions} onclick={() => (showFilterOptions = !showFilterOptions)} class="p-2 text-xs">
			{@html icons.get("funnel", "size-4")}
		</Button>

		{#if showFilterOptions}
			<div bind:this={filterEl} class="absolute rounded-xl right-0 top-full max-w-56 w-full mt-1 p-3 text-sm bg-zinc-950/80 backdrop-blur-xl border border-white/5 shadow-xl shadow-black z-40">
				<div class="flex flex-col gap-2">
					<div class="flex items-center w-full justify-between">
						<span>File names</span>
						<Switch bind:checked={searchInNames} />
					</div>
					<div class="flex items-center w-full justify-between">
						<span>File content</span>
						<Switch bind:checked={searchInContent} />
					</div>
				</div>
			</div>
		{/if}
	</div>
{/if}

{#if showCommandBar}
	<div class="w-full flex items-center justify-between gap-2 relative p-1.5 bg-zinc-950/50 rounded-sm text-xs">
		<div class="flex items-center gap-1 min-w-0 flex-wrap">
			<SplitButton
				label="New"
				icon="plus"
				title="New folder (Ctrl+Shift+N)"
				menuTitle="Create new item"
				disabled={inArchive || inTrash}
				onclick={() => onCommand("new-folder")}
				items={[
					{ label: "New folder", icon: "folder", onclick: () => onCommand("new-folder") },
					{ label: "New file", icon: "textFile", onclick: () => onCommand("new-file") },
				]} />

			<div class="w-px h-5 bg-white/10 mx-1 shrink-0"></div>

			<Button
				variant="icon-ghost"
				size="none"
				disabled={!canCut}
				title="Cut (Ctrl+X)"
				onclick={() => onCommand("cut")}
				class="h-8 w-8 inline-flex items-center justify-center disabled:opacity-30 disabled:pointer-events-none">
				{@html icons.get("scissors", "size-4")}
			</Button>
			<Button
				variant="icon-ghost"
				size="none"
				disabled={!canCopy}
				title="Copy (Ctrl+C)"
				onclick={() => onCommand("copy")}
				class="h-8 w-8 inline-flex items-center justify-center disabled:opacity-30 disabled:pointer-events-none">
				{@html icons.get("copy", "size-4")}
			</Button>
			<Button
				variant="icon-ghost"
				size="none"
				disabled={!canPaste}
				title="Paste (Ctrl+V)"
				onclick={() => onCommand("paste")}
				class="h-8 w-8 inline-flex items-center justify-center disabled:opacity-30 disabled:pointer-events-none">
				{@html icons.get("clipboard", "size-4")}
			</Button>
			<Button
				variant="icon-ghost"
				size="none"
				disabled={!canRename}
				title="Rename (F2)"
				onclick={() => onCommand("rename")}
				class="h-8 w-8 inline-flex items-center justify-center disabled:opacity-30 disabled:pointer-events-none">
				{@html icons.get("edit", "size-4")}
			</Button>
			<Button
				variant="icon-ghost"
				size="none"
				disabled={!canShare}
				title="Share"
				onclick={() => onCommand("share")}
				class="h-8 w-8 inline-flex items-center justify-center disabled:opacity-30 disabled:pointer-events-none">
				{@html icons.get("send", "size-4")}
			</Button>
			<Button
				variant="icon-ghost"
				size="none"
				disabled={!canDelete}
				title={inTrash ? "Delete permanently (Shift+Del)" : "Move to Trash (Del · Shift-click to delete permanently)"}
				onclick={(e) => onCommand(e.shiftKey ? "delete-permanent" : "delete")}
				class="h-8 w-8 inline-flex items-center justify-center hover:text-red-300 hover:bg-red-500/15 disabled:opacity-30 disabled:pointer-events-none">
				{@html icons.get("trash", "size-4")}
			</Button>

			<div class="w-px h-5 bg-white/10 mx-1 shrink-0"></div>

			{#if canExtract}
				<SplitButton
					label="Extract"
					icon="archive"
					title="Smart extract"
					menuTitle="Extract options"
					menuWidth="w-48"
					onclick={() => onCommand("extract-smart")}
					items={[
						{ label: "Smart extract", icon: "archive", onclick: () => onCommand("extract-smart") },
						{ label: "Extract here", icon: "download", onclick: () => onCommand("extract-here") },
						{ label: "Extract to...", icon: "folder", onclick: () => onCommand("extract-to") },
					]} />
			{:else}
				<Button
					variant="icon-ghost"
					size="none"
					disabled={!canCompress}
					title="Compress to ZIP"
					onclick={() => onCommand("compress")}
					class="h-8 w-8 inline-flex items-center justify-center disabled:opacity-30 disabled:pointer-events-none">
					{@html icons.get("archive", "size-4")}
				</Button>
			{/if}

			<Button
				variant="icon-ghost"
				size="none"
				title="Select all (Ctrl+A)"
				onclick={() => onCommand("select-all")}
				class="h-8 w-8 inline-flex items-center justify-center">
				{@html icons.get("check", "size-4")}
			</Button>

			{#if selectedCount > 0}
				<span class="ml-1 px-2 py-0.5 rounded-full bg-white/5 text-zinc-400 tabular-nums shrink-0">{selectedCount} selected</span>
			{/if}
		</div>

		<Button
			variant="icon-ghost"
			size="none"
			title="Hide command bar"
			onclick={() => (showCommandBar = false)}
			class="h-7 w-7 inline-flex items-center justify-center shrink-0 text-zinc-500 hover:text-zinc-200">
			{@html icons.get("x", "size-3.5")}
		</Button>
	</div>
{/if}