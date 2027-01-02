<script>
	import icons from "#lib/icons/index.js";
	import Button from "./Button.svelte";
	import { fly } from "svelte/transition";

	let {
		class: classes = "",
		innerClass = "",
		containerClass = "",
		searchable = false,
		searchPlaceholder = "Search...",
		placeholder = "Select...",
		options = [],
		selected = $bindable(""),
		footerLabel = "",
		onSelect = () => {},
		onFooterClick = () => {},
	} = $props();

	let isOpen = $state(false);
	let searchQuery = $state("");
	let buttonRef = $state();
	let searchInputRef = $state();

	function getOptionLabel(opt) {
		if (typeof opt === "object" && opt !== null) return opt.label || opt.name || opt.value;
		return String(opt);
	}

	function getOptionValue(opt) {
		if (typeof opt === "object" && opt !== null) return opt.value ?? opt.id ?? opt;
		return opt;
	}

	let selectedLabel = $derived.by(() => {
		const match = options.find((opt) => getOptionValue(opt) === selected);
		return match ? getOptionLabel(match) : "";
	});

	let filteredOptions = $derived.by(() => {
		if (!searchable || !searchQuery.trim()) return options;
		const q = searchQuery.toLowerCase().trim();
		return options.filter((opt) => String(getOptionLabel(opt)).toLowerCase().includes(q));
	});

	function portal(node) {
		document.body.appendChild(node);
		return {
			destroy() {
				node.remove();
			},
		};
	}

	function positionMenu(node) {
		function update() {
			if (!buttonRef) return;
			const rect = buttonRef.getBoundingClientRect();
			const pad = 8;
			const gap = 6;
			const minW = Math.max(Math.round(rect.width), 96);
			node.style.minWidth = `${minW}px`;
			node.style.maxWidth = `${Math.max(160, window.innerWidth - pad * 2)}px`;

			const menuRect = node.getBoundingClientRect();
			const spaceBelow = window.innerHeight - rect.bottom - pad - gap;
			const spaceAbove = rect.top - pad - gap;

			let top;
			let maxH;
			if (spaceBelow < Math.min(menuRect.height, 260) && spaceAbove > spaceBelow) {
				maxH = Math.max(120, Math.min(288, spaceAbove));
				const actualH = Math.min(menuRect.height, maxH);
				top = Math.max(pad, rect.top - gap - actualH);
			} else {
				maxH = Math.max(120, Math.min(288, spaceBelow));
				top = Math.min(window.innerHeight - pad - 40, rect.bottom + gap);
			}

			let left = rect.left;
			const w = Math.max(menuRect.width, minW);
			if (left + w > window.innerWidth - pad) {
				left = rect.right - w;
			}
			left = Math.max(pad, Math.min(left, window.innerWidth - pad - w));

			node.style.left = `${Math.round(left)}px`;
			node.style.top = `${Math.round(top)}px`;
			node.style.maxHeight = `${Math.round(maxH)}px`;
		}

		const onKey = (e) => {
			if (e.key === "Escape") {
				e.stopPropagation();
				isOpen = false;
				searchQuery = "";
			}
		};

		requestAnimationFrame(update);
		if (searchable && searchInputRef) setTimeout(() => searchInputRef?.focus(), 40);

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

	function handleSelect(e, option) {
		e.stopPropagation();
		const val = getOptionValue(option);
		selected = val;
		isOpen = false;
		searchQuery = "";
		onSelect(val, option);
	}
</script>

<div class="relative inline-flex items-center w-full {classes}">
	<Button
		variant="default"
		size="none"
		bind:ref={buttonRef}
		onclick={(e) => {
			e.stopPropagation();
			isOpen = !isOpen;
			if (!isOpen) searchQuery = "";
		}}
		class="w-full flex items-center justify-between gap-2 border border-white/10 text-zinc-200 px-3 py-1.5 rounded-lg text-xs {innerClass}">
		<span class="truncate">
			{#if selectedLabel}
				{selectedLabel}
			{:else}
				<span class="text-zinc-500">{placeholder}</span>
			{/if}
		</span>
		{@html icons.get("chevronRight", "size-3.5 text-zinc-500 rotate-90 transition-transform duration-150 shrink-0 " + (isOpen ? "-rotate-90 text-white" : ""))}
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
				searchQuery = "";
			}}></div>
		<div
			use:portal
			use:positionMenu
			transition:fly={{ y: 4, duration: 120 }}
			class="fixed bg-zinc-950/95 backdrop-blur-xl border border-white/10 rounded-xl shadow-2xl z-[195] p-1.5 flex flex-col text-xs select-none {containerClass}">
			{#if searchable}
				<div class="p-1 pb-1.5 border-b border-white/10 shrink-0">
					<input
						type="text"
						bind:this={searchInputRef}
						bind:value={searchQuery}
						placeholder={searchPlaceholder}
						class="w-full bg-white/5 border border-white/10 rounded-lg px-2.5 py-1 text-xs text-zinc-100 placeholder-zinc-500 focus:outline-none focus:border-white/25"
						onclick={(e) => e.stopPropagation()} />
				</div>
			{/if}

			<div class="overflow-y-auto space-y-0.5 {searchable ? 'mt-1' : ''}">
				{#if filteredOptions.length === 0}
					<div class="px-3 py-2 text-zinc-500 text-center">No matches found</div>
				{/if}
				{#each filteredOptions as option}
					{@const optVal = getOptionValue(option)}
					{@const optLabel = getOptionLabel(option)}
					{@const isSelected = selected === optVal}
					<Button
						variant="raw"
						size="none"
						onclick={(e) => handleSelect(e, option)}
						class="w-full text-left px-2.5 py-1.5 rounded-lg transition-colors flex items-center justify-between gap-2 cursor-pointer {isSelected
							? 'bg-white/15 text-white font-medium'
							: 'text-zinc-300 hover:bg-white/10 hover:text-white'}">
						<span class="truncate">{optLabel}</span>
						{#if isSelected}
							{@html icons.get("check", "size-3.5 text-white shrink-0")}
						{/if}
					</Button>
				{/each}
			</div>

			{#if footerLabel}
				<div class="mt-1 pt-1 border-t border-white/10 shrink-0">
					<Button
						variant="ghost"
						size="none"
						onclick={(e) => {
							e.stopPropagation();
							isOpen = false;
							searchQuery = "";
							onFooterClick();
						}}
						class="w-full text-left px-2.5 py-1.5 rounded-lg text-zinc-300 flex items-center gap-2">
						{@html icons.get("plus", "size-3.5 text-zinc-400 shrink-0")}
						<span class="truncate">{footerLabel}</span>
					</Button>
				</div>
			{/if}
		</div>
	{/if}
</div>
