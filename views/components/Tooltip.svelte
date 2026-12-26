<script>
	import { onMount, tick } from "svelte";
	import { fade } from "svelte/transition";

	let text = $state("");
	let pos = $state({ x: 0, y: 0 });
	let ready = $state(false);
	let tipEl = $state(null);
	let activeEl = null;
	let timer = null;

	function restoreTitle(el) {
		if (!el) return;
		if (el.dataset?.savedTitle !== undefined) {
			el.setAttribute("title", el.dataset.savedTitle);
			delete el.dataset.savedTitle;
		}
	}

	function stashTitle(el) {
		if (!el || !el.hasAttribute("title")) return;
		el.dataset.savedTitle = el.getAttribute("title") || "";
		el.removeAttribute("title");
	}

	function findTruncated(target) {
		let el = target instanceof Element ? target : target?.parentElement;
		while (el && el !== document.body && el !== document.documentElement) {
			if (el.matches("input, textarea, select, [contenteditable='true'], [data-tab]")) return null;
			const tag = el.tagName;
			if (tag !== "SVG" && tag !== "PATH") {
				const style = getComputedStyle(el);
				const clipX =
					(style.textOverflow === "ellipsis" || style.overflowX === "hidden" || style.overflowX === "clip") &&
					style.whiteSpace === "nowrap" &&
					el.scrollWidth > el.clientWidth + 1;
				const clampY =
					style.webkitLineClamp &&
					style.webkitLineClamp !== "none" &&
					el.scrollHeight > el.clientHeight + 1;
				if (clipX || clampY) {
					const raw = el.getAttribute("title") || el.dataset?.savedTitle || el.textContent || "";
					const value = raw.replace(/\s+/g, " ").trim();
					if (value) return { el, value };
				}
			}
			el = el.parentElement;
		}
		return null;
	}

	async function place(el) {
		ready = false;
		await tick();
		if (!tipEl || !activeEl) return;
		const pad = 8;
		const gap = 8;
		const rect = el.getBoundingClientRect();
		const tip = tipEl.getBoundingClientRect();
		const x = Math.max(pad, Math.min(rect.left + rect.width / 2 - tip.width / 2, window.innerWidth - tip.width - pad));
		const above = rect.top - tip.height - gap;
		const y = above >= pad ? above : Math.min(window.innerHeight - tip.height - pad, rect.bottom + gap);
		pos = { x, y };
		ready = true;
	}

	function hide() {
		clearTimeout(timer);
		timer = null;
		restoreTitle(activeEl);
		activeEl = null;
		ready = false;
		text = "";
	}

	function show(el, value) {
		if (activeEl && activeEl !== el) restoreTitle(activeEl);
		activeEl = el;
		stashTitle(el);
		text = value;
		place(el);
	}

	function onOver(e) {
		if (e.pointerType === "touch") return;
		const hit = findTruncated(e.target);
		if (!hit) {
			hide();
			return;
		}
		if (hit.el === activeEl) return;
		stashTitle(hit.el);
		clearTimeout(timer);
		if (text) {
			show(hit.el, hit.value);
		} else {
			if (activeEl && activeEl !== hit.el) restoreTitle(activeEl);
			activeEl = hit.el;
			timer = setTimeout(() => {
				if (activeEl === hit.el) show(hit.el, hit.value);
			}, 260);
		}
	}

	function onOut(e) {
		if (!activeEl) return;
		const next = e.relatedTarget;
		if (next instanceof Node && activeEl.contains(next)) return;
		hide();
	}

	function onKey(e) {
		if (e.key === "Escape") hide();
	}

	onMount(() => {
		document.addEventListener("pointerover", onOver, true);
		document.addEventListener("pointerout", onOut, true);
		document.addEventListener("pointerdown", hide, true);
		document.addEventListener("scroll", hide, true);
		document.addEventListener("keydown", onKey, true);
		window.addEventListener("blur", hide);
		window.addEventListener("resize", hide);
		return () => {
			hide();
			document.removeEventListener("pointerover", onOver, true);
			document.removeEventListener("pointerout", onOut, true);
			document.removeEventListener("pointerdown", hide, true);
			document.removeEventListener("scroll", hide, true);
			document.removeEventListener("keydown", onKey, true);
			window.removeEventListener("blur", hide);
			window.removeEventListener("resize", hide);
		};
	});
</script>

{#if text}
	<div
		bind:this={tipEl}
		role="tooltip"
		transition:fade={{ duration: 100 }}
		style:left={`${pos.x}px`}
		style:top={`${pos.y}px`}
		style:visibility={ready ? "visible" : "hidden"}
		class="fixed z-150 max-w-[min(32rem,calc(100vw-1rem))] px-3 py-1.5 rounded-xl bg-black/85 backdrop-blur-xl border border-white/10 shadow-2xl text-xs text-zinc-100 leading-relaxed wrap-anywhere pointer-events-none select-none">
		{text}
	</div>
{/if}
