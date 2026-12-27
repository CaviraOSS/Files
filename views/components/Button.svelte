<script>
	import icons from "#lib/icons";

	let {
		variant = "default",
		size = "sm",
		active = false,
		icon = "",
		iconClass = "size-4",
		type = "button",
		disabled = false,
		ref = $bindable(),
		class: cls = "",
		children,
		...rest
	} = $props();

	const BASE = "transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed";

	const VARIANTS = {
		default: "rounded-lg bg-white/5 hover:bg-white/10 text-zinc-300 hover:text-white",
		primary: "rounded-lg bg-white/15 hover:bg-white/20 text-white font-medium",
		ghost: "rounded-lg text-zinc-400 hover:text-white hover:bg-white/10",
		danger: "rounded-full bg-red-500/15 hover:bg-red-500/25 text-red-300 hover:text-red-200",
		"danger-ghost": "rounded-lg text-red-400/90 hover:bg-red-500/15 hover:text-red-300",
		pill: "rounded-full bg-white/5 hover:bg-white/10 text-zinc-300 hover:text-white inline-flex items-center justify-center gap-1.5",
		"pill-primary": "rounded-full bg-white/15 hover:bg-white/20 text-white font-medium inline-flex items-center justify-center gap-1.5",
		nav: "flex items-center gap-3.5 min-w-0",
		icon: "rounded-full bg-white/5 border border-white/5 hover:bg-white/10 text-zinc-300 hover:text-white flex items-center justify-center shrink-0",
		"icon-ghost": "rounded-lg text-zinc-300 hover:bg-white/10 flex items-center justify-center shrink-0",
		menu: "w-full text-left flex items-center gap-2.5 text-zinc-300 hover:bg-white/10 hover:text-white rounded-lg",
		raw: "",
	};

	const SIZES = {
		none: "",
		xs: "px-2.5 py-1 text-xs",
		sm: "px-3 py-1.5 text-xs",
		md: "px-4 py-2 text-xs",
		"icon-xs": "size-6 inline-flex items-center justify-center shrink-0",
		"icon-sm": "size-7 inline-flex items-center justify-center shrink-0",
		icon: "size-8 inline-flex items-center justify-center shrink-0",
		"icon-lg": "size-9 inline-flex items-center justify-center shrink-0",
	};

	const variantCls = $derived.by(() => {
		if (variant === "nav") {
			return `${VARIANTS.nav} ${
				active
					? "bg-zinc-900 rounded-full text-white"
					: "bg-white/3 rounded-sm first:rounded-t-xl last:rounded-b-xl hover:bg-zinc-900 text-zinc-300"
			}`;
		}
		if (active && (variant === "default" || variant === "ghost" || variant === "icon" || variant === "icon-ghost" || variant === "pill")) {
			return `${VARIANTS[variant].replace(/bg-white\/5|hover:bg-white\/10|text-zinc-300|text-zinc-400/g, "")} bg-white/15 text-white`;
		}
		return VARIANTS[variant] ?? VARIANTS.default;
	});

	const sizeCls = $derived(variant === "raw" && size === "sm" ? "" : SIZES[size] ?? "");
	const showBase = $derived(variant !== "raw");
</script>

<button
	bind:this={ref}
	{type}
	{disabled}
	{...rest}
	class="{showBase ? BASE : ''} {variantCls} {sizeCls} {cls}">
	{#if icon}
		<span class="shrink-0 flex items-center justify-center">{@html icons.get(icon, iconClass)}</span>
	{/if}
	{@render children?.()}
</button>
