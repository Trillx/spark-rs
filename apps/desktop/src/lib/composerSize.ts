// The floating composer's size, dragged from its top and left edges (its
// bottom-right corner stays put). It's kept on this machine like the theme.

const STORAGE_KEY = "spark-rs:composer-size";

export const COMPOSER_DEFAULT = { width: 560, height: 540 };
/** Any smaller and the toolbar or its menus wouldn't fit. */
export const COMPOSER_MIN = { width: 520, height: 360 };

/** What was dragged; a side that never was follows the default. */
export interface ComposerSize {
  width?: number;
  height?: number;
}

export type ComposerEdge = "top" | "left" | "corner";

/** Where a drag starts: the size on screen, which a small window keeps under the saved one. */
interface Box {
  width: number;
  height: number;
}

export function loadComposerSize(): ComposerSize {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "{}");
    const side = (key: "width" | "height") =>
      Number.isFinite(saved?.[key]) ? { [key]: Math.max(COMPOSER_MIN[key], saved[key]) } : {};
    return { ...side("width"), ...side("height") };
  } catch {
    return {};
  }
}

export function saveComposerSize(size: ComposerSize) {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(size));
}

/**
 * The size after dragging `edge` by (dx, dy): left and up make it bigger, up to `max`. The side
 * that isn't dragged keeps what was saved, even if the window has no room for it now.
 */
export function dragComposer(
  size: ComposerSize,
  edge: ComposerEdge,
  start: Box,
  max: Box,
  dx: number,
  dy: number,
): ComposerSize {
  const fit = (key: "width" | "height", value: number) =>
    Math.round(Math.max(COMPOSER_MIN[key], Math.min(max[key], value)));
  return {
    ...size,
    ...(edge !== "top" && dx !== 0 && { width: fit("width", start.width - dx) }),
    ...(edge !== "left" && dy !== 0 && { height: fit("height", start.height - dy) }),
  };
}

/** Double-clicking an edge puts its side back to the default. */
export function resetComposer(size: ComposerSize, edge: ComposerEdge): ComposerSize {
  if (edge === "corner") return {};
  return edge === "top" ? { width: size.width } : { height: size.height };
}
