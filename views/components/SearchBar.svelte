<script>
	import { onMount, tick } from "svelte";
	import icons from "#lib/icons";
	import Button from "#lib/components/Button.svelte";
	import DatePicker from "#lib/components/DatePicker.svelte";
	import Dropdown from "#lib/components/Dropdown.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Switch from "#lib/components/Switch.svelte";
	import { tagsStore } from "#lib/utils/tags.svelte.js";
	import {
		parseSearchQuery,
		stringifySearchTokens,
		getSearchHistory,
		pushSearchHistory,
		clearSearchHistory,
	} from "#lib/utils/searchFilter.js";

	let {
		value = $bindable(""),
		inputEl = $bindable(null),
		placeholder = "Search files…",
		showFilters = true,
		showScopeSwitches = false,
		searchInNames = $bindable(true),
		searchInContent = $bindable(false),
		compact = false,
		class: cls = "",
		onSubmit = () => {},
	} = $props();

	let open = $state(false);
	let showModal = $state(false);
	let wrapEl = $state(null);
	let history = $state([]);

	let tokens = $state([]);
	let draftText = $state("");
	let lastEmitted = "";

	let fType = $state("");
	let fExt = $state("");
	let fSizeOp = $state(">");
	let fSizeVal = $state("");
	let fSizeUnit = $state("mb");
	let fTag = $state("");
	let fIn = $state("");
	let fHidden = $state(false);
	let fDates = $state([]);

	const QUICK_FILTERS = [
		{ key: "type", icon: "folder", title: "Filter by file type", hint: "image, video, audio, code, archive, doc", insert: "type:" },
		{ key: "ext", icon: "textFile", title: "Filter by extension", hint: "png, mp4, rs, pdf…", insert: "ext:" },
		{ key: "size", icon: "drive", title: "Filter by size", hint: ">10mb, <500kb, >=1gb", insert: "size:>" },
		{ key: "tag", icon: "star", title: "Filter by tag color", hint: "red, yellow, blue, green…", insert: "tag:" },
	];

	const TYPE_OPTIONS = [
		{ id: "", label: "Any type" },
		{ id: "image", label: "Images" },
		{ id: "video", label: "Videos" },
		{ id: "audio", label: "Audio" },
		{ id: "doc", label: "Documents" },
		{ id: "code", label: "Code" },
		{ id: "archive", label: "Archives" },
		{ id: "folder", label: "Folders" },
		{ id: "file", label: "Files only" },
	];

	const SIZE_OPS = [
		{ id: ">", label: ">" },
		{ id: ">=", label: "≥" },
		{ id: "<", label: "<" },
		{ id: "<=", label: "≤" },
	];

	const SIZE_UNITS = [
		{ id: "kb", label: "KB" },
		{ id: "mb", label: "MB" },
		{ id: "gb", label: "GB" },
	];

	const DATE_OPS = [
		{ id: "before", label: "Before" },
		{ id: "after", label: "After" },
	];

	const TAG_OPTIONS = $derived([
		{ id: "", label: "Any tag" },
		...tagsStore.palette.map((tag) => ({ id: tag.id, label: tag.label })),
	]);

	function emitQuery(nextTokens = tokens, nextDraft = draftText) {
		const trimmed = nextDraft.trim();
		const built = stringifySearchTokens(nextTokens, trimmed ? [trimmed] : []);
		lastEmitted = built;
		value = built;
		return built;
	}

	function syncFromExternal(raw) {
		const parsed = parseSearchQuery(raw);
		tokens = parsed.tokens;
		draftText = parsed.terms.join(" ");
		lastEmitted = raw;
	}

	function commitDraftTokens() {
		if (!draftText.trim()) return;
		const parsed = parseSearchQuery(draftText);
		if (parsed.tokens.length === 0) return;
		tokens = [...tokens, ...parsed.tokens];
		draftText = parsed.terms.join(" ");
		emitQuery();
	}

	function removeToken(idx) {
		tokens = tokens.filter((_, i) => i !== idx);
		const q = emitQuery();
		onSubmit(q);
		tick().then(() => inputEl?.focus());
	}

	$effect(() => {
		const cur = value;
		if (cur !== lastEmitted) {
			syncFromExternal(cur);
		}
	});

	function syncModalFromValue() {
		commitDraftTokens();
		const p = parseSearchQuery(value);
		fType = "";
		fExt = "";
		fSizeOp = ">";
		fSizeVal = "";
		fSizeUnit = "mb";
		fTag = "";
		fIn = "";
		fHidden = false;
		const dates = [];
		for (const t of p.tokens) {
			if (t.key === "type" || t.key === "has") fType = t.value;
			else if (t.key === "ext") fExt = t.value;
			else if (t.key === "size") {
				const m = /^(>=|<=|>|<|=)?(\d+(?:\.\d+)?)(b|kb|mb|gb)?/i.exec(t.value);
				if (m) {
					fSizeOp = m[1] || ">=";
					fSizeVal = m[2];
					fSizeUnit = (m[3] || "mb").toLowerCase();
				}
			} else if (t.key === "tag") fTag = t.value;
			else if (t.key === "in" || t.key === "from") fIn = t.value;
			else if (t.key === "is" && t.value.toLowerCase() === "hidden") fHidden = true;
			else if (t.key === "before" || t.key === "after") dates.push({ op: t.key, date: t.value });
		}
		fDates = dates;
	}

	function applyModal() {
		const p = parseSearchQuery(value);
		const next = [];
		if (fType) next.push({ key: "type", value: fType });
		if (fExt.trim()) next.push({ key: "ext", value: fExt.trim().replace(/^\./, "") });
		if (fSizeVal.trim()) next.push({ key: "size", value: `${fSizeOp}${fSizeVal.trim()}${fSizeUnit}` });
		if (fTag) next.push({ key: "tag", value: fTag });
		if (fIn.trim()) next.push({ key: "in", value: fIn.trim() });
		if (fHidden) next.push({ key: "is", value: "hidden" });
		for (const d of fDates) {
			if (d.date) next.push({ key: d.op, value: d.date });
		}
		tokens = next;
		draftText = p.terms.join(" ");
		const q = emitQuery();
		if (q.trim()) history = pushSearchHistory(q);
		showModal = false;
		open = false;
		onSubmit(q);
	}

	function clearModal() {
		fType = "";
		fExt = "";
		fSizeOp = ">";
		fSizeVal = "";
		fSizeUnit = "mb";
		fTag = "";
		fIn = "";
		fHidden = false;
		fDates = [];
	}

	function insertToken(snippet) {
		commitDraftTokens();
		const trimmed = draftText.trimEnd();
		draftText = trimmed ? `${trimmed} ${snippet}` : snippet;
		emitQuery();
		open = true;
		tick().then(() => {
			inputEl?.focus();
			const len = draftText.length;
			inputEl?.setSelectionRange?.(len, len);
		});
	}

	function applyHistoryItem(q) {
		syncFromExternal(q);
		history = pushSearchHistory(q);
		open = false;
		onSubmit(q);
	}

	function openMoreFilters() {
		syncModalFromValue();
		open = false;
		showModal = true;
	}

	onMount(() => {
		history = getSearchHistory();
		if (value) syncFromExternal(value);
		const onDocDown = (e) => {
			if (wrapEl && !wrapEl.contains(e.target)) open = false;
		};
		document.addEventListener("pointerdown", onDocDown);
		return () => document.removeEventListener("pointerdown", onDocDown);
	});
