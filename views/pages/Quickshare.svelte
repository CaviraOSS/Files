<script>
	import { onMount } from "svelte";
	import { PUBLIC_APP_HOST, isTauri, tauriInvoke, tauriListen, fileUrl as apiFileUrl } from "#lib/utils/api.js";
	import { apiFetchFiles } from "#lib/utils/files.js";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import { formatBytes, formatDate } from "#lib/utils/format.js";
	import PageHeader from "#lib/components/PageHeader.svelte";
	import Button from "#lib/components/Button.svelte";
	import Dropdown from "#lib/components/Dropdown.svelte";
	import Progress from "#lib/components/Progress.svelte";
	import DirPicker from "#lib/components/DirPicker.svelte";

	const availabilityOptions = [
		{ id: "everyone", label: "Everyone" },
		{ id: "ten-minutes", label: "Everyone for 10 minutes" },
		{ id: "while-active", label: "Everyone while Quickshare is open" },
		{ id: "nobody", label: "Nobody" },
	];

	let errorMsg = $state("");
	let config = $state({
		name: "",
		port: 45678,
		path: "",
		availability: "nobody",
		listenUntil: null,
	});
	let status = $state({
		running: false,
		address: null,
		downloadPath: null,
		error: null,
		pending: [],
		transfers: [],
	});
	let loading = $state(true);
	let showPathPicker = $state(false);
	let saving = $state(false);
	let busyRequestId = $state(null);
	let pathDraft = $state("");
	let pathFocused = $state(false);
	let pathSuggestionIndex = $state(0);
	let pathCache = $state({});
	let pathSuggestionError = $state("");
	let pageActive = false;
	let lastSavedKey = $state(null);

	const isImage = (name = "") => /\.(png|jpe?g|webp|gif|avif)$/i.test(name);
	const fileUrl = (filePath) => (isTauri ? apiFileUrl(filePath) : `${PUBLIC_APP_HOST}/api/v1/quickshare/file?path=${encodeURIComponent(filePath)}`);

	function serializeSettings(cfg, draftPath) {
		return JSON.stringify({
			name: String(cfg.name || "").trim(),
			port: Number(cfg.port),
			path: String(draftPath || cfg.path || "").trim(),
			availability: cfg.availability,
		});
	}

	const parsedPathDraft = $derived.by(() => {
		const normalized = pathDraft.replace(/\\/g, "/");
		const slash = normalized.lastIndexOf("/");
		let parent = slash < 0 ? "." : slash === 0 ? "/" : normalized.slice(0, slash);
		if (slash === 2 && /^[a-z]:\//i.test(normalized)) parent = normalized.slice(0, 3);
		return { parent, query: normalized.slice(slash + 1).toLowerCase() };
	});

	const pathSuggestions = $derived.by(() => {
		if (!pathFocused) return [];
		const { parent, query } = parsedPathDraft;
		return (pathCache[parent] || [])
			.filter((item) => item.isDirectory && item.name.toLowerCase().startsWith(query))
			.sort((a, b) => a.name.localeCompare(b.name))
			.map((item) => ({
				name: item.name,
				fullPath: parent === "." ? item.name : parent === "/" ? `/${item.name}` : `${parent.replace(/\/$/, "")}/${item.name}`,
			}));
	});

	$effect(() => {
		if (!pathFocused) return;
		const { parent } = parsedPathDraft;
		if (pathCache[parent]) return;
		const controller = new AbortController();
		const timer = setTimeout(async () => {
			try {
				const directories = await apiFetchFiles(parent, controller.signal);
				if (!controller.signal.aborted) {
					pathCache = { ...pathCache, [parent]: directories };
					pathSuggestionError = "";
				}
			} catch (error) {
				if (!controller.signal.aborted) pathSuggestionError = error.message;
			}
		}, 120);
		return () => {
			clearTimeout(timer);
			controller.abort();
		};
	});

	$effect(() => {
		if (loading || lastSavedKey === null) return;

		const name = String(config.name || "").trim();
		const port = Number(config.port);
		const path = String(pathDraft || config.path || "").trim();
		const availability = config.availability;

		const currentKey = JSON.stringify({ name, port, path, availability });
		if (currentKey === lastSavedKey) return;
		if (!name || !path || !Number.isInteger(port) || port < 1 || port > 65535) return;

		let prevAvail;
		try {
			prevAvail = JSON.parse(lastSavedKey)?.availability;
		} catch {}
		if (availability !== prevAvail) {
			saveConfig({ ...config, name, port, path, availability }, currentKey);
			return;
		}

		const timer = setTimeout(() => {
			saveConfig({ ...config, name, port, path, availability }, currentKey);
		}, 2000);

		return () => clearTimeout(timer);
	});

	function updateSnapshot(next) {
		const prevById = new Map(status.transfers.map((t) => [t.id, t]));
		const mergedTransfers = (next.transfers ?? []).map((tx) => {
			const prev = prevById.get(tx.id);
			if (!prev || tx.status !== "receiving") return tx;
			return {
				...tx,
				lastTickAt: prev.lastTickAt ?? tx.startedAt,
				lastTickBytes: prev.lastTickBytes ?? tx.receivedBytes ?? 0,
				speedBps: prev.speedBps ?? 0,
				speedMbps: prev.speedMbps ?? 0,
			};
		});
		status = {
			running: Boolean(next.running),
			address: next.address ?? null,
			downloadPath: next.downloadPath ?? config.path,
			error: next.error ?? null,
			pending: next.pending ?? [],
			transfers: mergedTransfers,
		};
		if (next.error) errorMsg = next.error;
		else if (status.running) errorMsg = "";
	}

	async function refreshStatus() {
		if (isTauri) {
			updateSnapshot(await tauriInvoke("quickshare_status"));
			return;
		}
		const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare/status`);
		const data = await response.json().catch(() => ({}));
		if (!response.ok) throw new Error(data.error || `Unable to load receiver status (${response.status})`);
		updateSnapshot(data);
	}

	function handleQuickshareEvent(event) {
		if (event.type === "snapshot") {
			updateSnapshot(JSON.parse(event.data));
			return;
		}
		const update = JSON.parse(event.data);
		if (update.type === "request") {
			status.pending = [...status.pending.filter((item) => item.id !== update.request.id), update.request];
		} else if (update.type === "accepted") {
			status.pending = status.pending.filter((item) => item.id !== update.id);
			const now = Date.now();
			const transfer = {
				id: update.id,
				sender: update.request?.sender || "Nearby device",
				status: "receiving",
				totalBytes: update.request?.totalBytes || 0,
				receivedBytes: 0,
				totalItems: update.totalItems || 0,
				savedFiles: [],
				fileProgress: {},
				startedAt: now,
				lastTickAt: now,
				lastTickBytes: 0,
				speedBps: 0,
				speedMbps: 0,
			};
			status.transfers = [transfer, ...status.transfers.filter((item) => item.id !== update.id)].slice(0, 12);
		} else if (update.type === "progress") {
			const now = Date.now();
			status.transfers = status.transfers.map((transfer) => {
				if (transfer.id !== update.id) return transfer;

				const fileProgress = {
					...transfer.fileProgress,
					[update.name]: { receivedBytes: update.receivedBytes, totalBytes: update.totalBytes },
				};
				const fpList = Object.values(fileProgress);
				const receivedBytes = fpList.reduce((total, file) => total + (file.receivedBytes || 0), 0);
				const sumTotal = fpList.reduce((total, file) => total + (file.totalBytes || 0), 0);
				const totalBytes = transfer.totalBytes > 0 ? Math.max(transfer.totalBytes, sumTotal) : sumTotal;

				let { lastTickAt = transfer.startedAt, lastTickBytes = 0, speedBps = 0, speedMbps = 0 } = transfer;
				const elapsedMs = now - lastTickAt;

				if (elapsedMs >= 300) {
					const instantBps = Math.max(0, ((receivedBytes - lastTickBytes) * 1000) / elapsedMs);
					speedBps = speedBps > 0 ? speedBps * 0.6 + instantBps * 0.4 : instantBps;
					speedMbps = (speedBps * 8) / 1_000_000;
					lastTickAt = now;
					lastTickBytes = receivedBytes;
				} else if (speedBps === 0 && now > transfer.startedAt) {
					speedBps = (receivedBytes * 1000) / Math.max(1, now - transfer.startedAt);
					speedMbps = (speedBps * 8) / 1_000_000;
				}

				return {
					...transfer,
					fileProgress,
					receivedBytes,
					totalBytes,
					currentFile: update.name,
					lastTickAt,
					lastTickBytes,
					speedBps,
					speedMbps,
				};
			});
		} else if (update.type === "file") {
			status.transfers = status.transfers.map((transfer) => (transfer.id === update.id ? { ...transfer, savedFiles: [...transfer.savedFiles, update.file] } : transfer));
		} else if (update.type === "complete") {
			status.transfers = status.transfers.map((transfer) => (transfer.id === update.id ? { ...transfer, status: "completed", savedFiles: update.files, completedAt: Date.now() } : transfer));
		} else if (update.type === "declined" || update.type === "disconnected") {
			status.pending = status.pending.filter((item) => item.id !== update.id);
			status.transfers = status.transfers.map((transfer) => (transfer.id === update.id && transfer.status === "receiving" ? { ...transfer, status: update.type, completedAt: Date.now() } : transfer));
		} else if (update.type === "error") {
			if (update.id) {
				status.transfers = status.transfers.map((transfer) => (transfer.id === update.id ? { ...transfer, status: "failed", error: update.message, completedAt: Date.now() } : transfer));
			} else {
				status.error = update.message;
				errorMsg = update.message;
			}
		} else if (update.type === "service") {
			status.running = update.running;
			status.address = update.running ? { ip: update.ip, port: update.port } : null;
			status.downloadPath = update.downloadDir || config.path;
			if (update.running) {
				status.error = null;
				errorMsg = "";
			}
		} else if (update.type === "expired") {
			config.availability = "nobody";
			config.listenUntil = null;
			lastSavedKey = serializeSettings(config, pathDraft);
			status.running = false;
			status.address = null;
		}
	}

	async function setPageActive(active) {
		if (isTauri) return tauriInvoke("quickshare_active", { active });
		const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare/active`, {
			method: "POST",
			headers: { "Content-Type": "application/json" },
			body: JSON.stringify({ active }),
		});
		const data = await response.json().catch(() => ({}));
		if (!response.ok) throw new Error(data.error || `Unable to update receiver state (${response.status})`);
		return data;
	}

	async function saveConfig(payload, submittedKey) {
		saving = true;
		errorMsg = "";
		try {
			let data;
			if (isTauri) {
				data = await tauriInvoke("quickshare_post", { body: payload });
			} else {
				const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare`, {
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify(payload),
				});
				data = await response.json().catch(() => ({}));
				if (!response.ok) throw new Error(data.error || `Unable to save Quickshare settings (${response.status})`);
			}

			if (serializeSettings(config, pathDraft) === submittedKey) {
				config = data.data;
				pathDraft = config.path;
				lastSavedKey = serializeSettings(config, pathDraft);
			} else {
				lastSavedKey = submittedKey;
			}

			pageActive = data.data.availability === "while-active";
			await setPageActive(pageActive);
			await refreshStatus();
		} catch (error) {
			errorMsg = error.message;
		} finally {
			saving = false;
		}
	}

	async function decide(request, decision) {
		busyRequestId = request.id;
		errorMsg = "";
		try {
			if (isTauri) {
				await tauriInvoke("quickshare_decision", { requestId: request.id, decision });
			} else {
				const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare/decision`, {
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify({ requestId: request.id, decision }),
				});
				const data = await response.json().catch(() => ({}));
				if (!response.ok) throw new Error(data.error || `Unable to ${decision} share (${response.status})`);
			}
			status.pending = status.pending.filter((item) => item.id !== request.id);
			await refreshStatus();
		} catch (error) {
			errorMsg = error.message;
		} finally {
			busyRequestId = null;
		}
	}

	function handlePathKeydown(event) {
		if (event.key === "Escape") {
			pathFocused = false;
			return;
		}
		if ((event.key === "ArrowDown" || event.key === "ArrowUp") && pathSuggestions.length) {
			event.preventDefault();
			const direction = event.key === "ArrowDown" ? 1 : -1;
			pathSuggestionIndex = (pathSuggestionIndex + direction + pathSuggestions.length) % pathSuggestions.length;
		} else if ((event.key === "Tab" || event.key === "Enter") && pathSuggestions.length && pathSuggestions[pathSuggestionIndex]) {
			event.preventDefault();
			pathDraft = `${pathSuggestions[pathSuggestionIndex].fullPath.replace(/\/$/, "")}/`;
		}
	}

	function transferPercent(transfer) {
		return transfer.totalBytes > 0 ? Math.min(100, Math.round((transfer.receivedBytes / transfer.totalBytes) * 100)) : 0;
	}

	onMount(() => {
		let mounted = true;
		let eventSource;
		let unlisten;

		async function initialize() {
			try {
				let data;
				if (isTauri) {
					data = await tauriInvoke("quickshare_get");
				} else {
					const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare`);
					data = await response.json().catch(() => ({}));
					if (!response.ok) throw new Error(data.error || `Unable to load Quickshare settings (${response.status})`);
				}
				if (!mounted) return;
				config = data.data;
				pathDraft = config.path;
				lastSavedKey = serializeSettings(config, pathDraft);
				if (config.availability === "while-active") {
					await setPageActive(true);
					if (!mounted) {
						await setPageActive(false);
						return;
					}
					pageActive = true;
				}
				await refreshStatus();
				if (!mounted) return;
				if (isTauri) {
					unlisten = await tauriListen("quickshare-event", (ev) => {
						handleQuickshareEvent({ type: "update", data: JSON.stringify(ev.payload) });
					});
				} else {
					eventSource = new EventSource(`${PUBLIC_APP_HOST}/api/v1/quickshare/events`);
					eventSource.addEventListener("snapshot", handleQuickshareEvent);
					eventSource.addEventListener("update", handleQuickshareEvent);
					eventSource.onerror = () => {
						status.error = "Live receiver updates disconnected";
					};
				}
			} catch (error) {
				if (mounted) errorMsg = error.message;
			} finally {
				if (mounted) loading = false;
			}
		}

		initialize();
		return () => {
			mounted = false;
			eventSource?.close();
			unlisten?.();
			if (pageActive) {
				if (isTauri) {
					tauriInvoke("quickshare_active", { active: false }).catch(() => {});
				} else {
					fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare/active`, {
						method: "POST",
						headers: { "Content-Type": "application/json" },
						body: JSON.stringify({ active: false }),
						keepalive: true,
					}).catch(() => {});
				}
				pageActive = false;
			}
		};
	});

	function formatMbps(mbps = 0) {
		if (!mbps || mbps < 0.05) return "0 Mbps";
		return `${mbps >= 10 ? Math.round(mbps) : mbps.toFixed(1)} Mbps`;
	}
