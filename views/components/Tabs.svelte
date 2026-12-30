<script>
	import { tick } from "svelte";
	import Button from "./Button.svelte";

	let { items = [], value = $bindable(""), class: cls = "", onchange = () => {} } = $props();

	let trackEl = $state(null);
	let trackInnerW = $state(0);
	let lastItemsKey = "";

	let pill = $state({ left: 0, width: 0, scaleX: 1, scaleY: 1, ready: false });
	let pressed = $state(false);
	let dragging = $state(false);

	let rafId = null;
	let targetLeft = 0;
	let targetWidth = 0;
	let targetScaleX = 1;
	let targetScaleY = 1;

	let pointerId = null;
	let startX = 0;
	let startLeft = 0;
	let lastX = 0;
	let dragLeft = 0;
	let moved = false;
	let suppressClick = false;

	const getItemValue = (item) => (typeof item === "string" ? item : item.value);
	const getItemLabel = (item) => (typeof item === "string" ? item : item.label);

	const activeIndex = $derived.by(() => {
		if (!items.length) return 0;
		const idx = items.findIndex((item) => getItemValue(item) === value);
		return idx >= 0 ? idx : 0;
	});

	function getScaleX() {
		if (!trackEl || !trackEl.clientWidth) return 1;
		return trackEl.getBoundingClientRect().width / trackEl.clientWidth;
	}

	const itemsKey = $derived(items.map((item) => `${getItemValue(item)}:${getItemLabel(item)}`).join("\0"));

	const clipInset = $derived.by(() => {
		if (!trackEl || !pill.ready) return "inset(0 100% 0 0 round 9999px)";
		const innerW = Math.max(0, trackInnerW || trackEl.clientWidth - 8);
		const innerLeft = Math.max(0, pill.left - 4);
		const innerRight = Math.max(0, innerW - (innerLeft + pill.width));
		return `inset(0 ${innerRight}px 0 ${innerLeft}px round 9999px)`;
	});

	function measureItems() {
		if (!trackEl) return [];
		const tRect = trackEl.getBoundingClientRect();
		const scale = getScaleX() || 1;
		trackInnerW = Math.max(0, trackEl.clientWidth - 8);
		const nodes = Array.from(trackEl.querySelectorAll('[role="tab"]'));
		return nodes.map((el, idx) => {
			const r = el.getBoundingClientRect();
			const left = (r.left - tRect.left) / scale;
			const width = r.width / scale;
			return { idx, left, width, center: left + width / 2 };
		});
	}

	function startAnim() {
		if (rafId !== null) return;
		const step = () => {
			const lerp = dragging ? 0.24 : 0.18;
			const nextLeft = pill.left + (targetLeft - pill.left) * lerp;
			const nextWidth = pill.width + (targetWidth - pill.width) * lerp;
			const nextScaleX = pill.scaleX + (targetScaleX - pill.scaleX) * 0.25;
			const nextScaleY = pill.scaleY + (targetScaleY - pill.scaleY) * 0.25;

			const done = Math.abs(targetLeft - nextLeft) < 0.25 && Math.abs(targetWidth - nextWidth) < 0.25 && Math.abs(targetScaleX - nextScaleX) < 0.004 && Math.abs(targetScaleY - nextScaleY) < 0.004;

			pill = done ? { left: targetLeft, width: targetWidth, scaleX: targetScaleX, scaleY: targetScaleY, ready: true } : { left: nextLeft, width: nextWidth, scaleX: nextScaleX, scaleY: nextScaleY, ready: true };

			if (!done) rafId = requestAnimationFrame(step);
			else rafId = null;
		};
		rafId = requestAnimationFrame(step);
	}

	async function glideToIndex(idx, { instant = false } = {}) {
		await tick();
		const rects = measureItems();
		const target = rects.find((r) => r.idx === idx);
		if (!target) return;

		targetLeft = target.left;
		targetWidth = target.width;
		if (!dragging && !pressed) {
			targetScaleX = 1;
			targetScaleY = 1;
		}

		if (instant || !pill.ready) {
			if (rafId !== null) {
				cancelAnimationFrame(rafId);
				rafId = null;
			}
			pill = { left: targetLeft, width: targetWidth, scaleX: 1, scaleY: 1, ready: true };
			return;
		}
		startAnim();
	}

	$effect(() => {
		const idx = activeIndex;
		const key = itemsKey;
		const listChanged = lastItemsKey !== "" && lastItemsKey !== key;
		lastItemsKey = key;
		if (!dragging) glideToIndex(idx, { instant: listChanged });
	});

	$effect(() => {
		const el = trackEl;
		if (!el || typeof ResizeObserver === "undefined") return;
		const obs = new ResizeObserver(() => {
			if (!dragging) glideToIndex(activeIndex, { instant: true });
		});
		obs.observe(el);
		return () => obs.disconnect();
	});

	function interpolateWidthForCenter(centerX, rects) {
		if (!rects.length) return pill.width;
		let prev = rects[0];
		let next = rects[rects.length - 1];
		for (let i = 0; i < rects.length; i++) {
			if (rects[i].center <= centerX) prev = rects[i];
			if (rects[i].center >= centerX) {
				next = rects[i];
				break;
			}
		}
		if (prev.idx === next.idx) return prev.width;
		const t = Math.min(1, Math.max(0, (centerX - prev.center) / (next.center - prev.center)));
		return prev.width + (next.width - prev.width) * t;
	}

	function nearestIndex(centerX, rects) {
		let best = rects[0]?.idx ?? activeIndex;
		let bestDist = Infinity;
		for (const r of rects) {
			const d = Math.abs(r.center - centerX);
			if (d < bestDist) {
				bestDist = d;
				best = r.idx;
			}
		}
		return best;
	}

	function onPointerDown(e) {
		if (e.button !== 0 && e.pointerType === "mouse") return;
		if (!pill.ready || items.length <= 1) return;

		pointerId = e.pointerId;
		pressed = true;
		startX = e.clientX;
		lastX = e.clientX;
		startLeft = pill.left;
		dragLeft = pill.left;
		moved = false;
		suppressClick = false;

		targetScaleX = 1.04;
		targetScaleY = 1.12;
		startAnim();
	}

	function onPointerMove(e) {
		if (pointerId !== e.pointerId) return;
		const scale = getScaleX() || 1;
		const dx = (e.clientX - startX) / scale;

		if (!dragging) {
			if (Math.abs(dx) < 5) return;
			dragging = true;
			moved = true;
			trackEl?.setPointerCapture(pointerId);
		}

		const rects = measureItems();
		const maxLeft = Math.max(0, (trackEl?.clientWidth ?? 0) - pill.width);
		dragLeft = Math.min(maxLeft, Math.max(0, startLeft + dx));

		const speed = Math.min(1, Math.abs(e.clientX - lastX) / scale / 24);
		lastX = e.clientX;

		targetLeft = dragLeft;
		targetWidth = interpolateWidthForCenter(dragLeft + pill.width / 2, rects);
		targetScaleX = 1.06 + speed * 0.08;
		targetScaleY = 1.14 + speed * 0.04;
		startAnim();
	}

	function finishPointer(e) {
		if (pointerId !== e.pointerId) return;

		pressed = false;
		targetScaleX = 1;
		targetScaleY = 1;

		if (dragging) {
			const rects = measureItems();
			const idx = nearestIndex(dragLeft + pill.width / 2, rects);
			const nextVal = getItemValue(items[idx]);
			suppressClick = moved;

			if (trackEl?.hasPointerCapture(pointerId)) trackEl.releasePointerCapture(pointerId);

			dragging = false;
			if (nextVal !== value) {
				value = nextVal;
				onchange(nextVal);
			}
			glideToIndex(idx);
		} else {
			startAnim();
		}

		pointerId = null;
	}

	function selectItem(item) {
		if (suppressClick) {
			suppressClick = false;
			return;
		}
		const nextVal = getItemValue(item);
		if (nextVal !== value) {
			value = nextVal;
			onchange(nextVal);
		}
		targetScaleX = 1;
		targetScaleY = 1;
		glideToIndex(activeIndex);
	}
