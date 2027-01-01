<script>
	import { onMount } from "svelte";
	import { PUBLIC_APP_HOST, isTauri, tauriInvoke, tauriListen } from "#lib/utils/api.js";
	import { isVideoFile } from "#lib/utils/media.js";
	import { getRawFileUrl, isSupportedImage, isAudioFile, getAudioCoverUrl, formatSize } from "#lib/utils/files.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js"; 
	import icons from "#lib/icons";
	import Progress from "#lib/components/Progress.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";

	let { fileContext = [], directory = "/", onClose = () => {}, onError = () => {} } = $props();

	let config = $state({
		name: "",
		port: 45678,
		path: "",
		availability: "nobody",
		listenUntil: null,
	});
	let nameDraft = $state("");
	let lastSavedName = "";

	let status = $state({ running: false, address: null });
	let peers = $state([]);
	let scanning = $state(false);
	let selectedPeerKey = $state("");
	let sending = $state(false);
	let currentJob = $state(null);
	let localError = $state("");
	let brokenCovers = $state({});
	let closingAfterComplete = false;

	const peerKey = (p) => `${p.host}:${p.port}`;

	function splitDirAndName(fullPath = "") {
		const normalized = String(fullPath).replace(/\\/g, "/");
		const idx = normalized.lastIndexOf("/");
		if (idx < 0) return { dir: directory, name: normalized };
		const dir = idx === 0 ? "/" : normalized.slice(0, idx);
		return { dir, name: normalized.slice(idx + 1) };
	}

	const normalizedFiles = $derived.by(() =>
		(Array.isArray(fileContext) ? fileContext : []).map((entry) => {
			if (typeof entry === "string") {
				const { dir, name } = splitDirAndName(entry);
				return { path: entry, name, size: null, item: { name, path: entry, isDirectory: false, dir } };
			}
			const filePath = entry?.path ?? entry?.fullPath ?? "";
			const { dir, name } = splitDirAndName(filePath || entry?.name || "");
			const item = {
				...entry,
				name: entry?.name || name || "File",
				path: filePath,
				isDirectory: Boolean(entry?.isDirectory),
				dir,
			};
			return {
				path: filePath,
				name: item.name,
				size: typeof entry?.size === "number" ? entry.size : null,
				item,
			};
		}),
	);

	const totalKnownBytes = $derived.by(() => normalizedFiles.reduce((sum, f) => sum + (typeof f.size === "number" ? f.size : 0), 0));

	function fileSrc(file) {
		if (!file?.path) return "";
		return getRawFileUrl(file.item, file.item.dir || directory);
	}

	function setErr(msg) {
		localError = msg;
		onError?.(msg);
	}

	async function commitName() {
		const trimmed = nameDraft.trim();
		if (!trimmed || trimmed === lastSavedName) {
			nameDraft = config.name;
			return;
		}
		config.name = trimmed;
		try {
			let data;
			if (isTauri) {
				data = await tauriInvoke("quickshare_post", { body: { ...config, name: trimmed } });
			} else {
				const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare`, {
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify({ ...config, name: trimmed }),
				});
				data = await res.json().catch(() => ({}));
				if (!res.ok) throw new Error(data.error || "Unable to save device name");
			}
			config = data.data;
			nameDraft = config.name;
			lastSavedName = config.name;
		} catch (err) {
			setErr(err.message);
		}
	}

	async function loadMeta() {
		try {
			if (isTauri) {
				const [cfgData, statusData] = await Promise.all([tauriInvoke("quickshare_get"), tauriInvoke("quickshare_status")]);
				if (cfgData?.data) {
					config = cfgData.data;
					nameDraft = config.name;
					lastSavedName = config.name;
				}
				status = { running: Boolean(statusData?.running), address: statusData?.address ?? null };
				if (statusData?.error) setErr(statusData.error);
				const activeJob = Array.isArray(statusData?.outbound)
					? statusData.outbound.find((j) => ["connecting", "awaiting-accept", "sending"].includes(j.status) && (!normalizedFiles[0]?.path || j.filePath === normalizedFiles[0].path))
					: null;
				if (activeJob && !currentJob) {
					currentJob = activeJob;
					sending = true;
					if (activeJob.target?.host && activeJob.target?.port) {
						selectedPeerKey = `${activeJob.target.host}:${activeJob.target.port}`;
					}
				}
				return;
			}
			const [cfgRes, statusRes] = await Promise.all([fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare`), fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare/status`)]);
			const cfgData = await cfgRes.json().catch(() => ({}));
			if (cfgRes.ok && cfgData.data) {
				config = cfgData.data;
				nameDraft = config.name;
				lastSavedName = config.name;
			}
			const statusData = await statusRes.json().catch(() => ({}));
			if (statusRes.ok) {
				status = { running: Boolean(statusData.running), address: statusData.address ?? null };
			}
		} catch (err) {
			setErr(err.message);
		}
	}

	async function scanPeers() {
		scanning = true;
		localError = "";
		try {
			if (isTauri) {
				const data = await tauriInvoke("quickshare_peers", { timeoutMs: 4000 });
				peers = data.peers || [];
				if (peers.length && !peers.some((p) => peerKey(p) === selectedPeerKey)) {
					selectedPeerKey = peerKey(peers[0]);
				}
				return;
			}
			const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare/peers?timeoutMs=4000`);
			const data = await res.json().catch(() => ({}));
			if (!res.ok) throw new Error(data.error || "Failed to scan nearby devices");
			peers = data.peers || [];
			if (peers.length && !peers.some((p) => peerKey(p) === selectedPeerKey)) {
				selectedPeerKey = peerKey(peers[0]);
			}
		} catch (err) {
			setErr(err.message);
		} finally {
			scanning = false;
		}
	}

	async function sendToPeer(peer) {
		const targetFile = normalizedFiles[0];
		if (!targetFile?.path) return setErr("No file selected to share.");
		if (!peer?.host || !peer?.port) return setErr("Choose a reachable device.");

		selectedPeerKey = peerKey(peer);
		sending = true;
		closingAfterComplete = false;
		localError = "";

		try {
			let data;
			if (isTauri) {
				data = await tauriInvoke("quickshare_send", { body: { filePath: targetFile.path, host: peer.host, port: peer.port } });
			} else {
				const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/quickshare/send`, {
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify({ filePath: targetFile.path, host: peer.host, port: peer.port }),
				});
				data = await res.json().catch(() => ({}));
				if (!res.ok) throw new Error(data.error || "Failed to start transfer");
			}
			currentJob = { ...data.job, targetName: peer.name || peer.host };
		} catch (err) {
			sending = false;
			setErr(err.message);
		}
	}

	function progressPct(job) {
		if (!job?.totalBytes) return 0;
		return Math.min(100, Math.round((job.sentBytes / job.totalBytes) * 100));
	}

	onMount(() => {
		loadMeta();
		scanPeers();
		const onUpdate = (ev) => {
			try {
				const payload = JSON.parse(ev.data);
				if (payload.type === "service") {
					status.running = payload.running;
					status.address = payload.running ? { ip: payload.ip, port: payload.port } : null;
				} else if (payload.type === "send-update" && payload.job) {
					const incoming = payload.job;
					if (currentJob && incoming.id !== currentJob.id) return;

					const alreadyDone = currentJob?.status === "completed" || closingAfterComplete || (currentJob?.totalBytes > 0 && currentJob.sentBytes >= currentJob.totalBytes);

					if ((incoming.status === "failed" || incoming.status === "disconnected") && alreadyDone) {
						if (!closingAfterComplete) {
							closingAfterComplete = true;
							sending = false;
							localError = "";
							const merged = { ...currentJob, ...incoming, status: "completed" };
							currentJob = merged;
							showAlert(`Sent ${merged.fileName || "file"} via Quick Share`);
							setTimeout(() => onClose?.(), 350);
						}
						return;
					}

					const merged = { ...currentJob, ...incoming };
					currentJob = merged;

					if (incoming.status === "completed") {
						sending = false;
						localError = "";
						if (!closingAfterComplete) {
							closingAfterComplete = true;
							showAlert(`Sent ${merged.fileName || "file"} via Quick Share`);
							setTimeout(() => onClose?.(), 350);
						}
					} else if (incoming.status === "failed") {
						sending = false;
						setErr(incoming.error || "Transfer failed");
					}
				}
			} catch {}
		};

		if (isTauri) {
			let unlisten;
			let active = true;
			tauriListen("quickshare-event", (ev) => {
				onUpdate({ data: JSON.stringify(ev.payload) });
			}).then((fn) => {
				if (active) unlisten = fn;
				else fn();
			});
			return () => {
				active = false;
				unlisten?.();
			};
		}
		const es = new EventSource(`${PUBLIC_APP_HOST}/api/v1/quickshare/events`);
		es.addEventListener("update", onUpdate);
		return () => {
			es.removeEventListener("update", onUpdate);
			es.close();
		};
	});

	let audioEls = $state({});
	let audioState = $state({});

	function toggleAudio(key) {
		const el = audioEls[key];
		if (!el) return;
		if (el.paused) el.play().catch(() => {});
		else el.pause();
	}

	function formatTime(sec = 0) {
		if (!Number.isFinite(sec)) return "0:00";
		const m = Math.floor(sec / 60);
		const s = Math.floor(sec % 60);
		return `${m}:${String(s).padStart(2, "0")}`;
	}
</script>

<Modal size="xl" z="z-50" class="backdrop-blur-xl" positioned="absolute" ariaLabel="Quick Share" {onClose} headerClass="px-6 pt-5 pb-4">
	{#snippet header()}
		<div class="min-w-0 flex-1 flex flex-col">
			<label for="qs-share-device-name" class="text-xs text-zinc-400">Device name</label>
			<input
				id="qs-share-device-name"
				bind:value={nameDraft}
				maxlength="64"
				onblur={commitName}
				onkeydown={(e) => {
					if (e.key === "Enter") {
						e.preventDefault();
						e.currentTarget.blur();
					}
					if (e.key === "Escape") {
						nameDraft = config.name;
						e.currentTarget.blur();
					}
				}}
				class="w-full text-xl font-medium text-zinc-100 bg-transparent border-0 outline-none focus:outline-none focus:ring-0 p-0" />
		</div>
	{/snippet}

	{#snippet headerActions()}
		<Button variant="icon" size="icon-lg" onclick={scanPeers} disabled={scanning || sending} title="Rescan nearby devices">
			{@html icons.get("rotateLeft", "size-4")}
		</Button>
	{/snippet}

	
	<div class="px-6 pb-6 grid grid-cols-1 md:grid-cols-12 gap-6 min-h-[260px]">
			
			<div class="md:col-span-5 flex flex-col justify-between gap-4">
				<div class="flex flex-col gap-3">
					<div class="text-xs text-zinc-300 font-medium">
						Sharing {normalizedFiles.length}
						{normalizedFiles.length === 1 ? "file" : "files"}
						{#if totalKnownBytes > 0}
							<span class="text-zinc-500 font-normal">· {formatSize(totalKnownBytes)}</span>
						{/if}
					</div>

					<div class="flex flex-col gap-2 max-h-44 overflow-y-auto pr-0.5">
						{#each normalizedFiles as file (file.path || file.name)}
							{#if file.path && isSupportedImage(file.item)}
								<div class="rounded-2xl overflow-hidden border border-white/5 relative">
									<img src={fileSrc(file)} alt={file.name} loading="lazy" class="w-full h-28 object-cover bg-black/40" />
									<div class="absolute w-full bottom-0 p-1">
										<div class="px-3 py-1.5 flex items-center justify-between gap-2 text-xs bg-black/50 border border-white/5 backdrop-blur-xl rounded-full">
											<span class="truncate text-zinc-200">{file.name}</span>
											{#if typeof file.size === "number"}
												<span class="text-[11px] text-zinc-400 shrink-0">{formatSize(file.size)}</span>
											{/if}
										</div>
									</div>
								</div>
							{:else if file.path && isVideoFile(file.item)}
								<div class="rounded-2xl overflow-hidden border border-white/5 relative">
									<video src={fileSrc(file)} muted preload="metadata" playsinline class="w-full h-28 object-cover bg-black/40">
										<track kind="captions" />
									</video>
									<div class="absolute w-full bottom-0 p-1">
										<div class="px-3 py-1.5 flex items-center justify-between gap-2 text-xs bg-black/50 border border-white/5 backdrop-blur-xl rounded-full">
											<span class="truncate text-zinc-200">{file.name}</span>
											{#if typeof file.size === "number"}
												<span class="text-[11px] text-zinc-400 shrink-0">{formatSize(file.size)}</span>
											{/if}
										</div>
									</div>
								</div>
							{:else if file.path && isAudioFile(file.item)}
								<div class="rounded-2xl overflow-hidden border border-white/5 relative bg-black/40">
									{#if !brokenCovers[file.path]}
										<img src={getAudioCoverUrl(file.item, file.item.dir || directory)} alt={file.name} onerror={() => (brokenCovers = { ...brokenCovers, [file.path]: true })} class="w-full h-48 object-cover" />
									{:else}
										<div class="w-full h-28 flex items-center justify-center text-zinc-400">
											{@html icons.get("music", "size-8")}
										</div>
									{/if}

									<audio
										bind:this={audioEls[file.path]}
										src={fileSrc(file)}
										preload="metadata"
										onloadedmetadata={(e) => {
											const el = e.currentTarget;
											audioState[file.path] = { ...(audioState[file.path] || {}), duration: el.duration };
										}}
										ontimeupdate={(e) => {
											const el = e.currentTarget;
											audioState[file.path] = { ...(audioState[file.path] || {}), currentTime: el.currentTime, duration: el.duration };
										}}
										onplay={() => (audioState[file.path] = { ...(audioState[file.path] || {}), playing: true })}
										onpause={() => (audioState[file.path] = { ...(audioState[file.path] || {}), playing: false })}
										onended={() => (audioState[file.path] = { ...(audioState[file.path] || {}), playing: false })}></audio>

									<div class="absolute w-full bottom-0 p-1 flex flex-col gap-1">
										<div class="px-2.5 py-2 flex items-center gap-2 text-[11px] bg-black/50 border border-white/5 backdrop-blur-xl rounded-full">
											<Button variant="raw" size="none" onclick={() => toggleAudio(file.path)} class="text-zinc-100 hover:text-white shrink-0 cursor-pointer">
												{@html icons.get(audioState[file.path]?.playing ? "pause" : "play", "size-4 fill-current")}
											</Button>

											<div class="relative flex-1 h-1.5 rounded-full bg-white/15 overflow-hidden">
												<div class="h-full rounded-full bg-white/90" style:width={`${audioState[file.path]?.duration ? Math.min(100, (audioState[file.path].currentTime / audioState[file.path].duration) * 100) : 0}%`}></div>
												<input
													type="range"
													min="0"
													max={audioState[file.path]?.duration || 0}
													value={audioState[file.path]?.currentTime || 0}
													oninput={(e) => {
														const el = audioEls[file.path];
														if (el) el.currentTime = Number(e.currentTarget.value);
													}}
													class="absolute inset-0 w-full h-full opacity-0 cursor-pointer" />
											</div>

											<span class="text-zinc-300 tabular-nums shrink-0">
												{formatTime(audioState[file.path]?.currentTime)} / {formatTime(audioState[file.path]?.duration)}
											</span>
										</div>

										<div class="px-3 py-1.5 flex items-center justify-between gap-2 text-xs bg-black/50 border border-white/5 backdrop-blur-xl rounded-full">
											<span class="truncate text-zinc-200">{file.name}</span>
											{#if typeof file.size === "number"}
												<span class="text-[11px] text-zinc-400 shrink-0">{formatSize(file.size)}</span>
											{/if}
										</div>
									</div>
								</div>
							{:else}
								<div title={file.path} class="rounded-2xl overflow-hidden border border-white/5 relative bg-black/40 h-28 flex items-center justify-center">
									<span class="text-zinc-400">
										{@html icons.get("textFile", "size-8")}
									</span>
									<div class="absolute w-full bottom-0 p-1">
										<div class="px-3 py-1.5 flex items-center justify-between gap-2 text-xs bg-black/50 border border-white/5 backdrop-blur-xl rounded-full">
											<span class="truncate text-zinc-200">{file.name}</span>
											{#if typeof file.size === "number"}
												<span class="text-[11px] text-zinc-400 shrink-0">{formatSize(file.size)}</span>
											{/if}
										</div>
									</div>
								</div>
							{/if}
						{/each}
					</div>

					{#if localError}
						<p class="text-xs text-red-400">{localError}</p>
					{:else}
						<p class="text-xs leading-relaxed text-zinc-400">Make sure both devices are unlocked, on the same network, and have Quick Share visible.</p>
					{/if}
				</div>

				<div class="pt-1">
					<Button variant="pill" size="none" onclick={onClose} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
				</div>
			</div>

			
			<div class="md:col-span-7 flex flex-col gap-3">
				<div class="flex items-center justify-between">
					<span class="text-xs text-zinc-300 font-medium">Nearby devices</span>
					<span class="text-[11px] text-zinc-500">
						{scanning ? "Scanning…" : status.address ? `${status.address.ip}:${status.address.port}` : `:${config.port}`}
					</span>
				</div>

				{#if peers.length === 0}
					<div class="flex-1 rounded-2xl bg-white/5 shadow flex items-center justify-center p-6 text-xs text-zinc-400">
						{scanning ? "Looking for nearby devices…" : "No nearby devices found."}
					</div>
				{:else}
					<div class="flex flex-col gap-2 max-h-64 overflow-y-auto pr-1">
						{#each peers as peer (peerKey(peer))}
							{@const isActivePeer = selectedPeerKey === peerKey(peer) && currentJob}
							<div
								role="button"
								tabindex={sending || !normalizedFiles.length ? -1 : 0}
								aria-disabled={sending || !normalizedFiles.length}
								onclick={() => !(sending || !normalizedFiles.length) && sendToPeer(peer)}
								onkeydown={(e) => {
									if ((e.key === "Enter" || e.key === " ") && !(sending || !normalizedFiles.length)) {
										e.preventDefault();
										sendToPeer(peer);
									}
								}}
								class="w-full px-3 py-2.5 rounded-2xl flex flex-col gap-2 text-left transition-colors {sending || !normalizedFiles.length ? 'opacity-60 cursor-not-allowed' : 'cursor-pointer'} {selectedPeerKey === peerKey(peer) ? 'bg-white/5' : 'bg-white/5 hover:bg-white/10'}">
								<div class="flex items-center justify-between gap-3">
									<div class="flex items-center gap-3.5 min-w-0">
										<div class="size-10 rounded-full bg-white/5 text-zinc-300 flex items-center justify-center shrink-0 text-sm font-medium">
											{(peer.name || peer.host).slice(0, 1).toUpperCase()}
										</div>
										<div class="min-w-0 flex-1">
											<div class="text-sm text-zinc-100 truncate">{peer.name || peer.host}</div>
										</div>
									</div>

									{#if isActivePeer && currentJob?.pin}
										<span class="px-2.5 py-1 rounded-full bg-white/10 border border-white/10 text-xs font-medium text-white tabular-nums shrink-0">PIN: {currentJob.pin}</span>
									{:else if isActivePeer && currentJob?.status === "completed"}
										<span class="px-2.5 py-1 rounded-full bg-emerald-500/15 text-emerald-300 text-xs font-medium shrink-0">Sent</span>
									{/if}
								</div>

								{#if isActivePeer}
									<div class="w-full">
										<Progress progress={progressPct(currentJob)} max={100} />
									</div>
								{/if}
							</div>
						{/each}
					</div>
				{/if}
			</div>
		</div>
</Modal>
