<script>
	import { fly } from "svelte/transition";
	import icons from "#lib/icons/index.js";
	import Button from "#lib/components/Button.svelte";

	let {
		label = "",
		icon = "",
		title = "",
		menuTitle = "",
		disabled = false,
		items = [],
		menuWidth = "w-44",
		open = $bindable(false),
		onclick = () => {},
		class: cls = "",
	} = $props();

	let rootEl = $state(null);

	$effect(() => {
		if (!open) return;
		const onDown = (e) => {
			if (!rootEl?.contains(e.target)) open = false;
		};
		const onKey = (e) => {
			if (e.key === "Escape") open = false;
		};
		document.addEventListener("pointerdown", onDown);
		document.addEventListener("keydown", onKey);
		return () => {
			document.removeEventListener("pointerdown", onDown);
			document.removeEventListener("keydown", onKey);
		};
	});
</script>

<div bind:this={rootEl} class="relative flex items-center gap-0.5 shrink-0 {cls}">
	<Button
		variant="raw"
		size="none"
		{disabled}
		{title}
		onclick={() => onclick()}
		class="h-8 pl-3 pr-2.5 rounded-l-[16px] rounded-r-[2px] bg-white/10 hover:bg-white/15 text-zinc-100 inline-flex items-center gap-1.5 font-medium transition-colors duration-200 ease-out cursor-pointer disabled:opacity-35 disabled:pointer-events-none">
		{#if icon}
			{@html icons.get(icon, "size-3.5")}
		{/if}
		<span>{label}</span>
	</Button>
	<Button
		variant="raw"
		size="none"
		{disabled}
		title={menuTitle}
		aria-expanded={open}
		onclick={() => (open = !open)}
		class="h-8 px-2 bg-white/10 hover:bg-white/15 text-zinc-200 inline-flex items-center justify-center transition-[background-color,color,border-radius] duration-200 ease-out cursor-pointer disabled:opacity-35 disabled:pointer-events-none {open ? 'rounded-[16px]' : 'rounded-r-[16px] rounded-l-[2px]'}">
		{@html icons.get("chevronRight", `size-3.5 transition-transform duration-200 ease-out ${open ? "-rotate-90" : "rotate-90"}`)}
	</Button>

	{#if open}
		<div
			transition:fly={{ y: -4, duration: 150 }}
			class="absolute left-0 top-full mt-1 {menuWidth} rounded-xl p-1.5 bg-zinc-950/95 backdrop-blur-xl border border-white/10 shadow-2xl shadow-black z-40 flex flex-col gap-0.5">
			{#each items as item}
				<Button
					variant="menu"
					size="none"
					disabled={item.disabled}
					onclick={() => {
						open = false;
						item.onclick?.();
					}}
					class="px-2.5 py-1.5 text-xs">
					{#if item.icon}
						<span class="shrink-0 text-zinc-400">{@html icons.get(item.icon, "size-3.5")}</span>
					{/if}
					<span class="truncate">{item.label}</span>
				</Button>
			{/each}
		</div>
	{/if}
</div>
