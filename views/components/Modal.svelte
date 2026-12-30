<script>
	import { onDestroy } from "svelte";
	import icons from "#lib/icons";
	import Button from "./Button.svelte";
	import { isTauri } from "#lib/utils/api.js";
	import { appConfig } from "#lib/utils/config.svelte.js";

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
		disablePopout = false,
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
	const modalBg = $derived(`color-mix(in oklab, var(--color-modal-bg, #000000) ${Math.round((appConfig.values.appearance?.modalOpacity ?? 0.5) * 100)}%, transparent)`);
	const modalBlur = $derived(`blur(var(--blur-modal, 24px))`);

	const usePopout = $derived(open && !isTauri && !disablePopout && Boolean(appConfig.values.general?.modalsInNewWindow));
	const POP_DIMS = {
		sm: [420, 320],
		md: [500, 420],
		lg: [740, 560],
		xl: [880, 660],
		full: [1100, 760],
	};

	let popWin = null;
	let popSlot = $state(null);
	let popBlocked = $state(false);
	let popObs = null;

	function syncPopStyles(doc) {
		if (!doc) return;
		doc.documentElement.lang = document.documentElement.lang || "en";
		doc.documentElement.className = document.documentElement.className;
		doc.documentElement.style.cssText = document.documentElement.style.cssText;
		doc.head.querySelectorAll("[data-modal-style]").forEach((n) => n.remove());
		for (const node of document.head.querySelectorAll('link[rel="stylesheet"], style')) {
			const clone = doc.importNode(node, true);
			clone.setAttribute("data-modal-style", "1");
			doc.head.appendChild(clone);
		}
	}

	function teardownPopout() {
		popObs?.disconnect();
		popObs = null;
		const win = popWin;
		popWin = null;
		if (win && !win.closed) {
			try {
				win.close();
			} catch {}
		}
	}

	$effect(() => {
		if (!usePopout) {
			popBlocked = false;
			teardownPopout();
			return;
		}
		if (!popSlot) return;
		const [w, h] = isPopup ? [420, 520] : POP_DIMS[size] || POP_DIMS.md;
		const left = Math.max(0, Math.round(window.screenX + (window.outerWidth - w) / 2));
		const top = Math.max(0, Math.round(window.screenY + (window.outerHeight - h) / 2));
		const win = window.open("", `files-modal-${Math.random().toString(36).slice(2, 8)}`, `popup=yes,width=${w},height=${h},left=${left},top=${top},resizable=yes,scrollbars=yes`);
		if (!win) {
			popBlocked = true;
			return;
		}
		popBlocked = false;
		popWin = win;
		win.document.title = title || ariaLabel || "Dialog";
		syncPopStyles(win.document);
		win.document.body.style.cssText = "margin:0;padding:0;background:#09090b;color:#d4d4d8;height:100vh;width:100vw;overflow:hidden;display:flex;flex-direction:column;";
		win.document.body.appendChild(popSlot);
		popObs = new MutationObserver(() => {
			if (win && !win.closed) syncPopStyles(win.document);
		});
		popObs.observe(document.head, { childList: true, subtree: true, characterData: true });
		popObs.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "class"] });
		const onUnload = () => {
			if (popWin === win) {
				popWin = null;
				if (open) close();
			}
		};
		win.addEventListener("pagehide", onUnload);
		win.addEventListener("keydown", onKeydown);
		return () => {
			win.removeEventListener("pagehide", onUnload);
			win.removeEventListener("keydown", onKeydown);
			teardownPopout();
		};
	});

	onDestroy(teardownPopout);

	function close() {
		open = false;
		teardownPopout();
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
		style:background-color={modalBg}
		style:backdrop-filter={modalBlur}
		style:-webkit-backdrop-filter={modalBlur}
		class="rounded-2xl border border-white/5 shadow-2xl flex flex-col overflow-hidden text-zinc-100 {isPopup ? 'text-xs' : 'relative z-10 select-none'} {panelSize} {cls}">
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
	{#if usePopout && !popBlocked}
		<div bind:this={popSlot} class="w-full h-full flex flex-col min-h-0">
			<!-- svelte-ignore a11y_click_events_have_key_events -->
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div
				bind:this={panelEl}
				role="dialog"
				aria-modal="false"
				aria-label={ariaLabel || title || undefined}
				tabindex="-1"
				style:background-color={modalBg}
				style:backdrop-filter={modalBlur}
				style:-webkit-backdrop-filter={modalBlur}
				class="w-full h-full flex flex-col overflow-hidden text-zinc-100 text-xs">
				{#if hasHeader || usePopout}
					<div class="px-5 pt-4 pb-3 gap-3 flex items-start justify-between shrink-0 border-b border-white/5 {headerClass}">
						{#if header}
							<div class="min-w-0 flex-1">{@render header()}</div>
						{:else}
							<div class="flex items-start gap-2.5 min-w-0 flex-1">
								{#if icon}
									<span class="size-8 rounded-full border flex items-center justify-center shrink-0 {iconWrapClass} {iconClass}">{@html icons.get(icon, "size-4")}</span>
								{/if}
								<div class="min-w-0 flex-1 flex flex-col gap-0.5">
									{#if eyebrow}<span class="text-xs text-zinc-400 truncate">{eyebrow}</span>{/if}
									{#if title || badge}
										<div class="flex items-center gap-2 flex-wrap min-w-0">
											{#if title}<h2 class="text-sm font-medium text-zinc-100 truncate">{title}</h2>{/if}
											{#if badge}<span class="px-2 py-0.5 rounded-full text-xs shrink-0 {badgeClass}">{badge}</span>{/if}
										</div>
									{/if}
									{#if subtitle}<span class="text-xs text-zinc-500 truncate">{subtitle}</span>{/if}
								</div>
							</div>
						{/if}
						{#if headerActions || showClose || usePopout}
							<div class="flex items-center gap-1.5 shrink-0">
								{@render headerActions?.()}
								<Button variant="icon" size="icon-sm" aria-label="Close" title="Close" onclick={close}>{@html icons.get("x", "size-3.5")}</Button>
							</div>
						{/if}
					</div>
				{/if}
				<div class="min-h-0 flex flex-col grow overflow-auto {bodyClass}">{@render children?.()}</div>
				{#if footer}
					<div class="px-5 py-3 border-t border-white/5 flex items-center justify-between gap-3 shrink-0 {footerClass}">{@render footer()}</div>
				{/if}
			</div>
		</div>
	{:else if isPopup}
		{@render panel()}
	{:else}
		<div class="{positioned} inset-0 {z} flex items-center justify-center {size === 'full' ? 'p-0' : 'p-4'} select-none">
			<!-- svelte-ignore a11y_click_events_have_key_events -->
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div
				aria-hidden="true"
				onclick={() => closeOnBackdrop && close()}
				class="absolute inset-0 bg-black/50 backdrop-blur-xl {backdropClass}"></div>
			{@render panel()}
		</div>
	{/if}
{/if}
