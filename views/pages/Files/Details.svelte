<script>
	import { onMount } from "svelte";
	import { PUBLIC_APP_HOST, isTauri, tauriInvoke, isMediaStreamReady, ensureMediaStream } from "#lib/utils/api.js";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import icons from "#lib/icons";
	import { isVideoFile } from "#lib/utils/media.js";
	import Dropdown from "#lib/components/Dropdown.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	const loadMediaViewer = () => import("#lib/components/MediaViewer.svelte");
	import Tabs from "#lib/components/Tabs.svelte";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import { getItemFullPath, getRawFileUrl, getMediaUrl, getThumbnailUrl, getFileExtension, isSupportedImage, isAudioFile, isApkFile, isRemotePath, getAudioCoverUrl, getFileType, formatSize, formatDate, apiFetchOpenWithApps, apiSetDefaultApp, apiGetFileInfo, apiGetFileMetadata, apiDirSizeStart, apiDirSizeControl } from "#lib/utils/files.js";
	import { copyText, formatDuration, formatRate, formatRatio } from "#lib/utils/format.js";

	let { item = null, directory = "/", showApkIcons = true, viewerOpen = false, defaultAppsMap = $bindable({}), onClose = () => {}, onOpenAppModal = () => {}, onOpenFile = () => {} } = $props();
	const inMtp = $derived(isRemotePath(directory));

	const HASH_ALGORITHMS = ["MD5", "SHA-1", "SHA-256", "SHA-384", "SHA-512"];

	let isStuck = $state(false);
	let streamReady = $state(isMediaStreamReady());
	let imgLoadError = $state(false);
	let imageMetadata = $state(null);
	let previewImg = $state(null);
	let audioCoverError = $state(false);
	let apkIconError = $state(false);
	let apkIconLoaded = $state(false);
	let showExpandedPreview = $state(false);
	let playPreview = $state(false);
	let videoThumbErr = $state(false);
	let imageZoom = $state(1);
	let lastItemKey = "";

	$effect(() => {
		const k = item ? getItemFullPath(item, directory) : "";
		if (k !== lastItemKey) {
			playPreview = false;
			videoThumbErr = false;
		}
	});

	$effect(() => {
		if (viewerOpen && playPreview) {
			playPreview = false;
		}
	});

	const DEF_W = 320;
	const MIN_W = 220;
	const MAX_W = 640;
	const GAP_W = 360;

	let width = $state(DEF_W);
	let maxW = $state(MAX_W);
	let dragging = $state(false);
	let dragStart = { x: 0, width: DEF_W };

	const clampW = (val) => Math.round(Math.min(maxW, Math.max(MIN_W, Number(val) || DEF_W)));
	const syncMaxW = () => {
		maxW = Math.max(MIN_W, Math.min(MAX_W, window.innerWidth - GAP_W));
		width = clampW(width);
	};
	const saveW = () => appConfig.set("appearance", { detailsWidth: width }, { debounce: 180 });
	const setW = (next, persist = false) => {
		width = clampW(next);
		if (persist) saveW();
	};
	const resetW = () => setW(DEF_W, true);

	function releaseW() {
		if (!dragging) return;
		dragging = false;
		document.body.style.cursor = "";
		document.body.style.userSelect = "";
		saveW();
	}

	function onDownW(e) {
		if (e.button !== 0) return;
		e.preventDefault();
		syncMaxW();
		dragging = true;
		dragStart = { x: e.clientX, width };
		document.body.style.cursor = "col-resize";
		document.body.style.userSelect = "none";
		e.currentTarget.setPointerCapture(e.pointerId);
	}

	function onMoveW(e) {
		if (dragging) width = clampW(dragStart.width - (e.clientX - dragStart.x));
	}

	function onKeyW(e) {
		const step = e.shiftKey ? 48 : 16;
		if (e.key === "ArrowLeft") setW(width + step, true);
		else if (e.key === "ArrowRight") setW(width - step, true);
		else if (e.key === "Home") setW(MIN_W, true);
		else if (e.key === "End") setW(maxW, true);
		else return;
		e.preventDefault();
	}

	$effect(() => {
		const target = appConfig.values.appearance?.detailsWidth;
		if (!dragging && Number.isFinite(target)) width = clampW(target);
	});

	onMount(() => {
		if (!streamReady) {
			ensureMediaStream().finally(() => {
				streamReady = true;
			});
		}
		syncMaxW();
		appConfig.hydrateLocal();
		width = clampW(appConfig.values.appearance?.detailsWidth);
		window.addEventListener("resize", syncMaxW);
		return () => {
			window.removeEventListener("resize", syncMaxW);
			releaseW();
		};
	});

	let videoMetadata = $state(null);
	let videoDetailsElement = $state(null);
	let trackedVideoElement = null;
	let videoFrameCallbackId = null;
	let videoFrameSamples = [];
	let lastVideoMetricsUpdate = 0;

	let checksums = $state({});
	let loadingHash = $state({});
	let copiedHash = $state(null);

	let availableApps = $state([]);
	let info = $state(null);
	let audioMeta = $state(null);
	let fileMeta = $state(null);
	let loadingFileMeta = $state(false);
	let fileMetaLoadedKey = "";
	let metaFilter = $state("");
	let detailTab = $state("general");
	const hasMediaTab = $derived(Boolean(item && !item.isDirectory && (isAudioFile(item) || isSupportedImage(item) || isVideoFile(item))));
	const detailTabs = $derived.by(() => {
		const list = [{ value: "general", label: "General" }];
		if (hasMediaTab) list.push({ value: "media", label: "Media" });
		if (item && !item.isDirectory) list.push({ value: "metadata", label: "Metadata" });
		list.push({ value: "permissions", label: "Permissions" });
		if (item && !item.isDirectory) list.push({ value: "checksums", label: "Checksums" });
		return list;
	});
	const filteredMetaGroups = $derived.by(() => {
		const groups = Array.isArray(fileMeta?.groups) ? fileMeta.groups : [];
		const q = metaFilter.trim().toLowerCase();
		if (!q) return groups;
		return groups
			.map((g) => ({
				name: g.name,
				items: (g.items || []).filter(
					(row) =>
						g.name.toLowerCase().includes(q) ||
						row.key.toLowerCase().includes(q) ||
						String(row.value).toLowerCase().includes(q),
				),
			}))
			.filter((g) => g.items.length > 0);
	});
	const totalMetaCount = $derived(
		(Array.isArray(fileMeta?.groups) ? fileMeta.groups : []).reduce((n, g) => n + (g.items?.length || 0), 0),
	);
	$effect(() => {
		if (!detailTabs.some((t) => t.value === detailTab)) detailTab = "general";
	});
	let loadingInfo = $state(false);
	let dirStats = $state(null);
	let calcStatus = $state("idle");
	let calcJobId = $state(null);
	let stopDirSize = null;
	let prevValidStats = null;
	let copiedField = $state(null);

	$effect(() => {
		const target = item;
		const dir = directory;
		if (!target || !target.isDirectory || !isTauri) return;
		let active = true;
		const full = getItemFullPath(target, dir);
		tauriInvoke("indexer_dir_size", { path: full })
			.then((res) => {
				if (!active || !res?.indexed || calcStatus === "running" || calcStatus === "paused") return;
				if (!dirStats) {
					dirStats = {
						totalBytes: res.bytes || 0,
						totalFiles: res.files || 0,
						totalDirs: res.dirs || 0,
						unreadable: 0,
						cached: true,
						fromIndex: true,
						computedAt: res.indexedAt ? new Date(res.indexedAt).toISOString() : null,
					};
				}
			})
			.catch(() => {});
		return () => {
			active = false;
		};
	});

	$effect(() => {
		const target = item;
		const dir = directory;
		if (!target || target.isDirectory || !isAudioFile(target) || !isTauri) {
			audioMeta = null;
			return;
		}
		let active = true;
		const full = getItemFullPath(target, dir);
		tauriInvoke("audio_meta", { path: full })
			.then((res) => {
				if (active) audioMeta = res && typeof res === "object" ? res : null;
			})
			.catch(() => {
				if (active) audioMeta = null;
			});
		return () => {
			active = false;
		};
	});

	const itemKey = $derived(item ? getItemFullPath(item, directory) : "");
	const ext = $derived(item && !item.isDirectory ? getFileExtension(item) : "");
	const preferredApps = $derived.by(() => {
		if (!ext) return [];
		const saved = defaultAppsMap[ext];
		const list = Array.isArray(saved) ? saved : saved ? [saved] : [];
		const seen = new Set(list.map((a) => a.id));
		return [...list, ...availableApps.filter((a) => !seen.has(a.id))];
	});
	const dropdownOptions = $derived([{ id: "", name: "System Default" }, ...preferredApps]);

	$effect(() => {
		const key = itemKey;
		if (key === lastItemKey) return;
		lastItemKey = key;
		resetVideoMetadata();
		imgLoadError = false;
		imageMetadata = null;
		audioCoverError = false;
		apkIconError = false;
		apkIconLoaded = false;
		showExpandedPreview = false;
		imageZoom = 1;
		checksums = {};
		loadingHash = {};
		copiedHash = null;
		stopDirSize?.();
		stopDirSize = null;
		calcJobId = null;
		calcStatus = "idle";
		prevValidStats = null;
		info = null;
		fileMeta = null;
		loadingFileMeta = false;
		fileMetaLoadedKey = "";
		metaFilter = "";
		dirStats = null;
		copiedField = null;
	});

	$effect(() => {
		const key = itemKey;
		const tab = detailTab;
		if (!item || item.isDirectory || !key || tab !== "metadata") return;
		if (fileMetaLoadedKey === key) return;
		const controller = new AbortController();
		loadingFileMeta = true;
		apiGetFileMetadata(key, controller.signal)
			.then((res) => {
				if (!controller.signal.aborted && itemKey === key) {
					fileMeta = res && typeof res === "object" ? res : { source: null, groups: [] };
					fileMetaLoadedKey = key;
				}
			})
			.catch(() => {
				if (!controller.signal.aborted && itemKey === key) {
					fileMeta = { source: null, groups: [] };
					fileMetaLoadedKey = key;
				}
			})
			.finally(() => {
				if (!controller.signal.aborted) loadingFileMeta = false;
			});
		return () => controller.abort();
	});

	$effect(() => {
		const key = itemKey;
		if (!item || !key) {
			info = null;
			return;
		}
		const controller = new AbortController();
		loadingInfo = true;
		apiGetFileInfo(key, false, controller.signal)
			.then((res) => {
				if (!controller.signal.aborted && itemKey === key) {
					info = res;
					if (res?.dirStats && calcStatus === "idle") {
						dirStats = res.dirStats;
						prevValidStats = res.dirStats;
					}
				}
			})
			.catch(() => {
				if (!controller.signal.aborted && itemKey === key) info = null;
			})
			.finally(() => {
				if (!controller.signal.aborted) loadingInfo = false;
			});
		return () => controller.abort();
	});

	function calculateDirSize() {
		const key = itemKey;
		if (!item?.isDirectory || !key || calcStatus === "running" || calcStatus === "paused") return;
		stopDirSize?.();
		prevValidStats = dirStats && !dirStats.error ? dirStats : prevValidStats;
		const id = `ds-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
		calcJobId = id;
		calcStatus = "running";
		dirStats = { totalBytes: 0, totalFiles: 0, totalDirs: 0, unreadable: 0, cached: false };
		stopDirSize = apiDirSizeStart(id, key, (ev) => {
			if (calcJobId !== id) return;
			if (ev.status === "failed") {
				calcStatus = "idle";
				calcJobId = null;
				stopDirSize = null;
				dirStats = { error: ev.error || "Failed to calculate size" };
				return;
			}
			if (ev.status === "cancelled") {
				calcStatus = "idle";
				calcJobId = null;
				stopDirSize = null;
				dirStats = prevValidStats;
				return;
			}
			dirStats = {
				totalBytes: ev.totalBytes || 0,
				totalFiles: ev.totalFiles || 0,
				totalDirs: ev.totalDirs || 0,
				unreadable: ev.unreadable || 0,
				calculatedAt: ev.calculatedAt || null,
				cached: Boolean(ev.cached),
			};
			if (ev.status === "paused") {
				calcStatus = "paused";
			} else if (ev.status === "completed") {
				calcStatus = "idle";
				calcJobId = null;
				stopDirSize = null;
				prevValidStats = dirStats;
			} else {
				calcStatus = "running";
			}
		});
	}

	function toggleDirSizePause() {
		if (!calcJobId) return;
		const next = calcStatus === "paused" ? "resume" : "pause";
		calcStatus = next === "pause" ? "paused" : "running";
		apiDirSizeControl(calcJobId, next).catch(() => {});
	}

	function cancelDirSize() {
		if (!calcJobId) return;
		const id = calcJobId;
		stopDirSize?.();
		stopDirSize = null;
		calcJobId = null;
		calcStatus = "idle";
		dirStats = prevValidStats;
		apiDirSizeControl(id, "cancel").catch(() => {});
	}

	async function copyVal(field, val) {
		if (!val) return;
		await copyText(String(val));
		copiedField = field;
		setTimeout(() => {
			if (copiedField === field) copiedField = null;
		}, 1500);
	}

	$effect(() => {
		const img = previewImg;
		const key = itemKey;
		if (img && img.dataset.path === key && img.complete && img.naturalWidth > 0) {
			updateImageMetadata(img);
		}
	});

	$effect(() => {
		if (!item || item.isDirectory) {
			availableApps = [];
			return;
		}
		const controller = new AbortController();
		apiFetchOpenWithApps(getItemFullPath(item, directory), controller.signal).then((apps) => (availableApps = apps));
		return () => controller.abort();
	});

	function updateImageMetadata(image) {
		if (!item || !image || image.dataset.path !== getItemFullPath(item, directory)) return;
		imageMetadata = {
			width: image.naturalWidth || null,
			height: image.naturalHeight || null,
			format: (item.mime || item.mimeType || ext).split("/").at(-1).replace(/^\./, "").toUpperCase(),
		};
	}

	function formatImageRatio(width, height) {
		return formatRatio(width, height);
	}

	function resetVideoMetadata() {
		if (trackedVideoElement && videoFrameCallbackId !== null) {
			trackedVideoElement.cancelVideoFrameCallback?.(videoFrameCallbackId);
		}
		trackedVideoElement = null;
		videoFrameCallbackId = null;
		videoFrameSamples = [];
		lastVideoMetricsUpdate = 0;
		videoMetadata = null;
	}

	function updateVideoMetadata(video, observedFps = null) {
		if (videoDetailsElement !== video) return;
		const quality = video.getVideoPlaybackQuality?.();
		const frames = quality?.totalVideoFrames ?? video.webkitDecodedFrameCount ?? null;
		const currentTime = Number.isFinite(video.currentTime) ? video.currentTime : 0;
		const duration = Number.isFinite(video.duration) ? video.duration : null;

		videoMetadata = {
			duration,
			width: video.videoWidth || null,
			height: video.videoHeight || null,
			fps: observedFps ?? (frames && currentTime > 0 ? frames / currentTime : null),
			frames,
			droppedFrames: quality?.droppedVideoFrames ?? video.webkitDroppedFrameCount ?? null,
			audioTracks: video.audioTracks?.length ?? null,
		};
	}

	function startVideoFrameTracking(video) {
		if (videoDetailsElement !== video || typeof video.requestVideoFrameCallback !== "function") return;
		if (trackedVideoElement === video && videoFrameCallbackId !== null) return;
		trackedVideoElement = video;
		videoFrameSamples = [];
		lastVideoMetricsUpdate = 0;

		const trackFrame = (now, metadata) => {
			if (trackedVideoElement !== video) return;
			const prev = videoFrameSamples[videoFrameSamples.length - 1];
			if (prev && metadata.mediaTime <= prev.mediaTime) videoFrameSamples = [];
			videoFrameSamples.push({ now, mediaTime: metadata.mediaTime });
			videoFrameSamples = videoFrameSamples.slice(-90).filter((s) => now - s.now <= 2000);

			const first = videoFrameSamples[0];
			const last = videoFrameSamples[videoFrameSamples.length - 1];
			const dur = last.mediaTime - first.mediaTime;
			const fps = videoFrameSamples.length > 1 && dur > 0 ? (videoFrameSamples.length - 1) / dur : null;

			if (now - lastVideoMetricsUpdate >= 500) {
				updateVideoMetadata(video, fps);
				lastVideoMetricsUpdate = now;
			}
			videoFrameCallbackId = video.requestVideoFrameCallback(trackFrame);
		};
		videoFrameCallbackId = video.requestVideoFrameCallback(trackFrame);
	}

	function handleVideoPause(event) {
		const video = event.currentTarget;
		updateVideoMetadata(video, videoMetadata?.fps ?? null);
		if (trackedVideoElement === video) {
			video.cancelVideoFrameCallback?.(videoFrameCallbackId);
			trackedVideoElement = null;
			videoFrameCallbackId = null;
		}
	}

	function formatVideoDuration(seconds) {
		return formatDuration(seconds, true);
	}

	function formatBitrate(bps) {
		return formatRate(bps);
	}

	export async function computeAllChecksums() {
		await Promise.all(HASH_ALGORITHMS.map((algo) => computeChecksum(algo)));
	}

	async function computeChecksum(algo) {
		if (!item || item.isDirectory || loadingHash[algo]) return;
		const targetPath = getItemFullPath(item, directory);
		loadingHash = { ...loadingHash, [algo]: true };
		try {
			const apiAlgo = algo.toLowerCase().replace("-", "");
			if (isTauri) {
				const data = await tauriInvoke("files_hash", { path: targetPath, algo: apiAlgo });
				if (data?.hash) {
					checksums = { ...checksums, [algo]: data.hash };
					return;
				}
			} else {
				const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/files?path=${encodeURIComponent(targetPath)}&algo=${encodeURIComponent(apiAlgo)}`);
				if (res.ok) {
					const data = await res.json();
					if (data.hash) {
						checksums = { ...checksums, [algo]: data.hash };
						return;
					}
				}
			}
			const fileRes = await fetch(getRawFileUrl(item, directory));
			const buffer = await fileRes.arrayBuffer();
			const hashBuf = await crypto.subtle.digest(algo, buffer);
			checksums = {
				...checksums,
				[algo]: Array.from(new Uint8Array(hashBuf), (b) => b.toString(16).padStart(2, "0")).join(""),
			};
		} catch {
			checksums = { ...checksums, [algo]: "Error computing hash" };
		} finally {
			loadingHash = { ...loadingHash, [algo]: false };
		}
	}

	async function copyHash(algo, val) {
		if (!val || val === "Error computing hash") return;
		await copyText(val);
		copiedHash = algo;
		setTimeout(() => {
			if (copiedHash === algo) copiedHash = null;
		}, 1500);
	}

	function changeImageZoom(amount) {
		imageZoom = Math.min(4, Math.max(0.25, Math.round((imageZoom + amount) * 100) / 100));
	}

	$effect(() => {
		if (!showExpandedPreview) return;
		function handlePreviewKeydown(event) {
			if (event.key === "Escape") showExpandedPreview = false;
		}
		window.addEventListener("keydown", handlePreviewKeydown);
		return () => window.removeEventListener("keydown", handlePreviewKeydown);
	});
