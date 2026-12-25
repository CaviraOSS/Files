<script>
	import icons from "#lib/icons";
	import Button from "./Button.svelte";

	let {
		open = $bindable(true),
		mode = "modal",
		title = "",
		subtitle = "",
		eyebrow = "",
		icon = "",
		iconClass = "text-zinc-300",
		iconWrapClass = "bg-white/5 border-white/5",
		badge = "",
		badgeClass = "bg-white/5 text-zinc-300",
		size = "md",
		z = "z-120",
		positioned = "fixed",
		closeOnBackdrop = true,
		closeOnEsc = true,
		showClose = true,
		showHeader = true,
		ariaLabel = "",
		class: cls = "",
		backdropClass = "",
		headerClass = "",
		bodyClass = "",
		footerClass = "",
		panelEl = $bindable(null),
		onClose = () => {},
		header,
		headerActions,
		children,
		footer,
	} = $props();

	const SIZE_CLS = {
		sm: "w-full max-w-sm",
		md: "w-full max-w-md",
		lg: "w-full max-w-2xl",
		xl: "w-full max-w-3xl",
		full: "w-full h-full max-w-none max-h-none rounded-none border-0",
	};

	const isPopup = $derived(mode === "popup");
	const btnSize = $derived(isPopup ? "size-7" : "size-9");
	const iconBtnSize = $derived(isPopup ? "size-3.5" : "size-4");
	const panelSize = $derived(isPopup ? "" : SIZE_CLS[size] || SIZE_CLS.md);
	const hasHeader = $derived(showHeader && (header || title || eyebrow || subtitle || icon || headerActions || showClose));

	function close() {
		open = false;
		onClose();
	}

	function onKeydown(e) {
		if (!open || !closeOnEsc || e.key !== "Escape") return;
		e.stopPropagation();
		close();
	}
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet panel()}
	<!-- svelte-ignore a11y_click_events_have_key_events -->
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div
		bind:this={panelEl}
		role="dialog"
		aria-modal={isPopup ? "false" : "true"}
		aria-label={ariaLabel || title || undefined}
		tabindex="-1"
		onclick={(e) => !isPopup && e.stopPropagation()}
		class="rounded-2xl bg-black/50 backdrop-blur-xl border border-white/5 shadow-2xl flex flex-col overflow-hidden text-zinc-100 {isPopup ? 'text-xs' : 'relative z-10 select-none'} {panelSize} {cls}">
		{#if hasHeader}
			<div class="{isPopup ? 'px-4 pt-4 pb-3 gap-3' : 'px-6 pt-5 pb-4 gap-4'} flex items-start justify-between shrink-0 {headerClass}">
				{#if header}
					<div class="min-w-0 flex-1">
						{@render header()}
					</div>
				{:else}
					<div class="flex items-start gap-2.5 min-w-0 flex-1">
						{#if icon}
							<span class="{isPopup ? 'size-8' : 'size-9 mt-0.5'} rounded-full border flex items-center justify-center shrink-0 {iconWrapClass} {iconClass}">
								{@html icons.get(icon, "size-4")}
							</span>
						{/if}
						<div class="min-w-0 flex-1 flex flex-col gap-0.5">
							{#if eyebrow}
								<span class="text-xs text-zinc-400 truncate">{eyebrow}</span>
							{/if}
							{#if title || badge}
								<div class="flex items-center gap-2 flex-wrap min-w-0">
									{#if title}
										<h2 class="{isPopup ? 'text-sm' : 'text-base'} font-medium text-zinc-100 truncate">{title}</h2>
									{/if}
									{#if badge}
										<span class="px-2 py-0.5 rounded-full text-xs shrink-0 {badgeClass}">{badge}</span>
									{/if}
								</div>
							{/if}
							{#if subtitle}
								<span class="text-xs text-zinc-500 truncate">{subtitle}</span>
							{/if}
						</div>
					</div>
				{/if}

				{#if headerActions || showClose}
					<div class="flex items-center {isPopup ? 'gap-1.5' : 'gap-2'} shrink-0">
						{@render headerActions?.()}
						{#if showClose}
							<Button
								variant="icon"
								size={isPopup ? "icon-sm" : "icon-lg"}
								aria-label="Close"
								title="Close"
								onclick={close}>
								{@html icons.get("x", iconBtnSize)}
							</Button>
						{/if}
					</div>
				{/if}
			</div>
		{/if}

		<div class="min-h-0 flex flex-col grow {bodyClass}">
			{@render children?.()}
		</div>

		{#if footer}
			<div class="px-6 py-3.5 border-t border-white/5 flex items-center justify-between gap-3 shrink-0 {footerClass}">
				{@render footer()}
			</div>
		{/if}
	</div>
{/snippet}

{#if open}
	{#if isPopup}
		{@render panel()}
	{:else}
		<div class="{positioned} inset-0 {z} flex items-center justify-center {size === 'full' ? 'p-0' : 'p-4'} select-none">
			<!-- svelte-ignore a11y_click_events_have_key_events -->
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div
				aria-hidden="true"
				onclick={() => closeOnBackdrop && close()}
				class="absolute inset-0 bg-black/50 {backdropClass}"></div>
			{@render panel()}
		</div>
	{/if}
{/if}
