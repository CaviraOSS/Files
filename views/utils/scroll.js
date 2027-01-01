export function hoverScroll(node) {
	node.classList.add("hover-scroll");
	node.classList.remove("overflow-hidden");

	let rafId = null;
	let targetTop = node.scrollTop;
	let currentTop = node.scrollTop;
	let lastTs = 0;

	const stopAnim = () => {
		if (rafId !== null) {
			cancelAnimationFrame(rafId);
			rafId = null;
		}
		lastTs = 0;
	};

	const hasCloserVerticalScroller = (startEl, deltaY) => {
		let el = startEl;
		while (el && el !== node) {
			if (el.scrollHeight > el.clientHeight + 1) {
				const oy = getComputedStyle(el).overflowY;
				if (oy === "auto" || oy === "scroll" || oy === "overlay") {
					const canUp = deltaY < 0 && el.scrollTop > 0;
					const canDown = deltaY > 0 && el.scrollTop + el.clientHeight < el.scrollHeight - 1;
					if (canUp || canDown) return true;
				}
			}
			el = el.parentElement;
		}
		return false;
	};

	const step = (ts) => {
		const dt = lastTs ? Math.min(0.05, Math.max(0.001, (ts - lastTs) / 1000)) : 0.016;
		lastTs = ts;
		const diff = targetTop - currentTop;
		if (Math.abs(diff) < 0.4) {
			node.scrollTop = targetTop;
			currentTop = targetTop;
			stopAnim();
			return;
		}
		const alpha = 1 - Math.exp(-11 * dt);
		currentTop += diff * alpha;
		node.scrollTop = currentTop;
		rafId = requestAnimationFrame(step);
	};

	const onWheel = (e) => {
		if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
		if (Math.abs(e.deltaY) < 1 || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
		if (node.scrollHeight <= node.clientHeight + 1) return;
		if (hasCloserVerticalScroller(e.target, e.deltaY)) return;
		if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;

		let dy = e.deltaY;
		if (e.deltaMode === 1) dy *= 32;
		else if (e.deltaMode === 2) dy *= node.clientHeight * 0.9;

		if (Math.abs(dy) < 16) {
			stopAnim();
			return;
		}

		const max = Math.max(0, node.scrollHeight - node.clientHeight);
		if (rafId === null || Math.abs(node.scrollTop - currentTop) > 4) {
			currentTop = node.scrollTop;
			targetTop = currentTop;
		}
		const next = Math.max(0, Math.min(max, targetTop + dy * 1.1));
		if (next === targetTop && ((dy < 0 && currentTop <= 0.5) || (dy > 0 && currentTop >= max - 0.5))) {
			return;
		}
		e.preventDefault();
		targetTop = next;
		if (rafId === null) {
			lastTs = 0;
			rafId = requestAnimationFrame(step);
		}
	};

	const onInterrupt = () => stopAnim();

	node.addEventListener("wheel", onWheel, { passive: false });
	node.addEventListener("pointerdown", onInterrupt, { passive: true });
	node.addEventListener("touchstart", onInterrupt, { passive: true });

	return {
		destroy() {
			stopAnim();
			node.removeEventListener("wheel", onWheel);
			node.removeEventListener("pointerdown", onInterrupt);
			node.removeEventListener("touchstart", onInterrupt);
		},
	};
}

export function scrollHorizontal(node, options = {}) {
	let DRAG_THRESHOLD = options.dragThreshold ?? 5;

	let rafId = null;
	let targetScrollLeft = node.scrollLeft;

	let pointerId = null;
	let isPointerDown = false;
	let isDragging = false;
	let startX = 0;
	let startScrollLeft = 0;
	let dragEndedAt = 0;

	const clampScroll = (value) => {
		const max = Math.max(0, node.scrollWidth - node.clientWidth);
		return Math.max(0, Math.min(value, max));
	};

	const stopAnimation = () => {
		if (rafId !== null) {
			cancelAnimationFrame(rafId);
			rafId = null;
		}
	};

	const animateTo = (value) => {
		targetScrollLeft = clampScroll(value);

		const step = () => {
			const diff = targetScrollLeft - node.scrollLeft;
			if (Math.abs(diff) < 0.5) {
				node.scrollLeft = targetScrollLeft;
				rafId = null;
				return;
			}
			node.scrollLeft += diff * 0.22;
			rafId = requestAnimationFrame(step);
		};

		if (rafId === null) {
			rafId = requestAnimationFrame(step);
		}
	};

	const onWheel = (e) => {
		const delta = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
		if (!delta || node.scrollWidth <= node.clientWidth) return;

		e.preventDefault();
		if (rafId === null) targetScrollLeft = node.scrollLeft;
		animateTo(targetScrollLeft + delta);
	};

	const onPointerDown = (e) => {
		if (e.button !== 0 || e.pointerType === "touch") return;
		if (node.scrollWidth <= node.clientWidth) return;

		isPointerDown = true;
		isDragging = false;
		pointerId = e.pointerId;
		startX = e.clientX;
		startScrollLeft = node.scrollLeft;

		stopAnimation();
		targetScrollLeft = startScrollLeft;

		window.addEventListener("pointermove", onPointerMove);
		window.addEventListener("pointerup", finishPointer);
		window.addEventListener("pointercancel", finishPointer);
	};

	const onPointerMove = (e) => {
		if (!isPointerDown || e.pointerId !== pointerId) return;

		const dx = e.clientX - startX;
		if (!isDragging) {
			if (Math.abs(dx) < DRAG_THRESHOLD) return;
			isDragging = true;
			node.style.cursor = "grabbing";
			node.style.userSelect = "none";
		}

		const next = clampScroll(startScrollLeft - dx);
		node.scrollLeft = next;
		targetScrollLeft = next;
	};

	const finishPointer = (e) => {
		if (!isPointerDown || e.pointerId !== pointerId) return;

		const wasDragging = isDragging;
		isPointerDown = false;
		isDragging = false;
		pointerId = null;
		node.style.cursor = "";
		node.style.userSelect = "";

		window.removeEventListener("pointermove", onPointerMove);
		window.removeEventListener("pointerup", finishPointer);
		window.removeEventListener("pointercancel", finishPointer);

		if (wasDragging) {
			dragEndedAt = performance.now();
		}
	};

	const onClickCapture = (e) => {
		if (performance.now() - dragEndedAt > 250) return;
		e.preventDefault();
		e.stopPropagation();
		e.stopImmediatePropagation();
	};

	node.addEventListener("wheel", onWheel, { passive: false });
	node.addEventListener("pointerdown", onPointerDown);
	node.addEventListener("click", onClickCapture, true);

	return {
		update(nextOptions = {}) {
			DRAG_THRESHOLD = nextOptions.dragThreshold ?? 5;
		},
		destroy() {
			stopAnimation();
			window.removeEventListener("pointermove", onPointerMove);
			window.removeEventListener("pointerup", finishPointer);
			window.removeEventListener("pointercancel", finishPointer);
			node.removeEventListener("wheel", onWheel);
			node.removeEventListener("pointerdown", onPointerDown);
			node.removeEventListener("click", onClickCapture, true);
		},
	};
}

export default { hoverScroll, scrollHorizontal };