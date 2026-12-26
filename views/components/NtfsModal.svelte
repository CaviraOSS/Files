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
		onClose={() => !busy && onClose()}>
		<div class="px-6 pb-5 flex flex-col gap-3.5 text-xs">
			<p class="text-zinc-300 leading-relaxed">
				This NTFS partition appears to have Windows Fast Startup hibernation or an unclean dirty flag. Choose how to mount it:
			</p>
			{#if info.error}
				<div class="p-2.5 rounded-xl bg-white/5 text-zinc-400 break-words">{info.error}</div>
			{/if}

			<div class="flex flex-col gap-1.5">
				<Button
					variant="raw"
					size="none"
					disabled={busy}
					onclick={() => onChoose("ro")}
					class="w-full px-3.5 py-2.5 rounded-xl bg-white/5 hover:bg-white/10 text-left flex items-center justify-between gap-3 transition-colors cursor-pointer disabled:opacity-40">
					<div class="min-w-0">
						<div class="text-sm font-medium text-zinc-100">Mount read-only</div>
						<div class="text-zinc-400 mt-0.5">Preserves Windows hibernation state safely without modifying the disk</div>
					</div>
					<span class="shrink-0 text-emerald-300">{@html icons.get("shieldKey", "size-4")}</span>
				</Button>

				<Button
					variant="raw"
					size="none"
					disabled={busy || !info.hasNtfsfix}
					onclick={() => onChoose("ntfsfix")}
					class="w-full px-3.5 py-2.5 rounded-xl bg-white/5 hover:bg-white/10 text-left flex items-center justify-between gap-3 transition-colors cursor-pointer disabled:opacity-40">
					<div class="min-w-0">
						<div class="text-sm font-medium text-zinc-100">Repair dirty flag (ntfsfix -d) and mount</div>
						<div class="text-zinc-400 mt-0.5">
							{info.hasNtfsfix ? "Clears dirty volume bit and mounts read-write via PolicyKit" : "Requires ntfs-3g / ntfsfix (install in Settings -> Plugins)"}
						</div>
					</div>
					<span class="shrink-0 text-zinc-400">{@html icons.get("rotate", "size-4")}</span>
				</Button>

				<Button
					variant="raw"
					size="none"
					disabled={busy || !info.hasNtfs3g}
					onclick={() => onChoose("remove_hiberfile")}
					class="w-full px-3.5 py-2.5 rounded-xl bg-amber-500/10 hover:bg-amber-500/15 text-left flex items-center justify-between gap-3 transition-colors cursor-pointer disabled:opacity-40">
					<div class="min-w-0">
						<div class="text-sm font-medium text-amber-100">Remove hibernation file and mount R/W</div>
						<div class="text-amber-200/70 mt-0.5">
							{info.hasNtfs3g ? "Runs ntfs-3g -o remove_hiberfile; discards saved Windows sleep state" : "Requires ntfs-3g (install in Settings -> Plugins)"}
						</div>
					</div>
					<span class="shrink-0 text-amber-300">{@html icons.get("caution", "size-4")}</span>
				</Button>
			</div>

			<div class="flex justify-end pt-1">
				<Button variant="default" size="sm" disabled={busy} onclick={onClose}>Cancel</Button>
			</div>
		</div>
	</Modal>
{/if}
