<script>
	let { children } = $props();
</script>

<svelte:head>
	{#if import.meta.env.DEV}
		<script src="/assets/tailwind.js"></script>
	{:else}
		<link rel="stylesheet" href="/assets/tailwind.css" />
	{/if}
</svelte:head>

{@render children()}
