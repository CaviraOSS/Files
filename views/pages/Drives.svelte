<script>
	import icons from "#lib/icons";
	import { apiPlacesGet, apiPlacesPost, isTauri, tauriInvoke } from "#lib/utils/api.js";
	import { onMount, tick } from "svelte";
	import { formatBytes, formatDriveError, errorText } from "#lib/utils/format.js";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import PageHeader from "#lib/components/PageHeader.svelte";
	import Tabs from "#lib/components/Tabs.svelte";
	import Progress from "#lib/components/Progress.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import NtfsModal from "#lib/components/NtfsModal.svelte";
	import UnmountBusyModal from "#lib/components/UnmountBusyModal.svelte";

	let { externalData = null, onOpenPath = () => {}, onDrivesChanged = async () => {}, highlightNode = null, onHighlightDone = () => {} } = $props();
	let activeHighlight = $state(null);
	let busyPrompt = $state(null);

	let data = $state({
		drives: [],
		swaps: [],
		mtp: [],
		adb: [],
		user: null,
	});
	let loading = $state(true);
	let errorMsg = $state("");
	let errorRaw = $state("");
	let searchQuery = $state("");
	let sortKey = $state("sizeBytes");
	let sortDir = $state(-1);
	let expandedNode = $state(null);
	let expandedGroups = $state(new Set());
	let mtpBusy = $state(null);
	let driveBusy = $state(null);
	let containers = $state([]);
	let vhds = $state([]);

	async function loadVirtualDevices() {
		if (!isTauri) return;
		try {
			const res = await tauriInvoke("virtual_devices");
			containers = Array.isArray(res?.containers) ? res.containers : [];
			vhds = Array.isArray(res?.vhds) ? res.vhds : [];
		} catch {}
	}
	let ntfsPrompt = $state(null);
	let smartModal = $state(null);
	let smartLoading = $state(false);
	let smartAuthenticating = $state(false);
	let smartData = $state(null);
	let smartFilter = $state("");
	let smartTab = $state("Overview");
	let smartShowRaw = $state(false);
	let smartCopied = $state(false);

	const smartTabs = $derived.by(() => {
		if (!smartData?.ok) return [];
		const list = ["Overview"];
		if (smartData.nvme || smartData.ata?.length || smartData.selfTests?.length || smartData.messages?.length) list.push("Details");
		if (smartData.raw) list.push("All fields");
		return list;
	});

	function formatSmartDate(iso) {
		if (!iso) return "Unknown time";
		const d = new Date(iso);
		if (Number.isNaN(d.getTime())) return iso;
		const exact = d.toLocaleString("en-IN", { day: "2-digit", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" });
		const diffSec = Math.max(0, Math.floor((Date.now() - d.getTime()) / 1000));
		const ago = diffSec < 60 ? "just now" : diffSec < 3600 ? `${Math.floor(diffSec / 60)}m ago` : diffSec < 86400 ? `${Math.floor(diffSec / 3600)}h ago` : `${Math.floor(diffSec / 86400)}d ago`;
		return `${exact} (${ago})`;
	}

	function flattenSmart(obj, prefix = "", out = []) {
		if (obj === null || obj === undefined) return out;
		if (Array.isArray(obj)) {
			obj.forEach((v, i) => {
				const k = `${prefix}[${i}]`;
				if (v && typeof v === "object") flattenSmart(v, k, out);
				else out.push([k, String(v)]);
			});
			return out;
		}
		if (typeof obj === "object") {
			for (const [k, v] of Object.entries(obj)) {
				const key = prefix ? `${prefix}.${k}` : k;
				if (v && typeof v === "object") flattenSmart(v, key, out);
				else out.push([key, String(v)]);
			}
		}
		return out;
	}

	const allSmartRows = $derived.by(() => {
		if (!smartData?.raw) return [];
		const q = smartFilter.trim().toLowerCase();
		const rows = flattenSmart(smartData.raw);
		return q ? rows.filter(([k, v]) => k.toLowerCase().includes(q) || v.toLowerCase().includes(q)) : rows;
	});

	async function copySmartJson() {
		if (!smartData?.raw) return;
		try {
			await navigator.clipboard.writeText(JSON.stringify(smartData.raw, null, 2));
			smartCopied = true;
			setTimeout(() => (smartCopied = false), 1500);
		} catch {}
	}

	async function openSmart(device, { elevated = false, refresh = false } = {}) {
		if (!device || (elevated && smartAuthenticating)) return;
		smartModal = device;
		if (elevated) {
			smartAuthenticating = true;
		} else if (!refresh || !smartData?.ok) {
			smartLoading = true;
			smartData = null;
		}
		try {
			const json = await apiPlacesPost({ action: "smart", device, elevated, refresh });
			if (smartModal === device) smartData = json;
		} catch (error) {
			if (smartModal === device) smartData = { ok: false, device, error: error.message };
		} finally {
			if (smartModal === device) {
				smartLoading = false;
				smartAuthenticating = false;
			}
		}
	}

	function closeSmart() {
		smartModal = null;
		smartLoading = false;
		smartAuthenticating = false;
		smartData = null;
		smartFilter = "";
		smartTab = "Overview";
		smartShowRaw = false;
	}

	async function loadDrives() {
		loading = true;
		errorMsg = "";
		try {
			const json = await apiPlacesGet();
			data = {
				drives: Array.isArray(json.drives) ? json.drives : [],
				swaps: Array.isArray(json.swaps) ? json.swaps : [],
				mtp: Array.isArray(json.mtp) ? json.mtp : [],
				adb: Array.isArray(json.adb) ? json.adb : [],
				user: json.user ?? null,
			};
		} catch (error) {
			errorMsg = `Drives unavailable: ${errorText(error)}`;
			errorRaw = errorText(error);
		} finally {
			loading = false;
		}
	}

	async function mtpAction(action, dev) {
		if (!dev || mtpBusy) return;
		mtpBusy = dev.id;
		errorMsg = "";
		errorRaw = "";
		try {
			const json = await apiPlacesPost({ action, uri: dev.uri, path: dev.path });
			if (Array.isArray(json.mtp)) data = { ...data, mtp: json.mtp };
			else await loadDrives();
		} catch (error) {
			const info = formatDriveError(error, action === "mount");
			errorMsg = info.message;
			errorRaw = info.raw;
		} finally {
			mtpBusy = null;
		}
	}

	async function killBlockers(pids) {
		const drive = busyPrompt?.drive;
		if (!drive || driveBusy) return;
		driveBusy = drive.deviceNode;
		try {
			await apiPlacesPost({ action: "kill-blockers", device: drive.deviceNode, pids });
		} catch (err) {
			errorMsg = err?.message || "Failed to stop processes";
		} finally {
			driveBusy = null;
		}
		await blockAction(drive);
	}

	async function blockAction(drive, ntfsMode = "") {
		if (driveBusy) return;
		driveBusy = drive.deviceNode;
		errorMsg = "";
		errorRaw = "";
		const unmounting = Boolean(drive.isMounted);
		const mounts = [...new Set([...(drive.mountpoints || []), drive.path].filter(Boolean))];
		if (unmounting && mounts.length) {
			window.dispatchEvent(new CustomEvent("drive:unmounting", { detail: { device: drive.deviceNode, mountpoints: mounts } }));
		}
		try {
			const json = await apiPlacesPost({ action: unmounting ? "unmount-block" : "mount-block", device: drive.deviceNode, ...(ntfsMode ? { ntfsMode } : {}) });
			if (json?.ntfsBlocked) {
				ntfsPrompt = { ...json, drive };
				return;
			}
			if (json?.unmountBusy) {
				if (mounts.length) window.dispatchEvent(new CustomEvent("drive:unmount-failed", { detail: { device: drive.deviceNode, mountpoints: mounts } }));
				busyPrompt = { ...json, drive };
				return;
			}
			ntfsPrompt = null;
			busyPrompt = null;
			if (Array.isArray(json.drives)) data = { ...data, drives: json.drives };
			else await loadDrives();
			onDrivesChanged().catch(() => {});
			const updated = data.drives.find((d) => d.deviceNode === drive.deviceNode);
			const target = json.mountedPath || updated?.path;
			if (!unmounting && target) onOpenPath(target);
		} catch (error) {
			ntfsPrompt = null;
			busyPrompt = null;
			if (unmounting && mounts.length) window.dispatchEvent(new CustomEvent("drive:unmount-failed", { detail: { device: drive.deviceNode, mountpoints: mounts } }));
			const info = formatDriveError(error, !unmounting);
			errorMsg = info.message;
			errorRaw = info.raw;
		} finally {
			driveBusy = null;
		}
	}

	onMount(() => {
		loadDrives();
		loadVirtualDevices();
	});

	$effect(() => {
		if (!externalData || loading || driveBusy || mtpBusy) return;
		if (Array.isArray(externalData.drives)) {
			data = {
				drives: externalData.drives,
				swaps: Array.isArray(externalData.swaps) ? externalData.swaps : data.swaps,
				mtp: Array.isArray(externalData.mtp) ? externalData.mtp : data.mtp,
				adb: Array.isArray(externalData.adb) ? externalData.adb : data.adb,
				user: externalData.user ?? data.user,
			};
		}
	});

	$effect(() => {
		const target = highlightNode;
		if (!target || loading) return;
		const block = allDrives.find((d) => d.deviceNode === target);
		const mtp = !block ? allMtp.find((d) => d.id === target) : null;
		const adb = !block && !mtp ? allAdb.find((d) => d.id === target) : null;
		if (!block && !mtp && !adb) return;
		if (block) {
			const groupKey = block.parentDevice || block.deviceNode;
			const next = new Set(expandedGroups);
			next.add(groupKey);
			expandedGroups = next;
		}
		expandedNode = target;
		activeHighlight = target;
		onHighlightDone();
		tick().then(() => {
			document.querySelector(`[data-drive-row="${CSS.escape(target)}"]`)?.scrollIntoView({ block: "center", behavior: "smooth" });
		});
		const timer = setTimeout(() => {
			if (activeHighlight === target) activeHighlight = null;
		}, 2350);
		return () => clearTimeout(timer);
	});

	function getUsePct(drive) {
		if (drive.fsUsePercent) {
			const parsed = parseFloat(String(drive.fsUsePercent).replace("%", ""));
			if (Number.isFinite(parsed)) return Math.min(100, Math.max(0, parsed));
		}
		if (drive.fsUsedBytes != null && drive.sizeBytes > 0) {
			return Math.min(100, (drive.fsUsedBytes / drive.sizeBytes) * 100);
		}
		return 0;
	}

	const allDrives = $derived(data.drives ?? []);
	const allSwaps = $derived(data.swaps ?? []);
	const allMtp = $derived(data.mtp ?? []);
	const allAdb = $derived(data.adb ?? []);
	const readyAdbCount = $derived(allAdb.filter((d) => d.authorized).length);
	const mountedMtpCount = $derived(allMtp.filter((d) => d.isMounted).length);
	const swapTotalBytes = $derived(allSwaps.reduce((sum, s) => sum + (s.sizeBytes || 0), 0));
	const swapUsedBytes = $derived(allSwaps.reduce((sum, s) => sum + (s.usedBytes || 0), 0));

	const totalBytes = $derived(allDrives.reduce((sum, d) => sum + (d.sizeBytes || 0), 0));

	const totalUsedBytes = $derived(allDrives.reduce((sum, d) => sum + (d.fsUsedBytes || 0), 0));

	const mountedCount = $derived(allDrives.filter((d) => d.isMounted).length);
	const systemCount = $derived(allDrives.filter((d) => d.hideFromUI).length);

	const filteredDrives = $derived.by(() => {
		const q = searchQuery.trim().toLowerCase();
		const list = q ? allDrives.filter((d) => [d.display, d.name, d.deviceNode, d.parentDevice, d.path, d.fsType, d.model, d.label].filter(Boolean).some((val) => String(val).toLowerCase().includes(q))) : [...allDrives];

		return list.sort((a, b) => {
			let valA = a[sortKey];
			let valB = b[sortKey];

			if (typeof valA === "string" || typeof valB === "string") {
				valA = String(valA ?? "").toLowerCase();
				valB = String(valB ?? "").toLowerCase();
			} else {
				valA = Number(valA ?? 0);
				valB = Number(valB ?? 0);
			}

			if (valA < valB) return -1 * sortDir;
			if (valA > valB) return 1 * sortDir;
			return 0;
		});
	});

	const driveGroups = $derived.by(() => {
		const groups = new Map();
		for (const drive of filteredDrives) {
			const key = drive.parentDevice || drive.deviceNode;
			if (!groups.has(key)) groups.set(key, []);
			groups.get(key).push(drive);
		}
		return [...groups].map(([device, drives]) => ({ device, drives }));
	});

	function toggleSort(key) {
		if (sortKey === key) {
			sortDir *= -1;
		} else {
			sortKey = key;
			sortDir = key === "sizeBytes" || key === "fsUsedBytes" ? -1 : 1;
		}
	}

	function toggleExpand(deviceNode) {
		expandedNode = expandedNode === deviceNode ? null : deviceNode;
	}

	function toggleGroup(device) {
		const next = new Set(expandedGroups);
		if (next.has(device)) next.delete(device);
		else next.add(device);
		expandedGroups = next;
	}
</script>

<main class="relative grow flex flex-col gap-1 pb-2 pr-2 min-w-0 select-none overflow-hidden">
	<PageHeader
		class="p-3 px-4"
		title="Drives & Partitions"
		badge={`${allDrives.length} total`}
		error={errorMsg}
		{errorRaw}
		onDismissError={() => {
			errorMsg = "";
			errorRaw = "";
		}}>
		<div class="flex items-center gap-3">
			<div class="text-xs text-zinc-400 tabular-nums hidden sm:block">
				<span class="text-zinc-200 font-medium">{mountedCount} mounted</span>
				<span> · {allDrives.length - mountedCount} unmounted</span>
				{#if systemCount > 0}
					<span> · {systemCount} system</span>
				{/if}
			</div>
			<Button variant="icon-ghost" size="none" onclick={loadDrives} class="p-2 bg-white/5">
				{@html icons.get("rotate", "size-4")}
			</Button>
		</div>
	</PageHeader>

	<div class="w-full bg-zinc-950/50 rounded-b-sm p-4 flex flex-col gap-3">
		<div class="w-full h-2.5 rounded-full bg-white/5 overflow-hidden flex gap-0.5 p-0.5">
			{#each allDrives as drive (drive.deviceNode)}
				{@const share = totalBytes > 0 ? (drive.sizeBytes / totalBytes) * 100 : 0}
				{#if share > 0.3}
					<div title={`${drive.display} (${drive.deviceNode}): ${drive.size}`} style:width={`${share}%`} class="h-full first:rounded-l-full last:rounded-r-full transition-all {drive.isMounted ? (drive.hideFromUI ? 'bg-zinc-600' : 'bg-zinc-500') : 'bg-white/15'}"></div>
				{/if}
			{/each}
		</div>

		<div class="flex flex-wrap items-center justify-between gap-2 text-xs text-zinc-400">
			<div class="flex items-center gap-4">
				<div class="flex items-center gap-1.5">
					<span class="size-2 rounded-full bg-zinc-500"></span>
					<span>Mounted</span>
				</div>
				<div class="flex items-center gap-1.5">
					<span class="size-2 rounded-full bg-zinc-600"></span>
					<span>System / Hidden</span>
				</div>
				<div class="flex items-center gap-1.5">
					<span class="size-2 rounded-full bg-white/15"></span>
					<span>Unmounted</span>
				</div>
			</div>
			<span class="tabular-nums text-zinc-300">
				Total capacity: {formatBytes(totalBytes, 1)}
			</span>
		</div>
	</div>

	<div class="grow bg-zinc-950/50 rounded-sm overflow-auto p-4 flex flex-col gap-6 min-w-0">
		{#if loading}
			<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1 rounded-2xl overflow-hidden">
				{#each Array(6) as _}
					<div class="h-20 bg-white/3 animate-pulse rounded-sm"></div>
				{/each}
			</div>
		{:else if allDrives.length === 0}
			<div class="grow flex items-center justify-center text-xs text-zinc-500">No block devices or partitions found.</div>
		{:else}
			<div class="flex flex-col gap-2.5">
				<table class="w-full text-left border-collapse text-sm">
					<thead class="sticky -top-4 z-10 bg-zinc-900/50 backdrop-blur-md text-xs tracking-wider text-zinc-400">
						<tr>
							<th class="py-2.5 pl-4 pr-2 font-medium">
								<Button variant="raw" size="none" onclick={() => toggleSort("deviceNode")} class="hover:text-white cursor-pointer">
									Device {sortKey === "deviceNode" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
							<th class="py-2.5 px-3 font-medium">
								<Button variant="raw" size="none" onclick={() => toggleSort("path")} class="hover:text-white cursor-pointer">
									Mountpoint {sortKey === "path" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
							<th class="py-2.5 px-3 font-medium hidden md:table-cell">
								<Button variant="raw" size="none" onclick={() => toggleSort("fsType")} class="hover:text-white cursor-pointer">
									FS {sortKey === "fsType" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
							<th class="py-2.5 px-3 font-medium hidden sm:table-cell w-40">
								<Button variant="raw" size="none" onclick={() => toggleSort("fsUsedBytes")} class="hover:text-white cursor-pointer">
									Usage {sortKey === "fsUsedBytes" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
							<th class="py-2.5 px-3 font-medium text-right">
								<Button variant="raw" size="none" onclick={() => toggleSort("sizeBytes")} class="hover:text-white cursor-pointer">
									Size {sortKey === "sizeBytes" ? (sortDir === 1 ? "↑" : "↓") : ""}
								</Button>
							</th>
							<th class="py-2.5 pl-3 pr-4 font-medium text-right">Actions</th>
						</tr>
					</thead>
					<tbody class="divide-y divide-white/5">
						{#each driveGroups as group (group.device)}
							{@const expanded = expandedGroups.has(group.device)}
							{@const totalSize = group.drives.reduce((sum, drive) => sum + (drive.sizeBytes || 0), 0)}
							{@const mounted = group.drives.filter((drive) => drive.isMounted).length}
							{@const model = [group.drives[0]?.vendor, group.drives[0]?.model].filter(Boolean).join(" ")}
							{@const smartDev = group.drives.find((d) => d.smartSupported)?.smartDevice || null}
							<tr class="bg-white/3 border-y border-white/5">
								<td colspan="6" class="px-2 py-1.5">
									<div class="flex items-center gap-2">
										<Button variant="raw" size="none" onclick={() => toggleGroup(group.device)} class="grow min-w-0 flex items-center gap-2 px-2 py-1 rounded-lg text-left hover:bg-white/5 transition-colors cursor-pointer">
											{@html icons.get("chevronRight", `size-3 text-zinc-400 transition-transform ${expanded ? "rotate-90" : ""}`)}
											<span class="text-xs text-zinc-200 font-medium">{group.device}</span>
											{#if model}<span class="text-xs text-zinc-500 truncate">{model}</span>{/if}
											<span class="text-xs text-zinc-500 shrink-0">{group.drives.length} {group.drives.length === 1 ? "partition" : "partitions"}</span>
											<span class="ml-auto text-xs text-zinc-400 tabular-nums shrink-0">{mounted}/{group.drives.length} mounted · {formatBytes(totalSize, 1)}</span>
										</Button>
										{#if smartDev}
											<Button variant="default" size="xs" onclick={() => openSmart(smartDev)} title={`Inspect SMART health for ${smartDev}`} class="shrink-0 flex items-center gap-1.5">
												{@html icons.get("shieldKey", "size-3.5 text-zinc-400")}
												<span>SMART</span>
											</Button>
										{/if}
									</div>
								</td>
							</tr>
							{#if expanded}
								{#each group.drives as drive (drive.deviceNode)}
									{@const usePct = getUsePct(drive)}
									{@const isExpanded = expandedNode === drive.deviceNode}
									{@const isHighlighted = activeHighlight === drive.deviceNode}
									<tr
										data-drive-row={drive.deviceNode}
										onclick={() => toggleExpand(drive.deviceNode)}
										class="hover:bg-white/5 text-zinc-300 cursor-pointer {isHighlighted ? 'drive-blink' : isExpanded ? 'bg-white/3 transition-colors' : 'transition-colors'} {!drive.isMounted ? 'opacity-70 hover:opacity-100' : ''}">
										<td class="py-2.5 pl-14 pr-2">
											<div class="flex items-center gap-2 min-w-0">
												<span class="text-xs text-zinc-200">{drive.deviceNode}</span>
												{#if drive.hideFromUI}
													<span class="text-xs px-1.5 py-0.5 rounded bg-white/5 text-zinc-500">System</span>
												{/if}
												{#if drive.readOnly}
													<span class="text-xs px-1.5 py-0.5 rounded bg-white/5 text-zinc-400">RO</span>
												{/if}
											</div>
											<div class="text-xs text-zinc-500 truncate max-w-xs">{drive.display}</div>
										</td>
										<td class="py-2.5 px-3 text-xs text-zinc-400 max-w-0 truncate" title={drive.path || ""}>{drive.path || "—"}</td>
										<td class="py-2.5 px-3 text-xs text-zinc-400 uppercase hidden md:table-cell">{drive.fsType}</td>
										<td class="py-2.5 px-3 hidden sm:table-cell">
											{#if drive.isMounted && drive.fsUsedBytes != null}
												<div class="flex items-center gap-2">
													<div class="grow h-1.5 rounded-full bg-white/5 overflow-hidden"><div class="h-full rounded-full bg-white/40" style:width={`${usePct}%`}></div></div>
													<span class="text-xs text-zinc-400 tabular-nums w-10 text-right">{drive.fsUsePercent || `${usePct.toFixed(0)}%`}</span>
												</div>
											{:else}
												<span class="text-xs text-zinc-500">{drive.isMounted ? "Mounted" : "Unmounted"}</span>
											{/if}
										</td>
										<td class="py-2.5 px-3 text-xs text-zinc-200 text-right whitespace-nowrap tabular-nums">{drive.size}</td>
										<td class="py-2.5 pl-3 pr-4 text-right whitespace-nowrap">
											{#if isTauri && !drive.hideFromUI && (drive.mountpoints ?? []).every((p) => p.startsWith("/run/media/") || p.startsWith("/media/") || p.startsWith("/mnt/"))}
												<!-- svelte-ignore a11y_click_events_have_key_events -->
												<!-- svelte-ignore a11y_no_static_element_interactions -->
												<div class="inline-flex items-center gap-1.5" onclick={(e) => e.stopPropagation()}>
													<Button variant="default" size="xs" disabled={driveBusy !== null} onclick={() => blockAction(drive)} class="shrink-0 flex items-center gap-1.5">
														{@html icons.get("unmount", drive.isMounted ? "size-3.5 text-zinc-400" : "size-3.5 text-zinc-400 rotate-180")}
														<span>{driveBusy === drive.deviceNode ? "Working..." : drive.isMounted ? "Unmount" : "Mount"}</span>
													</Button>
												</div>
											{/if}
										</td>
									</tr>

									{#if isExpanded}
										<tr class="bg-white/3">
											<td colspan="6" class="pl-18 pr-4 py-3">
												<div class="grid grid-cols-2 sm:grid-cols-4 gap-3 text-xs">
													<div><span class="text-zinc-500 block">Model / Vendor</span><span class="text-zinc-300">{[drive.vendor, drive.model].filter(Boolean).join(" ") || "—"}</span></div>
													<div><span class="text-zinc-500 block">Transport / Media</span><span class="text-zinc-300 uppercase">{drive.transport} · {drive.mediaType}</span></div>
													<div><span class="text-zinc-500 block">Partition Table / Type</span><span class="text-zinc-300">{drive.partitionTableType?.toUpperCase() || "—"} · {drive.partitionTypeName || drive.detectedOS || "—"}</span></div>
													<div><span class="text-zinc-500 block">Available / Used</span><span class="text-zinc-300 tabular-nums">{drive.fsAvail || "—"} free · {drive.fsUsed || "—"} used</span></div>
													<div class="col-span-2"><span class="text-zinc-500 block">UUID</span><span class="text-zinc-400 break-all">{drive.uuid || "—"}</span></div>
													<div class="col-span-2"><span class="text-zinc-500 block">Mountpoints</span><span class="text-zinc-400 break-all">{drive.mountpoints?.length ? drive.mountpoints.join(", ") : "—"}</span></div>
												</div>
											</td>
										</tr>
									{/if}
								{/each}
							{/if}
						{/each}
					</tbody>
				</table>
			</div>
		{/if}

		<div class="flex flex-col gap-2.5 pt-2 border-t border-white/5">
			<div class="flex items-center justify-between gap-2 px-1">
				<span class="text-xs font-medium text-zinc-300">ADB Devices</span>
				<span class="text-xs text-zinc-400 tabular-nums">
					{#if allAdb.length}
						{allAdb.length} connected · {readyAdbCount} authorized
					{:else}
						None connected
					{/if}
				</span>
			</div>

			{#if allAdb.length === 0}
				<div class="text-xs text-zinc-500 px-1 py-2">No ADB devices detected. Enable USB debugging on your Android device to browse via ADB.</div>
			{:else}
				<table class="w-full text-left border-collapse text-sm">
					<thead class="bg-zinc-900/50 text-xs tracking-wider text-zinc-400">
						<tr>
							<th class="py-2 pl-4 pr-2 font-medium">Device</th>
							<th class="py-2 px-3 font-medium hidden md:table-cell">Status</th>
							<th class="py-2 px-3 font-medium hidden sm:table-cell w-40">Storage</th>
							<th class="py-2 pl-3 pr-4 font-medium text-right">Actions</th>
						</tr>
					</thead>
					<tbody class="divide-y divide-white/5">
						{#each allAdb as dev (dev.id)}
							{@const isExpanded = expandedNode === dev.id}
							{@const isHighlighted = activeHighlight === dev.id}
							{@const pct = dev.sizeBytes > 0 ? Math.min(100, (dev.usedBytes / dev.sizeBytes) * 100) : 0}
							<tr
								data-drive-row={dev.id}
								onclick={() => toggleExpand(dev.id)}
								class="hover:bg-white/5 text-zinc-300 cursor-pointer {isHighlighted ? 'drive-blink' : isExpanded ? 'bg-white/3 transition-colors' : 'transition-colors'} {!dev.authorized ? 'opacity-75 hover:opacity-100' : ''}">
								<td class="py-2.5 pl-4 pr-2">
									<div class="flex items-center gap-2 min-w-0">
										<span class="shrink-0 text-zinc-400">{@html icons.get("android", "size-4")}</span>
										<span class="text-xs text-zinc-200 truncate">{dev.display}</span>
										<span class="text-xs px-1.5 py-0.5 rounded bg-white/5 text-zinc-400 shrink-0">ADB</span>
									</div>
									<div class="text-xs text-zinc-500 truncate pl-6">
										{[dev.manufacturer, dev.model].filter(Boolean).join(" ") || dev.serial}
									</div>
								</td>
								<td class="py-2.5 px-3 text-xs hidden md:table-cell">
									{#if dev.authorized}
										<span class="text-zinc-300">Authorized</span>
									{:else}
										<span class="text-amber-300/90 capitalize">{dev.state} — allow USB debugging</span>
									{/if}
								</td>
								<td class="py-2.5 px-3 hidden sm:table-cell">
									{#if dev.sizeBytes > 0}
										<div class="flex items-center gap-2">
											<div class="grow h-1.5 rounded-full bg-white/5 overflow-hidden"><div class="h-full rounded-full bg-white/40" style:width={`${pct}%`}></div></div>
											<span class="text-xs text-zinc-400 tabular-nums w-10 text-right">{pct.toFixed(0)}%</span>
										</div>
									{:else}
										<span class="text-xs text-zinc-500">—</span>
									{/if}
								</td>
								<td class="py-2.5 pl-3 pr-4 text-right whitespace-nowrap">
									<!-- svelte-ignore a11y_click_events_have_key_events -->
									<!-- svelte-ignore a11y_no_static_element_interactions -->
									<div class="inline-flex items-center gap-1.5" onclick={(e) => e.stopPropagation()}>
										{#if dev.authorized && dev.path}
											<Button variant="default" size="xs" onclick={() => onOpenPath(dev.path)} class="shrink-0 flex items-center gap-1.5">
												<span>Open</span>
												{@html icons.get("arrowTop", "size-3 text-zinc-400 rotate-45 mt-0.5")}
											</Button>
										{/if}
									</div>
								</td>
							</tr>
							{#if isExpanded}
								<tr class="bg-white/3">
									<td colspan="4" class="pl-10 pr-4 py-3">
										<div class="grid grid-cols-2 sm:grid-cols-4 gap-3 text-xs">
											<div><span class="text-zinc-500 block">Backend</span><span class="text-zinc-300 uppercase">ADB</span></div>
											<div><span class="text-zinc-500 block">Serial</span><span class="text-zinc-300 break-all">{dev.serial || "—"}</span></div>
											<div><span class="text-zinc-500 block">State</span><span class="text-zinc-300 capitalize">{dev.state}</span></div>
											<div><span class="text-zinc-500 block">Transport ID</span><span class="text-zinc-300">{dev.transportId || "—"}</span></div>
											{#if dev.storages?.length}
												<div class="col-span-2 sm:col-span-4 flex flex-col gap-1.5 pt-1">
													<span class="text-zinc-500">Storages</span>
													{#each dev.storages as storage (storage.name)}
														{@const sPct = storage.sizeBytes > 0 ? Math.min(100, (storage.usedBytes / storage.sizeBytes) * 100) : 0}
														<div class="flex items-center justify-between gap-3">
															<span class="text-zinc-300 truncate">{storage.name}</span>
															<div class="flex items-center gap-2 shrink-0">
																{#if storage.sizeBytes > 0}
																	<div class="w-24 h-1.5 rounded-full bg-white/5 overflow-hidden"><div class="h-full rounded-full bg-white/40" style:width={`${sPct}%`}></div></div>
																	<span class="text-zinc-400 tabular-nums">{storage.used} / {storage.size}</span>
																{/if}
																{#if storage.path}
																	<Button variant="default" size="xs" onclick={() => onOpenPath(storage.path)} class="shrink-0 flex items-center gap-1.5">
																		<span>Open</span>
																		{@html icons.get("arrowTop", "size-3 text-zinc-400 rotate-45")}
																	</Button>
																{/if}
															</div>
														</div>
													{/each}
												</div>
											{/if}
										</div>
									</td>
								</tr>
							{/if}
						{/each}
					</tbody>
				</table>
			{/if}
		</div>

		<div class="flex flex-col gap-2.5 pt-2 border-t border-white/5">
			<div class="flex items-center justify-between gap-2 px-1">
				<span class="text-xs font-medium text-zinc-300">MTP Devices</span>
				<span class="text-xs text-zinc-400 tabular-nums">
					{#if allMtp.length}
						{allMtp.length} connected · {mountedMtpCount} mounted
					{:else}
						None connected
					{/if}
				</span>
			</div>

			{#if allMtp.length === 0}
				<div class="text-xs text-zinc-500 px-1 py-2">No MTP devices connected. Plug in a device and enable File Transfer (MTP).</div>
			{:else}
				<table class="w-full text-left border-collapse text-sm">
					<thead class="bg-zinc-900/50 text-xs tracking-wider text-zinc-400">
						<tr>
							<th class="py-2 pl-4 pr-2 font-medium">Device</th>
							<th class="py-2 px-3 font-medium hidden md:table-cell">Mountpoint</th>
							<th class="py-2 px-3 font-medium hidden sm:table-cell w-40">Storage</th>
							<th class="py-2 pl-3 pr-4 font-medium text-right">Actions</th>
						</tr>
					</thead>
					<tbody class="divide-y divide-white/5">
						{#each allMtp as dev (dev.id)}
							{@const isExpanded = expandedNode === dev.id}
							{@const isHighlighted = activeHighlight === dev.id}
							{@const busy = mtpBusy === dev.id}
							{@const total = (dev.storages ?? []).reduce((s, x) => s + (x.sizeBytes || 0), 0)}
							{@const used = (dev.storages ?? []).reduce((s, x) => s + (x.usedBytes || 0), 0)}
							{@const pct = total > 0 ? Math.min(100, (used / total) * 100) : 0}
							<tr data-drive-row={dev.id} onclick={() => toggleExpand(dev.id)} class="hover:bg-white/5 text-zinc-300 cursor-pointer {isHighlighted ? 'drive-blink' : isExpanded ? 'bg-white/3 transition-colors' : 'transition-colors'}">
								<td class="py-2.5 pl-4 pr-2">
									<div class="flex items-center gap-2 min-w-0">
										<span class="shrink-0 text-zinc-400">{@html icons.get("android", "size-4")}</span>
										<span class="text-xs text-zinc-200 truncate">{dev.display}</span>
										<span class="text-xs px-1.5 py-0.5 rounded bg-white/5 text-zinc-400 shrink-0">MTP</span>
									</div>
									{#if dev.vendor || dev.model || dev.deviceNode}
										<div class="text-xs text-zinc-500 truncate pl-6">
											{[dev.vendor, dev.model].filter(Boolean).join(" ") || dev.deviceNode}
										</div>
									{/if}
								</td>
								<td class="py-2.5 px-3 text-xs text-zinc-400 max-w-0 truncate hidden md:table-cell" title={dev.path || dev.uri || ""}>
									{dev.path || (dev.isMounted ? "Mounted" : "Not mounted")}
								</td>
								<td class="py-2.5 px-3 hidden sm:table-cell">
									{#if total > 0}
										<div class="flex items-center gap-2">
											<div class="grow h-1.5 rounded-full bg-white/5 overflow-hidden"><div class="h-full rounded-full bg-white/40" style:width={`${pct}%`}></div></div>
											<span class="text-xs text-zinc-400 tabular-nums w-10 text-right">{pct.toFixed(0)}%</span>
										</div>
									{:else}
										<span class="text-xs text-zinc-500">{dev.storages?.length ? `${dev.storages.length} storage` : dev.isMounted ? "Mounted" : "—"}</span>
									{/if}
								</td>
								<td class="py-2.5 pl-3 pr-4 text-right whitespace-nowrap">
									<!-- svelte-ignore a11y_click_events_have_key_events -->
									<!-- svelte-ignore a11y_no_static_element_interactions -->
									<div class="inline-flex items-center gap-1.5" onclick={(e) => e.stopPropagation()}>
										{#if dev.path}
											<Button variant="default" size="xs" onclick={() => onOpenPath(dev.path)} class="shrink-0 flex items-center gap-1.5">
												<span>Open</span>
												{@html icons.get("arrowTop", "size-3 text-zinc-400 rotate-45 mt-0.5")}
											</Button>
										{/if}
										{#if dev.canMount}
											<Button variant="default" size="xs" disabled={busy} onclick={() => mtpAction("mount", dev)} class="shrink-0 flex items-center gap-1.5">
												{@html icons.get("unmount", "size-3.5 text-zinc-400 rotate-180")}
												<span>{busy ? "Mounting..." : "Mount"}</span>
											</Button>
										{:else if dev.canUnmount}
											<Button variant="default" size="xs" disabled={busy} onclick={() => mtpAction("unmount", dev)} class="shrink-0 flex items-center gap-1.5">
												{@html icons.get("unmount", "size-3.5 text-zinc-400")}
												<span>{busy ? "Unmounting..." : "Unmount"}</span>
											</Button>
										{/if}
									</div>
								</td>
							</tr>

							{#if isExpanded}
								<tr class="bg-white/3">
									<td colspan="4" class="pl-10 pr-4 py-3">
										<div class="grid grid-cols-2 sm:grid-cols-4 gap-3 text-xs">
											<div><span class="text-zinc-500 block">Backend</span><span class="text-zinc-300 uppercase">{dev.backend}</span></div>
											<div><span class="text-zinc-500 block">USB Device</span><span class="text-zinc-300">{dev.deviceNode || "—"}</span></div>
											<div><span class="text-zinc-500 block">Serial</span><span class="text-zinc-300 break-all">{dev.serial || "—"}</span></div>
											<div><span class="text-zinc-500 block">Status</span><span class="text-zinc-300">{dev.isMounted ? "Mounted" : "Unmounted"}</span></div>
											{#if dev.uri}
												<div class="col-span-2 sm:col-span-4"><span class="text-zinc-500 block">URI</span><span class="text-zinc-400 break-all">{dev.uri}</span></div>
											{/if}
											{#if dev.storages?.length}
												<div class="col-span-2 sm:col-span-4 flex flex-col gap-1.5 pt-1">
													<span class="text-zinc-500">Storages</span>
													{#each dev.storages as storage (storage.name)}
														{@const sPct = storage.sizeBytes > 0 ? Math.min(100, (storage.usedBytes / storage.sizeBytes) * 100) : 0}
														<div class="flex items-center justify-between gap-3">
															<span class="text-zinc-300 truncate">{storage.name}</span>
															<div class="flex items-center gap-2 shrink-0">
																{#if storage.sizeBytes > 0}
																	<div class="w-24 h-1.5 rounded-full bg-white/5 overflow-hidden"><div class="h-full rounded-full bg-white/40" style:width={`${sPct}%`}></div></div>
																	<span class="text-zinc-400 tabular-nums">{storage.used} / {storage.size}</span>
																{/if}
																{#if storage.path}
																	<Button variant="default" size="xs" onclick={() => onOpenPath(storage.path)} class="shrink-0 flex items-center gap-1.5">
																		<span>Open</span>
																		{@html icons.get("arrowTop", "size-3 text-zinc-400 rotate-45")}
																	</Button>
																{/if}
															</div>
														</div>
													{/each}
												</div>
											{/if}
										</div>
									</td>
								</tr>
							{/if}
						{/each}
					</tbody>
				</table>
			{/if}
		</div>

		<div class="flex flex-col gap-2.5 pt-2 border-t border-white/5">
			<div class="flex items-center justify-between gap-2 px-1">
				<span class="text-xs font-medium text-zinc-300">Containers (Docker / Podman)</span>
				<span class="text-xs text-zinc-400 tabular-nums">
					{containers.length ? `${containers.length} found` : "None detected"}
				</span>
			</div>
			{#if !containers.length}
				<div class="px-4 py-3 text-xs text-zinc-500">No Docker or Podman containers found.</div>
			{:else}
				<div class="h-64 overflow-y-auto">
					<table class="w-full text-left border-collapse text-sm">
						<thead class="sticky top-0 z-10 bg-zinc-950 text-xs tracking-wider text-zinc-400">
							<tr>
								<th class="py-2 pl-4 pr-2 font-medium">Container</th>
								<th class="py-2 px-3 font-medium">Image</th>
								<th class="py-2 px-3 font-medium">Status</th>
								<th class="py-2 pl-3 pr-4 font-medium text-right">Actions</th>
							</tr>
						</thead>
						<tbody class="divide-y divide-white/5">
							{#each containers as c (c.id || c.name)}
								<tr class="hover:bg-white/5 transition-colors text-zinc-300">
									<td class="py-2.5 pl-4 pr-2 max-w-0">
										<div class="flex items-center gap-2.5 min-w-0">
											<span class="shrink-0 text-zinc-400">{@html icons.get("squareStack3", "size-4")}</span>
											<div class="min-w-0">
												<div class="text-zinc-100 text-xs truncate">{c.name}</div>
												<div class="text-xs text-zinc-500 capitalize">{c.engine} · {c.id}</div>
											</div>
										</div>
									</td>
									<td class="py-2.5 px-3 text-xs text-zinc-400 truncate max-w-48">{c.image || "—"}</td>
									<td class="py-2.5 px-3 text-xs whitespace-nowrap">
										<span class={c.running ? "text-emerald-400" : "text-zinc-500"}>{c.status || c.state}</span>
									</td>
									<td class="py-2.5 pl-3 pr-4 text-right whitespace-nowrap">
										<Button variant="default" size="xs" disabled={!c.running} onclick={() => onOpenPath(c.path)} title={c.running ? c.path : "Start container to browse"} class="inline-flex items-center gap-1.5 disabled:opacity-40">
											<span>Open</span>
											{@html icons.get("arrowTop", "size-3 text-zinc-400 rotate-45")}
										</Button>
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			{/if}
		</div>

		<div class="flex flex-col gap-2.5 pt-2 border-t border-white/5">
			<div class="flex items-center justify-between gap-2 px-1">
				<span class="text-xs font-medium text-zinc-300">VM Disks & VHDs</span>
				<span class="text-xs text-zinc-400 tabular-nums">
					{vhds.length ? `${vhds.length} found` : "None indexed"}
				</span>
			</div>
			{#if !vhds.length}
				<div class="px-4 py-3 text-xs text-zinc-500">No VHD, VHDX, VMDK, VDI, QCOW2, or ISO images found in the index.</div>
			{:else}
				<div class="h-64 overflow-y-auto">
					<table class="w-full text-left border-collapse text-sm">
						<thead class="sticky top-0 z-10 bg-zinc-950 text-xs tracking-wider text-zinc-400">
							<tr>
								<th class="py-2 pl-4 pr-2 font-medium">Image</th>
								<th class="py-2 px-3 font-medium">Format</th>
								<th class="py-2 px-3 font-medium text-right">Size</th>
								<th class="py-2 pl-3 pr-4 font-medium text-right">Actions</th>
							</tr>
						</thead>
						<tbody class="divide-y divide-white/5">
							{#each vhds as img (img.path)}
								<tr class="hover:bg-white/5 transition-colors text-zinc-300">
									<td class="py-2.5 pl-4 pr-2 max-w-0">
										<div class="flex items-center gap-2.5 min-w-0">
											<span class="shrink-0 text-zinc-400">{@html icons.get("drive", "size-4")}</span>
											<div class="min-w-0">
												<div class="text-zinc-100 text-xs truncate">{img.name}</div>
												<div class="text-xs text-zinc-500 truncate" title={img.path}>{img.parent}</div>
											</div>
										</div>
									</td>
									<td class="py-2.5 px-3 text-xs text-zinc-400 whitespace-nowrap">{img.format || "—"}</td>
									<td class="py-2.5 px-3 text-xs text-zinc-300 text-right tabular-nums whitespace-nowrap">{formatBytes(img.sizeBytes || 0, 1)}</td>
									<td class="py-2.5 pl-3 pr-4 text-right whitespace-nowrap">
										<Button variant="default" size="xs" onclick={() => onOpenPath(img.openPath)} title={img.openPath} class="inline-flex items-center gap-1.5">
											<span>Browse</span>
											{@html icons.get("arrowTop", "size-3 text-zinc-400 rotate-45")}
										</Button>
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			{/if}
		</div>

		<div class="flex flex-col gap-2.5 pt-2 border-t border-white/5">
			<div class="flex items-center justify-between gap-2 px-1">
				<span class="text-xs font-medium text-zinc-300">Swap</span>
				<span class="text-xs text-zinc-400 tabular-nums">
					{#if allSwaps.length}
						{allSwaps.length} active · {formatBytes(swapUsedBytes, 1)} / {formatBytes(swapTotalBytes, 1)} used
					{:else}
						Inactive
					{/if}
				</span>
			</div>

			{#if allSwaps.length === 0}
				<div class="text-xs text-zinc-500 px-1 py-2">No active swap files or partitions found.</div>
			{:else}
				<table class="w-full text-left border-collapse text-sm">
					<thead class="bg-zinc-900/50 text-xs tracking-wider text-zinc-400">
						<tr>
							<th class="py-2 pl-4 pr-2 font-medium">Path / Device</th>
							<th class="py-2 px-3 font-medium">Type</th>
							<th class="py-2 px-3 font-medium hidden md:table-cell">Priority</th>
							<th class="py-2 px-3 font-medium hidden sm:table-cell w-40">Usage</th>
							<th class="py-2 pl-3 pr-4 font-medium text-right">Size</th>
						</tr>
					</thead>
					<tbody class="divide-y divide-white/5">
						{#each allSwaps as swap (swap.path)}
							{@const swapPct = swap.sizeBytes > 0 ? Math.min(100, (swap.usedBytes / swap.sizeBytes) * 100) : 0}
							<tr class="hover:bg-white/5 transition-colors text-zinc-300">
								<td class="py-2.5 pl-4 pr-2">
									<div class="flex items-center gap-2 min-w-0">
										<span class="text-xs text-zinc-200 truncate">{swap.path}</span>
										{#if swap.isFile}
											<span class="text-xs px-1.5 py-0.5 rounded bg-white/5 text-zinc-400">File</span>
										{/if}
									</div>
									<div class="text-xs text-zinc-500 tabular-nums">{swap.avail} free · {swap.used} used</div>
								</td>
								<td class="py-2.5 px-3 text-xs text-zinc-400 capitalize">{swap.type}</td>
								<td class="py-2.5 px-3 text-xs text-zinc-400 tabular-nums hidden md:table-cell">{swap.priority}</td>
								<td class="py-2.5 px-3 hidden sm:table-cell">
									<div class="flex items-center gap-2">
										<div class="grow h-1.5 rounded-full bg-white/5 overflow-hidden"><div class="h-full rounded-full bg-white/40" style:width={`${swapPct}%`}></div></div>
										<span class="text-xs text-zinc-400 tabular-nums w-10 text-right">{swap.usePercent}</span>
									</div>
								</td>
								<td class="py-2.5 pl-3 pr-4 text-xs text-zinc-200 text-right whitespace-nowrap tabular-nums">{swap.size}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			{/if}
		</div>
	</div>

	<div class="w-full h-fit text-xs p-2 px-4 bg-zinc-950/50 rounded-b-2xl rounded-t-sm flex items-center justify-between text-zinc-400 tabular-nums shrink-0">
		<span>
			{allDrives.length} partitions detected · {mountedCount} mounted{#if allMtp.length}
				· {allMtp.length} MTP{/if}{#if allSwaps.length}
				· {allSwaps.length} swap{/if}
		</span>
		<span>
			{formatBytes(totalUsedBytes, 1)} used across mounted · {formatBytes(totalBytes, 1)} total{#if swapTotalBytes > 0}
				· {formatBytes(swapUsedBytes, 1)} swap used{/if}
		</span>
	</div>

	<NtfsModal
		info={ntfsPrompt}
		busy={driveBusy !== null}
		onChoose={(mode) => {
			const drive = ntfsPrompt?.drive;
			if (drive) blockAction(drive, mode);
		}}
		onClose={() => (ntfsPrompt = null)} />

	<UnmountBusyModal
		info={busyPrompt}
		busy={driveBusy !== null}
		onKillAll={killBlockers}
		onRetry={() => {
			const drive = busyPrompt?.drive;
			if (drive) blockAction(drive);
		}}
		onClose={() => (busyPrompt = null)} />

	{#if smartModal}
		<Modal
			size="xl"
			positioned="absolute"
			ariaLabel={`SMART details for ${smartModal}`}
			eyebrow={`SMART health${smartData?.protocol ? ` · ${smartData.protocol}` : ""}`}
			title={smartData?.model || smartModal}
			badge={smartData?.ok && smartData.passed !== null ? (smartData.passed ? "Healthy" : "At risk") : ""}
			badgeClass={smartData?.passed ? "bg-white/5 text-emerald-300" : "bg-white/5 text-red-400"}
			subtitle={`${smartModal}${smartData?.ok && smartData.fetchedAt ? ` · ${smartData.cached ? "Cached" : "Updated"} ${formatSmartDate(smartData.fetchedAt)}` : ""}`}
			class="h-full max-h-[81.5vh]"
			onClose={closeSmart}>
			{#snippet headerActions()}
				{#if smartData?.ok}
					<Button
						variant="icon"
						size="icon-lg"
						disabled={smartLoading || smartAuthenticating}
						onclick={() => openSmart(smartModal, { elevated: Boolean(smartData.refreshNeedsAuth || smartData.cached), refresh: true })}
						title={smartData.cached || smartData.refreshNeedsAuth ? "Authenticate to update snapshot" : "Refresh"}>
						{@html icons.get("rotateLeft", "size-4")}
					</Button>
				{:else}
					<Button variant="icon" size="icon-lg" disabled={smartLoading} onclick={() => openSmart(smartModal, { refresh: true })} title="Retry">
						{@html icons.get("rotateLeft", "size-4")}
					</Button>
				{/if}
			{/snippet}

			{#if smartData?.ok && smartTabs.length > 1}
				<div class="px-6 mb-4 flex items-center justify-between gap-3 shrink-0">
					<Tabs bind:value={smartTab} items={smartTabs} class="scale-75 -ml-9" />
					{#if smartData.cached}
						<Button variant="pill" size="none" disabled={smartAuthenticating} onclick={() => openSmart(smartModal, { elevated: true, refresh: true })} class="px-3.5 py-2 border border-white/5 text-xs text-zinc-200 shrink-0">
							{smartAuthenticating ? "Waiting for system prompt…" : "Update snapshot"}
						</Button>
					{/if}
				</div>
			{/if}

			<div use:hoverScroll class="px-6 pb-6 overflow-y-auto max-h-[60vh] flex flex-col gap-5 min-h-0 select-text">
				{#if smartLoading}
					<div class="grid grid-cols-2 sm:grid-cols-4 gap-1 rounded-2xl overflow-hidden">
						{#each Array(4) as _}
							<div class="h-18 bg-white/5 animate-pulse"></div>
						{/each}
					</div>
					<div class="flex flex-col gap-0.5 rounded-2xl overflow-hidden">
						{#each Array(5) as _}
							<div class="h-10 bg-white/3 animate-pulse"></div>
						{/each}
					</div>
				{:else if smartData && !smartData.ok}
					<div class="p-6 rounded-2xl bg-white/5 flex flex-col items-start gap-3">
						<div class="flex items-center gap-2.5 text-sm font-medium {smartData.permissionDenied ? 'text-zinc-100' : 'text-red-400'}">
							<span class="size-8 rounded-full bg-white/5 flex items-center justify-center text-zinc-300 shrink-0">
								{@html icons.get(smartData.permissionDenied ? "shieldKey" : "caution", "size-4")}
							</span>
							<span>{smartData.permissionDenied ? "Permission required" : "Unable to read SMART data"}</span>
						</div>
						<p class="text-xs text-zinc-300 leading-relaxed">{smartData.error}</p>
						{#if smartData.hint}
							<p class="text-xs text-zinc-500 leading-relaxed">{smartData.hint}</p>
						{/if}
						{#if smartData.permissionDenied}
							<div class="pt-1 flex items-center gap-2">
								<Button variant="pill-primary" size="md" disabled={smartAuthenticating} onclick={() => openSmart(smartModal, { elevated: true, refresh: true })} class="gap-2">
									{@html icons.get("shieldKey", "size-3.5")}
									<span>{smartAuthenticating ? "Waiting for authentication…" : "Request access"}</span>
								</Button>
							</div>
						{/if}
					</div>
				{:else if smartData?.ok}
					{#if smartTab === "Overview"}
						<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-1 rounded-2xl overflow-hidden min-h-fit">
							<div class="p-3.5 bg-zinc-950/60 flex flex-col gap-0.5 rounded-sm">
								<span class="text-xs text-zinc-500">Health</span>
								<span class="text-sm font-medium {smartData.passed === false ? 'text-red-400' : smartData.passed === true ? 'text-emerald-300' : 'text-zinc-200'}">
									{smartData.passed === true ? "Healthy" : smartData.passed === false ? "Failing" : "Unknown"}
								</span>
							</div>
							<div class="p-3.5 bg-zinc-950/60 flex flex-col gap-0.5 rounded-sm">
								<span class="text-xs text-zinc-500">Temperature</span>
								<span class="text-sm font-medium text-zinc-100 tabular-nums">{smartData.temperature != null ? `${smartData.temperature} °C` : "—"}</span>
							</div>
							<div class="p-3.5 bg-zinc-950/60 flex flex-col gap-0.5 rounded-sm">
								<span class="text-xs text-zinc-500">Power-on time</span>
								<span class="text-sm font-medium text-zinc-100 tabular-nums">{smartData.powerOnHours != null ? `${smartData.powerOnHours.toLocaleString()} h` : "—"}</span>
							</div>
							<div class="p-3.5 bg-zinc-950/60 flex flex-col gap-0.5 rounded-sm">
								<span class="text-xs text-zinc-500">Power cycles</span>
								<span class="text-sm font-medium text-zinc-100 tabular-nums">{smartData.powerCycles != null ? smartData.powerCycles.toLocaleString() : "—"}</span>
							</div>
						</div>

						{#if smartData.nvme?.percentageUsed != null}
							{@const wear = Math.min(100, Math.max(0, smartData.nvme.percentageUsed))}
							<div class="flex flex-col gap-2">
								<div class="flex items-center justify-between text-xs px-1">
									<span class="text-zinc-400">Drive life used</span>
									<span class="text-zinc-200 tabular-nums">{smartData.nvme.percentageUsed}%</span>
								</div>
								<Progress progress={wear} paused={true} class="gap-1" />
							</div>
						{/if}

						<div class="flex flex-col">
							<span class="text-xs text-zinc-400 pl-1 mb-2">Device information</span>
							<div class="flex flex-col gap-0.5">
								{#each [["Model", smartData.model], ["Family", smartData.family], ["Serial number", smartData.serial], ["Firmware", smartData.firmware], ["Capacity", smartData.capacity], ["Sector size", smartData.sectorSize], ["Interface", [smartData.interfaceSpeed, smartData.version]
											.filter(Boolean)
											.join(" · ") || null], ["Form factor", smartData.formFactor], ["Media", smartData.rotationRate === 0 ? "Solid state (SSD)" : smartData.rotationRate ? `${smartData.rotationRate} RPM` : smartData.protocol]].filter(([, v]) => v != null && v !== "") as [label, value] (label)}
									<div class="px-4 py-2.5 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950/60 flex items-center justify-between gap-4 text-xs">
										<span class="text-zinc-500 shrink-0">{label}</span>
										<span class="text-zinc-200 text-right break-all tabular-nums">{value}</span>
									</div>
								{/each}
							</div>
						</div>
					{:else if smartTab === "Details"}
						{#if smartData.nvme}
							{@const n = smartData.nvme}
							<div class="flex flex-col">
								<span class="text-xs text-zinc-400 pl-1 mb-2">NVMe health log</span>
								<div class="flex flex-col gap-0.5">
									{#each [["Critical warning", n.criticalWarning > 0 ? `0x${n.criticalWarning.toString(16)}` : "None", n.criticalWarning > 0], ["Life used", n.percentageUsed != null ? `${n.percentageUsed}%` : null, n.percentageUsed >= 90], ["Available spare", n.availableSpare != null ? `${n.availableSpare}%${n.availableSpareThreshold != null ? ` (threshold ${n.availableSpareThreshold}%)` : ""}` : null, false], ["Data read", n.dataRead, false], ["Data written", n.dataWritten, false], ["Unsafe shutdowns", n.unsafeShutdowns != null ? n.unsafeShutdowns.toLocaleString() : null, false], ["Media errors", n.mediaErrors != null ? n.mediaErrors.toLocaleString() : null, n.mediaErrors > 0], ["Error log entries", n.numErrLogEntries != null ? n.numErrLogEntries.toLocaleString() : null, false], ["Controller busy time", n.controllerBusyTime != null ? `${n.controllerBusyTime.toLocaleString()} min` : null, false]].filter(([, v]) => v != null) as [label, value, alert] (label)}
										<div class="px-4 py-2.5 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950/60 flex items-center justify-between gap-4 text-xs">
											<span class="text-zinc-500 shrink-0">{label}</span>
											<span class="tabular-nums text-right {alert ? 'text-red-400' : 'text-zinc-200'}">{value}</span>
										</div>
									{/each}
								</div>
							</div>
						{/if}

						{#if smartData.ata?.length}
							<div class="flex flex-col">
								<span class="text-xs text-zinc-400 pl-1 mb-2">SMART attributes</span>
								<div class="rounded-xl bg-zinc-950/60 overflow-x-auto">
									<table class="w-full text-left border-collapse text-xs">
										<thead class="bg-zinc-900/50 text-zinc-400">
											<tr>
												<th class="py-2 pl-4 pr-2 font-medium">ID</th>
												<th class="py-2 px-2 font-medium">Attribute</th>
												<th class="py-2 px-2 font-medium text-right">Value</th>
												<th class="py-2 px-2 font-medium text-right">Worst</th>
												<th class="py-2 px-2 font-medium text-right">Thresh</th>
												<th class="py-2 px-2 font-medium hidden sm:table-cell">Type</th>
												<th class="py-2 px-2 font-medium hidden md:table-cell">Updated</th>
												<th class="py-2 pl-2 pr-4 font-medium text-right">Raw</th>
											</tr>
										</thead>
										<tbody class="divide-y divide-white/5 tabular-nums">
											{#each smartData.ata as attr (attr.id)}
												<tr class="hover:bg-white/5 transition-colors {attr.failed ? 'text-red-400' : 'text-zinc-300'}">
													<td class="py-2 pl-4 pr-2 text-zinc-500">{attr.id}</td>
													<td class="py-2 px-2">{attr.name}</td>
													<td class="py-2 px-2 text-right">{attr.value}</td>
													<td class="py-2 px-2 text-right text-zinc-400">{attr.worst}</td>
													<td class="py-2 px-2 text-right text-zinc-500">{attr.thresh}</td>
													<td class="py-2 px-2 text-zinc-500 hidden sm:table-cell">{attr.type}</td>
													<td class="py-2 px-2 text-zinc-500 hidden md:table-cell">{attr.updated}</td>
													<td class="py-2 pl-2 pr-4 text-right">{attr.raw}</td>
												</tr>
											{/each}
										</tbody>
									</table>
								</div>
							</div>
						{/if}

						{#if smartData.selfTests?.length}
							<div class="flex flex-col">
								<span class="text-xs text-zinc-400 pl-1 mb-2">Self-tests</span>
								<div class="flex flex-col gap-0.5">
									{#each smartData.selfTests as test, idx (idx)}
										<div class="px-4 py-2.5 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950/60 flex items-center justify-between gap-4 text-xs">
											<span class="text-zinc-200">{test.type}</span>
											<span class="text-zinc-400 tabular-nums text-right">{test.status}{test.hours != null ? ` · ${test.hours.toLocaleString()} h` : ""}</span>
										</div>
									{/each}
								</div>
							</div>
						{/if}

						{#if smartData.messages?.length}
							<div class="flex flex-col">
								<span class="text-xs text-zinc-400 pl-1 mb-2">Messages</span>
								<div class="flex flex-col gap-0.5">
									{#each smartData.messages as msg, idx (idx)}
										<div class="px-4 py-2.5 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950/60 text-xs {msg.severity === 'error' ? 'text-red-400' : 'text-zinc-400'}">
											{msg.string}
										</div>
									{/each}
								</div>
							</div>
						{/if}
					{:else if smartTab === "All fields" && smartData.raw}
						<div class="flex flex-col gap-3">
							<div class="flex items-center gap-2">
								<input type="text" bind:value={smartFilter} placeholder="Filter fields…" class="grow min-w-0 px-3 py-2 bg-white/5 rounded-lg text-xs text-zinc-200 placeholder:text-zinc-500 outline-none" />
								<Button variant="default" size="none" onclick={copySmartJson} class="px-3 py-2 text-xs shrink-0">
									{smartCopied ? "Copied" : "Copy JSON"}
								</Button>
								<Button variant="default" size="none" onclick={() => (smartShowRaw = !smartShowRaw)} class="px-3 py-2 text-xs shrink-0">
									{smartShowRaw ? "List" : "JSON"}
								</Button>
							</div>

							{#if smartShowRaw}
								<pre class="p-4 rounded-xl bg-zinc-950/60 text-xs text-zinc-300 overflow-x-auto max-h-96 whitespace-pre-wrap break-all font-sans">{JSON.stringify(smartData.raw, null, 2)}</pre>
							{:else}
								<div class="flex flex-col gap-0.5">
									{#each allSmartRows as [key, val] (key)}
										<div class="px-4 py-2 rounded-sm first:rounded-t-xl last:rounded-b-xl bg-zinc-950/60 flex items-start justify-between gap-4 text-xs hover:bg-white/5 transition-colors">
											<span class="text-zinc-500 break-all w-1/2">{key}</span>
											<span class="text-zinc-200 break-all text-right tabular-nums w-1/2">{val}</span>
										</div>
									{/each}
									{#if allSmartRows.length === 0}
										<div class="py-8 text-center text-xs text-zinc-500">No matching fields</div>
									{/if}
								</div>
							{/if}
						</div>
					{/if}
				{/if}
			</div>
		</Modal>
	{/if}
</main>

<style>
	@keyframes drive-blink {
		0%,
		100% {
			background-color: transparent;
		}
		50% {
			background-color: rgba(255, 255, 255, 0.08);
		}
	}

	.drive-blink {
		animation: drive-blink 0.45s ease-in-out 5;
	}
</style>