</script>

<main class="grow flex flex-col gap-1 pb-2 pr-2 min-w-0 select-none overflow-hidden">
	<PageHeader icon="quickshare" title="Quickshare" badge={status.running ? "Broadcasting" : "Not broadcasting"} error={errorMsg} />

	<div class="grow flex gap-1 min-h-0 overflow-hidden">
		<aside use:hoverScroll class="w-80 max-w-[42vw] shrink-0 bg-zinc-950/50 rounded-sm rounded-bl-2xl p-4 pr-4 flex flex-col gap-4 overflow-y-auto">
			<form onsubmit={(e) => e.preventDefault()} class="flex flex-col gap-4">
				<div class="flex flex-col gap-1">
					<label for="quickshare-name" class="text-xs text-zinc-400">Device name</label>
					<input id="quickshare-name" bind:value={config.name} maxlength="64" required class="w-full text-zinc-200 text-xl outline-none bg-transparent" />
				</div>

				<div class="flex flex-col gap-1">
					<label for="quickshare-port" class="text-xs text-zinc-400">Listen port</label>
					<input id="quickshare-port" bind:value={config.port} type="number" min="1" max="65535" required class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 text-xs focus:outline-none focus:border-white/25" />
				</div>

				<div class="flex flex-col gap-1">
					<span class="text-xs text-zinc-400">Device visibility</span>
					<Dropdown bind:selected={config.availability} options={availabilityOptions} placeholder="Choose visibility" containerClass="max-h-56" />
				</div>

				<div class="flex flex-col gap-1">
					<label for="quickshare-path" class="text-xs text-zinc-400">Save received files to</label>
					<div class="relative flex items-center gap-2">
						<input
							id="quickshare-path"
							bind:value={pathDraft}
							onfocus={() => (pathFocused = true)}
							onblur={() => setTimeout(() => (pathFocused = false), 120)}
							onkeydown={handlePathKeydown}
							autocomplete="off"
							spellcheck="false"
							placeholder="~/Downloads/Quickshare"
							class="min-w-0 grow px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 text-xs focus:outline-none focus:border-white/25" />
						<Button variant="default" size="md" onclick={() => (showPathPicker = true)} class="rounded-xl shrink-0">Browse</Button>
						{#if pathFocused && pathSuggestions.length}
							<div class="absolute z-40 left-0 right-0 top-full mt-1 p-1 bg-zinc-950/95 backdrop-blur-md border border-white/10 rounded-xl shadow-2xl max-h-56 overflow-y-auto">
								{#each pathSuggestions as suggestion, index (suggestion.fullPath)}
									<Button
										variant="raw"
										size="none"
										onmouseenter={() => (pathSuggestionIndex = index)}
										onmousedown={(event) => {
											event.preventDefault();
											pathDraft = `${suggestion.fullPath.replace(/\/$/, "")}/`;
											pathFocused = false;
										}}
										class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs flex items-center justify-between gap-2 cursor-pointer {index === pathSuggestionIndex ? 'bg-white/10 text-white' : 'text-zinc-300 hover:bg-white/5'}">
										<span class="truncate">{suggestion.name}/</span>
										<span class="text-xs text-zinc-500 truncate">{suggestion.fullPath}</span>
									</Button>
								{/each}
							</div>
						{/if}
					</div>
					{#if pathSuggestionError}
						<span class="text-xs text-amber-300/80">Folder suggestions unavailable for this path.</span>
					{/if}
				</div>
			</form>

			<div class="mt-auto border-t border-white/5 pt-3 flex flex-col gap-1.5 text-xs">
				<div class="flex items-center justify-between">
					<span class="text-zinc-500">Status</span>
					<span class={saving ? "text-zinc-300" : status.running ? "text-emerald-400" : "text-zinc-500"}>
						{saving ? "Saving…" : status.running ? "Listening" : loading ? "Starting…" : "Off"}
					</span>
				</div>
				{#if status.address}
					<div class="flex items-center justify-between gap-2">
						<span class="text-zinc-500">Address</span>
						<span class="text-xs text-zinc-300">{status.address.ip}:{status.address.port}</span>
					</div>
				{/if}
				<div class="flex items-center justify-between gap-2">
					<span class="text-zinc-500 shrink-0">Folder</span>
					<span class="text-xs text-zinc-400 truncate" title={config.path}>{config.path || "—"}</span>
				</div>
			</div>
		</aside>

		<section class="relative grow bg-zinc-950/50 rounded-sm rounded-br-2xl flex flex-col min-w-0 overflow-hidden">
			<div use:hoverScroll pr="4" class="grow min-h-0 overflow-y-auto p-4 flex flex-col gap-5">
				{#if status.pending.length}
					<div class="flex flex-col gap-2">
						{#each status.pending as request (request.id)}
							<div class="rounded-xl bg-white/5 border border-white/10 p-3.5 flex flex-col gap-3">
								<div class="flex items-center justify-between gap-3">
									<div class="min-w-0 flex items-baseline gap-2">
										<span class="text-sm text-zinc-100 font-medium truncate">{request.sender || "Nearby device"}</span>
										<span class="text-xs text-zinc-500 shrink-0">
											{request.files.length + request.texts.length} · {formatBytes(request.totalBytes)}
										</span>
									</div>
									<span class="shrink-0 px-2.5 py-0.5 rounded-full bg-white/10 text-xs text-zinc-100 font-medium tabular-nums">
										PIN {request.pin || "----"}
									</span>
								</div>

								<div class="flex flex-col gap-1">
									{#each request.files as file (file.payloadId)}
										<div class="px-2.5 py-1.5 rounded-lg bg-zinc-950/50 flex items-center justify-between gap-3 text-xs">
											<span class="text-zinc-200 truncate">{file.name}</span>
											<span class="shrink-0 text-xs text-zinc-500">{formatBytes(file.size)}</span>
										</div>
									{/each}
									{#each request.texts as text (text.payloadId)}
										<div class="px-2.5 py-1.5 rounded-lg bg-zinc-950/50 flex items-center justify-between gap-3 text-xs">
											<span class="text-zinc-200 truncate">{text.title || "Text snippet"}</span>
											<span class="shrink-0 text-xs text-zinc-500">{formatBytes(text.size)}</span>
										</div>
									{/each}
								</div>

								<div class="flex items-center justify-end gap-1.5">
									<Button variant="default" size="sm" disabled={busyRequestId !== null} onclick={() => decide(request, "decline")} class="rounded-xl">Decline</Button>
									<Button variant="primary" size="sm" disabled={busyRequestId !== null} onclick={() => decide(request, "accept")} class="rounded-xl">Accept</Button>
								</div>
							</div>
						{/each}
					</div>
				{/if}

				<div class="flex flex-col gap-2">
					<span class="text-xs text-zinc-400">History</span>

					{#if !status.transfers.length}
						<p class="text-xs text-zinc-500">
							{status.running ? "No transfers yet." : "Visibility is off."}
						</p>
					{:else}
						<div class="flex flex-col gap-1">
							{#each status.transfers as transfer (transfer.id)}
								<div class="rounded-sm first:rounded-t-2xl last:rounded-b-2xl bg-white/3 px-3 py-2.5 flex flex-col gap-2">
									<div class="flex items-baseline justify-between gap-3 text-xs">
										<div class="min-w-0 flex items-baseline gap-2">
											<span class="text-zinc-200 truncate">{transfer.sender}</span>
											<span class="text-xs {transfer.status === 'failed' ? 'text-red-400' : 'text-zinc-500'}">
												{transfer.status === "receiving" ? `${transferPercent(transfer)}%` : transfer.status === "completed" ? `${transfer.savedFiles.length} saved` : transfer.status}
											</span>
										</div>
										<span class="shrink-0 text-xs text-zinc-500">
											{formatDate(transfer.completedAt || transfer.startedAt)}
										</span>
									</div>

									{#if transfer.status === "receiving"}
										<span class="text-xs text-zinc-500">
											{formatBytes(transfer.receivedBytes)}{transfer.totalBytes > 0 ? ` / ${formatBytes(transfer.totalBytes)}` : ""} · {formatMbps(transfer.speedMbps)}
										</span>

										<Progress progress={transferPercent(transfer)} max={100} speed={40} />
									{:else if transfer.status === "completed"}
										<div class="flex flex-col gap-1.5">
											{#each transfer.savedFiles as file (file.path)}
												<div class="flex items-center justify-between gap-2 text-xs">
													<div class="flex items-center gap-2 min-w-0">
														{#if isImage(file.name)}
															<img src={fileUrl(file.path)} alt={file.name} class="size-8 rounded-lg object-cover bg-white/5 shrink-0" />
														{/if}
														<span class="truncate text-zinc-300">{file.name}</span>
													</div>
													<span class="shrink-0 text-xs text-zinc-500">{formatBytes(file.size)}</span>
												</div>
											{/each}
										</div>
									{:else if transfer.error}
										<p class="text-xs text-red-400">{transfer.error}</p>
									{/if}
								</div>
							{/each}
						</div>
					{/if}
				</div>
			</div>
		</section>
	</div>
</main>

{#if showPathPicker}
	<DirPicker
		title="Select Quick Share folder"
		subtitle="Choose where received files are saved."
		value={pathDraft || config.path}
		confirmLabel="Use folder"
		onSelect={(chosen) => (pathDraft = chosen)}
		onClose={() => (showPathPicker = false)} />
{/if}
