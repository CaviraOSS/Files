<script>
	import { fly } from "svelte/transition";
	import icons from "#lib/icons";
	import Button from "./Button.svelte";

	let {
		value = $bindable(""),
		placeholder = "Select date",
		class: cls = "",
		onChange = () => {},
	} = $props();

	let isOpen = $state(false);
	let buttonRef = $state();

	const MONTHS = [
		"January", "February", "March", "April", "May", "June",
		"July", "August", "September", "October", "November", "December",
	];
	const MONTHS_SHORT = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
	const WEEKDAYS = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

	const now = new Date();
	const todayIso = toIso(now.getFullYear(), now.getMonth(), now.getDate());

	let viewYear = $state(now.getFullYear());
	let viewMonth = $state(now.getMonth());

	function toIso(y, m, d) {
		return `${y}-${String(m + 1).padStart(2, "0")}-${String(d).padStart(2, "0")}`;
	}

	function parseIso(iso) {
		const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(iso || "").trim());
		if (!m) return null;
		const y = Number(m[1]);
		const mo = Number(m[2]) - 1;
		const d = Number(m[3]);
		if (mo < 0 || mo > 11 || d < 1 || d > 31) return null;
		return { y, m: mo, d };
	}

	const displayLabel = $derived.by(() => {
		const p = parseIso(value);
		if (!p) return "";
		return `${MONTHS_SHORT[p.m]} ${p.d}, ${p.y}`;
	});

	const cells = $derived.by(() => {
		const firstDow = new Date(viewYear, viewMonth, 1).getDay();
		const daysInMonth = new Date(viewYear, viewMonth + 1, 0).getDate();
		const prevDays = new Date(viewYear, viewMonth, 0).getDate();
		const out = [];
		for (let i = firstDow - 1; i >= 0; i--) {
			const d = prevDays - i;
			const pm = viewMonth === 0 ? 11 : viewMonth - 1;
			const py = viewMonth === 0 ? viewYear - 1 : viewYear;
			out.push({ iso: toIso(py, pm, d), day: d, current: false });
		}
		for (let d = 1; d <= daysInMonth; d++) {
			out.push({ iso: toIso(viewYear, viewMonth, d), day: d, current: true });
		}
		let nextDay = 1;
		while (out.length < 42) {
			const nm = viewMonth === 11 ? 0 : viewMonth + 1;
			const ny = viewMonth === 11 ? viewYear + 1 : viewYear;
			out.push({ iso: toIso(ny, nm, nextDay), day: nextDay, current: false });
			nextDay += 1;
		}
		return out;
	});

	function openPicker(e) {
		e.stopPropagation();
		if (!isOpen) {
			const p = parseIso(value);
			viewYear = p ? p.y : now.getFullYear();
			viewMonth = p ? p.m : now.getMonth();
		}
		isOpen = !isOpen;
	}

	function stepMonth(delta) {
		const next = new Date(viewYear, viewMonth + delta, 1);
		viewYear = next.getFullYear();
		viewMonth = next.getMonth();
	}

	function pick(iso) {
		value = iso;
		isOpen = false;
		onChange(iso);
	}

	function portal(node) {
		document.body.appendChild(node);
		return {
			destroy() {
				node.remove();
			},
		};
	}

	function positionPopover(node) {
		function update() {
			if (!buttonRef) return;
			const rect = buttonRef.getBoundingClientRect();
			const pop = node.getBoundingClientRect();
			const pad = 8;
			const gap = 6;
			const spaceBelow = window.innerHeight - rect.bottom - pad - gap;
			const spaceAbove = rect.top - pad - gap;

			let top;
			if (spaceBelow < pop.height && spaceAbove > spaceBelow) {
				top = Math.max(pad, rect.top - gap - pop.height);
			} else {
				top = Math.max(pad, Math.min(window.innerHeight - pad - pop.height, rect.bottom + gap));
			}

			let left = rect.left;
			if (left + pop.width > window.innerWidth - pad) {
				left = rect.right - pop.width;
			}
			left = Math.max(pad, left);

			node.style.top = `${Math.round(top)}px`;
			node.style.left = `${Math.round(left)}px`;
		}

		const onKey = (e) => {
			if (e.key === "Escape") {
				e.stopPropagation();
				isOpen = false;
			}
		};

		requestAnimationFrame(update);
		window.addEventListener("scroll", update, true);
		window.addEventListener("resize", update);
		window.addEventListener("keydown", onKey, true);

		return {
			destroy() {
				window.removeEventListener("scroll", update, true);
				window.removeEventListener("resize", update);
				window.removeEventListener("keydown", onKey, true);
			},
		};
	}
