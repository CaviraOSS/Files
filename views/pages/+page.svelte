<script>
	import { PUBLIC_APP_NAME } from "$app/env/public";
	import { PUBLIC_APP_HOST, isTauri } from "#lib/utils/api.js";
	import { applyTheme } from "#lib/utils/theme.js";
	import { onMount } from "svelte";

	import { hoverScroll, scrollHorizontal } from "#lib/utils/scroll.js";
	import { operations, activeOperationCount, clearFinishedOperations, controlOperation, latestOperationId } from "#lib/utils/operations.js";
	import { apiGetOperations, formatSize } from "#lib/utils/files.js";
	import { tabManager } from "#lib/utils/tabs.svelte.js";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import { DEFAULT_KEYBINDS, matchesKeybind } from "#lib/utils/keybinds.js";

	import icons from "#lib/icons/index.js";
	import Files from "./Files.svelte";
	import Analytics from "./Analytics.svelte";
	import Manage from "./Manage.svelte";
	import Drives from "./Drives.svelte";
	import Settings from "./Settings.svelte";
	import Quickshare from "./Quickshare.svelte";
	import Progress from "#lib/components/Progress.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import Aside from "#lib/includes/Aside_0.svelte";

	applyTheme();

	let data = $state({
		places: {},
		user: {
			home: "/",
			name: "User",
		},
		drives: [],
		swaps: [],
		mtp: [],
	});

	let showOperations = $state(false);
	let isNativeApp = $state(false);

	function formatOperationSpeed(operation) {
		if (operation.speedBytesPerSecond > 0) {
			const speed = operation.speedBytesPerSecond;
			return `${speed >= 1024 ? formatSize(speed) : `${Math.round(speed)} Bytes`}/s`;
		}
		if (operation.speedItemsPerSecond > 0) return `${operation.speedItemsPerSecond.toFixed(1)} items/s`;
		return "Estimating speed";
	}

	function formatOperationEta(seconds) {
		if (seconds === null) return "Estimating";
		const remaining = Math.ceil(seconds);
		const hours = Math.floor(remaining / 3600);
		const minutes = Math.floor((remaining % 3600) / 60);
		const secs = remaining % 60;
		return hours ? `${hours}h ${minutes}m` : minutes ? `${minutes}m ${secs}s` : `${secs}s`;
	}

	const defaultHome = $derived(appConfig.values.general.defaultHome || data.user?.home || "/");

	onMount(async () => {
		isNativeApp = Boolean(window.__TAURI__?.core?.invoke);
		appConfig.hydrateLocal();
		tabManager.load();

		try {
			await appConfig.load();
		} catch (err) {
			console.error("Failed to load config:", err);
		}

		try {
			await apiGetOperations();
		} catch (err) {
			console.error("Failed to load file operations:", err);
		}

		try {
			const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/places`);
			const json = await res.json();
			data = json;
			tabManager.applyDefaultHome(appConfig.values.general.defaultHome || data.user?.home || "/");
		} catch (err) {
			console.error("Failed to load places:", err);
		}
	});

	function closeApp() {
		window.__TAURI__.core.invoke("close_app").catch((error) => console.error("Failed to close app:", error));
	}

	let windowBlurSupported = $state(true);

	$effect(() => {
		if (!isNativeApp) return;
		const enabled = Boolean(appConfig.values.blur.enabled && appConfig.values.blur.windowEnabled);
		const radius = Number(appConfig.values.blur.window) || 0;
		window.__TAURI__.core
			.invoke("set_window_blur", { enabled, radius })
			.then((ok) => {
				windowBlurSupported = Boolean(ok);
			})
			.catch((error) => {
				windowBlurSupported = false;
				console.error("Failed to set window blur:", error);
			});
	});

	$effect(() => {
		if ($latestOperationId) showOperations = true;
	});

	const tabIcons = {
		files: "folder",
		analytics: "presentationChart",
		manage: "starWand",
		drives: "drive",
		quickshare: "quickshare",
		settings: "cog",
	};
	const miscList = [
		{ id: "analytics", label: "Analytics" },
		
		
		{ id: "quickshare", label: "Quick Share" },
		{ id: "settings", label: "Settings" },
	];

	$effect(() => {
		window.addEventListener("keydown", handleGlobalKeydown);
		return () => {
			window.removeEventListener("keydown", handleGlobalKeydown);
		};
	});

	const ZOOM_STEP = 0.1;

	function applyZoom(next) {
		appConfig.set("appearance", { zoom: next }, { debounce: 180 });
	}

	function handleGlobalKeydown(e) {
		const el = e.target;
		if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable) && el.closest("[data-keybind-capture]")) return;
		const binds = appConfig.values.keybinds || DEFAULT_KEYBINDS;
		const hit = (id) => matchesKeybind(e, binds[id] ?? DEFAULT_KEYBINDS[id]);
		const zoom = appConfig.values.appearance.zoom;

		if (hit("reloadApp")) return e.preventDefault(), window.location.reload();
		if (hit("newTab")) return e.preventDefault(), tabManager.addTab(defaultHome);
		if (hit("closeTab") && tabManager.tabs.length > 1) return e.preventDefault(), tabManager.removeTab(e, tabManager.currentTabId);
		if (hit("zoomIn")) e.preventDefault(), applyZoom(zoom + ZOOM_STEP);
		else if (hit("zoomOut")) e.preventDefault(), applyZoom(zoom - ZOOM_STEP);
		else if (hit("zoomReset")) e.preventDefault(), applyZoom(1);
	}

	let tabStripEl;
	let lockedTabWidth = $state(null);

	function lockTabWidth() {
		if (!tabStripEl || lockedTabWidth !== null) return;
		const firstTab = tabStripEl.querySelector("[data-tab]");
		if (firstTab) {
			lockedTabWidth = firstTab.getBoundingClientRect().width;
		}
	}

	function unlockTabWidth() {
		lockedTabWidth = null;
	}

	let previewTab = $state(null);
	let previewPos = $state({ x: 0, y: 0 });
	let hoverTimeout = null;
	let lastPreviewClosedAt = 0;

	function showTabPreview(e, tab) {
		clearTimeout(hoverTimeout);
		const rect = e.currentTarget.getBoundingClientRect();
		const nextPos = {
			x: Math.min(rect.left, window.innerWidth - 280),
			y: rect.bottom + 6,
		};

		const withinWarmWindow = previewTab !== null || Date.now() - lastPreviewClosedAt < 1000;

		if (withinWarmWindow) {
			previewTab = tab;
			previewPos = nextPos;
		} else {
			hoverTimeout = setTimeout(() => {
				previewTab = tab;
				previewPos = nextPos;
			}, 300);
		}
	}

	function hideTabPreview() {
		clearTimeout(hoverTimeout);
		if (previewTab !== null) {
			lastPreviewClosedAt = Date.now();
			previewTab = null;
		}
	}

	$effect(() => {
		return () => clearTimeout(hoverTimeout);
	});
</script>

<svelte:head>
	<title>{tabManager.getTabTitle(tabManager.activeTab)} | {PUBLIC_APP_NAME}</title>
</svelte:head>

<div
	style:background-color={isTauri ? `color-mix(in oklab, var(--color-black) ${Math.round((appConfig.values.appearance.windowOpacity ?? 0.9) * 100)}%, transparent)` : undefined}
	data-window-blur={isNativeApp && !windowBlurSupported ? "compositor" : undefined}
	class="{isTauri ? '' : 'bg-black'} h-svh w-screen text-zinc-300 overflow-hidden relative">
	<div class="flex items-center px-2 mt-2.5 gap-1.5 text-sm min-w-0" onmousedown={(e) => { if (isNativeApp && e.button === 0 && !e.target.closest("button, [data-tab], input")) window.__TAURI__.window.getCurrentWindow().startDragging().catch(console.error); }}>
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div onmouseenter={lockTabWidth} onmouseleave={unlockTabWidth} class="flex items-center flex-1 min-w-0 gap-1">
			<div bind:this={tabStripEl} use:hoverScroll onwheel={scrollHorizontal} class="flex items-center gap-1 min-w-0 overflow-x-auto scrollbar-none">
				{#each tabManager.tabs as tab (tab.id)}
					{@const isActive = tab.id === tabManager.currentTabId}
					<!-- svelte-ignore a11y_click_events_have_key_events -->
					<!-- svelte-ignore a11y_no_static_element_interactions -->
					<div
						data-tab
						onclick={() => {
							hideTabPreview();
							tabManager.switchTab(tab.id);
						}}
						onmouseenter={(e) => showTabPreview(e, tab)}
						onmouseleave={hideTabPreview}
						style:width={lockedTabWidth !== null ? `${lockedTabWidth}px` : undefined}
						style:flex-shrink={lockedTabWidth !== null ? "0" : undefined}
						style:flex-grow={lockedTabWidth !== null ? "0" : undefined}
						class="group relative flex-auto w-40 min-w-16 max-w-40 h-8 rounded-lg px-2.5 pr-2 flex items-center gap-2 transition-colors cursor-pointer select-none {isActive ? 'bg-zinc-900 text-white' : 'bg-zinc-950 text-zinc-400 hover:bg-zinc-900/70 hover:text-zinc-200'}">
						<span class="shrink-0">
							{#if tab.mode === "files"}
								{@html icons.material(tabManager.getTabTitle(tab), "size-4", true) || icons.get(tabIcons[tab.mode] || "folder", "size-4")}
							{:else}
								{@html icons.get(tabIcons[tab.mode] || "folder", "size-4")}
							{/if}
						</span>
						<span class="text-sm truncate flex-1 min-w-0 pb-0.5 {tab.mode !== 'files' ? 'capitalize' : ''}">
							{tabManager.getTabTitle(tab)}
						</span>
						{#if tabManager.tabs.length > 1}
							<Button
								variant="raw"
								size="none"
								aria-label="Close tab"
								onclick={(e) => {
									hideTabPreview();
									tabManager.removeTab(e, tab.id);
								}}
								class="p-0.5 rounded-md shrink-0 transition-opacity hover:bg-zinc-700 cursor-pointer {isActive ? 'opacity-100' : 'opacity-0 group-hover:opacity-100'}">
								{@html icons.get("x", "size-3.5")}
							</Button>
						{/if}
					</div>
				{/each}
			</div>

			<Button variant="raw" size="none" aria-label="New tab" title="New tab" onclick={() => tabManager.addTab(defaultHome)} class="p-1.5 hover:bg-zinc-900 rounded-md transition-colors shrink-0 cursor-pointer">
				{@html icons.get("add", "size-4")}
			</Button>
		</div>

		<div data-tauri-drag-region class="grow min-w-8 h-8"></div>
		<div class="flex items-center gap-1 shrink-0 pl-1">
			<Button variant="raw" size="none" aria-label="Show file operations" aria-expanded={showOperations} onclick={() => (showOperations = !showOperations)} class="flex items-center p-1.5 rounded-md transition-colors shrink-0 cursor-pointer {showOperations ? 'bg-white/10' : 'bg-black hover:bg-zinc-900'}">
				{@html icons.get("sandclock", "size-4")}
				{#if $activeOperationCount > 0}
					<span class="ml-1 pr-1 text-center">
						{$activeOperationCount}
					</span>
				{/if}
			</Button>
			<Button variant="raw" size="none" aria-label="Reload window" title="Reload window" onclick={() => window.location.reload()} class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
				{@html icons.get("rotateLeft", "size-4")}
			</Button>
			{#if isNativeApp}
				<Button variant="raw" size="none" aria-label="Close app" title="Close app" onclick={closeApp} class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
					{@html icons.get("x", "size-4")}
				</Button>
			{/if}
		</div>
	</div>

	{#if previewTab}
		{@const previewPath = previewTab.mode === "files" ? previewTab.filePath || previewTab.path || "/" : `/${previewTab.mode}`}
		<div role="tooltip" style:left={`${Math.max(8, previewPos.x)}px`} style:top={`${previewPos.y}px`} class="fixed z-140 w-64 max-w-[calc(100vw-1rem)] px-3 py-2.5 rounded-xl bg-black/80 backdrop-blur-xl border border-white/10 shadow-2xl pointer-events-none select-none">
			<div class="flex items-center gap-1">
				<span class="shrink-0 text-zinc-400 mt-0.5">
					{@html icons.get(tabIcons[previewTab.mode] || "folder", "size-4")}
				</span>
				<span class="text-xs font-medium text-zinc-100 truncate {previewTab.mode !== 'files' ? 'capitalize' : ''}">
					{tabManager.getTabTitle(previewTab)}
				</span>
			</div>
			<span class="text-xs mt-1 text-zinc-500 break-all line-clamp-2">
				{previewPath}
			</span>
		</div>
	{/if}

	{#if showOperations}
		<Modal
			mode="popup"
			title="File operations"
			ariaLabel="File operations"
			badge={$activeOperationCount > 0 ? `${$activeOperationCount} active` : ""}
			class="fixed z-130 top-12 right-2 w-96 max-w-[calc(100vw-1rem)] max-h-[70vh] select-none"
			headerClass="px-4 py-3 border-b border-white/5"
			onClose={() => (showOperations = false)}>
			{#snippet headerActions()}
				{#if $operations.some((operation) => operation.status !== "running")}
					<Button
						variant="pill"
						size="xs"
						onclick={() => {
							clearFinishedOperations();
							showOperations = false;
						}}
						class="border border-white/5">
						Clear finished
					</Button>
				{/if}
			{/snippet}

			<div use:hoverScroll class="overflow-y-auto p-2 px-1 pl-1.5 flex flex-col gap-1 scrollbar-gutter-auto">
				{#if $operations.length === 0}
					<div class="py-10 px-4 flex flex-col items-center justify-center text-center gap-2">
						<div class="size-9 rounded-xl bg-white/3 border border-white/10 flex items-center justify-center text-zinc-500">
							{@html icons.get("check", "size-4")}
						</div>
						<div>
							<div class="text-zinc-300 font-medium">No recent operations</div>
							<div class="text-xs text-zinc-500 mt-0.5">Copies, moves, archives, and uploads appear here</div>
						</div>
					</div>
				{:else}
					{#each $operations as operation (operation.id)}
						{@const isRunning = operation.status === "running"}
						{@const isPaused = operation.status === "paused"}
						{@const isActive = ["running", "paused", "pausing", "resuming", "cancelling"].includes(operation.status)}
						{@const isFailed = operation.status === "failed"}
						{@const isWaiting = operation.status === "waiting"}
						{@const waveSpeed = operation.speedBytesPerSecond > 0 ? Math.min(120, Math.max(18, Math.round(Math.max(0, Math.log10(operation.speedBytesPerSecond) - 3) * 13 + 20))) : 12}
						{@const statusLabel = isRunning
							? "In progress"
							: isPaused
								? "Paused"
								: operation.status === "pausing"
									? "Pausing"
									: operation.status === "resuming"
										? "Resuming"
										: operation.status === "cancelling"
											? "Cancelling"
											: isFailed
												? "Failed"
												: isWaiting
													? "Needs attention"
													: operation.status === "cancelled"
														? "Cancelled"
														: "Complete"}
						{@const btnCls = "py-1.5 border border-white/5 shadow-sm shadow-black rounded-lg bg-white/5 hover:bg-white/10 text-zinc-300 transition-colors"}
						<div class="p-3 rounded-md first:rounded-t-xl last:rounded-b-xl bg-white/3 hover:bg-white/5 border border-white/5 transition-colors">
							<div class="flex items-start justify-between gap-2.5">
								<div class="min-w-0">
									<div class="font-medium text-zinc-100 truncate">{operation.title}</div>
									{#if operation.details}
										<div class="mt-0.5 text-xs text-zinc-500 truncate" title={operation.details}>
											{operation.details}
										</div>
									{/if}
								</div>

								<span class="shrink-0 px-2 py-0.5 rounded-full text-xs font-medium border bg-white/5 border-white/10 text-zinc-300">
									{statusLabel}
								</span>
							</div>

							{#if isActive}
								<div class="mt-2.5">
									<div class="mt-1.5 flex items-center justify-between gap-2 text-xs text-zinc-500">
										<span class={operation.percent !== null ? "text-zinc-300" : ""}>
											{operation.percent === null ? "Working…" : `${operation.percent}%`}
										</span>
										{#if isRunning}
											<span class="truncate text-right">
												{formatOperationSpeed(operation)} · ETA {formatOperationEta(operation.etaSeconds)}
											</span>
										{:else}
											<span class="truncate text-right">Paused</span>
										{/if}
									</div>
									<div class="w-full pr-2">
										<Progress progress={operation.percent ?? 0} max={100} strokeWidth={3} speed={waveSpeed} amplitude={3.7} wavelength={40} paused={!isRunning} class="mt-1" />
									</div>
								</div>
							{/if}

							{#if isActive && (operation.controls?.pause || operation.controls?.resume || operation.controls?.cancel)}
								<div class="mt-2 grid grid-cols-2 gap-2">
									{#if isRunning && operation.controls?.pause}
										<Button variant="default" size="none" onclick={() => controlOperation(operation.id, "pause")} class={btnCls}>Pause</Button>
									{/if}
									{#if isPaused && operation.controls?.resume}
										<Button variant="default" size="none" onclick={() => controlOperation(operation.id, "resume")} class={btnCls}>Resume</Button>
									{/if}
									{#if !(isRunning && operation.controls?.pause) && !(isPaused && operation.controls?.resume)}
										<div class=""></div>
									{/if}
									{#if operation.controls?.cancel}
										<Button
											variant="danger"
											size="none"
											disabled={operation.status === "cancelling"}
											onclick={() => controlOperation(operation.id, "cancel")}
											class="py-1.5 border border-red-500/10 shadow-sm shadow-black">
											Cancel
										</Button>
									{/if}
								</div>
							{/if}

							{#if operation.controlError}
								<div class="mt-2 px-2.5 py-1.5 rounded-lg bg-white/5 border border-white/10 text-xs text-zinc-400 wrap-break-word select-text">
									{operation.controlError}
								</div>
							{/if}

							{#if operation.error}
								<div class="mt-2 px-2.5 py-1.5 rounded-lg bg-white/5 border border-white/10 text-xs text-zinc-400 wrap-break-word select-text">
									{operation.error}
								</div>
							{/if}
						</div>
					{/each}
				{/if}
			</div>
		</Modal>
	{/if}

	<main class="relative flex h-[calc(100svh-3rem)] w-screen pt-2.5">
		<Aside onDrivesChanged={async () => { const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/places`); if (res.ok) data = await res.json(); }} {tabManager} {data} {miscList} {tabIcons} />

		{#if tabManager.currentMode === "files"}
			{#if tabManager.activeTab}
				<Files bind:directory={tabManager.activeTab.path} bind:filePath={tabManager.activeTab.filePath} mtpDevices={data.mtp} onOpenInTab={(item, directory) => tabManager.openInNewTab(item, directory)} />
			{/if}
		{:else if tabManager.currentMode === "analytics"}
			<Analytics />
		{:else if tabManager.currentMode === "manage"}
			<Manage />
		{:else if tabManager.currentMode === "drives"}
			<Drives onDrivesChanged={async () => { const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/places`); if (res.ok) data = await res.json(); }} onOpenPath={(p) => tabManager.openSidebarItem({}, { path: p }, data.user?.home || "/")} />
		{:else if tabManager.currentMode === "settings"}
			<Settings />
		{:else if tabManager.currentMode === "quickshare"}
			<Quickshare />
		{/if}
	</main>
</div>
