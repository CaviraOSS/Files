<script>
	import { tick } from "svelte";
	import icons from "#lib/icons";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import Switch from "#lib/components/Switch.svelte";
	import DirPicker from "#lib/components/DirPicker.svelte";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import { getRecentApps, recordRecentApp } from "#lib/utils/recentApps.js";
	import { apiFetchAllApps, apiSetDefaultAppsList, apiOpenWithApp, apiOpenMtpFile, isRemotePath } from "#lib/utils/files.js";

	let {
		open = $bindable(false),
		ext = "",
		filePath = "",
		associatedApps = [],
		onSaved = () => {},
		onError = () => {},
	} = $props();

	let installedApps = $state([]);
	let loading = $state(false);
	let search = $state("");
	let workingList = $state([]);
	let saving = $state(false);
	let openingId = $state(null);
	let setAsDefault = $state(false);
	let manageMode = $state(false);
	let showBinPicker = $state(false);
	let recentIds = $state(new Set());
	let searchInputEl = $state(null);
	let listEl = $state(null);
	let activeIndex = $state(0);

	const canOpenFile = $derived(Boolean(filePath));

	$effect(() => {
		if (!open) return;
		workingList = [...associatedApps];
		search = "";
		activeIndex = 0;
		setAsDefault = false;
		showBinPicker = false;
		manageMode = !filePath;
		recentIds = new Set(getRecentApps(ext).map((a) => a.id));
		if (installedApps.length === 0) {
			loading = true;
			apiFetchAllApps()
				.then((apps) => (installedApps = apps))
				.finally(() => (loading = false));
		}
		tick().then(() => searchInputEl?.focus());
	});

	$effect(() => {
		if (!open) return;
		manageMode;
		search;
		activeIndex = 0;
	});

	$effect(() => {
		if (!open) return;
		const len = (manageMode ? filteredInstalled : filteredPicker).length;
		if (len === 0) activeIndex = 0;
		else if (activeIndex >= len) activeIndex = len - 1;
	});

	function scrollActiveIntoView(idx) {
		tick().then(() => {
			listEl?.querySelector(`[data-app-idx="${idx}"]`)?.scrollIntoView({ block: "nearest" });
		});
	}

	function handleSearchKeydown(e) {
		const list = manageMode ? filteredInstalled : filteredPicker;
		if (!list.length) return;
		if (e.key === "ArrowDown") {
			e.preventDefault();
			activeIndex = Math.min(list.length - 1, activeIndex + 1);
			scrollActiveIntoView(activeIndex);
		} else if (e.key === "ArrowUp") {
			e.preventDefault();
			activeIndex = Math.max(0, activeIndex - 1);
			scrollActiveIntoView(activeIndex);
		} else if (e.key === "Enter") {
			e.preventDefault();
			const target = list[activeIndex];
			if (!target) return;
			if (manageMode) addApp(target);
			else openWith(target);
		}
	}

	const filteredPicker = $derived.by(() => {
		const q = search.trim().toLowerCase();
		const defIds = new Set(associatedApps.map((a) => a.id));
		return installedApps
			.filter((a) => !q || a.name.toLowerCase().includes(q) || a.command.toLowerCase().includes(q))
			.sort((a, b) => {
				const score = (x) => (defIds.has(x.id) ? 2 : 0) + (recentIds.has(x.id) ? 1 : 0);
				return score(b) - score(a);
			});
	});

	const filteredInstalled = $derived.by(() => {
		const q = search.trim().toLowerCase();
		const assignedIds = new Set(workingList.map((a) => a.id));
		return installedApps.filter((a) => {
			if (assignedIds.has(a.id)) return false;
			if (q && !a.name.toLowerCase().includes(q) && !a.command.toLowerCase().includes(q)) return false;
			return true;
		});
	});

	function moveUp(idx) {
		if (idx <= 0) return;
		const copy = [...workingList];
		[copy[idx - 1], copy[idx]] = [copy[idx], copy[idx - 1]];
		workingList = copy;
	}

	function moveDown(idx) {
		if (idx >= workingList.length - 1) return;
		const copy = [...workingList];
		[copy[idx], copy[idx + 1]] = [copy[idx + 1], copy[idx]];
		workingList = copy;
	}

	function removeApp(id) {
		workingList = workingList.filter((a) => a.id !== id);
	}

	function addApp(app) {
		workingList = [...workingList, app];
	}

	async function openWith(app) {
		if (!filePath || openingId) return;
		openingId = app.id;
		try {
			recordRecentApp(ext, app);
			if (setAsDefault && ext) {
				const nextList = [app, ...associatedApps.filter((a) => a.id !== app.id)];
				const updated = await apiSetDefaultAppsList(ext, nextList);
				onSaved(updated);
			}
			if (isRemotePath(filePath)) await apiOpenMtpFile(filePath, app);
			else await apiOpenWithApp(filePath, app);
			open = false;
		} catch (err) {
			onError(err?.message || String(err));
		} finally {
			openingId = null;
		}
	}

	async function save() {
		saving = true;
		try {
			const updated = await apiSetDefaultAppsList(ext, workingList);
			onSaved(updated);
			open = false;
		} finally {
			saving = false;
		}
	}