</script>

<!-- svelte-ignore a11y_interactive_supports_focus -->
<div bind:this={trackEl} role="tablist" onpointerdown={onPointerDown} onpointermove={onPointerMove} onpointerup={finishPointer} onpointercancel={finishPointer} class="relative inline-flex items-center p-1 rounded-full bg-white/5 border border-white/5 shadow-xl select-none touch-none {cls}">
	<div aria-hidden="true" class="pointer-events-none absolute top-1 bottom-1 rounded-full bg-white shadow-lg {pill.ready ? 'opacity-100' : 'opacity-0'}" style:left="{pill.left}px" style:width="{pill.width}px" style:transform="scale({pill.scaleX}, {pill.scaleY})"></div>

	<div class="relative z-10 flex items-center">
		{#each items as item, idx (getItemValue(item))}
			{@const active = idx === activeIndex}
			<Button variant="raw" size="none" role="tab" aria-selected={active} onclick={() => selectItem(item)} class="px-5 py-2 rounded-full text-sm font-medium whitespace-nowrap text-zinc-400 hover:text-zinc-200 transition-colors duration-200 cursor-pointer">
				{getItemLabel(item)}
			</Button>
		{/each}
	</div>

	<div aria-hidden="true" class="pointer-events-none absolute inset-1 z-20 flex items-center {pill.ready ? 'opacity-100' : 'opacity-0'}" style:clip-path={clipInset}>
		{#each items as item (getItemValue(item))}
			<span class="px-5 py-2 rounded-full text-sm font-medium whitespace-nowrap text-zinc-950">
				{getItemLabel(item)}
			</span>
		{/each}
	</div>
</div>