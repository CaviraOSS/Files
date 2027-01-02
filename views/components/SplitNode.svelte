<script>
	import { scale } from "svelte/transition";
	import { backOut } from "svelte/easing";
	import Files from "#lib/pages/Files.svelte";
	import Terminal from "./Terminal.svelte";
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
		termDragId = null,
		termDropTarget = null,
		onTermDragOver = () => {},
		onTermDrop = () => {},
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

	const previewTarget = $derived.by(() => {
		if (!node || node.type !== "leaf") return null;
		if (dragId && dragId !== node.id && dropTarget?.id === node.id) {
			return { zone: dropTarget.zone, label: dropTarget.zone === "center" ? "Swap" : `Move ${dropTarget.zone}` };
		}
		if (termDropTarget?.id === node.id && termDropTarget?.zone) {
			return { zone: termDropTarget.zone, label: termDropTarget.label || `Tile ${termDropTarget.zone}` };
		}
		return null;
	});

	const previewClass = $derived.by(() => {
		if (!previewTarget) return "";
		const z = previewTarget.zone;
		if (z === "left") return "inset-y-0 left-0 w-1/2";
		if (z === "right") return "inset-y-0 right-0 w-1/2";
		if (z === "top") return "inset-x-0 top-0 h-1/2";
		if (z === "bottom") return "inset-x-0 bottom-0 h-1/2";
		return "inset-0";
	});

	function zoneFromEvent(e) {
		const r = e.currentTarget.getBoundingClientRect();
		const nx = (e.clientX - r.left) / Math.max(1, r.width);
		const ny = (e.clientY - r.top) / Math.max(1, r.height);
		const dl = nx;
		const dr = 1 - nx;
		const dt = ny;
		const db = 1 - ny;
		const m = Math.min(dl, dr, dt, db);
		if (m === dl) return "left";
		if (m === dr) return "right";
		if (m === dt) return "top";
		return "bottom";
	}
</script>

{#if node?.type === "split"}
	{@const isH = node.dir === "h"}
	{@const r = Math.min(0.85, Math.max(0.15, Number(node.ratio) || 0.5))}
	<div bind:this={splitEl} class="grow flex {isH ? 'flex-row' : 'flex-col'} min-w-0 min-h-0 overflow-hidden">
		<div style:flex-grow={r} style:flex-basis="0px" class="flex min-w-0 min-h-0 overflow-hidden">
			{#if node?.a}
				<SplitNode
					bind:node={() => node?.a, (v) => { if (node) node.a = v; }}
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
					{onOpenInTab}
					{termDragId}
					{termDropTarget}
					{onTermDragOver}
					{onTermDrop} />
			{/if}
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
			{#if node?.b}
				<SplitNode
					bind:node={() => node?.b, (v) => { if (node) node.b = v; }}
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
					{onOpenInTab}
					{termDragId}
					{termDropTarget}
					{onTermDragOver}
					{onTermDrop} />
			{/if}
		</div>
	</div>
{:else if node?.type === "leaf"}
	{@const isFocused = node?.id === activePanelId}
	{@const isDragged = dragId === node?.id}
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div
		data-panel-id={node?.id}
		in:scale={{ start: 0.92, duration: 240, opacity: 0.4, easing: backOut }}
		onpointerenter={() => {
			if (node && !dragId && !resizingPanelId && !isFocused) onFocus(node.id);
		}}
		onpointerdowncapture={(e) => {
			if (!node) return;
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
		ondragover={(e) => {
			if (!node || (!termDragId && !e.dataTransfer?.types?.includes?.("application/x-cavira-terminal"))) return;
			e.preventDefault();
			e.stopPropagation();
			if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
			onTermDragOver(node.id, zoneFromEvent(e));
		}}
		ondrop={(e) => {
			const id = e.dataTransfer?.getData("application/x-cavira-terminal") || termDragId;
			if (!node || !id) return;
			e.preventDefault();
			e.stopPropagation();
			onTermDrop(node.id, zoneFromEvent(e), id);
		}}
		class="relative grow flex min-w-36 min-h-28 overflow-hidden rounded-xl {ctrlHeld ? 'cursor-grab' : ''} {isDragged ? 'opacity-45 scale-[0.97]' : ''} {isFocused && node?.kind !== 'terminal' ? 'ring-1 ring-inset ring-white/20' : node?.kind === 'terminal' ? '' : 'opacity-90'}">
		{#if node?.kind === "terminal"}
			<Terminal
				fullMode
				inSplit
				termId={node?.termId ?? null}
				cwd={node?.path || "/"}
				onClose={() => { if (node) onClosePanel(node.id); }} />
		{:else if node}
			<Files
				bind:directory={() => node?.path ?? "/", (v) => { if (node) node.path = v; }}
				bind:filePath={() => node?.filePath ?? null, (v) => { if (node) node.filePath = v; }}
				{isFocused}
				{canClosePanel}
				onClosePanel={() => { if (node) onClosePanel(node.id); }}
				{mtpDevices}
				{adbDevices}
				{onOpenInTab} />
		{/if}
		{#if node && resizingPanelId === node.id && resizeHud}
			<div class="pointer-events-none absolute inset-0 z-50 flex items-center justify-center">
				<div class="px-3 py-1.5 rounded-lg bg-zinc-950/90 border border-white/15 text-xs text-zinc-100 tabular-nums backdrop-blur-md shadow-2xl">
					{resizeHud.w} × {resizeHud.h} px
				</div>
			</div>
		{/if}
		{#if previewClass && previewTarget}
			<div class="pointer-events-none absolute z-40 rounded-xl bg-sky-400/10 border border-sky-400/60 transition-all duration-75 {previewClass}">
				<div class="w-full h-full flex items-center justify-center">
					<span class="px-2.5 py-1 rounded-full bg-zinc-950/85 border border-white/10 text-xs text-zinc-200 backdrop-blur-md">
						{previewTarget.label}
					</span>
				</div>
			</div>
		{/if}
	</div>
{/if}
