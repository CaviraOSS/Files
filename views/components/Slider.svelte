<script>
	import icons from "#lib/icons";
	import Button from "./Button.svelte";
	let { defaultValue = 0, title = "", min = 0, max = 100, step = 1, class: cls = "", value = $bindable(0) } = $props();

	let trackEl = $state(null);
	let dragging = $state(false);
	let draft = $state(String(value));
	let editing = $state(false);

	const dec = (String(step).split(".")[1] || "").length;
	const clamp = (v) => Math.min(max, Math.max(min, Number((Math.round((Number(v) - min) / step) * step + min).toFixed(dec))));
	const pct = $derived(max === min ? 0 : Math.min(100, Math.max(0, ((value - min) / (max - min)) * 100)));

	$effect(() => {
		if (!editing) draft = String(value);
	});

	function setFromX(clientX) {
		if (!trackEl) return;
		const { left, width } = trackEl.getBoundingClientRect();
		value = clamp(min + Math.min(1, Math.max(0, (clientX - left) / width)) * (max - min));
	}

	function commitDraft() {
		editing = false;
		const n = Number(draft);
		value = Number.isFinite(n) && draft.trim() !== "" ? clamp(n) : clamp(value);
		draft = String(value);
	}

	function onDown(e) {
		if (e.button !== 0 && e.pointerType === "mouse") return;
		dragging = true;
		trackEl?.setPointerCapture(e.pointerId);
		setFromX(e.clientX);
	}

	function onUp(e) {
		if (!dragging) return;
		dragging = false;
		if (trackEl?.hasPointerCapture(e.pointerId)) trackEl.releasePointerCapture(e.pointerId);
	}
</script>

<div class="relative flex items-center overflow-hidden rounded-full p-1 pl-1 pr-3 bg-white/5 border border-white/5 shadow-xl select-none w-full {cls}">
	<Button variant="raw" size="none" onclick={() => (value = defaultValue)} class="hover:bg-white/10 rounded-full p-1.5 shadow duration-150 transition-all cursor-pointer {value === defaultValue ? "opacity-50 cursor-not-allowed" : ""}">
		{@html icons.get("rotateLeft", "size-5")}
	</Button>
	<div
		bind:this={trackEl}
		onpointerdown={onDown}
		onpointermove={(e) => dragging && setFromX(e.clientX)}
		onpointerup={onUp}
		onpointercancel={onUp}
		role="slider"
		tabindex="-1"
		aria-valuemin={min}
		aria-valuemax={max}
		aria-valuenow={value}
		class="group relative h-2.5 px-1.5 flex items-center cursor-pointer touch-none w-full">
		<div class="w-full h-1 rounded-full bg-white/10 flex items-center gap-1">
			<div class="h-full bg-white/40 rounded-l-full" style:width="max(0px, calc({pct}% - 6px))"></div>
			<div class="h-full rounded-full bg-white shrink-0 transition-[width] duration-100 scale-150" style:width="{dragging ? 8 : 12}px"></div>
			<div class="h-full flex-1 bg-white/10 rounded-r-full"></div>
		</div>
	</div>
	<input
		type="text"
		inputmode="numeric"
		bind:value={draft}
		onfocus={(e) => ((editing = true), e.currentTarget.select())}
		onblur={commitDraft}
		onkeydown={(e) => {
			if (e.key === "Enter") commitDraft(), e.currentTarget.blur();
			if (e.key === "Escape") (editing = false), (draft = String(value)), e.currentTarget.blur();
		}}
		aria-label={title}
		class="max-w-10 w-full text-right bg-transparent outline-none tabular-nums {editing ? '' : 'select-none'}" />
</div>