</script>

{#if item}
	<div class="flex items-stretch shrink-0 min-h-0">
		<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div
			role="separator"
			aria-orientation="vertical"
			aria-label="Resize details sidebar"
			aria-valuemin={MIN_W}
			aria-valuemax={maxW}
			aria-valuenow={width}
			tabindex="0"
			title="Drag to resize · Double-click to reset"
			onpointerdown={onDownW}
			onpointermove={onMoveW}
			onpointerup={releaseW}
			onpointercancel={releaseW}
			ondblclick={resetW}
			onkeydown={onKeyW}
			class="group w-2 -ml-2 shrink-0 self-stretch flex items-center justify-center cursor-col-resize touch-none select-none outline-none">
			<div class="h-full w-0.5 rounded-full transition-colors duration-150 {dragging ? 'bg-zinc-400' : 'bg-transparent group-hover:bg-zinc-600/80 group-focus-visible:bg-zinc-400'}"></div>
		</div>
		<div class="pt-0 p-4 pr-1 bg-zinc-950/50 rounded-sm relative">
			<aside style:width={`${width}px`} class="relative isolate h-full shrink-0 overflow-y-auto overflow-x-hidden pr-3 flex flex-col gap-5 text-sm">
			<div
				class="h-px -mb-px"
				{@attach (el) => {
					const obs = new IntersectionObserver(([e]) => (isStuck = !e.isIntersecting), { rootMargin: "-9px 0px 0px 0px" });
					obs.observe(el);
					return () => obs.disconnect();
				}}>
			</div>

			<div class="sticky top-2 z-30 flex items-start justify-between gap-2 border transition-all duration-300 rounded-xl backdrop-blur-xl {isTauri ? "pr-4" : ""} {isStuck ? 'border-white/10 bg-black/20 px-2 py-1' : 'border-transparent'}">
				<div class="flex items-center gap-2.5 min-w-0">
					<span class="shrink-0 text-zinc-300">
						{@html icons.material(item.name, "size-5", item.isDirectory ? true : false) || icons.get(item.icon || (item.isDirectory ? "folder" : item.isSymbolicLink ? "urlLink" : "textFile"), "size-5")}
					</span>
					<h3 class="font-medium text-white truncate" title={item.name}>{item.name}</h3>
				</div>
				<Button variant="ghost" size="none" onclick={onClose} class="p-1 rounded-md shrink-0">
					{@html icons.get("x", "size-4")}
				</Button>
			</div>

			{#if !item.isDirectory && isSupportedImage(item) && !imgLoadError}
				{#key itemKey}
					<!-- svelte-ignore a11y_click_events_have_key_events -->
					<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
					<img
						bind:this={previewImg}
						data-path={itemKey}
						onclick={() => {
							imageZoom = 1;
							showExpandedPreview = true;
						}}
						src={getRawFileUrl(item, directory)}
						alt={item.name}
						onload={(e) => updateImageMetadata(e.currentTarget)}
						onerror={() => (imgLoadError = true)}
						class="w-full max-h-96 object-contain relative select-none cursor-zoom-in rounded-xl" />
				{/key}
			{:else if !item.isDirectory && isVideoFile(item) && inMtp}
				<div class="w-full py-6 px-4 rounded-xl bg-white/5 flex flex-col items-center justify-center gap-2.5 text-zinc-400">
					{@html icons.get("videoPlay", "size-10")}
					<span class="text-xs text-center text-zinc-400">MTP videos copy to temp before opening</span>
					<Button variant="default" size="sm" onclick={() => onOpenFile(item)} class="bg-white/10 hover:bg-white/15 text-zinc-100">Copy to temp & open</Button>
				</div>
			{:else if !item.isDirectory && isVideoFile(item) && !showExpandedPreview}
				{#if playPreview && streamReady && !viewerOpen}
					<video
						bind:this={videoDetailsElement}
						src={getMediaUrl(item, directory)}
						controls
						preload="metadata"
						playsinline
						autoplay
						onloadedmetadata={(e) => {
							updateVideoMetadata(e.currentTarget);
							if (!e.currentTarget.paused) startVideoFrameTracking(e.currentTarget);
						}}
						onplay={(e) => startVideoFrameTracking(e.currentTarget)}
						ontimeupdate={(e) => updateVideoMetadata(e.currentTarget, videoMetadata?.fps ?? null)}
						onpause={handleVideoPause}
						onended={handleVideoPause}
						class="max-h-56 w-full object-cover rounded-lg bg-black">
						<track kind="captions" />
					</video>
				{:else}
					<Button
						variant="raw"
						size="none"
						aria-label="Play video preview"
						onclick={() => (playPreview = true)}
						class="group relative w-full h-44 rounded-xl bg-zinc-900/80 overflow-hidden flex items-center justify-center cursor-pointer">
						{#if !videoThumbErr}
							<img
								src={getThumbnailUrl(item, directory)}
								alt={item.name}
								loading="lazy"
								decoding="async"
								onerror={() => (videoThumbErr = true)}
								class="w-full h-full object-cover opacity-85 group-hover:opacity-100 transition-opacity" />
						{:else}
							<span class="text-zinc-500">{@html icons.get("videoPlay", "size-10")}</span>
						{/if}
						<span class="absolute size-11 rounded-full bg-black/65 backdrop-blur-md text-white flex items-center justify-center shadow-lg group-hover:scale-105 transition-transform">
							{@html icons.get("play", "size-5 fill-current ml-0.5")}
						</span>
					</Button>
				{/if}
				<div class="flex items-center gap-1.5 -mt-1">
					<Button variant="raw" size="none" onclick={() => onOpenFile(item)} class="rounded-lg bg-white/8 hover:bg-white/15 px-2.5 py-1 text-xs text-zinc-200 cursor-pointer transition-colors">Open in viewer</Button>
					<Button variant="raw" size="none" onclick={() => (showExpandedPreview = true)} class="rounded-lg bg-white/5 hover:bg-white/10 px-2.5 py-1 text-xs text-zinc-300 cursor-pointer transition-colors">Expand</Button>
				</div>
			{:else if !item.isDirectory && isAudioFile(item)}
				{#if !audioCoverError}
					<img src={getAudioCoverUrl(item, directory)} alt={item.name} onerror={() => (audioCoverError = true)} class="w-full max-h-52 object-cover rounded-lg" />
				{:else}
					<div class="w-full py-8 flex items-center justify-center text-zinc-400">{@html icons.get("music", "size-12")}</div>
				{/if}
				{#if streamReady}
					<audio
						src={getMediaUrl(item, directory)}
						controls
						preload="metadata"
						class="w-full min-h-10 -mt-3 rounded-xl scheme-dark opacity-90 hover:opacity-100 transition-opacity">
					</audio>
				{/if}
			{:else if !item.isDirectory && isApkFile(item)}
				<div class="w-full py-6 rounded-xl bg-white/5 flex flex-col items-center justify-center gap-2 text-zinc-400">
					{#if !apkIconLoaded}
						{@html icons.material(item.name, "size-12", false) || icons.get(item.icon || "textFile", "size-12")}
					{/if}
					{#if showApkIcons && !apkIconError}
						<img
							src={getThumbnailUrl(item, directory)}
							alt={item.name}
							onload={() => (apkIconLoaded = true)}
							onerror={() => (apkIconError = true)}
							class="size-16 object-contain rounded-xl {apkIconLoaded ? '' : 'hidden'}" />
					{/if}
					<span class="text-xs">{getFileType(item)}</span>
				</div>
			{:else}
				<div class="w-full py-6 rounded-xl bg-white/5 flex flex-col items-center justify-center gap-2 text-zinc-400">
					{@html icons.material(item.name, "size-12", item.isDirectory ? true : false) || icons.get(item.icon || (item.isDirectory ? "folder" : item.isSymbolicLink ? "urlLink" : "textFile"), "size-12")}
					<span class="text-xs">{getFileType(item)}</span>
				</div>
			{/if}

			<div class="shrink-0 overflow-x-auto scrollbar-none -mx-1 px-1">
				<div class="scale-75 origin-left w-fit">
					<Tabs items={detailTabs} bind:value={detailTab} />
				</div>
			</div>

			{#if detailTab === "general"}
			<div class="flex flex-col gap-3.5 text-xs">
				<span class="font-medium uppercase tracking-wider text-zinc-400">{item.isDirectory ? "Directory Details" : "File Details"}</span>
				<div class="grid grid-cols-[1fr_auto] gap-x-4 gap-y-2 items-start">
					<span class="text-zinc-500">Type</span>
					<span class="text-zinc-200 text-right">{getFileType(item)}</span>
					{#if info?.mime && !item.isDirectory}
						<span class="text-zinc-500">MIME type</span>
						<span class="text-zinc-200 text-right break-all">{info.mime}</span>
					{/if}
					{#if item.extension && !item.isDirectory}
						<span class="text-zinc-500">Extension</span>
						<span class="text-zinc-200 text-right">{item.extension}</span>
					{/if}
				</div>

				<div class="flex flex-col gap-1">
					<div class="flex items-center justify-between gap-2">
						<span class="text-zinc-500">Location</span>
						<Button variant="raw" size="none" onclick={() => copyVal("loc", info?.location || directory)} class="text-xs text-zinc-400 hover:text-white cursor-pointer">{copiedField === "loc" ? "Copied" : "Copy"}</Button>
					</div>
					<span class="text-zinc-200 break-all select-text">{info?.location || directory}</span>
				</div>

				{#if !item.isDirectory}
					<div class="grid grid-cols-[1fr_auto] gap-x-4 gap-y-2">
						<span class="text-zinc-500">Size</span>
						<span class="text-zinc-200 tabular-nums text-right">
							{formatSize(item.size)}
							{#if item.size}<span class="text-zinc-500 block">{item.size.toLocaleString("en-IN")} bytes</span>{/if}
						</span>
						{#if info?.diskSize != null}
							<span class="text-zinc-500">Size on disk</span>
							<span class="text-zinc-200 tabular-nums text-right">{formatSize(info.diskSize)}</span>
						{/if}
					</div>
				{:else}
					<div class="flex flex-col gap-2 bg-white/5 p-2.5 rounded-xl">
						<div class="flex items-center justify-between gap-2">
							<span class="text-zinc-400 font-medium">Directory size</span>
							{#if calcStatus === "running" || calcStatus === "paused"}
								<div class="flex items-center gap-1">
									<Button variant="default" size="none" onclick={toggleDirSizePause} class="px-2 py-0.5 rounded text-xs">
										{calcStatus === "paused" ? "Resume" : "Pause"}
									</Button>
									<Button variant="default" size="none" onclick={cancelDirSize} class="px-2 py-0.5 rounded text-xs text-red-300 hover:text-red-200">
										Cancel
									</Button>
								</div>
							{:else}
								<Button variant="default" size="none" onclick={calculateDirSize} class="px-2 py-0.5 rounded text-xs">
									{dirStats && !dirStats.error ? "Recalculate" : "Calculate"}
								</Button>
							{/if}
						</div>
						{#if dirStats?.error}
							<span class="text-red-400 text-xs">{dirStats.error}</span>
						{:else if dirStats}
							<div class="grid grid-cols-[1fr_auto] gap-x-3 gap-y-1.5 tabular-nums">
								<span class="text-zinc-500">Total size</span>
								<span class="text-zinc-200 text-right">{formatSize(dirStats.totalBytes)}</span>
								<span class="text-zinc-500">Exact bytes</span>
								<span class="text-zinc-300 text-right">{dirStats.totalBytes.toLocaleString("en-IN")}</span>
								<span class="text-zinc-500">Contents</span>
								<span class="text-zinc-200 text-right">{dirStats.totalFiles} files · {dirStats.totalDirs} folders</span>
								{#if dirStats.unreadable > 0}
									<span class="text-zinc-500">Skipped</span>
									<span class="text-amber-300 text-right">{dirStats.unreadable} unreadable</span>
								{/if}
								{#if calcStatus === "running" || calcStatus === "paused"}
									<span class="text-zinc-500">Status</span>
									<span class="text-zinc-400 text-right">{calcStatus === "paused" ? "Paused" : "Calculating..."}</span>
								{:else if dirStats.calculatedAt}
									<span class="text-zinc-500">{dirStats.cached ? "Cached" : "Calculated"}</span>
									<span class="text-zinc-400 text-right">{formatDate(dirStats.calculatedAt)}</span>
								{/if}
							</div>
						{:else}
							<span class="text-zinc-500 text-xs">Click Calculate to scan total size and item count.</span>
						{/if}
					</div>
				{/if}

				<div class="grid grid-cols-[1fr_auto] gap-x-4 gap-y-2 border-t border-white/5 pt-3">
					<span class="text-zinc-500">Modified</span>
					<span class="text-zinc-200 text-right">{formatDate(info?.modifiedAt || item.mtime || item.modifiedAt || item.updatedAt)}</span>
					{#if info?.createdAt || item.birthtime || item.createdAt || item.ctime}
						<span class="text-zinc-500">Created</span>
						<span class="text-zinc-200 text-right">{formatDate(info?.createdAt || item.birthtime || item.createdAt || item.ctime)}</span>
					{/if}
					{#if info?.accessedAt || item.atime || item.accessedAt}
						<span class="text-zinc-500">Accessed</span>
						<span class="text-zinc-200 text-right">{formatDate(info?.accessedAt || item.atime || item.accessedAt)}</span>
					{/if}
					{#if info?.changedAt}
						<span class="text-zinc-500">Changed</span>
						<span class="text-zinc-200 text-right">{formatDate(info.changedAt)}</span>
					{/if}
				</div>

				{#if loadingInfo && !info}
					<span class="text-zinc-500 text-xs">Loading metadata...</span>
				{/if}
			</div>

			{#if info?.trash}
				<div class="flex flex-col gap-3 border-t border-white/10 pt-4 text-xs">
					<span class="font-medium uppercase tracking-wider text-zinc-400">Trash Details</span>
					<div class="flex flex-col gap-1">
						<div class="flex items-center justify-between gap-2">
							<span class="text-zinc-500">Restore path</span>
							<Button variant="raw" size="none" onclick={() => copyVal("restore", info.trash.originalPath)} class="text-xs text-zinc-400 hover:text-white cursor-pointer">{copiedField === "restore" ? "Copied" : "Copy"}</Button>
						</div>
						<span class="text-zinc-200 break-all select-text">{info.trash.originalPath}</span>
					</div>
					<div class="grid grid-cols-[1fr_auto] gap-x-4 gap-y-2">
						{#if info.trash.deletionDate}
							<span class="text-zinc-500">Deleted on</span>
							<span class="text-zinc-200 text-right">{formatDate(info.trash.deletionDate)}</span>
						{/if}
						<span class="text-zinc-500">Trash location</span>
						<span class="text-zinc-200 text-right capitalize">{info.trash.source || "host"}</span>
						{#if info.trash.trashName}
							<span class="text-zinc-500">Entry name</span>
							<span class="text-zinc-200 text-right break-all">{info.trash.trashName}</span>
						{/if}
					</div>
					{#if info.trash.infoPath}
						<div class="flex flex-col gap-1">
							<span class="text-zinc-500">Metadata file</span>
							<span class="text-zinc-400 break-all select-text">{info.trash.infoPath}</span>
						</div>
					{/if}
				</div>
			{/if}

			{#if !item.isDirectory && ext}
				<div class="flex flex-col gap-2 border-t border-white/10 pt-4 text-xs">
					<span class="font-medium uppercase tracking-wider text-zinc-400">Default App (.{ext})</span>
					<Dropdown
						searchable
						placeholder="System Default"
						options={dropdownOptions}
						selected={Array.isArray(defaultAppsMap[ext]) ? defaultAppsMap[ext][0]?.id || "" : defaultAppsMap[ext]?.id || ""}
						footerLabel="Add other app..."
						onSelect={async (val) => {
							const appObj = preferredApps.find((a) => a.id === val) ?? null;
							defaultAppsMap = await apiSetDefaultApp(ext, appObj);
						}}
						onFooterClick={onOpenAppModal} />
				</div>
			{/if}
			{/if}

			{#if detailTab === "metadata" && !item.isDirectory}
				<div class="flex flex-col gap-3 text-xs">
					<div class="flex items-center justify-between gap-2">
						<div class="flex items-center gap-2 min-w-0">
							<span class="font-medium uppercase tracking-wider text-zinc-400">Metadata</span>
							{#if fileMeta?.source}
								<span class="px-1.5 py-0.5 rounded bg-white/5 text-[10px] text-zinc-500 uppercase">{fileMeta.source}</span>
							{/if}
						</div>
						{#if totalMetaCount > 0}
							<Button
								variant="raw"
								size="none"
								onclick={() => copyVal("meta-json", JSON.stringify(fileMeta.groups, null, 2))}
								class="text-xs text-zinc-400 hover:text-white cursor-pointer shrink-0">
								{copiedField === "meta-json" ? "Copied" : "Copy JSON"}
							</Button>
						{/if}
					</div>

					{#if totalMetaCount > 6}
						<input
							type="text"
							placeholder="Filter tags (EXIF, GPS, ISO, codec…)"
							bind:value={metaFilter}
							class="w-full px-3 py-1.5 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:bg-white/10 text-xs transition-colors" />
					{/if}

					{#if loadingFileMeta}
						<span class="text-zinc-500 text-xs">Reading metadata...</span>
					{:else if totalMetaCount === 0}
						<span class="text-zinc-500 text-xs">No embedded metadata found.</span>
					{:else if filteredMetaGroups.length === 0}
						<span class="text-zinc-500 text-xs">No tags match "{metaFilter}".</span>
					{:else}
						<div class="flex flex-col gap-3">
							{#each filteredMetaGroups as group (group.name)}
								<div class="flex flex-col gap-1">
									<div class="flex items-center justify-between px-1">
										<span class="text-[11px] font-medium text-zinc-400">{group.name}</span>
										<span class="text-[10px] text-zinc-600 tabular-nums">{group.items.length}</span>
									</div>
									<div class="flex flex-col gap-0.5">
										{#each group.items as row (`${group.name}:${row.key}:${row.value}`)}
											<button
												type="button"
												title="Click to copy value"
												onclick={() => copyVal(`${group.name}:${row.key}`, row.value)}
												class="w-full text-left bg-white/5 hover:bg-white/8 transition-colors px-2.5 py-1.5 rounded-sm first:rounded-t-xl last:rounded-b-xl grid grid-cols-[minmax(0,42%)_1fr] gap-x-3 items-start cursor-pointer">
												<span class="text-zinc-500 break-words">{row.key}</span>
												<span class="text-zinc-200 text-right break-all select-text">
													{copiedField === `${group.name}:${row.key}` ? "Copied" : row.value}
												</span>
											</button>
										{/each}
									</div>
								</div>
							{/each}
						</div>
					{/if}
				</div>
			{/if}

			{#if detailTab === "permissions"}
				<div class="grid grid-cols-[1fr_auto] gap-x-4 gap-y-2 text-xs">
					<span class="text-zinc-500">Permissions</span>
					<span class="text-zinc-200 text-right tabular-nums">
						{info?.permissionsSymbolic || item.permissions || item.mode || "—"}
						{#if info?.permissions && info?.permissionsSymbolic}
							<span class="text-zinc-500 ml-1">({info.permissions})</span>
						{/if}
					</span>
					{#if info?.owner || info?.uid != null || item.owner || item.uid != null}
						<span class="text-zinc-500">Owner</span>
						<span class="text-zinc-200 text-right">{info?.owner ? `${info.owner} (${info.uid})` : (info?.uid ?? item.owner ?? item.uid)}</span>
					{/if}
					{#if info?.group || info?.gid != null || item.group || item.gid != null}
						<span class="text-zinc-500">Group</span>
						<span class="text-zinc-200 text-right">{info?.group ? `${info.group} (${info.gid})` : (info?.gid ?? item.group ?? item.gid)}</span>
					{/if}
					{#if info?.hardlinks != null}
						<span class="text-zinc-500">Hard links</span>
						<span class="text-zinc-200 text-right tabular-nums">{info.hardlinks}</span>
					{/if}
					{#if info?.inode != null || item.inode != null}
						<span class="text-zinc-500">Inode</span>
						<span class="text-zinc-200 text-right tabular-nums">{info?.inode ?? item.inode}</span>
					{/if}
					{#if info?.deviceId != null}
						<span class="text-zinc-500">Device ID</span>
						<span class="text-zinc-200 text-right tabular-nums">{info.deviceId}</span>
					{/if}
					{#if info?.readonly != null}
						<span class="text-zinc-500">Read-only</span>
						<span class="text-zinc-200 text-right">{info.readonly ? "Yes" : "No"}</span>
					{/if}
					{#if item.isSymbolicLink && (info?.symlinkTarget || item.target)}
						<span class="text-zinc-500">Target</span>
						<span class="text-zinc-200 break-all text-right select-text">{info?.symlinkTarget || item.target}</span>
					{/if}
					<span class="text-zinc-500">Hidden</span>
					<span class="text-zinc-200 text-right">{item.isHidden || item.name?.startsWith(".") ? "Yes" : "No"}</span>
				</div>
			{/if}

			{#if detailTab === "media"}
			{#if !item.isDirectory && isAudioFile(item) && audioMeta}
				{@const audioRows = [
					["Title", audioMeta.title],
					["Artist", audioMeta.artist],
					["Album", audioMeta.album],
					["Album artist", audioMeta.albumArtist],
					["Track", audioMeta.track],
					["Disc", audioMeta.disc],
					["Year", audioMeta.year],
					["Genre", audioMeta.genre],
					["Composer", audioMeta.composer],
					["Comment", audioMeta.comment],
					["Duration", audioMeta.duration ? formatDuration(audioMeta.duration) : null],
					["Codec", audioMeta.codec],
					["Bitrate", audioMeta.bitrate ? `${Math.round(audioMeta.bitrate / 1000)} kbps` : null],
					["Sample rate", audioMeta.sampleRate ? `${audioMeta.sampleRate.toLocaleString()} Hz` : null],
					["Channels", audioMeta.channels ? `${audioMeta.channels}${audioMeta.channelLayout ? ` (${audioMeta.channelLayout})` : ""}` : null],
					["Container", audioMeta.format],
				].filter(([, v]) => v)}
				{#if audioRows.length > 0}
					<div class="flex flex-col gap-3 text-xs">
						<span class="font-medium uppercase tracking-wider text-zinc-400">Audio Details</span>
						<div class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 items-start">
							{#each audioRows as [label, val] (label)}
								<span class="text-zinc-500">{label}</span>
								<span class="text-zinc-200 text-right break-words select-text">{val}</span>
							{/each}
						</div>
					</div>
				{/if}
			{/if}

			{#if !item.isDirectory && isSupportedImage(item)}
				<div class="flex flex-col gap-3.5 text-xs">
					<span class="font-medium uppercase tracking-wider text-zinc-400">Image Details</span>
					<div class="grid grid-cols-[1fr_auto] gap-x-4 gap-y-2">
						<span class="text-zinc-500">Dimensions</span>
						<span class="text-right text-zinc-200 tabular-nums">{imageMetadata?.width && imageMetadata?.height ? `${imageMetadata.width.toLocaleString("en-IN")} × ${imageMetadata.height.toLocaleString("en-IN")} px` : "—"}</span>
						<span class="text-zinc-500">Megapixels</span>
						<span class="text-right text-zinc-200 tabular-nums">{imageMetadata?.width && imageMetadata?.height ? `${((imageMetadata.width * imageMetadata.height) / 1_000_000).toFixed(2)} MP` : "—"}</span>
						<span class="text-zinc-500">Aspect ratio</span>
						<span class="text-right text-zinc-200 tabular-nums">{imageMetadata?.width && imageMetadata?.height ? formatImageRatio(imageMetadata.width, imageMetadata.height) : "—"}</span>
						<span class="text-zinc-500">Orientation</span>
						<span class="text-right text-zinc-200">{imageMetadata?.width && imageMetadata?.height ? (imageMetadata.width === imageMetadata.height ? "Square" : imageMetadata.width > imageMetadata.height ? "Landscape" : "Portrait") : "—"}</span>
						<span class="text-zinc-500">Format</span>
						<span class="text-right text-zinc-200">{imageMetadata?.format || "—"}</span>
					</div>
				</div>
			{/if}

			{#if !item.isDirectory && isVideoFile(item)}
				<div class="flex flex-col gap-3.5 text-xs">
					<span class="font-medium uppercase tracking-wider text-zinc-400">Video Details</span>
					<div class="grid grid-cols-[1fr_auto] gap-x-4 gap-y-2">
						<span class="text-zinc-500">Duration</span>
						<span class="text-right text-zinc-200 tabular-nums">{formatVideoDuration(videoMetadata?.duration)}</span>
						<span class="text-zinc-500">Resolution</span>
						<span class="text-right text-zinc-200 tabular-nums">{videoMetadata?.width && videoMetadata?.height ? `${videoMetadata.width} × ${videoMetadata.height}` : "—"}</span>
						<span class="text-zinc-500">Observed FPS</span>
						<span class="text-right text-zinc-200 tabular-nums">{videoMetadata?.fps ? `${videoMetadata.fps.toFixed(2)} fps` : "—"}</span>
						<span class="text-zinc-500">Frames presented</span>
						<span class="text-right text-zinc-200 tabular-nums">{videoMetadata?.frames == null ? "—" : videoMetadata.frames.toLocaleString("en-IN")}</span>
						<span class="text-zinc-500">Dropped frames</span>
						<span class="text-right text-zinc-200 tabular-nums">{videoMetadata?.droppedFrames == null ? "—" : videoMetadata.droppedFrames.toLocaleString("en-IN")}</span>
						<span class="text-zinc-500">Avg. bitrate (est.)</span>
						<span class="text-right text-zinc-200 tabular-nums">{formatBitrate(item.size && videoMetadata?.duration ? (item.size * 8) / videoMetadata.duration : null)}</span>
					</div>
				</div>
			{/if}
			{/if}

			{#if detailTab === "checksums" && !item.isDirectory}
				<div class="flex flex-col text-xs">
					<div class="flex items-center justify-between mb-3">
						<span class="font-medium uppercase tracking-wider text-zinc-400">Checksums</span>
						<Button variant="default" size="none" onclick={computeAllChecksums} class="px-2 py-0.5 rounded text-xs">Calculate All</Button>
					</div>
					<div class="flex flex-col gap-1">
						{#each HASH_ALGORITHMS as algo}
							<div class="flex flex-col gap-1 bg-white/5 p-2 rounded-sm first:rounded-t-xl last:rounded-b-xl">
								<div class="flex items-center justify-between">
									<span class="text-zinc-400 font-medium">{algo}</span>
									{#if checksums[algo]}
										<Button variant="raw" size="none" onclick={() => copyHash(algo, checksums[algo])} class="text-xs text-zinc-400 hover:text-white cursor-pointer">{copiedHash === algo ? "Copied" : "Copy"}</Button>
									{:else}
										<Button variant="raw" size="none" disabled={loadingHash[algo]} onclick={() => computeChecksum(algo)} class="text-xs text-zinc-300 hover:text-white disabled:text-zinc-600 cursor-pointer">{loadingHash[algo] ? "Hashing..." : "Calculate"}</Button>
									{/if}
								</div>
								{#if checksums[algo]}
									<span class="text-xs text-zinc-200 break-all select-all">{checksums[algo]}</span>
								{/if}
							</div>
						{/each}
					</div>
				</div>
			{/if}
		</aside>
		</div>
	</div>
{/if}

{#if showExpandedPreview && item && !item.isDirectory && (isSupportedImage(item) || (isVideoFile(item) && !inMtp) || isAudioFile(item))}
	{#await loadMediaViewer() then { default: MediaViewer }}
		<MediaViewer
			{item}
			{directory}
			onClose={() => (showExpandedPreview = false)} />
	{/await}
{/if}
