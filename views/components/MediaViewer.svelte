<script>
	import { onMount } from "svelte";
	import icons from "#lib/icons";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import { isVideoFile } from "#lib/utils/media.js";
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
	let altHeld = $state(false);
	let audioCoverErr = $state(false);
	let viewerEl = $state(null);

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
		if (typeLabel) out.push(typeLabel);
		if (imgDims?.w && imgDims?.h) {
			out.push(`${imgDims.w} × ${imgDims.h}`);
			out.push(formatRatio(imgDims.w, imgDims.h));
			const mp = (imgDims.w * imgDims.h) / 1_000_000;
			if (mp >= 0.1) out.push(`${mp.toFixed(mp >= 10 ? 1 : 2)} MP`);
		}
		if (videoMeta?.w && videoMeta?.h) {
			out.push(`${videoMeta.w} × ${videoMeta.h}`);
		}
		if (videoMeta?.duration && Number.isFinite(videoMeta.duration)) {
			out.push(formatDuration(videoMeta.duration, true));
		}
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

	function resetTransform() {
		zoom = 1;
		rotation = 0;
		flipX = false;
		flipY = false;
		pan = { x: 0, y: 0 };
		imgDims = null;
		videoMeta = null;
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

	function setZoom(next) {
		const clamped = Math.min(5, Math.max(0.25, Number(next.toFixed(2))));
		zoom = clamped;
		if (clamped <= 1) pan = { x: 0, y: 0 };
	}

	function handleWheel(e) {
		if (!isImg) return;
		e.preventDefault();
		const delta = e.deltaY < 0 ? 0.2 : -0.2;
		setZoom(zoom + delta);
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
		if (moved < 4 && altHeld) setZoom(zoom - 0.5);
	}

	function handleImageClick() {
		if (!isImg) return;
		if (altHeld && zoom > 1) {
			setZoom(zoom - 0.5);
			return;
		}
		if (zoom <= 1) {
			setZoom(2);
		}
	}

	function handleImageDblClick() {
		if (!isImg) return;
		setZoom(zoom > 1 ? 1 : 2);
	}

	function toggleFullscreen() {
		if (!document.fullscreenElement) {
			viewerEl?.requestFullscreen?.().catch(() => {});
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
			if (e.key === "ArrowLeft" && canPrev) {
				e.preventDefault();
				stepMedia(-1);
			} else if (e.key === "ArrowRight" && canNext) {
				e.preventDefault();
				stepMedia(1);
			} else if (isImg && (e.key === "+" || e.key === "=")) {
				e.preventDefault();
				setZoom(zoom + 0.25);
			} else if (isImg && e.key === "-") {
				e.preventDefault();
				setZoom(zoom - 0.25);
			} else if (isImg && e.key === "0") {
				e.preventDefault();
				resetTransform();
			} else if (isImg && e.key.toLowerCase() === "r") {
				e.preventDefault();
				rotation = (rotation + (e.shiftKey ? -90 : 90)) % 360;
			} else if (e.key.toLowerCase() === "f") {
				e.preventDefault();
				toggleFullscreen();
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
	<Modal
		size="full"
		z="z-[120]"
		title={item.name}
		subtitle={mediaList.length > 1 && currentIndex >= 0 ? `${currentIndex + 1} / ${mediaList.length}` : undefined}
		ariaLabel={`Media viewer: ${item.name}`}
		closeOnBackdrop={true}
		headerClass="px-4 sm:px-5 py-2.5 border-b border-white/5"
		bodyClass="relative items-center justify-center overflow-hidden p-0 flex-1 min-h-0"
		footerClass="flex-wrap justify-between gap-x-4 gap-y-2 px-4 py-2.5 border-t border-white/5"
		{onClose}>
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			bind:this={viewerEl}
			onwheel={handleWheel}
			class="relative w-full h-full flex items-center justify-center overflow-hidden select-none {isImg && checkerboard ? 'bg-[linear-gradient(45deg,#27272a_25%,transparent_25%),linear-gradient(-45deg,#27272a_25%,transparent_25%),linear-gradient(45deg,transparent_75%,#27272a_75%),linear-gradient(-45deg,transparent_75%,#27272a_75%)] bg-[length:20px_20px] bg-[position:0_0,0_10px,10px_-10px,-10px_0] bg-zinc-900' : 'bg-black/40'}">
			{#if canPrev}
				<Button
					variant="icon"
					size="icon-lg"
					aria-label="Previous item"
					title="Previous (←)"
					onclick={() => stepMedia(-1)}
					class="absolute left-3 z-20 bg-black/60 backdrop-blur-md">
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
					class="absolute right-3 z-20 bg-black/60 backdrop-blur-md">
					{@html icons.get("chevronRight", "size-5")}
				</Button>
			{/if}

			{#if isVid}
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
					}}
					class="w-full h-full max-h-[82vh] max-w-[96vw] rounded-lg bg-black object-contain shadow-2xl">
					<track kind="captions" />
				</video>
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
					style:transform={`translate(${pan.x}px, ${pan.y}px) scale(${zoom}) rotate(${rotation}deg) scaleX(${flipX ? -1 : 1}) scaleY(${flipY ? -1 : 1})`}
					class="max-h-full max-w-full object-contain shadow-2xl touch-none {dragging ? '' : 'transition-transform duration-150 ease-out'} {imageCursor}" />
			{/if}
		</div>

		{#snippet footer()}
			<div class="flex items-center gap-2 min-w-0 text-xs text-zinc-400 tabular-nums truncate">
				{#each detailBits as bit, idx}
					{#if idx > 0}
						<span class="text-zinc-600">·</span>
					{/if}
					<span class="truncate">{bit}</span>
				{/each}
			</div>

			{#if isImg}
				<div class="flex items-center gap-1 shrink-0">
					<Button
						variant={checkerboard ? "primary" : "default"}
						size="icon-sm"
						aria-label="Toggle transparency grid"
						title="Transparency grid"
						onclick={() => (checkerboard = !checkerboard)}>
						{@html icons.get("grid", "size-3.5")}
					</Button>
					<span class="w-px h-4 bg-white/10 mx-1"></span>
					<Button variant="default" size="icon-sm" aria-label="Zoom out" title="Zoom out (-)" disabled={zoom <= 0.25} onclick={() => setZoom(zoom - 0.25)}>
						<span class="text-sm leading-none">−</span>
					</Button>
					<Button variant="raw" size="none" title="Reset zoom (0)" onclick={() => setZoom(1)} class="min-w-12 text-center text-xs tabular-nums text-zinc-300 hover:text-white cursor-pointer py-1 px-1.5 rounded-lg hover:bg-white/5">
						{Math.round(zoom * 100)}%
					</Button>
					<Button variant="default" size="icon-sm" aria-label="Zoom in" title="Zoom in (+)" disabled={zoom >= 5} onclick={() => setZoom(zoom + 0.25)}>
						{@html icons.get("plus", "size-3.5")}
					</Button>
					<span class="w-px h-4 bg-white/10 mx-1"></span>
					<Button variant="default" size="icon-sm" aria-label="Rotate left" title="Rotate left (Shift+R)" onclick={() => (rotation = (rotation - 90) % 360)}>
						{@html icons.get("rotateLeft", "size-3.5")}
					</Button>
					<Button variant="default" size="icon-sm" aria-label="Rotate right" title="Rotate right (R)" onclick={() => (rotation = (rotation + 90) % 360)}>
						{@html icons.get("rotate", "size-3.5")}
					</Button>
					<Button variant={flipX ? "primary" : "default"} size="xs" title="Flip horizontal" onclick={() => (flipX = !flipX)}>
						Flip H
					</Button>
					<Button variant={flipY ? "primary" : "default"} size="xs" title="Flip vertical" onclick={() => (flipY = !flipY)}>
						Flip V
					</Button>
					<Button variant="default" size="xs" title="Reset view (0)" onclick={resetTransform}>
						Reset
					</Button>
				</div>
			{/if}

			<div class="flex items-center gap-1.5 shrink-0">
				<Button variant="default" size="icon-sm" aria-label="Fullscreen" title="Fullscreen (F)" onclick={toggleFullscreen}>
					{@html icons.get("fullscreen", "size-3.5")}
				</Button>
				<Button variant="default" size="xs" title="Open with default system app" onclick={openExternally} class="inline-flex items-center gap-1.5">
					<span>Open external</span>
					{@html icons.get("arrowTop", "size-3 rotate-45")}
				</Button>
			</div>
		{/snippet}
	</Modal>
{/if}
