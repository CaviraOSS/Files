import { isTauri } from "#lib/utils/api";

export function hoverScroll(node) {
	if (isTauri) return;

	const hasOverflow = () => node.scrollHeight > node.clientHeight;
	const isTouchDevice = () => window.matchMedia("(pointer: coarse)").matches;

	let isHovered = false;

	const apply = () => {
		const overflowing = hasOverflow();
		const touch = isTouchDevice();
		const active = overflowing && (hoveredOrTouch(touch));
		if (overflowing) {
			node.classList.contains("scrollbar-gutter-stable") || node.classList.add("scrollbar-gutter-stable");
		}
		node.classList.toggle("overflow-hidden", !active);
		node.classList.toggle("overflow-y-auto", active);

		//const p = parseInt(node.getAttribute("pr")) || 2;
		//const needsPaddingShift = !touch /* && overflowing */ && !active;

		/* node.classList.toggle("pr-" + p, needsPaddingShift);
		node.classList.toggle("pr-" + Math.max(p - 2, 0), !needsPaddingShift); */
	};

	const hoveredOrTouch = (touch) => touch || isHovered;

	const onEnter = (e) => {
		if (e.pointerType === "touch") return;
		isHovered = true;
		apply();
	};

	const onLeave = (e) => {
		if (e.pointerType === "touch") return;
		isHovered = false;
		apply();
	};

	const observer = new ResizeObserver(apply);
	observer.observe(node);
	if (node.firstElementChild) {
		observer.observe(node.firstElementChild);
	}

	const pointerMedia = window.matchMedia("(pointer: coarse)");
	pointerMedia.addEventListener("change", apply);

	apply();
	node.addEventListener("pointerenter", onEnter);
	node.addEventListener("pointerleave", onLeave);

	return {
		destroy() {
			observer.disconnect();
			pointerMedia.removeEventListener("change", apply);
			node.removeEventListener("pointerenter", onEnter);
			node.removeEventListener("pointerleave", onLeave);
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