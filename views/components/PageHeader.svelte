<script>
	import icons from "#lib/icons";
	import ErrorBanner from "#lib/components/ErrorBanner.svelte";

	let { title, icon = "folder", badge = "", error = "", errorRaw = "", onDismissError = null, class: classes = "", children } = $props();

	
	if (!classes.match(/p-|px-|py-|pt-|pb-|pl-|pr-/)) {
		classes = `p-4 ${classes}`;
	}
</script>

<div class="w-full bg-zinc-950/50 rounded-t-2xl rounded-b-sm flex flex-col gap-3 shrink-0 {classes}">
	<div class="flex flex-wrap items-center justify-between gap-2">
		<div class="flex items-center gap-2.5">
			<span class="text-zinc-300">{@html icons.get(icon, "size-5")}</span>
			<h2 class="text-sm font-medium text-white">{title}</h2>
			{#if badge}
				<span class="text-xs px-2 py-0.5 rounded-full bg-white/5 text-zinc-400">{badge}</span>
			{/if}
		</div>
		{@render children?.()}
	</div>
</div>
<ErrorBanner {error} raw={errorRaw} onDismiss={onDismissError} />