</script>

<Modal
	bind:open
	size="lg"
	z="z-[120]"
	title={manageMode ? `Default apps & order (.${ext || "file"})` : `Open with${ext ? ` (.${ext})` : ""}`}
	subtitle={manageMode ? `Top application opens .${ext || "file"} files by default` : "Pick an application to open this file"}
	closeOnEsc={!showBinPicker}
	class="max-h-[82vh] text-xs"
	headerClass="px-5 pt-5 pb-4 border-b border-white/5"
	footerClass="px-5 py-3.5 justify-between gap-3">
	{#if manageMode}
		<div class="grid grid-cols-1 md:grid-cols-2 gap-1 p-3 min-h-0 grow overflow-hidden">
			<div class="flex flex-col gap-2 min-h-0 overflow-hidden bg-zinc-950/40 rounded-xl p-3">
				<div class="flex items-center justify-between px-1">
					<span class="text-xs text-zinc-400">Preferred order</span>
					<span class="text-xs text-zinc-500 tabular-nums">{workingList.length}</span>
				</div>
				<div use:hoverScroll class="overflow-y-auto flex flex-col gap-1 grow pr-1">
					{#if workingList.length === 0}
						<div class="m-auto text-zinc-500 text-center py-8">Using system default<br />Add apps from the right</div>
					{/if}
					{#each workingList as app, idx (app.id)}
						<div class="flex items-center justify-between gap-2 bg-white/5 px-3 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl">
							<div class="flex items-center gap-2.5 min-w-0">
								<span class="text-xs text-zinc-500 tabular-nums w-3.5 shrink-0">{idx + 1}</span>
								<div class="flex flex-col min-w-0">
									<span class="text-zinc-200 font-medium truncate flex items-center gap-1.5">
										<span class="truncate">{app.name}</span>
										{#if idx === 0}
											<span class="text-[11px] px-1.5 py-0.5 rounded-full bg-white/15 text-white shrink-0">Default</span>
										{/if}
									</span>
									<span class="text-xs text-zinc-500 truncate">{app.command}</span>
								</div>
							</div>
							<div class="flex items-center gap-0.5 shrink-0">
								<Button variant="icon-ghost" size="icon-xs" title="Move up" disabled={idx === 0} onclick={() => moveUp(idx)}>
									{@html icons.get("arrowTop", "size-3")}
								</Button>
								<Button variant="icon-ghost" size="icon-xs" title="Move down" disabled={idx === workingList.length - 1} onclick={() => moveDown(idx)}>
									{@html icons.get("arrowTop", "size-3 rotate-180")}
								</Button>
								<Button variant="danger-ghost" size="icon-xs" title="Remove" onclick={() => removeApp(app.id)}>
									{@html icons.get("x", "size-3")}
								</Button>
							</div>
						</div>
					{/each}
				</div>
			</div>

			<div class="flex flex-col gap-2 min-h-0 overflow-hidden bg-zinc-950/40 rounded-xl p-3">
				<span class="text-xs text-zinc-400 px-1">Installed applications</span>
				<input
					bind:this={searchInputEl}
					type="text"
					placeholder="Search apps…"
					bind:value={search}
					onkeydown={handleSearchKeydown}
					class="w-full px-3 py-2 rounded-lg bg-white/5 text-xs text-zinc-200 placeholder:text-zinc-500 outline-none focus:bg-white/10 transition-colors" />
				<div bind:this={listEl} use:hoverScroll class="overflow-y-auto flex flex-col gap-1 grow pr-1">
					{#if loading}
						<div class="m-auto text-zinc-500 py-8">Scanning installed apps…</div>
					{:else if filteredInstalled.length === 0}
						<div class="m-auto text-zinc-500 py-8">No applications found</div>
					{:else}
						{#each filteredInstalled as app, idx (app.id)}
							<Button
								variant="raw"
								size="none"
								data-app-idx={idx}
								onmouseenter={() => (activeIndex = idx)}
								onclick={() => addApp(app)}
								class="group w-full flex items-center justify-between gap-2 px-3 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl text-left transition-colors cursor-pointer {idx === activeIndex ? 'bg-white/12 ring-1 ring-inset ring-white/15' : 'bg-white/3 hover:bg-white/8'}">
								<div class="flex flex-col min-w-0">
									<span class="text-zinc-200 truncate">{app.name}</span>
									<span class="text-xs text-zinc-500 truncate">{app.command}</span>
								</div>
								<span class="text-zinc-500 group-hover:text-zinc-200 shrink-0 transition-colors">{@html icons.get("add", "size-3.5")}</span>
							</Button>
						{/each}
					{/if}
				</div>
			</div>
		</div>
	{:else}
		<div class="flex flex-col p-3 gap-2 min-h-0 grow overflow-hidden">
			<input
				bind:this={searchInputEl}
				type="text"
				placeholder="Search installed apps…"
				bind:value={search}
				onkeydown={handleSearchKeydown}
				class="w-full px-3 py-2 rounded-lg bg-white/5 text-xs text-zinc-200 placeholder:text-zinc-500 outline-none focus:bg-white/10 transition-colors" />
			<div bind:this={listEl} use:hoverScroll class="overflow-y-auto flex flex-col gap-1 grow pr-1">
				{#if loading}
					<div class="m-auto text-zinc-500 py-8">Scanning installed apps…</div>
				{:else if filteredPicker.length === 0}
					<div class="m-auto text-zinc-500 py-8">No applications found</div>
				{:else}
					{#each filteredPicker as app, idx (app.id)}
						{@const isDefault = associatedApps[0]?.id === app.id}
						{@const isRecent = recentIds.has(app.id)}
						<Button
							variant="raw"
							size="none"
							data-app-idx={idx}
							disabled={openingId !== null}
							onmouseenter={() => (activeIndex = idx)}
							onclick={() => openWith(app)}
							class="group w-full flex items-center justify-between gap-2 px-3 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl text-left transition-colors cursor-pointer disabled:opacity-50 {idx === activeIndex ? 'bg-white/12 ring-1 ring-inset ring-white/15' : 'bg-white/3 hover:bg-white/8'}">
							<div class="flex items-center gap-2.5 min-w-0">
								<span class="shrink-0 text-zinc-400">{@html icons.get("urlLink", "size-3.5")}</span>
								<div class="flex flex-col min-w-0">
									<span class="text-zinc-200 truncate flex items-center gap-1.5">
										<span class="truncate">{app.name}</span>
										{#if isDefault}
											<span class="text-[11px] px-1.5 py-0.5 rounded-full bg-white/15 text-white shrink-0">Default</span>
										{:else if isRecent}
											<span class="text-[11px] px-1.5 py-0.5 rounded-full bg-white/5 text-zinc-400 shrink-0">Recent</span>
										{/if}
									</span>
									<span class="text-xs text-zinc-500 truncate">{app.command}</span>
								</div>
							</div>
							<span class="text-zinc-500 group-hover:text-zinc-200 shrink-0 flex items-center gap-1 transition-colors">
								<span>{openingId === app.id ? "Opening…" : "Open"}</span>
								{@html icons.get("arrowTop", "size-3 rotate-45")}
							</span>
						</Button>
					{/each}
				{/if}
			</div>
		</div>
	{/if}

	{#snippet footer()}
		{#if manageMode}
			<Button variant="pill" size="none" onclick={() => (open = false)} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
			<div class="flex items-center gap-2">
				{#if canOpenFile}
					<Button variant="pill" size="none" onclick={() => (manageMode = false)} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Back</Button>
				{/if}
				<Button variant="pill-primary" size="none" disabled={saving} onclick={save} class="px-5 py-2 border border-white/15 text-xs">
					{saving ? "Saving…" : "Save changes"}
				</Button>
			</div>
		{:else}
			<div class="flex items-center gap-2.5 flex-wrap">
				<Switch bind:checked={setAsDefault} disabled={!ext} />
				<span class="text-xs text-zinc-300">Use as default</span>
				<Button variant="pill" size="none" onclick={() => (showBinPicker = true)} class="px-3.5 py-1.5 border border-white/10 text-xs text-zinc-200">
					Browse binary…
				</Button>
			</div>
			<div class="flex items-center gap-2">
				<Button variant="pill" size="none" disabled={!ext} onclick={() => (manageMode = true)} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Manage defaults</Button>
				<Button variant="pill" size="none" onclick={() => (open = false)} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
			</div>
		{/if}
	{/snippet}
</Modal>

{#if showBinPicker}
	<DirPicker
		mode="file"
		z="z-[140]"
		value="/usr/bin"
		title="Select application binary"
		subtitle="Choose an executable to run with this file"
		confirmLabel="Run"
		onSelect={(chosen) => {
			if (!chosen) return;
			const name = chosen.split(/[\\/]/).at(-1) || chosen;
			openWith({ id: `bin:${chosen}`, name, command: chosen, binary: true });
		}}
		onClose={() => (showBinPicker = false)} />
{/if}
