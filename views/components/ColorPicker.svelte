<script>
	import { tick } from "svelte";
	import Button from "./Button.svelte";
	import icons from "#lib/icons";
	import { parseColor, rgbaToHex, hsvToRgb, rgbToHsv } from "#lib/utils/theme.js";

	let {
		value = $bindable("#000000"),
		defaultValue = "",
		label = "Color",
		onchange = () => {},
	} = $props();

	let open = $state(false);
	let triggerEl = $state(null);
	let panelEl = $state(null);
	let svEl = $state(null);
	let hueEl = $state(null);
	let alphaEl = $state(null);
	let pos = $state({ left: 12, top: 12 });
	let draft = $state(value);

	let h = $state(0);
	let s = $state(0);
	let v = $state(0);
	let a = $state(1);

	const checker = "repeating-conic-gradient(rgba(255,255,255,0.18) 0% 25%, rgba(255,255,255,0.04) 0% 50%) 50% / 10px 10px";

	const rgbNow = $derived(hsvToRgb(h, s, v));
	const solidHex = $derived(rgbaToHex(rgbNow.r, rgbNow.g, rgbNow.b, 1));
	const outHex = $derived(a <= 0.001 ? "transparent" : rgbaToHex(rgbNow.r, rgbNow.g, rgbNow.b, a));
	const alphaPct = $derived(Math.round(a * 100));

	function syncFromValue(raw) {
		const parsed = parseColor(raw);
		const hsv = rgbToHsv(parsed.r, parsed.g, parsed.b);
		h = hsv.h;
		s = hsv.s;
		v = hsv.v;
		a = parsed.a;
		draft = raw === "transparent" || parsed.a === 0 ? "transparent" : rgbaToHex(parsed.r, parsed.g, parsed.b, parsed.a);
	}

	function emit() {
		const next = a <= 0.001 ? "transparent" : rgbaToHex(rgbNow.r, rgbNow.g, rgbNow.b, a);
		value = next;
		draft = next;
		onchange(next);
	}

	function place() {
		if (!triggerEl || !panelEl) return;
		const tr = triggerEl.getBoundingClientRect();
		const pr = panelEl.getBoundingClientRect();
		const gap = 8;
		const pad = 12;
		let left = tr.right - pr.width;
		if (left < pad) left = tr.left;
		left = Math.min(Math.max(pad, left), window.innerWidth - pr.width - pad);
		let top = tr.bottom + gap;
		if (top + pr.height > window.innerHeight - pad) {
			const above = tr.top - pr.height - gap;
			top = above >= pad ? above : Math.max(pad, window.innerHeight - pr.height - pad);
		}
		pos = { left: Math.round(left), top: Math.round(top) };
	}

	async function toggle() {
		if (open) {
			open = false;
			return;
		}
		syncFromValue(value);
		open = true;
		await tick();
		place();
	}

	function bindDrag(el, apply) {
		function move(e) {
			if (!el) return;
			const rect = el.getBoundingClientRect();
			const x = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
			const y = Math.min(1, Math.max(0, (e.clientY - rect.top) / rect.height));
			apply(x, y);
			emit();
		}
		return (e) => {
			if (e.button !== 0 && e.pointerType === "mouse") return;
			e.preventDefault();
			el.setPointerCapture(e.pointerId);
			move(e);
			const onMove = (ev) => move(ev);
			const onUp = () => {
				if (el?.hasPointerCapture(e.pointerId)) el.releasePointerCapture(e.pointerId);
				window.removeEventListener("pointermove", onMove);
				window.removeEventListener("pointerup", onUp);
				window.removeEventListener("pointercancel", onUp);
			};
			window.addEventListener("pointermove", onMove);
			window.addEventListener("pointerup", onUp);
			window.addEventListener("pointercancel", onUp);
		};
	}

	function commitDraft() {
		const raw = String(draft || "").trim().toLowerCase();
		if (raw === "transparent") {
			a = 0;
			emit();
			return;
		}
		const parsed = parseColor(raw, null);
		if (!parsed) {
			draft = outHex;
			return;
		}
		const hsv = rgbToHsv(parsed.r, parsed.g, parsed.b);
		h = hsv.h;
		s = hsv.s;
		v = hsv.v;
		a = parsed.a;
		emit();
	}

	function setTransparent() {
		a = 0;
		emit();
	}

	function resetColor() {
		if (!defaultValue) return;
		syncFromValue(defaultValue);
		emit();
	}

	$effect(() => {
		if (!open) return;
		const onDown = (e) => {
			if (!panelEl?.contains(e.target) && !triggerEl?.contains(e.target)) open = false;
		};
		const onKey = (e) => {
			if (e.key === "Escape") {
				e.stopPropagation();
				open = false;
			}
		};
		const onMove = () => place();
		document.addEventListener("pointerdown", onDown);
		document.addEventListener("keydown", onKey, true);
		window.addEventListener("resize", onMove);
		window.addEventListener("scroll", onMove, true);
		return () => {
			document.removeEventListener("pointerdown", onDown);
			document.removeEventListener("keydown", onKey, true);
			window.removeEventListener("resize", onMove);
			window.removeEventListener("scroll", onMove, true);
		};
	});
