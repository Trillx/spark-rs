import type { Attach } from "../assistant";

/** Files the assistant can't open (src-tauri's `read_attachment`), by extension: it isn't offered on them. */
const UNREADABLE =
  /^(dwg|dxf|step|stp|igs|iges|stl|sldprt|sldasm|slddrw|ipt|iam|x_t|heic|heif|avif|svgz|psd|ai|eps|mp4|mov|avi|mkv|webm|mp3|wav|m4a|aac|flac|7z|rar|gz|tar|tgz|doc|dot|ppt|pps|msg|xlsb|rtf|pages|numbers|key|exe|msi|dll|p7s|p7m)$/;

/** Whether the assistant may be able to read a file: one it doesn't know is worth a try. */
export function readable(name: string): boolean {
  const ext = name.includes(".") ? name.split(".").pop()!.toLowerCase() : "";
  return !UNREADABLE.test(ext);
}

/** Files with one question, and the biggest: what the app takes (src-tauri's `attached.rs`). */
const MAX_AT_ONCE = 10;
export const MAX_BYTES = 40 * 1024 * 1024;

/** Whether they're the same file; a pasted one is only itself. */
function same(a: Attach, b: Attach): boolean {
  if (a.kind === "file" && b.kind === "file") return a.path === b.path;
  if (a.kind === "email" && b.kind === "email") return a.email === b.email && a.index === b.index;
  return a === b;
}

/** The files in the chat box with `more` added, less any the assistant can't read, and `problem`: why those were left out. */
export function addFiles(files: Attach[], more: Attach[]): { files: Attach[]; problem: string | null } {
  const all = [...files];
  let problem: string | null = null;
  for (const file of more) {
    if (all.some((f) => same(f, file))) continue;
    const why = !readable(file.name)
      ? `The assistant can't read ${file.name}: it's not a kind of file it knows.`
      : file.size > MAX_BYTES
        ? `${file.name} is over 40 MB, the most the assistant reads.`
        : all.length >= MAX_AT_ONCE
          ? `Attach up to ${MAX_AT_ONCE} files at a time.`
          : null;
    if (why) problem ??= why;
    else all.push(file);
  }
  return { files: all, problem };
}

/** What to call a file off the clipboard: a copied picture has no name of its own, just "image.png". */
export function pastedName(name: string, type: string): string {
  if (name && !/^image\.\w+$/.test(name)) return name;
  const ext = /^image\/(\w+)/.exec(type)?.[1] ?? "";
  return ext ? `Pasted picture.${ext.replace("jpeg", "jpg")}` : name || "Pasted file";
}

/** The pictures among what's on the clipboard, one for each item that is one. */
export async function copiedPictures(items: Pick<ClipboardItem, "types" | "getType">[]): Promise<File[]> {
  const pictures = items.map(async (item) => {
    const type = item.types.find((t) => t.startsWith("image/"));
    return type ? [new File([await item.getType(type)], "", { type })] : [];
  });
  return (await Promise.all(pictures)).flat();
}
