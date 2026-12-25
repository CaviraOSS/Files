<script>
	import { onMount } from "svelte";
	import icons from "#lib/icons";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import Input from "#lib/components/Input.svelte";
	import { PUBLIC_APP_HOST } from "#lib/utils/api.js";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import { apiFetchFiles, apiFsAction, normalizeDirPath } from "#lib/utils/files.js";

	let {
		open = $bindable(true),
		value = "",
		title = "Select folder",
		subtitle = "Navigate to a folder and confirm your selection.",
		confirmLabel = "Select folder",
		z = "z-140",
		onSelect = () => {},
		onClose = () => {},
	} = $props();

	let current = $state("/");
	let draft = $state("/");
	let folders = $state([]);
	let loading = $state(false);
	let error = $state("");
	let showHidden = $state(false);
	let home = $state("/");
	let places = $state([]);
	let creating = $state(false);
	let newName = $state("");
	let history = $state(["/"]);
	let histIdx = $state(0);

	const visible = $derived(
		folders
			.filter((item) => item.isDirectory && (showHidden || !(item.isHidden || item.name?.startsWith("."))))
			.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" })),
	);

	const crumbs = $derived.by(() => {
		const parts = current.split("/").filter(Boolean);
		const list = [{ label: "/", path: "/" }];
		let acc = "";
		for (const part of parts) {
			acc += `/${part}`;
			list.push({ label: part, path: acc });
		}
		return list;
	});

	const quickPlaces = $derived.by(() => {
		const base = [{ key: "home", name: "Home", path: home, icon: "home" }, ...places];
		const custom = (appConfig.values.places?.custom || []).map((item) => ({
			key: item.key,
			name: item.name,
			path: item.path,
			icon: item.icon || "folder",
		}));
		return [...base, ...custom];
	});

	async function loadDir(target, push = false) {
		const clean = normalizeDirPath(target);
		loading = true;
		error = "";
		try {
			const entries = await apiFetchFiles(clean);
			current = clean;
			draft = clean;
			folders = Array.isArray(entries) ? entries.filter((item) => item.isDirectory) : [];
			if (push && history[histIdx] !== clean) {
				const next = history.slice(0, histIdx + 1);
				next.push(clean);
				history = next;
				histIdx = next.length - 1;
			}
		} catch (err) {
			error = err.message || "Unable to open folder";
		} finally {
			loading = false;
		}
	}

	async function loadPlaces() {
		try {
			const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/places`);
			const json = await res.json().catch(() => ({}));
			if (json?.user?.home) home = json.user.home;
			if (json?.places && typeof json.places === "object") {
				places = Object.entries(json.places).map(([key, info]) => ({
					key,
					name: key,
					path: info.path,
					icon: info.icon || "folder",
				}));
			}
		} catch {}
	}

	function goUp() {
		if (current === "/") return;
		const parts = current.split("/").filter(Boolean);
		parts.pop();
		loadDir(parts.length ? `/${parts.join("/")}` : "/", true);
	}

	function goBack() {
		if (histIdx <= 0) return;
		histIdx -= 1;
		loadDir(history[histIdx], false);
	}

	async function createFolder() {
		const name = newName.trim();
		if (!name) return;
		try {
			await apiFsAction({ action: "new-folder", path: current, name });
			newName = "";
			creating = false;
			await loadDir(current, false);
		} catch (err) {
			error = err.message || "Failed to create folder";
		}
	}

	function confirm() {
		const chosen = normalizeDirPath(current);
		onSelect(chosen);
		open = false;
		onClose();
	}

	function close() {
		open = false;
		onClose();
	}

	onMount(() => {
		const init = normalizeDirPath(value || "/");
		current = init;
		draft = init;
		history = [init];
		loadPlaces();
		loadDir(init, false);
	});
</script>

<Modal
	bind:open
	size="lg"
	{z}
	{title}
	{subtitle}
	ariaLabel={title}
	onClose={close}
	bodyClass="px-5 pb-4 flex flex-col gap-3 min-h-0"
	footerClass="justify-between gap-3 text-xs">
	<div class="flex items-center gap-1.5">
		<Button variant="icon-ghost" size="icon-sm" title="Back" disabled={histIdx <= 0} onclick={goBack}>
			{@html icons.get("arrowTop", "size-3.5 -rotate-90")}
		</Button>
		<Button variant="icon-ghost" size="icon-sm" title="Up" disabled={current === "/"} onclick={goUp}>
			{@html icons.get("arrowTop", "size-3.5")}
		</Button>
		<form
			onsubmit={(e) => {
				e.preventDefault();
				loadDir(draft, true);
			}}
			class="min-w-0 grow">
			<Input bind:value={draft} title="Folder path" class="w-full py-1.5 text-xs" />
		</form>
		<Button variant="default" size="sm" onclick={() => (creating = !creating)} class="shrink-0">
			New folder
		</Button>
		<Button variant="ghost" size="sm" active={showHidden} onclick={() => (showHidden = !showHidden)} class="shrink-0">
			Hidden
		</Button>
		<Button variant="icon-ghost" size="icon-sm" title="Refresh" onclick={() => loadDir(current, false)}>
			{@html icons.get("rotate", "size-3.5")}
		</Button>
	</div>

	<div class="flex items-center gap-1 flex-wrap text-xs text-zinc-400">
		{#each crumbs as crumb, idx (crumb.path)}
			{#if idx > 0}<span class="text-zinc-600">/</span>{/if}
			<Button
				variant="raw"
				size="none"
				onclick={() => loadDir(crumb.path, true)}
				class="px-1.5 py-0.5 rounded-md cursor-pointer transition-colors {crumb.path === current ? 'bg-white/10 text-zinc-100' : 'hover:bg-white/5 hover:text-zinc-200'}">
				{crumb.label}
			</Button>
		{/each}
	</div>

	{#if creating}
		<form
			onsubmit={(e) => {
				e.preventDefault();
				createFolder();
			}}
			class="flex items-center gap-2">
			<Input bind:value={newName} title="New folder name" class="min-w-0 grow py-1.5 text-xs" />
			<Button variant="primary" size="sm" type="submit" disabled={!newName.trim()}>Create</Button>
			<Button variant="ghost" size="sm" onclick={() => ((creating = false), (newName = ""))}>Cancel</Button>
		</form>
	{/if}

	<div class="grid grid-cols-[10rem_1fr] gap-2 h-72 min-h-0">
		<div use:hoverScroll class="overflow-y-auto rounded-xl bg-white/[0.03] p-1.5 flex flex-col gap-0.5 text-xs">
			{#each quickPlaces as place (place.key)}
				<Button
					variant="raw"
					size="none"
					onclick={() => loadDir(place.path, true)}
					class="w-full px-2.5 py-1.5 rounded-lg flex items-center gap-2 text-left transition-colors cursor-pointer {normalizeDirPath(current) === normalizeDirPath(place.path) ? 'bg-white/10 text-white' : 'text-zinc-300 hover:bg-white/5 hover:text-white'}">
					<span class="size-3.5 shrink-0 flex items-center justify-center text-zinc-400">
						{@html icons.get(place.icon, "size-3.5")}
					</span>
					<span class="truncate capitalize">{place.name}</span>
				</Button>
			{/each}
		</div>

		<div use:hoverScroll class="overflow-y-auto rounded-xl bg-white/[0.03] p-1.5 flex flex-col gap-0.5 text-xs">
			{#if error}
				<div class="px-3 py-2 text-xs text-red-400">{error}</div>
			{/if}
			{#if loading}
				<div class="flex flex-col gap-1 p-1">
					{#each Array(6) as _}
						<div class="h-7 rounded-lg bg-white/[0.03] animate-pulse"></div>
					{/each}
				</div>
			{:else if visible.length === 0}
				<div class="h-full flex items-center justify-center text-zinc-500 py-8">No subfolders here</div>
			{:else}
				{#each visible as folder (folder.path || folder.name)}
					{@const target = folder.path || (current === "/" ? `/${folder.name}` : `${current}/${folder.name}`)}
					<Button
						variant="raw"
						size="none"
						onclick={() => loadDir(target, true)}
						class="w-full px-2.5 py-1.5 rounded-lg flex items-center justify-between gap-2 text-left text-zinc-300 hover:bg-white/10 hover:text-white transition-colors cursor-pointer">
						<span class="flex items-center gap-2 min-w-0">
							<span class="size-4 shrink-0 text-zinc-400 flex items-center justify-center">
								{@html icons.material(folder.name, "size-4", true) || icons.get("folder", "size-4")}
							</span>
							<span class="truncate">{folder.name}</span>
						</span>
						<span class="text-zinc-500 shrink-0">
							{@html icons.get("chevronRight", "size-3")}
						</span>
					</Button>
				{/each}
			{/if}
		</div>
	</div>

	{#snippet footer()}
		<span class="text-zinc-400 truncate min-w-0" title={current}>{current}</span>
		<div class="flex items-center gap-2 shrink-0">
			<Button variant="default" size="sm" onclick={close}>Cancel</Button>
			<Button variant="primary" size="sm" onclick={confirm}>{confirmLabel}</Button>
		</div>
	{/snippet}
</Modal>
