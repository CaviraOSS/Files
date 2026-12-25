<script>
	import icons from "#lib/icons";
	import { PUBLIC_APP_HOST } from "#lib/utils/api.js";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import PageHeader from "#lib/components/PageHeader.svelte";

	let errorMsg = $state("");
</script>

<main class="grow flex flex-col gap-1 pb-2 pr-2 min-w-0 select-none overflow-hidden">
	<PageHeader title="Storage Manager" error={errorMsg}></PageHeader>
	<div class="grow flex gap-1 min-h-0 overflow-hidden">
		<aside use:hoverScroll class="w-72 shrink-0 bg-zinc-950/50 rounded-sm rounded-bl-2xl p-3 flex flex-col gap-5"></aside>
		<section class="relative grow bg-zinc-950/50 rounded-sm rounded-br-2xl flex flex-col justify-end items-center min-w-0 overflow-hidden"></section>
	</div>
</main>