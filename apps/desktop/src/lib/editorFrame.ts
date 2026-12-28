import { copiedPictures } from "./clipboard";
import { escapeHtml } from "./richText";
import { IS_LINUX } from "./shortcuts";

/**
 * The sandbox of a frame the user writes in (an email's body, a signature). Nothing in its HTML
 * runs: the frame's CSP allows no scripts, and on Windows the sandbox doesn't either. WebKitGTK,
 * the web view on Linux, holds back this side's listeners too in a frame without `allow-scripts`,
 * and with them everything that's typed, so there it's the CSP that keeps scripts out.
 */
export const EDITOR_SANDBOX = IS_LINUX ? "allow-same-origin allow-scripts" : "allow-same-origin";

/** A paste that's pictures, for the editor to put in itself. */
export interface PastedPictures {
  files: Promise<File[]>;
  /** What goes in if there turn out to be none: a picture off a web page, by its address. */
  html: string;
}

/**
 * The pictures being pasted in an editor's frame (`view`), or null when it's something else, which
 * goes in on its own. WebKitGTK leaves a copied picture out of the paste, and would put in one that
 * shows only while the app runs, but it hands the picture over when the frame asks for it.
 */
export function pastedPictures(data: DataTransfer, view: Window): PastedPictures | null {
  const files = [...data.files].filter((f) => f.type.startsWith("image/"));
  if (files.length) return { files: Promise.resolve(files), html: "" };
  if (!IS_LINUX || data.getData("text/plain")) return null;
  // A browser's Copy Image brings the picture's HTML too. More HTML than that, like a
  // spreadsheet's cells, can come with a picture of itself: it's pasted as what it is.
  const html = data.getData("text/html");
  const img = html ? lonePicture(html) : null;
  const src = img?.getAttribute("src") ?? "";
  if (html ? !img || /^data:/i.test(src) : data.types.length > 0) return null;
  const link = /^https?:/i.test(src) ? `<img src="${escapeHtml(src)}" alt="${escapeHtml(img!.alt)}">` : "";
  const read = view.navigator.clipboard.read().then(copiedPictures);
  return {
    files: read.catch(() => {
      if (link) return [];
      throw new Error("Couldn't read the picture.");
    }),
    html: link,
  };
}

/** The one picture some HTML is, with nothing else in it. */
function lonePicture(html: string): HTMLImageElement | null {
  // A parsed document is inert: nothing in it loads or runs.
  const { body } = new DOMParser().parseFromString(html, "text/html");
  const pictures = body.querySelectorAll("img");
  return pictures.length === 1 && !body.textContent?.trim() ? pictures[0] : null;
}
