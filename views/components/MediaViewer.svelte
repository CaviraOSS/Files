<script>
	import { onMount } from "svelte";
	import icons from "#lib/icons";
	import Button from "#lib/components/Button.svelte";
	import Slider from "#lib/components/Slider.svelte";
	import { isVideoFile } from "#lib/utils/media.js";
	import { tabManager } from "#lib/utils/tabs.svelte.js";
	import { formatDuration, formatRatio } from "#lib/utils/format.js";
	import {
		getItemFullPath,
		getRawFileUrl,
		isSupportedImage,
		isAudioFile,
		getAudioCoverUrl,
		getFileType,
		formatSize,
		formatDate,
		apiOpenWithApp,
		isRemotePath,
		apiOpenMtpFile,
	} from "#lib/utils/files.js";

	let {
		item = $bindable(null),
		items = [],
		directory = "/",
		onClose = () => {},
		onNavigate = () => {},
	} = $props();

	let zoom = $state(1);
	let rotation = $state(0);
	let flipX = $state(false);
	let flipY = $state(false);
	let pan = $state({ x: 0, y: 0 });
	let dragging = $state(false);
	let dragStart = { x: 0, y: 0, panX: 0, panY: 0 };
	let checkerboard = $state(false);
	let imgDims = $state(null);
	let videoMeta = $state(null);
	let videoNoTrack = $state(false);
	let altHeld = $state(false);
	let audioCoverErr = $state(false);
	let showPanel = $state(false);
	let stageEl = $state(null);
	let rootEl = $state(null);
	let activePreset = $state("none");

	let brightness = $state(100);
	let exposure = $state(0);
	let contrast = $state(100);
	let saturate = $state(100);
	let sepia = $state(0);
	let hue = $state(0);
	let grayscale = $state(0);
	let invert = $state(0);
	let blur = $state(0);
	let opacity = $state(100);
	let vignette = $state(0);

	const PRESETS = [
		{ id: "none", label: "None", vals: {} },
		{ id: "vivid", label: "Vivid", vals: { contrast: 115, saturate: 138, brightness: 104 } },
		{ id: "mono", label: "Mono", vals: { grayscale: 100, contrast: 112 } },
		{ id: "warm", label: "Warm", vals: { sepia: 28, saturate: 115, brightness: 103 } },
		{ id: "cool", label: "Cool", vals: { hue: -14, contrast: 106, saturate: 92 } },
		{ id: "noir", label: "Noir", vals: { grayscale: 100, contrast: 145, brightness: 94, vignette: 45 } },
		{ id: "fade", label: "Fade", vals: { contrast: 84, brightness: 108, saturate: 78, sepia: 12 } },
	];

	function applyPreset(preset) {
		resetAdjustments();
		activePreset = preset.id;
		const v = preset.vals || {};
		if (v.brightness !== undefined) brightness = v.brightness;
		if (v.exposure !== undefined) exposure = v.exposure;
		if (v.contrast !== undefined) contrast = v.contrast;
		if (v.saturate !== undefined) saturate = v.saturate;
		if (v.sepia !== undefined) sepia = v.sepia;
		if (v.hue !== undefined) hue = v.hue;
		if (v.grayscale !== undefined) grayscale = v.grayscale;
		if (v.invert !== undefined) invert = v.invert;
		if (v.blur !== undefined) blur = v.blur;
		if (v.opacity !== undefined) opacity = v.opacity;
		if (v.vignette !== undefined) vignette = v.vignette;
	}

	const hasAdjustments = $derived(
		brightness !== 100 ||
			exposure !== 0 ||
			contrast !== 100 ||
			saturate !== 100 ||
			sepia !== 0 ||
			hue !== 0 ||
			grayscale !== 0 ||
			invert !== 0 ||
			blur !== 0 ||
			opacity !== 100 ||
			vignette !== 0,
	);
	const hasTransform = $derived(zoom !== 1 || rotation !== 0 || flipX || flipY || hasAdjustments);
	const cssFilter = $derived.by(() => {
		if (!hasAdjustments) return undefined;
		const effBright = Math.max(10, brightness + exposure);
		return `brightness(${effBright}%) contrast(${contrast}%) saturate(${saturate}%) sepia(${sepia}%) hue-rotate(${hue}deg) grayscale(${grayscale}%) invert(${invert}%) blur(${blur}px) opacity(${opacity}%)`;
	});

	const mediaList = $derived(
		items.filter((entry) => entry && !entry.isDirectory && (isSupportedImage(entry) || isVideoFile(entry) || isAudioFile(entry))),
	);
	const currentIndex = $derived.by(() => {
		if (!item) return -1;
		const key = item.path || item.name;
		return mediaList.findIndex((m) => (m.path || m.name) === key);
	});
	const canPrev = $derived(currentIndex > 0);
	const canNext = $derived(currentIndex >= 0 && currentIndex < mediaList.length - 1);

	const isImg = $derived(item ? isSupportedImage(item) : false);
	const isVid = $derived(item ? isVideoFile(item) : false);
	const isAud = $derived(item ? isAudioFile(item) : false);
	const fullPath = $derived(item ? getItemFullPath(item, directory) : "");

	const detailBits = $derived.by(() => {
		if (!item) return [];
		const out = [];
		const typeLabel = getFileType(item);
		if (typeLabel) out.push(typeLabel.replace(/ File$/i, ""));
		if (imgDims?.w && imgDims?.h) {
			out.push(`${imgDims.w} × ${imgDims.h}`);
			out.push(formatRatio(imgDims.w, imgDims.h));
			const mp = (imgDims.w * imgDims.h) / 1_000_000;
			if (mp >= 0.1) out.push(`${mp.toFixed(mp >= 10 ? 1 : 2)} MP`);
		}
		if (videoMeta?.w && videoMeta?.h) out.push(`${videoMeta.w} × ${videoMeta.h}`);
		if (videoMeta?.duration && Number.isFinite(videoMeta.duration)) out.push(formatDuration(videoMeta.duration, true));
		out.push(formatSize(item.size));
		if (item.modifiedAt) out.push(formatDate(item.modifiedAt, true));
		return out;
	});

	const imageCursor = $derived(
		dragging
			? "cursor-grabbing"
			: zoom > 1
				? altHeld
					? "cursor-zoom-out"
					: "cursor-grab"
				: "cursor-zoom-in",
	);

	function resetAdjustments() {
		activePreset = "none";
		brightness = 100;
		exposure = 0;
		contrast = 100;
		saturate = 100;
		sepia = 0;
		hue = 0;
		grayscale = 0;
		invert = 0;
		blur = 0;
		opacity = 100;
		vignette = 0;
	}

	function resetTransform() {
		zoom = 1;
		rotation = 0;
		flipX = false;
		flipY = false;
		pan = { x: 0, y: 0 };
		resetAdjustments();
		imgDims = null;
		videoMeta = null;
		videoNoTrack = false;
		audioCoverErr = false;
	}

	function stepMedia(delta) {
		const nextIdx = currentIndex + delta;
		if (nextIdx < 0 || nextIdx >= mediaList.length) return;
		const next = mediaList[nextIdx];
		resetTransform();
		item = next;
		onNavigate(next);
	}

	function setZoomAt(next, clientX = null, clientY = null) {
		const clamped = Math.min(5, Math.max(0.25, Number(next.toFixed(2))));
		if (clamped === zoom) return;
		if (clamped <= 1) {
			zoom = clamped;
			pan = { x: 0, y: 0 };
			return;
		}
		if (clientX !== null && clientY !== null && stageEl) {
			const r = stageEl.getBoundingClientRect();
			const dx = clientX - (r.left + r.width / 2);
			const dy = clientY - (r.top + r.height / 2);
			const k = clamped / zoom;
			pan = {
				x: dx - (dx - pan.x) * k,
				y: dy - (dy - pan.y) * k,
			};
		}
		zoom = clamped;
	}

	function handleWheel(e) {
		if (!isImg) return;
		e.preventDefault();
		const factor = e.deltaY < 0 ? 1.18 : 1 / 1.18;
		setZoomAt(zoom * factor, e.clientX, e.clientY);
	}

	function handleImagePointerDown(e) {
		if (!isImg || e.button !== 0 || zoom <= 1 || altHeld) return;
		e.preventDefault();
		dragging = true;
		dragStart = { x: e.clientX, y: e.clientY, panX: pan.x, panY: pan.y };
		e.currentTarget?.setPointerCapture?.(e.pointerId);
	}

	function handleImagePointerMove(e) {
		if (!dragging) return;
		pan = {
			x: dragStart.panX + (e.clientX - dragStart.x),
			y: dragStart.panY + (e.clientY - dragStart.y),
		};
	}

	function handleImagePointerUp(e) {
		if (!dragging) return;
		dragging = false;
		const moved = Math.hypot(e.clientX - dragStart.x, e.clientY - dragStart.y);
		if (moved < 4 && altHeld) setZoomAt(zoom / 1.4, e.clientX, e.clientY);
	}

	function handleImageClick(e) {
		if (!isImg) return;
		if (altHeld && zoom > 1) {
			setZoomAt(zoom / 1.4, e.clientX, e.clientY);
			return;
		}
		if (zoom <= 1) {
			setZoomAt(2, e.clientX, e.clientY);
		}
	}

	function handleImageDblClick(e) {
		if (!isImg) return;
		setZoomAt(zoom > 1 ? 1 : 2, e.clientX, e.clientY);
	}

	function toggleFullscreen() {
		if (!document.fullscreenElement) {
			rootEl?.requestFullscreen?.().catch(() => {});
		} else {
			document.exitFullscreen?.().catch(() => {});
		}
	}

	function openExternally() {
		if (!fullPath) return;
		if (isRemotePath(fullPath)) apiOpenMtpFile(fullPath, null).catch(() => {});
		else apiOpenWithApp(fullPath, null).catch(() => {});
	}

	$effect(() => {
		item?.path;
		resetTransform();
	});

	onMount(() => {
		const onKey = (e) => {
			if (!item) return;
			if (e.key === "Alt") {
				altHeld = e.type === "keydown";
				return;
			}
			if (e.type !== "keydown") return;
			if (e.key === "Escape") {
				e.preventDefault();
				onClose();
			} else if (e.key === "ArrowLeft" && canPrev) {
				e.preventDefault();
				stepMedia(-1);
			} else if (e.key === "ArrowRight" && canNext) {
				e.preventDefault();
				stepMedia(1);
			} else if (isImg && (e.key === "+" || e.key === "=")) {
				e.preventDefault();
				setZoomAt(zoom * 1.2);
			} else if (isImg && e.key === "-") {
				e.preventDefault();
				setZoomAt(zoom / 1.2);
			} else if (isImg && e.key === "0") {
				e.preventDefault();
				setZoomAt(1);
			} else if (isImg && e.key.toLowerCase() === "r") {
				e.preventDefault();
				rotation = (rotation + (e.shiftKey ? -90 : 90)) % 360;
			} else if (e.key.toLowerCase() === "f") {
				e.preventDefault();
				toggleFullscreen();
			} else if (isImg && e.key.toLowerCase() === "e") {
				e.preventDefault();
				showPanel = !showPanel;
			}
		};
		const onBlur = () => {
			altHeld = false;
			dragging = false;
		};
		window.addEventListener("keydown", onKey);
		window.addEventListener("keyup", onKey);
		window.addEventListener("blur", onBlur);
		return () => {
			window.removeEventListener("keydown", onKey);
			window.removeEventListener("keyup", onKey);
			window.removeEventListener("blur", onBlur);
		};
	});
