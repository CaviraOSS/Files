<script>
	import { onMount, tick } from "svelte";
	import icons from "#lib/icons";
	import ErrorBanner from "#lib/components/ErrorBanner.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import Input from "#lib/components/Input.svelte";
	import { apiPlacesGet } from "#lib/utils/api.js";
	import { hoverScroll, scrollHorizontal } from "#lib/utils/scroll.js";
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
	let showAsPills = $state(true);
	let pathBarEl = $state(null);
	let pathInputEl = $state(null);
	let folders = $state([]);
	let loading = $state(false);
	let error = $state("");
	let showHidden = $state(false);
	let home = $state("/");
	let places = $state([]);
	let creating = $state(false);
	let newName = $state("");
	let newNameEl = $state(null);
	let menu = $state(null);
	let menuEl = $state(null);
	let menuPos = $state({ x: 0, y: 0 });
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
			const json = await apiPlacesGet();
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

	async function openPathEditor() {
		draft = current === "/" ? "/" : `${current}/`;
		showAsPills = false;
		await tick();
		pathInputEl?.focus();
		pathInputEl?.setSelectionRange(draft.length, draft.length);
	}

	function handlePathKeydown(e) {
		if (e.key === "Escape") {
			e.preventDefault();
			e.stopPropagation();
			showAsPills = true;
		} else if (e.key === "Enter") {
			e.preventDefault();
			showAsPills = true;
			loadDir(draft, true);
		}
	}

	$effect(() => {
		if (showAsPills) return;
		function onDown(e) {
			if (pathBarEl && !pathBarEl.contains(e.target)) showAsPills = true;
		}
		document.addEventListener("pointerdown", onDown);
		return () => document.removeEventListener("pointerdown", onDown);
	});

	function openMenu(e) {
		e.preventDefault();
		e.stopPropagation();
		menu = { x: e.clientX, y: e.clientY };
		menuPos = { x: e.clientX, y: e.clientY };
		tick().then(() => {
			if (!menuEl || !menu) return;
			const rect = menuEl.getBoundingClientRect();
			const pad = 8;
			menuPos = {
				x: Math.max(pad, Math.min(menu.x, window.innerWidth - rect.width - pad)),
				y: Math.max(pad, Math.min(menu.y, window.innerHeight - rect.height - pad)),
			};
		});
	}

	function closeMenu() {
		menu = null;
	}

	async function startNewFolder() {
		closeMenu();
		creating = true;
		await tick();
		newNameEl?.focus();
	}

	$effect(() => {
		if (!menu) return;
		function onDown(e) {
			if (menuEl && !menuEl.contains(e.target)) closeMenu();
		}
		function onKey(e) {
			if (e.key === "Escape") {
				e.preventDefault();
				e.stopPropagation();
				closeMenu();
			}
		}
		document.addEventListener("pointerdown", onDown);
		document.addEventListener("keydown", onKey, true);
		window.addEventListener("resize", closeMenu);
		return () => {
			document.removeEventListener("pointerdown", onDown);
			document.removeEventListener("keydown", onKey, true);
			window.removeEventListener("resize", closeMenu);
		};
	});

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
		<!-- svelte-ignore a11y_click_events_have_key_events -->
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			bind:this={pathBarEl}
			onclick={() => showAsPills && openPathEditor()}
			class="relative grow min-w-0 bg-zinc-950/50 rounded-sm flex items-center justify-between gap-2 p-1.5 text-xs transition-colors border {showAsPills ? 'border-transparent cursor-text hover:bg-zinc-950/70' : 'border-white/10 rounded-xl bg-zinc-950/80'}">
			{#if showAsPills}
				<div use:scrollHorizontal class="flex items-center gap-0.5 overflow-x-auto scrollbar-none">
					{#each crumbs as crumb, idx (crumb.path)}
						<Button
							variant="raw"
							size="none"
							onclick={(e) => {
								e.stopPropagation();
								loadDir(crumb.path, true);
							}}
							class="{idx === crumbs.length - 1 ? 'rounded-full bg-white/15 text-white' : 'rounded-sm bg-white/5 text-zinc-300 hover:bg-white/10 first:rounded-l-xl'} px-3 py-1 transition-colors shrink-0 cursor-pointer">
							{crumb.label}
						</Button>
					{/each}
				</div>
			{:else}
				<input
					bind:this={pathInputEl}
					type="text"
					spellcheck="false"
					autocomplete="off"
					bind:value={draft}
					onkeydown={handlePathKeydown}
					class="w-full bg-transparent border-none focus:outline-none text-zinc-100 text-xs py-1 px-1.5" />
			{/if}
		</div>
		<Button variant="icon-ghost" size="icon-sm" title="Refresh" onclick={() => loadDir(current, false)}>
			{@html icons.get("rotate", "size-3.5")}
		</Button>
	</div>

	{#if creating}
		<form
			onsubmit={(e) => {
				e.preventDefault();
				createFolder();
			}}
			class="flex items-center gap-2">
			<Input bind:this={newNameEl} bind:value={newName} title="New folder name" class="min-w-0 grow py-1.5 text-xs" />
			<Button variant="pill-primary" size="none" type="submit" disabled={!newName.trim()} class="px-5 py-2 border border-white/15 text-xs">Create</Button>
			<Button variant="pill" size="none" onclick={() => ((creating = false), (newName = ""))} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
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
					<span class="size-4 shrink-0 flex items-center justify-center text-zinc-400">
						{@html icons.material(place.icon, "size-4 -mt-0.5", true) || icons.material(place.name, "size-4 -mt-0.5", true) || icons.get(place.icon, "size-4")}
					</span>
					<span class="truncate capitalize">{place.name}</span>
				</Button>
			{/each}
		</div>

		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div use:hoverScroll oncontextmenu={openMenu} class="overflow-y-auto rounded-xl bg-white/[0.03] p-1.5 flex flex-col gap-0.5 text-xs">
			{#if error}
				<ErrorBanner {error} onDismiss={() => (error = "")} class="rounded-lg" />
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
			<Button variant="pill" size="none" onclick={close} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
			<Button variant="pill-primary" size="none" onclick={confirm} class="px-5 py-2 border border-white/15 text-xs">{confirmLabel}</Button>
		</div>
	{/snippet}
</Modal>

{#if menu}
	<div
		bind:this={menuEl}
		role="menu"
		tabindex="-1"
		oncontextmenu={(e) => e.preventDefault()}
		style:left={`${menuPos.x}px`}
		style:top={`${menuPos.y}px`}
		class="fixed z-150 w-44 bg-zinc-950/95 backdrop-blur-md border border-white/10 rounded-xl shadow-2xl py-1.5 px-1.25 flex flex-col gap-0.5 text-xs select-none">
		<Button variant="menu" size="none" role="menuitem" onclick={startNewFolder} class="px-2.5 py-1.5">
			<span class="shrink-0 text-zinc-400">{@html icons.get("folder", "size-3.5")}</span>
			<span class="truncate">New folder</span>
		</Button>
		<Button
			variant="menu"
			size="none"
			role="menuitem"
			onclick={() => {
				showHidden = !showHidden;
				closeMenu();
			}}
			class="px-2.5 py-1.5 justify-between">
			<span class="flex items-center gap-2.5 min-w-0">
				<span class="shrink-0 text-zinc-400 {showHidden ? 'opacity-100' : 'opacity-0'}">{@html icons.get("check", "size-3.5")}</span>
				<span class="truncate">Hidden files</span>
			</span>
		</Button>
	</div>
{/if}