</script>

<div class="relative w-full {cls}">
	<Button
		variant="default"
		size="none"
		bind:ref={buttonRef}
		onclick={openPicker}
		class="w-full flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-white/5 border border-white/10 hover:bg-white/10 text-xs text-zinc-100">
		<span class="truncate tabular-nums {displayLabel ? 'text-zinc-100' : 'text-zinc-500'}">
			{displayLabel || placeholder}
		</span>
		<span class="text-zinc-400 shrink-0">{@html icons.get("calendar", "size-3.5")}</span>
	</Button>

	{#if isOpen}
		<!-- svelte-ignore a11y_click_events_have_key_events -->
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			use:portal
			class="fixed inset-0 z-[190]"
			onclick={(e) => {
				e.stopPropagation();
				isOpen = false;
			}}></div>

		<div
			use:portal
			use:positionPopover
			transition:fly={{ y: 4, duration: 120 }}
			class="fixed z-[195] w-[16.5rem] rounded-2xl bg-zinc-950/95 backdrop-blur-xl border border-white/10 shadow-2xl p-3 text-xs select-none flex flex-col gap-2.5">
			<div class="flex items-center justify-between gap-1">
				<Button variant="icon-ghost" size="icon-xs" aria-label="Previous month" onclick={() => stepMonth(-1)}>
					{@html icons.get("chevronLeft", "size-3.5")}
				</Button>
				<div class="flex items-center gap-1 text-xs font-medium text-zinc-100">
					<span>{MONTHS[viewMonth]}</span>
					<span class="text-zinc-400 tabular-nums">{viewYear}</span>
				</div>
				<Button variant="icon-ghost" size="icon-xs" aria-label="Next month" onclick={() => stepMonth(1)}>
					{@html icons.get("chevronRight", "size-3.5")}
				</Button>
			</div>

			<div class="grid grid-cols-7 gap-0.5 text-center text-[10px] font-medium text-zinc-500">
				{#each WEEKDAYS as wd (wd)}
					<span class="py-1">{wd}</span>
				{/each}
			</div>

			<div class="grid grid-cols-7 gap-0.5">
				{#each cells as c (c.iso)}
					{@const isSel = value === c.iso}
					{@const isToday = todayIso === c.iso}
					<Button
						variant="raw"
						size="none"
						onclick={() => pick(c.iso)}
						class="h-8 rounded-lg text-[11px] tabular-nums flex items-center justify-center cursor-pointer transition-colors {isSel
							? 'bg-white/20 text-white font-semibold'
							: isToday
								? 'ring-1 ring-white/25 text-zinc-100 hover:bg-white/10'
								: c.current
									? 'text-zinc-200 hover:bg-white/10 hover:text-white'
									: 'text-zinc-600 hover:bg-white/5 hover:text-zinc-400'}">
						{c.day}
					</Button>
				{/each}
			</div>

			<div class="pt-2 border-t border-white/5 flex items-center justify-between gap-2">
				<Button variant="pill" size="xs" class="border border-white/10" onclick={() => pick(todayIso)}>Today</Button>
				<Button variant="ghost" size="xs" onclick={() => pick("")}>Clear</Button>
			</div>
		</div>
	{/if}
</div>