</script>

<div bind:this={wrapEl} class="relative flex items-center gap-1.5 {cls}">
	<!-- svelte-ignore a11y_click_events_have_key_events -->
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div
		onclick={() => inputEl?.focus()}
		class="relative flex items-center flex-wrap gap-1 grow min-w-0 min-h-[2rem] pl-8 pr-8 py-1 rounded-full bg-white/5 text-xs text-zinc-100 focus-within:bg-white/10 transition-colors cursor-text">
		<span class="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-zinc-500">{@html icons.get("search", "size-3.5")}</span>

		{#each tokens as t, i (`${t.key}:${t.value}:${i}`)}
			<span class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md bg-white/10 border border-white/10 text-[11px] leading-tight shrink-0 select-none">
				<span class="font-semibold text-white">{t.key}:</span>
				<span class="text-zinc-300 max-w-28 truncate">{t.value}</span>
				<button
					type="button"
					aria-label="Remove {t.key} filter"
					onclick={(e) => {
						e.stopPropagation();
						removeToken(i);
					}}
					class="text-zinc-400 hover:text-white cursor-pointer ml-0.5">
					{@html icons.get("x", "size-2.5")}
				</button>
			</span>
		{/each}

		<input
			bind:this={inputEl}
			type="text"
			bind:value={draftText}
			placeholder={tokens.length ? "" : placeholder}
			oninput={() => emitQuery()}
			onfocus={() => {
				history = getSearchHistory();
				if (showFilters) open = true;
			}}
			onblur={() => commitDraftTokens()}
			onkeydown={(e) => {
				if (e.key === "Escape") {
					open = false;
				} else if (e.key === " " && draftText.includes(":")) {
					const parsed = parseSearchQuery(draftText);
					if (parsed.tokens.length > 0) {
						e.preventDefault();
						tokens = [...tokens, ...parsed.tokens];
						draftText = parsed.terms.join(" ");
						emitQuery();
					}
				} else if (e.key === "Backspace" && !draftText && tokens.length > 0) {
					e.preventDefault();
					removeToken(tokens.length - 1);
				} else if (e.key === "Enter") {
					commitDraftTokens();
					const q = emitQuery();
					if (q.trim()) history = pushSearchHistory(q);
					open = false;
					onSubmit(q);
				}
			}}
			class="grow min-w-14 bg-transparent text-xs text-zinc-100 placeholder:text-zinc-500 outline-none {compact ? 'py-0' : 'py-0.5'}" />

		{#if value || tokens.length || draftText}
			<Button
				variant="raw"
				size="none"
				aria-label="Clear search"
				onclick={(e) => {
					e.stopPropagation();
					tokens = [];
					draftText = "";
					emitQuery([], "");
					onSubmit("");
					inputEl?.focus();
				}}
				class="absolute right-2 top-1/2 -translate-y-1/2 p-1 rounded-full text-zinc-500 hover:text-zinc-200 hover:bg-white/10 cursor-pointer transition-colors">
				{@html icons.get("x", "size-3")}
			</Button>
		{/if}
	</div>

	{#if showFilters}
		<Button
			variant="icon-ghost"
			size="none"
			active={showModal}
			aria-label="Search filters"
			title="Search filters"
			onclick={(e) => {
				e.stopPropagation();
				openMoreFilters();
			}}
			class="p-2 text-xs shrink-0">
			{@html icons.get("funnel", "size-4")}
		</Button>
	{/if}

	{#if open && showFilters}
		<div class="absolute right-0 top-full mt-1.5 w-80 max-w-[calc(100vw-24px)] rounded-2xl bg-zinc-950/95 backdrop-blur-xl border border-white/10 shadow-2xl p-2 z-50 flex flex-col gap-2 text-xs select-none">
			<div class="flex flex-col gap-0.5">
				<span class="px-2.5 py-1 text-[11px] font-medium uppercase tracking-wider text-zinc-500">Filters</span>
				{#each QUICK_FILTERS as f (f.key)}
					<Button
						variant="raw"
						size="none"
						onclick={() => insertToken(f.insert)}
						class="w-full px-2.5 py-2 rounded-xl hover:bg-white/8 flex items-center gap-3 text-left transition-colors cursor-pointer">
						<span class="text-zinc-400 shrink-0">{@html icons.get(f.icon, "size-4")}</span>
						<div class="flex flex-col min-w-0">
							<span class="text-zinc-100">{f.title}</span>
							<span class="text-[11px] text-zinc-500 truncate"><span class="text-zinc-300">{f.insert}</span> {f.hint}</span>
						</div>
					</Button>
				{/each}
				<Button
					variant="raw"
					size="none"
					onclick={openMoreFilters}
					class="w-full px-2.5 py-2 rounded-xl hover:bg-white/8 flex items-center gap-3 text-left transition-colors cursor-pointer">
					<span class="text-zinc-400 shrink-0">{@html icons.get("adjustments", "size-4")}</span>
					<div class="flex flex-col min-w-0">
						<span class="text-zinc-100">More filters</span>
						<span class="text-[11px] text-zinc-500">dates, size ranges, tags, and hidden files</span>
					</div>
				</Button>
			</div>

			{#if history.length > 0}
				<div class="border-t border-white/5 pt-2 flex flex-col gap-1">
					<div class="px-2.5 flex items-center justify-between">
						<span class="text-[11px] font-medium uppercase tracking-wider text-zinc-500">History</span>
						<Button
							variant="raw"
							size="none"
							title="Clear history"
							onclick={() => (history = clearSearchHistory())}
							class="text-zinc-500 hover:text-zinc-200 cursor-pointer p-0.5 rounded hover:bg-white/10">
							{@html icons.get("trash", "size-3.5")}
						</Button>
					</div>
					<div class="flex flex-col gap-0.5 max-h-40 overflow-y-auto">
						{#each history as h (h)}
							{@const parsedH = parseSearchQuery(h)}
							<Button
								variant="raw"
								size="none"
								onclick={() => applyHistoryItem(h)}
								class="w-full px-2.5 py-1.5 rounded-lg hover:bg-white/8 flex items-center flex-wrap gap-1.5 text-left transition-colors cursor-pointer min-w-0">
								<span class="text-zinc-500 shrink-0">{@html icons.get("search", "size-3")}</span>
								{#each parsedH.tokens as ht, hi (`${ht.key}:${ht.value}:${hi}`)}
									<span class="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-md bg-white/10 border border-white/10 text-[11px] leading-tight shrink-0">
										<span class="font-semibold text-white">{ht.key}:</span>
										<span class="text-zinc-300">{ht.value}</span>
									</span>
								{/each}
								{#if parsedH.terms.length}
									<span class="truncate text-zinc-300">{parsedH.terms.join(" ")}</span>
								{/if}
							</Button>
						{/each}
					</div>
				</div>
			{/if}
		</div>
	{/if}
</div>

{#if showModal}
	<Modal
		size="md"
		z="z-140"
		icon="adjustments"
		title="Filters"
		subtitle="Combine rules to narrow down files"
		footerClass="justify-between gap-3"
		onClose={() => (showModal = false)}>
		<div class="px-6 pb-5 flex flex-col gap-3.5 text-xs select-none max-h-[68vh] overflow-y-auto">
			<div class="flex flex-col gap-1.5">
				<span class="text-zinc-200 font-medium">Type</span>
				<span class="text-[11px] text-zinc-500 -mt-1">Match a category of files or folders</span>
				<Dropdown
					bind:selected={fType}
					options={TYPE_OPTIONS}
					placeholder="Any type"
					innerClass="py-2 rounded-xl bg-white/5 border-white/10" />
			</div>

			<label class="flex flex-col gap-1.5">
				<span class="text-zinc-200 font-medium">Extension</span>
				<span class="text-[11px] text-zinc-500 -mt-1">Comma-separated, e.g. png, jpg, mp4</span>
				<input type="text" bind:value={fExt} placeholder="ex. png, rs, pdf" class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
			</label>

			<div class="flex flex-col gap-1.5">
				<span class="text-zinc-200 font-medium">Size</span>
				<div class="grid grid-cols-[4.5rem_1fr_5rem] gap-1.5 items-center">
					<Dropdown
						bind:selected={fSizeOp}
						options={SIZE_OPS}
						innerClass="py-2 rounded-xl bg-white/5 border-white/10" />
					<input type="number" min="0" bind:value={fSizeVal} placeholder="ex. 10" class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors tabular-nums" />
					<Dropdown
						bind:selected={fSizeUnit}
						options={SIZE_UNITS}
						innerClass="py-2 rounded-xl bg-white/5 border-white/10" />
				</div>
			</div>

			<div class="flex flex-col gap-1.5">
				<span class="text-zinc-200 font-medium">Date</span>
				<span class="text-[11px] text-zinc-500 -mt-1">Filter by modified date</span>
				<div class="flex flex-col gap-1.5">
					{#each fDates as row, i (i)}
						<div class="grid grid-cols-[6.5rem_1fr_auto] items-center gap-1.5">
							<Dropdown
								bind:selected={row.op}
								options={DATE_OPS}
								innerClass="py-2 rounded-xl bg-white/5 border-white/10" />
							<DatePicker bind:value={row.date} />
							<Button
								variant="icon"
								size="icon-sm"
								aria-label="Remove date"
								onclick={() => (fDates = fDates.filter((_, idx) => idx !== i))}>
								{@html icons.get("trash", "size-3.5")}
							</Button>
						</div>
					{/each}
					<Button
						variant="pill"
						size="none"
						onclick={() => (fDates = [...fDates, { op: "before", date: new Date().toISOString().slice(0, 10) }])}
						class="w-full py-2 px-4 border border-white/10 text-xs font-medium text-zinc-200">
						{@html icons.get("plus", "size-3.5")}
						<span>Add date</span>
					</Button>
				</div>
			</div>

			<div class="flex flex-col gap-1.5">
				<span class="text-zinc-200 font-medium">Tag</span>
				<Dropdown
					bind:selected={fTag}
					options={TAG_OPTIONS}
					placeholder="Any tag"
					innerClass="py-2 rounded-xl bg-white/5 border-white/10" />
			</div>

			<label class="flex flex-col gap-1.5">
				<span class="text-zinc-200 font-medium">Folder contains</span>
				<input type="text" bind:value={fIn} placeholder="ex. downloads" class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
			</label>

			{#if showScopeSwitches}
				<div class="pt-3 border-t border-white/5 flex flex-col gap-2.5">
					<span class="text-zinc-200 font-medium">Search in</span>
					<div class="flex items-center justify-between">
						<span class="text-zinc-300">File names</span>
						<Switch bind:checked={searchInNames} />
					</div>
					<div class="flex items-center justify-between">
						<span class="text-zinc-300">File content</span>
						<Switch bind:checked={searchInContent} />
					</div>
				</div>
			{/if}
		</div>

		{#snippet footer()}
			<Button variant="pill" size="none" onclick={clearModal} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Clear Filters</Button>
			<div class="flex items-center gap-2 shrink-0">
				<Button variant="pill" size="none" onclick={() => (showModal = false)} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
				<Button variant="pill-primary" size="none" onclick={applyModal} class="px-5 py-2 border border-white/15 text-xs">Apply Filters</Button>
			</div>
		{/snippet}
	</Modal>
{/if}
