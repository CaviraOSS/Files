<script>
	import icons from "#lib/icons";
	import Button from "#lib/components/Button.svelte";
	import { showAlert } from "#lib/utils/alerts.svelte.js";
	import { copyText } from "#lib/utils/format.js";

	let { error = "", raw = "", title = "Error", compact = false, onDismiss = null, class: classes = "" } = $props();

	async function copy() {
		const target = raw || error;
		if (!target || window.getSelection()?.toString()) return;
		const ok = await copyText(target);
		showAlert(ok ? "Error copied to clipboard" : "Failed to copy error", 2000, ok ? "info" : "error");
	}
</script>

{#if error}
	<div role="alert" class="shrink-0 flex items-center justify-between gap-2 {compact ? 'pl-3 pr-1.5 py-1.5' : 'pl-3 pr-2 py-2'} rounded-sm bg-red-500/10 text-xs {classes}">
		<div class="flex items-center gap-2 min-w-0 grow">
			<span class="text-red-300 shrink-0 flex items-center">{@html icons.get("caution", compact ? "size-3.5" : "size-4")}</span>
			<div class="min-w-0 grow leading-snug {compact ? 'flex items-center' : ''}">
				{#if title}
					<span class="text-red-100 font-medium mr-1.5 shrink-0">{title}</span>
				{/if}
				<!-- svelte-ignore a11y_click_events_have_key_events -->
				<!-- svelte-ignore a11y_no_static_element_interactions -->
				<span onclick={copy} title={raw && raw !== error ? `Click to copy full error: ${raw}` : "Click to copy error"} class="text-red-100/80 select-text cursor-pointer {compact ? 'truncate block min-w-0' : 'wrap-break-word'}">{error}</span>
			</div>
		</div>
		{#if onDismiss}
			<Button variant="raw" size="none" onclick={onDismiss} class="shrink-0 p-1 rounded-lg bg-red-400/10 hover:bg-red-400/20 text-red-100 transition-colors cursor-pointer flex items-center justify-center" aria-label="Dismiss error">
				{@html icons.get("x", "size-3")}
			</Button>
		{/if}
	</div>
{/if}
