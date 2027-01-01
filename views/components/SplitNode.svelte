<script>
	import { scale } from "svelte/transition";
	import { backOut } from "svelte/easing";
	import Files from "#lib/pages/Files.svelte";
	import SplitNode from "./SplitNode.svelte";

	let {
		node = $bindable(),
		activePanelId = null,
		ctrlHeld = false,
		dragId = null,
		resizingPanelId = null,
		resizeHud = null,
		dropTarget = null,
		canClosePanel = false,
		mtpDevices = [],
		adbDevices = [],
		onFocus = () => {},
		onStartDrag = () => {},
		onStartResize = () => {},
		onClosePanel = () => {},
		onOpenInTab = () => {},
	} = $props();

	let splitEl = $state(null);
	let resizing = $state(false);

	function startResize(e) {
		if (!splitEl || node?.type !== "split") return;
		e.preventDefault();
		e.stopPropagation();
		resizing = true;
		const isH = node.dir === "h";
		const rect = splitEl.getBoundingClientRect();
		const total = Math.max(1, isH ? rect.width : rect.height);
		const startPos = isH ? e.clientX : e.clientY;
		const startRatio = Math.min(0.85, Math.max(0.15, Number(node.ratio) || 0.5));
		document.body.style.cursor = isH ? "col-resize" : "row-resize";
		document.body.style.userSelect = "none";

		const onMove = (ev) => {
			const cur = isH ? ev.clientX : ev.clientY;
			const next = startRatio + (cur - startPos) / total;
			node.ratio = Number(Math.min(0.85, Math.max(0.15, next)).toFixed(4));
		};
		const onUp = () => {
			resizing = false;
			document.body.style.cursor = "";
			document.body.style.userSelect = "";
			window.removeEventListener("pointermove", onMove);
			window.removeEventListener("pointerup", onUp);
			window.removeEventListener("pointercancel", onUp);
		};
		window.addEventListener("pointermove", onMove);
		window.addEventListener("pointerup", onUp);
		window.addEventListener("pointercancel", onUp);
	}

	const previewClass = $derived.by(() => {
		if (!node || node.type !== "leaf" || !dragId || dragId === node.id || dropTarget?.id !== node.id) return "";
		const z = dropTarget.zone;
		if (z === "left") return "inset-y-0 left-0 w-1/2";
		if (z === "right") return "inset-y-0 right-0 w-1/2";
		if (z === "top") return "inset-x-0 top-0 h-1/2";
		if (z === "bottom") return "inset-x-0 bottom-0 h-1/2";
		return "inset-0";
	});
</script>

{#if node?.type === "split"}
	{@const isH = node.dir === "h"}
	{@const r = Math.min(0.85, Math.max(0.15, Number(node.ratio) || 0.5))}
	<div bind:this={splitEl} class="grow flex {isH ? 'flex-row' : 'flex-col'} min-w-0 min-h-0 overflow-hidden">
		<div style:flex-grow={r} style:flex-basis="0px" class="flex min-w-0 min-h-0 overflow-hidden">
			<SplitNode
				bind:node={node.a}
				{activePanelId}
				{ctrlHeld}
				{dragId}
				{resizingPanelId}
				{resizeHud}
				{dropTarget}
				{canClosePanel}
				{mtpDevices}
				{adbDevices}
				{onFocus}
				{onStartDrag}
				{onStartResize}
				{onClosePanel}
				{onOpenInTab} />
		</div>
		<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
		<div
			role="separator"
			aria-orientation={isH ? "vertical" : "horizontal"}
			aria-label="Resize panel"
			title="Drag to resize · Double-click to balance"
			onpointerdown={startResize}
			ondblclick={() => (node.ratio = 0.5)}
			class="group shrink-0 self-stretch flex items-center justify-center touch-none select-none outline-none {isH ? 'w-2 cursor-col-resize' : 'h-2 cursor-row-resize'}">
			<div class="rounded-full transition-colors duration-150 {isH ? 'h-full w-0.5' : 'w-full h-0.5'} {resizing ? 'bg-zinc-400' : 'bg-transparent group-hover:bg-zinc-600/80'}"></div>
		</div>
		<div style:flex-grow={1 - r} style:flex-basis="0px" class="flex min-w-0 min-h-0 overflow-hidden">
			<SplitNode
				bind:node={node.b}
				{activePanelId}
				{ctrlHeld}
				{dragId}
				{resizingPanelId}
				{resizeHud}
				{dropTarget}
				{canClosePanel}
				{mtpDevices}
				{adbDevices}
				{onFocus}
				{onStartDrag}
				{onStartResize}
				{onClosePanel}
				{onOpenInTab} />
		</div>
	</div>
{:else if node?.type === "leaf"}
	{@const isFocused = node.id === activePanelId}
	{@const isDragged = dragId === node.id}
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div
		data-panel-id={node.id}
		in:scale={{ start: 0.92, duration: 240, opacity: 0.4, easing: backOut }}
		onpointerenter={() => {
			if (!dragId && !resizingPanelId && !isFocused) onFocus(node.id);
		}}
		onpointerdowncapture={(e) => {
			if ((ctrlHeld || e.ctrlKey) && e.button === 0) {
				onStartDrag(e, node.id);
			} else if ((ctrlHeld || e.ctrlKey) && e.button === 2) {
				onStartResize(e, node.id);
			} else if (!isFocused) {
				onFocus(node.id);
			}
		}}
		oncontextmenucapture={(e) => {
			if (e.ctrlKey || ctrlHeld || resizingPanelId !== null) {
				e.preventDefault();
				e.stopPropagation();
			}
		}}
		style="transition: opacity 180ms cubic-bezier(0.22, 1.35, 0.36, 1), box-shadow 180ms cubic-bezier(0.22, 1.35, 0.36, 1), transform 220ms cubic-bezier(0.22, 1.35, 0.36, 1);"
		class="relative grow flex min-w-36 min-h-28 overflow-hidden rounded-xl {ctrlHeld ? 'cursor-grab' : ''} {isDragged ? 'opacity-45 scale-[0.97]' : ''} {isFocused ? 'ring-1 ring-inset ring-white/20' : 'opacity-90'}">
		<Files
			bind:directory={node.path}
			bind:filePath={node.filePath}
			{isFocused}
			{canClosePanel}
			onClosePanel={() => onClosePanel(node.id)}
			{mtpDevices}
			{adbDevices}
			{onOpenInTab} />
		{#if resizingPanelId === node.id && resizeHud}
			<div class="pointer-events-none absolute inset-0 z-50 flex items-center justify-center">
				<div class="px-3 py-1.5 rounded-lg bg-zinc-950/90 border border-white/15 text-xs text-zinc-100 tabular-nums backdrop-blur-md shadow-2xl">
					{resizeHud.w} × {resizeHud.h} px
				</div>
			</div>
		{/if}
		{#if previewClass}
			<div class="pointer-events-none absolute z-40 rounded-xl bg-sky-400/15 border border-sky-400/60 shadow-[inset_0_0_24px_rgba(56,189,248,0.18)] transition-all duration-75 {previewClass}">
				<div class="w-full h-full flex items-center justify-center">
					<span class="px-2.5 py-1 rounded-full bg-zinc-950/85 border border-white/10 text-xs text-zinc-200 backdrop-blur-md">
						{dropTarget?.zone === "center" ? "Swap" : `Move ${dropTarget?.zone}`}
					</span>
				</div>
			</div>
		{/if}
	</div>
{/if}
