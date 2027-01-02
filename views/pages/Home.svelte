<script>
	import icons from "#lib/icons";
	import { apiPlacesPost, isTauri, tauriInvoke } from "#lib/utils/api.js";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import { formatBytes, formatDate, formatDriveError } from "#lib/utils/format.js";
	import { apiOpenWithApp, getThumbnailUrl, isSupportedImage } from "#lib/utils/files.js";
	import { isVideoFile } from "#lib/utils/media.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";
	import PageHeader from "#lib/components/PageHeader.svelte";
	import Button from "#lib/components/Button.svelte";
	import ErrorBanner from "#lib/components/ErrorBanner.svelte";
	import NtfsModal from "#lib/components/NtfsModal.svelte";

	let {
		data = { places: {}, user: { home: "/", name: "User" }, drives: [], adb: [], mtp: [] },
		tabManager,
		onOpenPath = () => {},
		onOpenFile = () => {},
		onOpenMode = () => {},
		onDrivesChanged = async () => {},
	} = $props();

	let recent = $state([]);
	let loading = $state(false);
	let loadedOnce = false;
	let query = $state("");
	let category = $state("all");
	let thumbErrors = $state(new Set());
	let busyDrive = $state(null);
	let driveError = $state(null);
	let ntfsPrompt = $state(null);

	async function mountOrOpenDrive(e, drive, ntfsMode = "") {
		if (busyDrive) return;
		if (drive.isMounted && drive.path) {
			handlePlaceClick(e, drive.path);
			return;
		}
		if (!isTauri || !drive.deviceNode) {
			onOpenMode("drives");
			return;
		}
		busyDrive = drive.deviceNode;
		driveError = null;
		try {
			const json = await apiPlacesPost({
				action: "mount-block",
				device: drive.deviceNode,
				...(ntfsMode ? { ntfsMode } : {}),
			});
			if (json?.ntfsBlocked) {
				ntfsPrompt = { ...json, drive };
				return;
			}
			ntfsPrompt = null;
			onDrivesChanged().catch(() => {});
			const mounted = json.drives?.find((d) => d.deviceNode === drive.deviceNode);
			const target = json.mountedPath || mounted?.path;
			if (target) handlePlaceClick({}, target);
		} catch (err) {
			ntfsPrompt = null;
			const info = formatDriveError(err, true);
			driveError = { id: drive.deviceNode, ...info };
			showAlert(info.message || "Failed to mount drive", 4000, "error");
		} finally {
			busyDrive = null;
		}
	}

	const showRecentFiles = $derived(Boolean(appConfig.values.general?.showRecentFiles));

	const CATEGORIES = [
		{ id: "all", label: "All" },
		{ id: "image", label: "Images" },
		{ id: "video", label: "Videos" },
		{ id: "audio", label: "Audio" },
		{ id: "doc", label: "Documents" },
		{ id: "archive", label: "Archives" },
	];

	const DOC_EXTS = new Set(["pdf", "doc", "docx", "odt", "rtf", "txt", "md", "csv", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "json", "xml", "yaml", "yml", "toml"]);
	const ARCHIVE_EXTS = new Set(["zip", "tar", "gz", "tgz", "xz", "txz", "bz2", "7z", "rar", "iso", "zst"]);
	const AUDIO_EXTS = new Set(["mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "wma", "alac"]);

	const TOOL_LINKS = [
		{ mode: "drives", label: "Drives", icon: "drive" },
		{ mode: "analytics", label: "Analytics", icon: "presentationChart" },
		{ mode: "quickshare", label: "Quick Share", icon: "quickshare" },
		{ mode: "settings", label: "Settings", icon: "cog" },
	];

	const homePath = $derived(appConfig.values.general?.defaultHome || data.user?.home || "/");

	const quickLinks = $derived.by(() => {
		const defaults = Object.entries(data.places || {}).map(([key, val]) => ({
			key,
			name: key,
			path: val.path,
			icon: val.icon || "folder",
		}));
		const custom = (appConfig.values.places?.custom || []).map((item) => ({
			key: item.key,
			name: item.name,
			path: item.path,
			icon: item.icon || "folder",
		}));
		const all = [...defaults, ...custom];
		const order = appConfig.values.places?.order || [];
		const rank = new Map(order.map((k, idx) => [k, idx]));
		all.sort((a, b) => (rank.has(a.key) ? rank.get(a.key) : 1e9) - (rank.has(b.key) ? rank.get(b.key) : 1e9));
		return [{ key: "__home__", name: "Home", path: homePath, icon: "home" }, ...all];
	});

	const filteredQuickLinks = $derived.by(() => {
		const q = query.trim().toLowerCase();
		if (!q) return quickLinks;
		return quickLinks.filter((p) => p.name.toLowerCase().includes(q) || (p.path || "").toLowerCase().includes(q));
	});

	const visibleDrives = $derived((data.drives || []).filter((d) => !d.hideFromUI));

	const deviceCards = $derived.by(() => {
		const out = [];
		for (const dev of data.adb || []) {
			out.push({
				key: `adb:${dev.id}`,
				name: dev.name || dev.model || dev.id,
				sub: "ADB device",
				path: dev.path || `/adb/${dev.id}`,
				icon: "android",
			});
		}
		for (const dev of data.mtp || []) {
			if ((data.adb || []).some((a) => a.serial && dev.serial && a.serial === dev.serial)) continue;
			out.push({
				key: `mtp:${dev.id || dev.path}`,
				name: dev.name || "MTP Device",
				sub: "MTP device",
				path: dev.path,
				icon: "android",
			});
		}
		return out;
	});

	const driveSummary = $derived.by(() => {
		let total = 0;
		let used = 0;
		let mountedCount = 0;
		for (const d of visibleDrives) {
			if (d.isMounted) {
				mountedCount += 1;
				total += Number(d.sizeBytes ?? d.totalBytes ?? 0);
				used += Number(d.fsUsedBytes ?? d.usedBytes ?? 0);
			}
		}
		const parts = [];
		if (total > 0 && used > 0) parts.push(`${formatBytes(used)} / ${formatBytes(total)} used`);
		else if (total > 0) parts.push(`${formatBytes(total)} mounted`);
		const totalDevs = visibleDrives.length + deviceCards.length;
		parts.push(`${totalDevs} ${totalDevs === 1 ? "device" : "devices"}`);
		return parts.join(" · ");
	});

	function fileCategory(item) {
		const mime = (item.mime || "").toLowerCase();
		const ext = (item.extension || "").toLowerCase();
		if (mime.startsWith("image/") || isSupportedImage(item)) return "image";
		if (mime.startsWith("video/") || isVideoFile(item)) return "video";
		if (mime.startsWith("audio/") || AUDIO_EXTS.has(ext)) return "audio";
		if (ARCHIVE_EXTS.has(ext)) return "archive";
		if (mime.startsWith("text/") || mime === "application/pdf" || DOC_EXTS.has(ext)) return "doc";
		return "other";
	}

	const filteredRecent = $derived.by(() => {
		const q = query.trim().toLowerCase();
		return recent.filter((item) => {
			if (category !== "all" && fileCategory(item) !== category) return false;
			if (!q) return true;
			return item.name.toLowerCase().includes(q) || (item.parentDir || "").toLowerCase().includes(q);
		});
	});

	function shortDir(dir) {
		if (!dir) return "";
		if (homePath && homePath !== "/" && dir.startsWith(homePath)) {
			return `~${dir.slice(homePath.length)}` || "~";
		}
		return dir;
	}

	function driveStats(drive) {
		const usedBytes = drive.fsUsedBytes ?? drive.usedBytes ?? null;
		const availBytes = drive.fsAvailBytes ?? drive.availableBytes ?? null;
		const totalBytes = drive.sizeBytes ?? drive.totalBytes ?? null;
		const rawPct =
			drive.fsUsePercent ??
			drive.usePercent ??
			(totalBytes > 0 && usedBytes != null ? (usedBytes / totalBytes) * 100 : null);
		const pctNum = rawPct != null ? Number(String(rawPct).replace("%", "")) : null;
		const pct = pctNum != null && Number.isFinite(pctNum) ? Math.min(100, Math.max(0, pctNum)) : null;
		const tone =
			pct === null
				? { ring: "rgba(255,255,255,0.18)", wash: "transparent", line: "transparent", text: "text-zinc-400" }
				: pct >= 90
					? { ring: "rgb(248 113 113)", wash: "rgba(248,113,113,0.08)", line: "rgba(248,113,113,0.65)", text: "text-red-300" }
					: pct >= 75
						? { ring: "rgb(251 191 36)", wash: "rgba(251,191,36,0.07)", line: "rgba(251,191,36,0.6)", text: "text-amber-300" }
						: { ring: "rgba(255,255,255,0.75)", wash: "rgba(255,255,255,0.035)", line: "rgba(255,255,255,0.35)", text: "text-zinc-200" };
		return {
			usedLabel: drive.fsUsed || (usedBytes != null ? formatBytes(usedBytes) : ""),
			availLabel: drive.fsAvail || (availBytes != null ? formatBytes(availBytes) : ""),
			totalLabel: drive.size || (totalBytes != null ? formatBytes(totalBytes) : ""),
			pct,
			tone,
			hasUsage: Boolean(drive.isMounted && (usedBytes != null || pct != null)),
		};
	}

	function formatRecentTime(isoOrMs) {
		if (!isoOrMs) return "";
		const ms = typeof isoOrMs === "number" ? isoOrMs : Date.parse(isoOrMs);
		if (!Number.isFinite(ms)) return "";
		const diff = Math.max(0, Math.floor((Date.now() - ms) / 1000));
		if (diff < 60) return "Just now";
		if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
		if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
		if (diff < 604800) return `${Math.floor(diff / 86400)}d ago`;
		return formatDate(ms, true);
	}

	function markThumbError(path) {
		const next = new Set(thumbErrors);
		next.add(path);
		thumbErrors = next;
	}

	async function loadRecent() {
		if (!isTauri || !showRecentFiles) {
			loading = false;
			return;
		}
		loading = true;
		try {
			const res = await tauriInvoke("recent_files", { limit: 80 });
			recent = Array.isArray(res?.items) ? res.items : [];
			loadedOnce = true;
		} catch (err) {
			recent = [];
			showAlert(err?.message || "Failed to load recent files", 3500, "error");
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		if (showRecentFiles && !loadedOnce && !loading) {
			loadRecent();
		} else if (!showRecentFiles) {
			loadedOnce = false;
		}
	});

	function handlePlaceClick(e, path) {
		if (!path) return;
		if (e.ctrlKey || e.metaKey) {
			tabManager.openSidebarItem(e, { path, mode: "files" }, homePath);
		} else {
			onOpenPath(path);
		}
	}

	function handleOpenExternal(e, item) {
		e.stopPropagation();
		if (!item?.path) return;
		apiOpenWithApp(item.path, null).catch((err) => showAlert(err?.message || "Failed to open file", 3500, "error"));
	}
</script>

<main class="grow flex flex-col gap-1 pb-2 pr-2 min-w-0 select-none overflow-hidden">
	<PageHeader title="Home" icon="home">
		<div class="flex items-center gap-1.5">
			<div class="relative flex items-center">
				<span class="pointer-events-none absolute left-3 text-zinc-500">{@html icons.get("search", "size-3.5")}</span>
				<input
					type="text"
					bind:value={query}
					placeholder={showRecentFiles ? "Search places & recents…" : "Search places…"}
					class="w-48 sm:w-60 pl-8 pr-7 py-1.5 rounded-full bg-white/5 text-xs text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 transition-colors" />
				{#if query}
					<Button
						variant="raw"
						size="none"
						aria-label="Clear filter"
						onclick={() => (query = "")}
						class="absolute right-2.5 text-zinc-500 hover:text-zinc-200 cursor-pointer">
						{@html icons.get("x", "size-3.5")}
					</Button>
				{/if}
			</div>
			{#if showRecentFiles}
				<Button variant="icon" size="icon-sm" aria-label="Refresh" title="Refresh recent files" onclick={loadRecent}>
					{@html icons.get("rotate", "size-3.5")}
				</Button>
			{/if}
		</div>
	</PageHeader>

	<div use:hoverScroll class="grow min-h-0 flex flex-col gap-6 bg-zinc-950/50 rounded-t-sm rounded-b-2xl p-4">
		<div class="flex flex-col gap-3 shrink-0">
			<div class="flex flex-wrap items-center justify-between gap-2 px-1">
				<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">Places</span>
				<div class="flex items-center gap-1.5 flex-wrap">
					{#each TOOL_LINKS as tool (tool.mode)}
						<Button
							variant="raw"
							size="none"
							onclick={() => onOpenMode(tool.mode)}
							class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/5 hover:bg-white/10 text-xs text-zinc-400 hover:text-zinc-100 transition-colors cursor-pointer">
							{@html icons.get(tool.icon, "size-3.5")}
							<span>{tool.label}</span>
						</Button>
					{/each}
				</div>
			</div>

			{#if filteredQuickLinks.length === 0}
				<div class="text-xs text-zinc-500 px-1 py-2">No matching places.</div>
			{:else}
				<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1 rounded-2xl overflow-hidden">
					{#each filteredQuickLinks as place (place.key)}
						<Button
							variant="raw"
							size="none"
							onclick={(e) => handlePlaceClick(e, place.path)}
							class="group flex items-center gap-4 px-4 py-3 rounded-sm bg-white/3 hover:bg-white/10 transition-colors text-left cursor-pointer min-w-0">
							<span class="text-zinc-300 shrink-0 size-6 flex items-center justify-center">
								{@html icons.material(place.name, "size-5", true) || icons.get(place.icon || "folder", "size-5")}
							</span>
							<div class="flex flex-col min-w-0">
								<span class="text-sm text-zinc-100 capitalize truncate">{place.name}</span>
								<div class="flex items-center gap-2 min-w-0">
									<span class="text-xs text-zinc-400 truncate">{shortDir(place.path)}</span>
								</div>
							</div>
						</Button>
					{/each}
				</div>
			{/if}
		</div>

		{#if visibleDrives.length > 0 || deviceCards.length > 0}
			<div class="flex flex-col gap-3 shrink-0">
				<div class="flex items-center justify-between gap-2 px-1">
					<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">Drives & Devices</span>
					<div class="flex items-center gap-3">
						<span class="text-xs text-zinc-500 tabular-nums hidden sm:inline">{driveSummary}</span>
						<Button
							variant="raw"
							size="none"
							onclick={() => onOpenMode("drives")}
							class="text-xs text-zinc-400 hover:text-white inline-flex items-center gap-1 cursor-pointer transition-colors">
							<span>Manage</span>
							{@html icons.get("chevronRight", "size-3.5")}
						</Button>
					</div>
				</div>

				<div class="grid grid-cols-1 {visibleDrives.length > 1 ? 'sm:grid-cols-2' : ''} {visibleDrives.length > 2 ? 'lg:grid-cols-3' : ''} gap-1 rounded-2xl overflow-hidden">
					{#each visibleDrives as drive (drive.deviceNode)}
						{@const mounted = Boolean(drive.isMounted && drive.path)}
						{@const st = driveStats(drive)}
						{@const isBusy = busyDrive === drive.deviceNode}
						<Button
							variant="raw"
							size="none"
							disabled={busyDrive !== null}
							onclick={(e) => mountOrOpenDrive(e, drive)}
							class="group relative overflow-hidden flex items-center justify-between gap-4 px-4 py-3.5 rounded-sm bg-white/3 hover:bg-white/10 transition-colors text-left cursor-pointer min-w-0 disabled:opacity-60">
							{#if st.hasUsage && st.pct !== null}
								<div
									class="pointer-events-none absolute inset-y-0 left-0 transition-all duration-500"
									style:width={`${st.pct}%`}
									style:background={st.tone.wash}></div>
								<div
									class="pointer-events-none absolute bottom-0 left-0 h-[2px] transition-all duration-500"
									style:width={`${st.pct}%`}
									style:background={st.tone.line}></div>
							{/if}

							<div class="relative z-10 flex items-center gap-4 min-w-0">
								<span class="shrink-0 size-6 flex items-center justify-center {mounted ? 'text-zinc-200' : 'text-zinc-500 opacity-50 grayscale'}">
									{@html icons.material(drive?.detectedOS === "Windows" ? "windows" : "storage", "size-5", true) || icons.get(drive?.detectedOS === "Windows" ? "windows" : "drive", "size-5")}
								</span>
								<div class="flex flex-col min-w-0">
									<span class="text-sm {mounted ? 'text-zinc-100' : 'text-zinc-400'} truncate">{isBusy ? "Mounting…" : drive.display || drive.deviceNode}</span>
									<div class="flex items-center gap-2 flex-wrap min-w-0">
										{#if mounted}
											<span class="text-xs text-zinc-400 truncate max-w-28">{drive.path}</span>
											{#if st.usedLabel || st.totalLabel}
												<div class="size-1 bg-zinc-600 rounded-full shrink-0"></div>
												<span class="text-xs text-zinc-400 tabular-nums shrink-0">{st.usedLabel || "—"} / {st.totalLabel || "—"}</span>
											{/if}
											{#if drive.fsType}
												<div class="size-1 bg-zinc-600 rounded-full shrink-0 hidden xl:block"></div>
												<span class="text-xs text-zinc-500 uppercase shrink-0 hidden xl:inline">{drive.fsType}</span>
											{/if}
										{:else}
											<span class="text-xs text-zinc-500 shrink-0">Not mounted</span>
											{#if st.totalLabel}
												<div class="size-1 bg-zinc-700 rounded-full shrink-0"></div>
												<span class="text-xs text-zinc-500 tabular-nums shrink-0">{st.totalLabel}</span>
											{/if}
											{#if drive.fsType}
												<div class="size-1 bg-zinc-700 rounded-full shrink-0"></div>
												<span class="text-xs text-zinc-600 uppercase shrink-0">{drive.fsType}</span>
											{/if}
										{/if}
									</div>
								</div>
							</div>

							<div class="relative z-10 shrink-0">
								{#if mounted && st.pct !== null}
									<div
										class="size-9 rounded-full flex items-center justify-center p-[2.5px]"
										style:background={`conic-gradient(${st.tone.ring} ${st.pct}%, rgba(255,255,255,0.08) 0)`}>
										<div class="w-full h-full rounded-full bg-zinc-950/90 flex items-center justify-center">
											<span class="text-[10px] font-medium tabular-nums {st.tone.text}">{Math.round(st.pct)}%</span>
										</div>
									</div>
								{:else if !mounted}
									<div class="size-9 rounded-full bg-white/5 flex items-center justify-center text-zinc-500 group-hover:text-zinc-300 transition-colors">
										{@html icons.get("notMounted", "size-4")}
									</div>
								{/if}
							</div>
						</Button>
					{/each}

					{#each deviceCards as dev (dev.key)}
						<Button
							variant="raw"
							size="none"
							onclick={(e) => handlePlaceClick(e, dev.path)}
							class="group flex items-center justify-between gap-4 px-4 py-3.5 rounded-sm bg-white/3 hover:bg-white/10 transition-colors text-left cursor-pointer min-w-0">
							<div class="flex items-center gap-4 min-w-0">
								<span class="text-zinc-300 shrink-0 size-6 flex items-center justify-center">
									{@html icons.get(dev.icon, "size-5")}
								</span>
								<div class="flex flex-col min-w-0">
									<span class="text-sm text-zinc-100 truncate">{dev.name}</span>
									<div class="flex items-center gap-2 min-w-0">
										<span class="text-xs text-zinc-400 truncate">{dev.sub}</span>
									</div>
								</div>
							</div>
							<span class="text-zinc-500 group-hover:text-zinc-300 shrink-0 transition-colors">
								{@html icons.get("chevronRight", "size-4")}
							</span>
						</Button>
					{/each}
				</div>
				{#if driveError}
					<ErrorBanner compact title="" error={driveError.message} raw={driveError.raw} onDismiss={() => (driveError = null)} class="rounded-xl py-2 bg-red-500/8" />
				{/if}
			</div>
		{/if}

		{#if showRecentFiles}
			<div class="flex flex-col gap-3 shrink-0">
				<div class="flex flex-wrap items-center justify-between gap-2 px-1">
					<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">
						Recent Files
						{#if !loading}
							<span class="text-zinc-500 tabular-nums font-normal">({filteredRecent.length})</span>
						{/if}
					</span>
					<div class="flex items-center gap-1 flex-wrap">
						{#each CATEGORIES as cat (cat.id)}
							<Button
								variant="raw"
								size="none"
								onclick={() => (category = cat.id)}
								class="px-2.5 py-1 rounded-full text-xs transition-colors cursor-pointer {category === cat.id ? 'bg-white/15 text-white' : 'bg-white/3 text-zinc-400 hover:bg-white/10 hover:text-zinc-200'}">
								{cat.label}
							</Button>
						{/each}
					</div>
				</div>

				{#if loading}
					<div class="flex flex-col gap-1 rounded-2xl overflow-hidden">
						{#each Array(6) as _, i (i)}
							<div class="h-13 rounded-sm bg-white/3 animate-pulse"></div>
						{/each}
					</div>
				{:else if filteredRecent.length === 0}
					<div class="flex flex-col items-center justify-center gap-2 py-10 text-center text-zinc-500 rounded-2xl bg-white/3">
						<span class="size-10 rounded-full bg-white/5 flex items-center justify-center">{@html icons.get("hourglass", "size-5")}</span>
						<span class="text-xs text-zinc-300">No recent files found</span>
						<span class="text-[11px] text-zinc-500">{isTauri ? "Files you open in apps on your system will appear here." : "Recent files are available in the desktop app."}</span>
					</div>
				{:else}
					<div class="flex flex-col gap-1 rounded-2xl overflow-hidden">
						{#each filteredRecent as item (item.path)}
							{@const isImg = isSupportedImage(item) && !thumbErrors.has(item.path)}
							<div
								role="button"
								tabindex="0"
								onclick={() => onOpenFile(item)}
								ondblclick={(e) => handleOpenExternal(e, item)}
								onkeydown={(e) => {
									if (e.key === "Enter" || e.key === " ") {
										e.preventDefault();
										onOpenFile(item);
									}
								}}
								class="group flex items-center justify-between gap-4 px-4 py-2.5 rounded-sm bg-white/3 hover:bg-white/10 transition-colors cursor-pointer min-w-0">
								<div class="flex items-center gap-4 min-w-0">
									<span class="size-8 rounded-lg bg-white/5 overflow-hidden flex items-center justify-center shrink-0">
										{#if isImg}
											<img
												src={getThumbnailUrl(item, item.parentDir || "/")}
												alt=""
												loading="lazy"
												decoding="async"
												onerror={() => markThumbError(item.path)}
												class="w-full h-full object-cover" />
										{:else}
											{@html icons.material(item.name, "size-5", false) || icons.get(isVideoFile(item) ? "videoPlay" : "textFile", "size-5 text-zinc-400")}
										{/if}
									</span>
									<div class="flex flex-col min-w-0">
										<span class="text-sm text-zinc-100 truncate">{item.name}</span>
										<div class="flex items-center gap-2 min-w-0">
											<span class="text-xs text-zinc-400 truncate">{shortDir(item.parentDir)}</span>
										</div>
									</div>
								</div>

								<div class="flex items-center gap-3 shrink-0">
									<span class="hidden sm:inline text-xs text-zinc-400 tabular-nums">{formatBytes(item.size)}</span>
									<div class="hidden sm:block size-1 bg-zinc-600 rounded-full shrink-0"></div>
									<span class="text-xs text-zinc-500 tabular-nums w-16 text-right">{formatRecentTime(item.recentAt || item.modifiedAt)}</span>
									<Button
										variant="icon-ghost"
										size="icon-xs"
										aria-label={`Open ${item.name}`}
										onclick={(e) => handleOpenExternal(e, item)}
										class="opacity-0 group-hover:opacity-100 focus-within:opacity-100 transition-opacity">
										{@html icons.get("arrowTop", "size-3.5 rotate-45")}
									</Button>
								</div>
							</div>
						{/each}
					</div>
				{/if}
			</div>
		{/if}
	</div>
</main>

<NtfsModal
	info={ntfsPrompt}
	busy={busyDrive !== null}
	onChoose={(mode) => {
		const drive = ntfsPrompt?.drive;
		if (drive) mountOrOpenDrive({}, drive, mode);
	}}
	onClose={() => (ntfsPrompt = null)} />
