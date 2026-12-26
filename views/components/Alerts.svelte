<script>
    import { fly, fade } from 'svelte/transition';
    import { flip } from 'svelte/animate';
    import { alertStore, showAlert } from '../utils/alerts.svelte.js';
    import { copyText as copyClip } from "#lib/utils/format.js";
    import icons from "#lib/icons/index.js";
    import Button from "./Button.svelte";

    async function copyError(text) {
        if (!text || window.getSelection()?.toString()) return;
        const ok = await copyClip(text);
        showAlert(ok ? "Error copied to clipboard" : "Failed to copy error", 2000, ok ? "info" : "error");
    }
</script>

<div class="pointer-events-none fixed inset-x-0 top-0 z-150 flex flex-col items-center gap-2 pt-24 px-4">
    {#each alertStore.items as item (item.id)}
        <div
            role={item.type === 'error' ? 'alert' : 'status'}
            animate:flip={{ duration: 250 }}
            in:fly={{ y: -20, duration: 250 }}
            out:fade={{ duration: 200 }}
            class="pointer-events-auto h-fit w-fit max-w-md rounded-2xl border px-4 pr-2 py-2 text-sm shadow-lg backdrop-blur-lg flex items-center gap-2 {item.type === 'error' ? 'border-red-500/40 bg-zinc-950/95 text-red-200' : 'border-white/10 bg-zinc-950/85 text-white'}"
        >
            {#if item.type === 'error'}
                <span class="shrink-0 text-red-400">{@html icons.get('caution', 'size-4')}</span>
                <!-- svelte-ignore a11y_click_events_have_key_events -->
                <!-- svelte-ignore a11y_no_static_element_interactions -->
                <span onclick={() => copyError(item.text)} title="Click to copy error" class="wrap-break-word select-text cursor-pointer">{item.text}</span>
            {:else}
                <span class="wrap-break-word select-text">{item.text}</span>
            {/if}
            <Button variant="ghost" size="none" aria-label="Dismiss" class="p-1.5 shrink-0 w-fit rounded-full" onclick={() => alertStore.remove(item.id)}>
                {@html icons.get('x', "size-4")}
            </Button>
        </div>
    {/each}
</div>