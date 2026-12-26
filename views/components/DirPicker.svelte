<script>
	import { onMount, tick } from "svelte";
	import icons from "#lib/icons";
	import ErrorBanner from "#lib/components/ErrorBanner.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import Input from "#lib/components/Input.svelte";
	import { apiPlacesGet, PUBLIC_APP_HOST, isTauri, tauriInvoke, tauriListen } from "#lib/utils/api.js";
	import { hoverScroll, scrollHorizontal } from "#lib/utils/scroll.js";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import { DEFAULT_KEYBINDS, matchesKeybind } from "#lib/utils/keybinds.js";
	import { apiFetchFiles, apiFsAction, normalizeDirPath, isWinPath, isRemotePath } from "#lib/utils/files.js";

	let {
		open = $bindable(true),
		value = "",
		mode = "dir",
		title = "Select folder",
		subtitle = "Navigate to a folder and confirm your selection.",
		confirmLabel = "Select folder",
		z = "z-140",
		standalone = false,
		onSelect = () => {},
		onClose = () => {},
	} = $props();

	const isFileMode = $derived(mode === "file");
	let selectedFile = $state("");

	let current = $state("/");
	let draft = $state("/");
	let showAsPills = $state(true);
	let pathBarEl = $state(null);
	let pathInputEl = $state(null);
	let dropdownEl = $state(null);
	let suggestionIndex = $state(0);
	let dirCache = $state({});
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
	let lastPointer = { x: -1, y: -1 };

	const useNativeWindow = $derived(!standalone && isTauri && Boolean(appConfig.values.general?.modalsInNewWindow));
	const modalBg = $derived(`color-mix(in oklab, var(--color-modal-bg, #000000) ${Math.round((appConfig.values.appearance?.modalOpacity ?? 0.5) * 100)}%, transparent)`);
	const modalBlur = $derived(`blur(var(--blur-modal, 24px))`);

	const visible = $derived(
		folders
			.filter((item) => (isFileMode || item.isDirectory) && (showHidden || !(item.isHidden || item.name?.startsWith("."))))
			.sort((a, b) => {
				if (a.isDirectory !== b.isDirectory) return a.isDirectory ? -1 : 1;
				return a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });
			}),
	);

	const crumbs = $derived.by(() => {
		if (isWinPath(current)) {
			const parts = current.split("/").filter(Boolean);
			const list = [{ label: parts[0], path: `${parts[0]}/` }];
			let acc = parts[0];
			for (let i = 1; i < parts.length; i++) {
				acc += `/${parts[i]}`;
				list.push({ label: parts[i], path: acc });
			}
			return list;
		}
		const parts = current.split("/").filter(Boolean);
		const list = [{ label: "/", path: "/" }];
		let acc = "";
		for (const part of parts) {
			acc += `/${part}`;
			list.push({ label: part, path: acc });
		}
		return list;
	});

	const parsedDraft = $derived.by(() => {
		const trimmed = draft.trim().replace(/\\/g, "/");
		const raw = isWinPath(trimmed) || trimmed.startsWith("/") ? trimmed : `/${trimmed}`;
		const slash = raw.lastIndexOf("/");
		if (isWinPath(raw)) {
			const root = `${raw.slice(0, 2)}/`;
			return {
				parent: slash <= 2 ? root : raw.slice(0, slash),
				query: raw.slice(slash + 1).toLowerCase(),
			};
		}
		return {
			parent: slash <= 0 ? "/" : raw.slice(0, slash),
			query: raw.slice(slash + 1).toLowerCase(),
		};
	});

	const pathSuggestions = $derived.by(() => {
		if (showAsPills) return [];
		const { parent, query } = parsedDraft;
		const entries = dirCache[parent] ?? (parent === current ? folders : []);
		return entries
			.filter((item) => item.isDirectory && item.name.toLowerCase().startsWith(query))
			.sort((a, b) => a.name.localeCompare(b.name))
			.map((item) => ({
				name: item.name,
				fullPath: parent.endsWith("/") ? `${parent}${item.name}` : `${parent}/${item.name}`,
			}));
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

	async function loadDir(target, push = false, silent = false) {
		const clean = normalizeDirPath(target);
		if (!silent) {
			loading = true;
			error = "";
		}
		try {
			const entries = await apiFetchFiles(clean);
			current = clean;
			draft = clean.endsWith("/") ? clean : `${clean}/`;
			if (!silent) selectedFile = "";
			folders = Array.isArray(entries) ? (isFileMode ? entries : entries.filter((item) => item.isDirectory)) : [];
			dirCache = { ...dirCache, [clean]: folders.filter((item) => item.isDirectory) };
			if (push && history[histIdx] !== clean) {
				const next = history.slice(0, histIdx + 1);
				next.push(clean);
				history = next;
				histIdx = next.length - 1;
			}
		} catch (err) {
			if (!silent) error = err.message || "Unable to open folder";
		} finally {
			if (!silent) loading = false;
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
			const created = current.endsWith("/") ? `${current}${name}` : `${current}/${name}`;
			newName = "";
			creating = false;
			if (isFileMode) {
				await loadDir(current, false);
				selectedFile = created;
			} else {
				await loadDir(created, true);
			}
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

	function onSuggestionMove(e, idx) {
		if (e.clientX === lastPointer.x && e.clientY === lastPointer.y) return;
		lastPointer = { x: e.clientX, y: e.clientY };
		suggestionIndex = idx;
	}

	async function scrollSuggestionIntoView(index) {
		await tick();
		if (!dropdownEl) return;
		const el = dropdownEl.querySelector(`[data-suggestion-index="${index}"]`);
		if (!el) return;
		const pad = 4;
		const box = dropdownEl.getBoundingClientRect();
		const row = el.getBoundingClientRect();
		let next = dropdownEl.scrollTop;
		if (row.top < box.top + pad) next += row.top - (box.top + pad);
		else if (row.bottom > box.bottom - pad) next += row.bottom - (box.bottom - pad);
		else return;
		dropdownEl.scrollTop = Math.max(0, next);
	}

	function handlePathKeydown(e) {
		if (e.key === "Escape") {
			e.preventDefault();
			e.stopPropagation();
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
			draft = `${pathSuggestions[suggestionIndex].fullPath}/`;
		} else if (e.key === "Enter") {
			e.preventDefault();
			const active = pathSuggestions[suggestionIndex];
			const target = active && !draft.endsWith("/") ? active.fullPath : draft;
			showAsPills = true;
			loadDir(target, true);
		}
	}

	function handleKeydown(e) {
		if (!open && !standalone) return;
		const binds = { ...DEFAULT_KEYBINDS, ...(appConfig.values.keybinds || {}) };
		const inInput = Boolean(e.target?.closest?.("input, textarea, select, [contenteditable='true']"));
		const hit = (id) => Boolean(binds[id] && matchesKeybind(e, binds[id]));

		if (hit("editPath") || hit("focusPath")) {
			e.preventDefault();
			e.stopPropagation();
			openPathEditor();
			return;
		}
		if (hit("refresh")) {
			e.preventDefault();
			e.stopPropagation();
			loadDir(current, false);
			return;
		}
		if (hit("toggleHidden")) {
			e.preventDefault();
			e.stopPropagation();
			showHidden = !showHidden;
			return;
		}
		if (inInput) return;
		if (hit("navBack")) {
			e.preventDefault();
			e.stopPropagation();
			goBack();
		} else if (hit("navUp")) {
			e.preventDefault();
			e.stopPropagation();
			goUp();
		} else if (standalone && e.key === "Escape") {
			e.preventDefault();
			close();
		}
	}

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

	function confirm() {
		const chosen = isFileMode ? selectedFile : normalizeDirPath(current);
		if (!chosen) return;
		onSelect(chosen);
		if (!standalone) open = false;
		onClose();
	}

	function close() {
		if (!standalone) open = false;
		onClose();
	}

	function startDrag(e) {
		if (!standalone || !isTauri || e.button !== 0 || e.target.closest("button, input")) return;
		window.__TAURI__?.window?.getCurrentWindow?.()?.startDragging?.().catch(() => {});
	}

	$effect(() => {
		pathSuggestions.length;
		suggestionIndex = 0;
	});

	$effect(() => {
		if (showAsPills || useNativeWindow) return;
		const { parent } = parsedDraft;
		if (dirCache[parent]) return;
		const controller = new AbortController();
		const timer = setTimeout(async () => {
			try {
				const list = await apiFetchFiles(parent, controller.signal);
				dirCache = { ...dirCache, [parent]: Array.isArray(list) ? list : [] };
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
		if (showAsPills) return;
		function onDown(e) {
			if (pathBarEl && !pathBarEl.contains(e.target)) showAsPills = true;
		}
		document.addEventListener("pointerdown", onDown);
		return () => document.removeEventListener("pointerdown", onDown);
	});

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

	$effect(() => {
		if (!useNativeWindow || !open) return;
		let active = true;
		let unReady = null;
		let unSelect = null;
		let unClose = null;
		const sendInit = () => {
			window.__TAURI__?.event?.emit("picker:init", { value, title, subtitle, confirmLabel }).catch(() => {});
		};
		(async () => {
			unReady = await tauriListen("picker:ready", sendInit);
			unSelect = await tauriListen("picker:select", (ev) => {
				if (!active) return;
				const chosen = ev.payload?.path;
				if (typeof chosen === "string" && chosen) onSelect(chosen);
				open = false;
				tauriInvoke("close_sub_window", { label: "dirpicker-window" }).catch(() => {});
				onClose();
			});
			unClose = await tauriListen("picker:close", () => {
				if (!active) return;
				open = false;
				tauriInvoke("close_sub_window", { label: "dirpicker-window" }).catch(() => {});
				onClose();
			});
			await tauriInvoke("open_sub_window", {
				label: "dirpicker-window",
				url: "/?win=dirpicker",
				title,
				width: 740,
				height: 540,
			}).catch(() => {});
			sendInit();
		})();
		return () => {
			active = false;
			unReady?.();
			unSelect?.();
			unClose?.();
		};
	});

	$effect(() => {
		if (useNativeWindow) return;
		const init = normalizeDirPath(value || "/");
		if (standalone) {
			current = init;
			draft = init === "/" ? "/" : `${init}/`;
			history = [init];
			histIdx = 0;
			loadDir(init, false);
		}
	});

	$effect(() => {
		if (useNativeWindow || (!open && !standalone)) return;
		const dir = current;
		if (!dir || isRemotePath(dir) || dir.includes("!/")) return;
		let debounce = null;
		const onChange = () => {
			clearTimeout(debounce);
			debounce = setTimeout(() => {
				if (current === dir) loadDir(dir, false, true);
			}, 180);
		};
		if (isTauri) {
			const id = `picker-watch-${Math.random().toString(36).slice(2)}`;
			let unlisten = null;
			let active = true;
			tauriListen(`files-watch:${id}`, onChange).then((fn) => {
				if (active) unlisten = fn;
				else fn();
			});
			tauriInvoke("files_watch_start", { id, dir }).catch(() => {});
			return () => {
				active = false;
				clearTimeout(debounce);
				unlisten?.();
				tauriInvoke("files_watch_stop", { id }).catch(() => {});
			};
		}
		if (typeof EventSource === "undefined") return;
		const source = new EventSource(`${PUBLIC_APP_HOST}/api/v1/files?dir=${encodeURIComponent(dir)}&watch=1`);
		source.addEventListener("change", onChange);
		return () => {
			clearTimeout(debounce);
			source.close();
		};
	});

	onMount(() => {
		if (useNativeWindow) return;
		const init = normalizeDirPath(value || "/");
		current = init;
		draft = init === "/" ? "/" : `${init}/`;
		history = [init];
		loadPlaces();
		loadDir(init, false);
	});
</script>

<svelte:window onkeydown={handleKeydown} />

{#snippet content()}
	<div class="flex items-center gap-1.5 relative z-20">
		<Button variant="icon-ghost" size="icon-sm" title="Back (Alt+←)" disabled={histIdx <= 0} onclick={goBack}>
			{@html icons.get("arrowTop", "size-3.5 -rotate-90")}
		</Button>
		<Button variant="icon-ghost" size="icon-sm" title="Up (Backspace)" disabled={current === "/"} onclick={goUp}>
			{@html icons.get("arrowTop", "size-3.5")}
		</Button>
		<!-- svelte-ignore a11y_click_events_have_key_events -->
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			bind:this={pathBarEl}
			onclick={() => showAsPills && openPathEditor()}
			class="relative grow min-w-0 bg-zinc-950/50 rounded-sm flex items-center justify-between gap-2 p-1.5 text-xs transition-colors border {showAsPills ? 'border-transparent cursor-text hover:bg-zinc-950/70' : 'border-white/10 rounded-t-xl bg-zinc-950/80'}">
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

				{#if pathSuggestions.length > 0}
					<div bind:this={dropdownEl} class="absolute scale-x-[100.12%] -mt-0.5 left-0 right-0 top-full p-1 bg-zinc-950/95 backdrop-blur-md border border-white/10 rounded-xl rounded-t-none shadow-2xl max-h-52 overflow-y-auto z-30">
						{#each pathSuggestions as s, idx (s.fullPath)}
							<Button
								variant="raw"
								size="none"
								data-suggestion-index={idx}
								onpointermove={(e) => onSuggestionMove(e, idx)}
								onmousedown={(e) => {
									e.preventDefault();
									showAsPills = true;
									loadDir(s.fullPath, true);
								}}
								class="w-full px-3 py-1.5 rounded-lg flex items-center justify-between gap-2 text-xs cursor-pointer {idx === suggestionIndex ? 'bg-white/10 text-white' : 'text-zinc-300'}">
								<span class="truncate">{s.name}/</span>
								<span class="text-xs text-zinc-500 truncate">{s.fullPath}</span>
							</Button>
						{/each}
					</div>
				{/if}
			{/if}
		</div>
		<Button variant="icon-ghost" size="icon-sm" title="Refresh (F5)" onclick={() => loadDir(current, false)}>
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

	<div class="grid grid-cols-[10rem_1fr] gap-2 {standalone ? 'grow min-h-0' : 'h-72 min-h-0'}">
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
				<div class="h-full flex items-center justify-center text-zinc-500 py-8">{isFileMode ? "Folder is empty" : "No subfolders here"}</div>
			{:else}
				{#each visible as entry (entry.path || entry.name)}
					{@const target = entry.path || (current === "/" ? `/${entry.name}` : `${current}/${entry.name}`)}
					{@const picked = !entry.isDirectory && selectedFile === target}
					<Button
						variant="raw"
						size="none"
						onclick={() => (entry.isDirectory ? loadDir(target, true) : (selectedFile = target))}
						ondblclick={() => {
							if (!entry.isDirectory) {
								selectedFile = target;
								confirm();
							}
						}}
						class="w-full px-2.5 py-1.5 rounded-lg flex items-center justify-between gap-2 text-left transition-colors cursor-pointer {picked ? 'bg-white/15 text-white' : 'text-zinc-300 hover:bg-white/10 hover:text-white'}">
						<span class="flex items-center gap-2 min-w-0">
							<span class="size-4 shrink-0 text-zinc-400 flex items-center justify-center">
								{@html icons.material(entry.name, "size-4", entry.isDirectory) || icons.get(entry.isDirectory ? "folder" : "textFile", "size-4")}
							</span>
							<span class="truncate">{entry.name}</span>
						</span>
						{#if entry.isDirectory}
							<span class="text-zinc-500 shrink-0">
								{@html icons.get("chevronRight", "size-3")}
							</span>
						{/if}
					</Button>
				{/each}
			{/if}
		</div>
	</div>
{/snippet}

{#snippet footerContent()}
	<span class="text-zinc-400 truncate min-w-0">{isFileMode ? selectedFile || current : current}</span>
	<div class="flex items-center gap-2 shrink-0">
		<Button variant="pill" size="none" onclick={close} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
		<Button variant="pill-primary" size="none" disabled={isFileMode && !selectedFile} onclick={confirm} class="px-5 py-2 border border-white/15 text-xs">{confirmLabel}</Button>
	</div>
{/snippet}

{#if standalone}
	<div
		style:background-color={modalBg}
		style:backdrop-filter={modalBlur}
		style:-webkit-backdrop-filter={modalBlur}
		class="h-svh w-screen rounded-2xl border border-white/10 flex flex-col overflow-hidden text-zinc-100 select-none">
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div onmousedown={startDrag} class="px-5 pt-4 pb-3 flex items-start justify-between gap-3 shrink-0 cursor-move">
			<div class="min-w-0 flex flex-col gap-0.5">
				<h2 class="text-sm font-medium text-zinc-100 truncate">{title}</h2>
				{#if subtitle}
					<span class="text-xs text-zinc-500 truncate">{subtitle}</span>
				{/if}
			</div>
			<Button variant="icon" size="icon-sm" aria-label="Close" title="Close" onclick={close}>
				{@html icons.get("x", "size-3.5")}
			</Button>
		</div>
		<div class="px-5 pb-4 flex flex-col gap-3 min-h-0 grow">
			{@render content()}
		</div>
		<div class="px-5 py-3 border-t border-white/5 flex items-center justify-between gap-3 shrink-0 text-xs">
			{@render footerContent()}
		</div>
	</div>
{:else if !useNativeWindow}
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
		{@render content()}
		{#snippet footer()}
			{@render footerContent()}
		{/snippet}
	</Modal>
{/if}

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
			class="px-2.5 py-1.5">
			<span class="shrink-0 text-zinc-400 {showHidden ? 'opacity-100' : 'opacity-0'}">{@html icons.get("check", "size-3.5")}</span>
			<span class="truncate">Hidden files</span>
		</Button>
	</div>
{/if}