</script>

<Button
	variant="default"
	size="none"
	bind:ref={triggerEl}
	onclick={toggle}
	aria-label={`Choose ${label}`}
	aria-expanded={open}
	class="px-2 py-1.5 flex items-center gap-2 shrink-0">
	<span class="size-5 rounded-md border border-white/15 shrink-0 relative overflow-hidden" style:background={checker}>
		<span class="absolute inset-0" style:background-color={value === "transparent" ? "transparent" : value}></span>
	</span>
	<span class="text-xs text-zinc-200 tabular-nums min-w-[4.5rem] text-left">
		{value === "transparent" ? "Transparent" : value.toUpperCase()}
	</span>
</Button>

{#if open}
	<div
		bind:this={panelEl}
		role="dialog"
		aria-label={`${label} picker`}
		style:left={`${pos.left}px`}
		style:top={`${pos.top}px`}
		class="fixed z-160 w-68 rounded-2xl bg-black/80 backdrop-blur-xl border border-white/10 shadow-2xl p-3 flex flex-col gap-3 select-none">
		<div class="flex items-center justify-between gap-2">
			<div class="flex items-center gap-2 min-w-0">
				<span class="size-5 rounded-md border border-white/15 shrink-0 relative overflow-hidden" style:background={checker}>
					<span class="absolute inset-0" style:background-color={outHex === "transparent" ? "transparent" : outHex}></span>
				</span>
				<span class="text-xs font-medium text-zinc-100 truncate">{label}</span>
			</div>
			<Button variant="icon" size="icon-sm" aria-label="Close" onclick={() => (open = false)}>
				{@html icons.get("x", "size-3.5")}
			</Button>
		</div>

		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			bind:this={svEl}
			onpointerdown={(e) => bindDrag(svEl, (x, y) => { s = x; v = 1 - y; })(e)}
			style:background-color={`hsl(${h} 100% 50%)`}
			class="relative w-full h-36 rounded-xl overflow-hidden cursor-crosshair touch-none border border-white/10">
			<div class="absolute inset-0 bg-gradient-to-r from-white to-transparent"></div>
			<div class="absolute inset-0 bg-gradient-to-t from-black to-transparent"></div>
			<div
				style:left={`${s * 100}%`}
				style:top={`${(1 - v) * 100}%`}
				class="absolute size-4 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white shadow-lg pointer-events-none"></div>
		</div>

		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			bind:this={hueEl}
			onpointerdown={(e) => bindDrag(hueEl, (x) => { h = Math.round(x * 360); })(e)}
			style:background="linear-gradient(to right, #f00, #ff0, #0f0, #0ff, #00f, #f0f, #f00)"
			class="relative w-full h-3 rounded-full cursor-pointer touch-none border border-white/10">
			<div
				style:left={`${(h / 360) * 100}%`}
				class="absolute top-1/2 size-4 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white border border-black/40 shadow pointer-events-none"></div>
		</div>

		<div class="flex flex-col gap-1">
			<div class="flex items-center justify-between text-xs text-zinc-400 tabular-nums">
				<span>Opacity</span>
				<span>{alphaPct}%</span>
			</div>
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div
				bind:this={alphaEl}
				onpointerdown={(e) => bindDrag(alphaEl, (x) => { a = Number(x.toFixed(2)); })(e)}
				style:background={checker}
				class="relative w-full h-3 rounded-full cursor-pointer touch-none overflow-hidden border border-white/10">
				<div class="absolute inset-0" style:background={`linear-gradient(to right, transparent, ${solidHex})`}></div>
				<div
					style:left={`${a * 100}%`}
					class="absolute top-1/2 size-4 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white border border-black/40 shadow pointer-events-none"></div>
			</div>
		</div>

		<div class="flex items-center gap-1.5">
			<input
				type="text"
				bind:value={draft}
				spellcheck="false"
				aria-label="Color value"
				onblur={commitDraft}
				onkeydown={(e) => e.key === "Enter" && commitDraft()}
				class="min-w-0 grow px-2.5 py-1.5 rounded-lg bg-white/5 text-xs text-zinc-100 tabular-nums focus:outline-none focus:bg-white/10" />
			<Button variant="default" size="xs" onclick={setTransparent} class="shrink-0">Clear</Button>
			{#if defaultValue && value !== defaultValue}
				<Button variant="default" size="none" title="Reset color" onclick={resetColor} class="p-1.5 shrink-0">
					{@html icons.get("rotateLeft", "size-3.5")}
				</Button>
			{/if}
		</div>
	</div>
{/if}