</script>

{#if item}
	<div
		bind:this={rootEl}
		role="dialog"
		aria-modal="true"
		aria-label={`Media viewer: ${item.name}`}
		class="fixed inset-0 z-[120] flex flex-col bg-black/92 backdrop-blur-2xl text-zinc-200 select-none overflow-hidden">
		<header class="h-12 shrink-0 px-3 flex items-center justify-between gap-3 border-b border-white/5 bg-zinc-950/70">
			<div class="flex items-center gap-1 shrink-0">
				<Button variant="icon-ghost" size="icon-sm" aria-label="Close" title="Close (Esc)" onclick={onClose}>
					{@html icons.get("chevronLeft", "size-4")}
				</Button>
				{#if isImg}
					<span class="w-px h-4 bg-white/10 mx-1"></span>
					<Button variant="icon-ghost" size="icon-sm" aria-label="Rotate left" title="Rotate left (Shift+R)" onclick={() => (rotation = (rotation - 90) % 360)}>
						{@html icons.get("rotateLeft", "size-4")}
					</Button>
					<Button variant="icon-ghost" size="icon-sm" aria-label="Rotate right" title="Rotate right (R)" onclick={() => (rotation = (rotation + 90) % 360)}>
						{@html icons.get("rotateLeft", "size-4 -scale-x-100")}
					</Button>
					<Button variant={flipX ? "primary" : "icon-ghost"} size="icon-sm" aria-label="Flip horizontal" title="Flip horizontal" onclick={() => (flipX = !flipX)}>
						<span class="text-xs font-medium">⇄</span>
					</Button>
					<Button variant={flipY ? "primary" : "icon-ghost"} size="icon-sm" aria-label="Flip vertical" title="Flip vertical" onclick={() => (flipY = !flipY)}>
						<span class="text-xs font-medium">⇅</span>
					</Button>
					<Button variant={checkerboard ? "primary" : "icon-ghost"} size="icon-sm" aria-label="Toggle transparency grid" title="Transparency grid" onclick={() => (checkerboard = !checkerboard)}>
						{@html icons.get("grid", "size-4")}
					</Button>
					{#if hasTransform}
						<Button variant="ghost" size="xs" onclick={resetTransform} class="ml-1">Reset</Button>
					{/if}
				{/if}
			</div>

			<div class="min-w-0 flex items-center justify-center gap-2 text-xs">
				<span class="text-zinc-100 font-medium truncate max-w-[40vw]" title={item.name}>{item.name}</span>
				{#if mediaList.length > 1 && currentIndex >= 0}
					<span class="text-zinc-500 tabular-nums shrink-0">{currentIndex + 1} / {mediaList.length}</span>
				{/if}
			</div>

			<div class="flex items-center gap-1 shrink-0">
				{#if isImg}
					<Button variant={showPanel ? "primary" : "icon-ghost"} size="icon-sm" aria-label="Preview adjustments" title="Adjustments (E)" onclick={() => (showPanel = !showPanel)}>
						{@html icons.get("adjustments", "size-4")}
					</Button>
				{/if}
				<Button variant="icon-ghost" size="icon-sm" aria-label="Open external" title="Open with default app" onclick={openExternally}>
					{@html icons.get("arrowTop", "size-4 rotate-45")}
				</Button>
				<Button variant="icon-ghost" size="icon-sm" aria-label="Fullscreen" title="Fullscreen (F)" onclick={toggleFullscreen}>
					{@html icons.get("fullscreen", "size-4")}
				</Button>
				<Button variant="icon-ghost" size="icon-sm" aria-label="Close" title="Close (Esc)" onclick={onClose}>
					{@html icons.get("x", "size-4")}
				</Button>
			</div>
		</header>

		<div class="flex-1 min-h-0 flex overflow-hidden">
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div
				bind:this={stageEl}
				onwheel={handleWheel}
				class="relative flex-1 min-w-0 h-full flex items-center justify-center overflow-hidden {isImg && checkerboard ? 'bg-[linear-gradient(45deg,#27272a_25%,transparent_25%),linear-gradient(-45deg,#27272a_25%,transparent_25%),linear-gradient(45deg,transparent_75%,#27272a_75%),linear-gradient(-45deg,transparent_75%,#27272a_75%)] bg-[length:20px_20px] bg-[position:0_0,0_10px,10px_-10px,-10px_0] bg-zinc-900' : ''}">
				{#if canPrev}
					<Button
						variant="icon"
						size="icon-lg"
						aria-label="Previous item"
						title="Previous (←)"
						onclick={() => stepMedia(-1)}
						class="absolute left-4 z-20 bg-zinc-950/70 backdrop-blur-md">
						{@html icons.get("chevronLeft", "size-5")}
					</Button>
				{/if}

				{#if canNext}
					<Button
						variant="icon"
						size="icon-lg"
						aria-label="Next item"
						title="Next (→)"
						onclick={() => stepMedia(1)}
						class="absolute right-4 z-20 bg-zinc-950/70 backdrop-blur-md">
						{@html icons.get("chevronRight", "size-5")}
					</Button>
				{/if}

				{#if isVid}
					<div class="relative w-full h-full flex items-center justify-center">
						<video
							src={getRawFileUrl(item, directory)}
							controls
							autoplay
							preload="metadata"
							playsinline
							aria-label={item.name}
							onloadedmetadata={(e) => {
								const v = e.currentTarget;
								videoMeta = { w: v.videoWidth, h: v.videoHeight, duration: v.duration };
								videoNoTrack = v.videoWidth === 0 && v.videoHeight === 0;
							}}
							onloadeddata={(e) => {
								const v = e.currentTarget;
								if (v.videoWidth > 0 && v.videoHeight > 0) {
									videoNoTrack = false;
									videoMeta = { w: v.videoWidth, h: v.videoHeight, duration: v.duration };
								}
							}}
							class="w-full h-full max-w-[96%] max-h-[94%] rounded-xl bg-black object-contain shadow-2xl">
							<track kind="captions" />
						</video>
						{#if videoNoTrack}
							<div class="absolute inset-0 pointer-events-none flex items-center justify-center">
								<div class="pointer-events-auto rounded-2xl bg-zinc-950/90 backdrop-blur-xl border border-white/10 px-5 py-4 max-w-sm text-center flex flex-col items-center gap-2.5 shadow-2xl">
									<span class="text-amber-400">{@html icons.get("caution", "size-5")}</span>
									<div class="text-sm font-medium text-zinc-100">Video stream could not be decoded</div>
									<div class="text-xs text-zinc-400">Install <span class="text-zinc-200">gst-libav</span> from Settings → Plugins to decode this video codec or pixel format in the built-in player.</div>
									<div class="flex items-center gap-2 mt-1">
										<Button
											variant="default"
											size="xs"
											onclick={() => {
												onClose();
												tabManager.openSidebarItem({}, { mode: "settings" });
											}}>
											Open Plugins
										</Button>
										<Button variant="primary" size="xs" onclick={openExternally} class="inline-flex items-center gap-1.5">
											<span>Open external</span>
											{@html icons.get("arrowTop", "size-3 rotate-45")}
										</Button>
									</div>
								</div>
							</div>
						{/if}
					</div>
				{:else if isAud}
					<div class="flex flex-col items-center gap-5 p-8 max-w-md w-full">
						<div class="size-56 rounded-2xl bg-white/5 border border-white/10 overflow-hidden flex items-center justify-center shadow-2xl">
							{#if !audioCoverErr}
								<img
									src={getAudioCoverUrl(item, directory)}
									alt={item.name}
									onerror={() => (audioCoverErr = true)}
									class="w-full h-full object-cover" />
							{:else}
								<span class="text-zinc-500">{@html icons.get("music", "size-16")}</span>
							{/if}
						</div>
						<div class="text-center min-w-0 w-full">
							<div class="text-sm font-medium text-white truncate">{item.name}</div>
							<div class="text-xs text-zinc-400 mt-0.5 tabular-nums">{formatSize(item.size)}</div>
						</div>
						<audio src={getRawFileUrl(item, directory)} controls autoplay class="w-full">
							<track kind="captions" />
						</audio>
					</div>
				{:else if isImg}
					<!-- svelte-ignore a11y_click_events_have_key_events -->
					<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
					<img
						src={getRawFileUrl(item, directory)}
						alt={item.name}
						draggable="false"
						decoding="async"
						onload={(e) => {
							imgDims = { w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight };
						}}
						onpointerdown={handleImagePointerDown}
						onpointermove={handleImagePointerMove}
						onpointerup={handleImagePointerUp}
						onpointercancel={handleImagePointerUp}
						onclick={handleImageClick}
						ondblclick={handleImageDblClick}
						style:filter={cssFilter}
						style:transform={`translate(${pan.x}px, ${pan.y}px) scale(${zoom}) rotate(${rotation}deg) scaleX(${flipX ? -1 : 1}) scaleY(${flipY ? -1 : 1})`}
						class="max-h-[94%] max-w-[94%] object-contain touch-none {dragging ? '' : 'transition-transform duration-150 ease-out'} {imageCursor}" />
					{#if vignette > 0}
						<div
							class="pointer-events-none fixed inset-0 z-10"
							style:background={`radial-gradient(circle, transparent ${Math.max(20, 85 - vignette * 0.65)}%, rgba(0, 0, 0, ${(vignette / 100) * 0.85}) 100%)`}></div>
					{/if}
				{/if}
			</div>

			{#if isImg && showPanel}
				<aside class="w-80 shrink-0 border-l border-white/5 bg-zinc-950/85 backdrop-blur-xl p-4 flex flex-col gap-4 overflow-y-auto text-xs select-none">
					<div class="flex items-center justify-between">
						<span class="text-xs font-medium text-zinc-200">Preview adjustments</span>
						{#if hasAdjustments}
							<Button variant="ghost" size="xs" onclick={resetAdjustments}>Reset all</Button>
						{/if}
					</div>

					<div class="flex flex-wrap gap-1">
						{#each PRESETS as preset (preset.id)}
							<Button
								variant={activePreset === preset.id ? "primary" : "default"}
								size="xs"
								onclick={() => applyPreset(preset)}>
								{preset.label}
							</Button>
						{/each}
					</div>

					<div class="flex flex-col gap-3 rounded-2xl bg-white/3 p-3.5">
						<span class="text-[11px] uppercase tracking-wider text-zinc-500 font-medium">Light</span>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Brightness</span><span class="tabular-nums text-zinc-200">{brightness}%</span></div>
							<Slider defaultValue={100} min={25} max={200} step={1} bind:value={brightness} />
						</div>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Exposure</span><span class="tabular-nums text-zinc-200">{exposure > 0 ? `+${exposure}` : exposure}</span></div>
							<Slider defaultValue={0} min={-50} max={50} step={1} bind:value={exposure} />
						</div>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Contrast</span><span class="tabular-nums text-zinc-200">{contrast}%</span></div>
							<Slider defaultValue={100} min={25} max={200} step={1} bind:value={contrast} />
						</div>
					</div>

					<div class="flex flex-col gap-3 rounded-2xl bg-white/3 p-3.5">
						<span class="text-[11px] uppercase tracking-wider text-zinc-500 font-medium">Color</span>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Saturation</span><span class="tabular-nums text-zinc-200">{saturate}%</span></div>
							<Slider defaultValue={100} min={0} max={200} step={1} bind:value={saturate} />
						</div>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Warmth</span><span class="tabular-nums text-zinc-200">{sepia}%</span></div>
							<Slider defaultValue={0} min={0} max={100} step={1} bind:value={sepia} />
						</div>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Hue</span><span class="tabular-nums text-zinc-200">{hue}°</span></div>
							<Slider defaultValue={0} min={-180} max={180} step={1} bind:value={hue} />
						</div>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Grayscale</span><span class="tabular-nums text-zinc-200">{grayscale}%</span></div>
							<Slider defaultValue={0} min={0} max={100} step={1} bind:value={grayscale} />
						</div>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Invert</span><span class="tabular-nums text-zinc-200">{invert}%</span></div>
							<Slider defaultValue={0} min={0} max={100} step={1} bind:value={invert} />
						</div>
					</div>

					<div class="flex flex-col gap-3 rounded-2xl bg-white/3 p-3.5">
						<span class="text-[11px] uppercase tracking-wider text-zinc-500 font-medium">Effects</span>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Blur</span><span class="tabular-nums text-zinc-200">{blur} px</span></div>
							<Slider defaultValue={0} min={0} max={20} step={1} bind:value={blur} />
						</div>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Opacity</span><span class="tabular-nums text-zinc-200">{opacity}%</span></div>
							<Slider defaultValue={100} min={10} max={100} step={1} bind:value={opacity} />
						</div>
						<div class="flex flex-col gap-1.5">
							<div class="flex justify-between text-zinc-400"><span>Vignette</span><span class="tabular-nums text-zinc-200">{vignette}%</span></div>
							<Slider defaultValue={0} min={0} max={100} step={1} bind:value={vignette} />
						</div>
					</div>

					<span class="text-zinc-500">Preview only — original file is not modified.</span>
				</aside>
			{/if}
		</div>

		<footer class="h-11 shrink-0 px-4 flex items-center justify-between gap-4 border-t border-white/5 bg-zinc-950/70 text-xs">
			<div class="flex items-center gap-2 min-w-0 text-zinc-400 tabular-nums truncate">
				{#each detailBits as bit, idx}
					{#if idx > 0}
						<span class="text-zinc-600">·</span>
					{/if}
					<span class="truncate">{bit}</span>
				{/each}
			</div>

			{#if isImg}
				<div class="flex items-center gap-1.5 shrink-0">
					<Button variant="icon-ghost" size="icon-sm" aria-label="Fit to window" title="Fit to window (0)" onclick={() => setZoomAt(1)}>
						{@html icons.get("fullscreen", "size-3.5")}
					</Button>
					<Button variant="raw" size="none" title="Toggle 100% / 200%" onclick={() => setZoomAt(zoom > 1 ? 1 : 2)} class="min-w-12 text-center text-xs tabular-nums text-zinc-300 hover:text-white cursor-pointer py-1 px-1.5 rounded-lg hover:bg-white/5">
						{Math.round(zoom * 100)}%
					</Button>
					<Button variant="icon-ghost" size="icon-sm" aria-label="Zoom out" title="Zoom out (-)" disabled={zoom <= 0.25} onclick={() => setZoomAt(zoom / 1.2)}>
						<span class="text-sm leading-none">−</span>
					</Button>
					<input
						type="range"
						min={25}
						max={500}
						step={5}
						value={Math.round(zoom * 100)}
						oninput={(e) => setZoomAt(Number(e.currentTarget.value) / 100)}
						aria-label="Zoom level"
						class="w-28 h-1 appearance-none rounded-full bg-white/15 accent-white cursor-pointer" />
					<Button variant="icon-ghost" size="icon-sm" aria-label="Zoom in" title="Zoom in (+)" disabled={zoom >= 5} onclick={() => setZoomAt(zoom * 1.2)}>
						{@html icons.get("plus", "size-3.5")}
					</Button>
				</div>
			{/if}
		</footer>
	</div>
{/if}
