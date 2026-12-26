<script>
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import icons from "#lib/icons";

	let {
		info = null,
		busy = false,
		onChoose = () => {},
		onClose = () => {},
	} = $props();

	const optCls = "w-full px-4 py-3 rounded-sm first:rounded-t-2xl last:rounded-b-2xl bg-white/5 hover:bg-white/10 text-left flex items-center justify-between gap-3 transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed";
</script>

{#if info}
	<Modal
		size="md"
		z="z-130"
		icon="caution"
		iconClass="text-amber-400"
		iconWrapClass="bg-amber-500/10 border-amber-500/20"
		title="NTFS volume needs safe handling"
		subtitle={info.device || info.drive?.display || "NTFS partition"}
		bodyClass="px-6 pb-4 flex flex-col gap-3.5 text-xs"
		onClose={() => !busy && onClose()}>
		<p class="text-zinc-300 leading-relaxed">
			This NTFS partition appears to have Windows Fast Startup hibernation or an unclean dirty flag. Choose how to mount it:
		</p>

		{#if info.error}
			<div class="px-3.5 py-2.5 rounded-xl bg-red-500/10 border border-red-500/15 text-red-300 leading-relaxed break-words select-text flex items-start gap-2.5">
				<span class="shrink-0 mt-0.5 text-red-400">{@html icons.get("warning", "size-3.5")}</span>
				<span class="min-w-0">{info.error}</span>
			</div>
		{/if}

		<div class="flex flex-col gap-1">
			<Button variant="raw" size="none" disabled={busy} onclick={() => onChoose("ro")} class={optCls}>
				<div class="min-w-0">
					<div class="text-sm font-medium text-zinc-100">Mount read-only</div>
					<div class="text-zinc-400 mt-0.5">Preserves Windows hibernation state safely without modifying the disk</div>
				</div>
				<span class="shrink-0 text-zinc-400">{@html icons.get("shieldKey", "size-4")}</span>
			</Button>

			<Button variant="raw" size="none" disabled={busy || !info.hasNtfsfix} onclick={() => onChoose("ntfsfix")} class={optCls}>
				<div class="min-w-0">
					<div class="text-sm font-medium text-zinc-100">Repair dirty flag (ntfsfix -d) and mount</div>
					<div class="text-zinc-400 mt-0.5">
						{info.hasNtfsfix ? "Clears dirty volume bit and mounts read-write via PolicyKit" : "Requires ntfs-3g / ntfsfix (install in Settings -> Plugins)"}
					</div>
				</div>
				<span class="shrink-0 text-zinc-400">{@html icons.get("rotate", "size-4")}</span>
			</Button>

			<Button variant="raw" size="none" disabled={busy || !info.hasNtfs3g} onclick={() => onChoose("remove_hiberfile")} class={optCls}>
				<div class="min-w-0">
					<div class="text-sm font-medium text-zinc-100">Remove hibernation file and mount R/W</div>
					<div class="text-zinc-400 mt-0.5">
						{info.hasNtfs3g ? "Runs ntfs-3g -o remove_hiberfile; discards saved Windows sleep state" : "Requires ntfs-3g (install in Settings -> Plugins)"}
					</div>
				</div>
				<span class="shrink-0 text-amber-400">{@html icons.get("caution", "size-4")}</span>
			</Button>
		</div>

		{#snippet footer()}
			<Button variant="pill" size="none" disabled={busy} onclick={onClose} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
		{/snippet}
	</Modal>
{/if}
