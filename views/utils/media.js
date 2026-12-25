const VIDEO_EXTENSIONS = new Set([
	"3gp",
	"avi",
	"m4v",
	"mkv",
	"mov",
	"mp4",
	"mpeg",
	"mpg",
	"ogv",
	"webm",
]);

export function isVideoFile(item) {
	if (!item || item.isDirectory) return false;
	const mime = (item.mime || item.mimeType || "").toLowerCase();
	if (mime.startsWith("video/")) return true;
	if (mime) return false;
	const extension = (item.extension || item.name?.split(".").pop() || "").toLowerCase().replace(/^\./, "");
	return VIDEO_EXTENSIONS.has(extension);
}
