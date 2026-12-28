/** Files the assistant can't open (src-tauri's `read_attachment`), by extension: it isn't offered on them. */
const UNREADABLE =
  /^(dwg|dxf|step|stp|igs|iges|stl|sldprt|sldasm|slddrw|ipt|iam|x_t|heic|heif|avif|svgz|psd|ai|eps|mp4|mov|avi|mkv|webm|mp3|wav|m4a|aac|flac|7z|rar|gz|tar|tgz|doc|dot|ppt|pps|msg|xlsb|rtf|pages|numbers|key|exe|msi|dll|p7s|p7m)$/;

/** Whether the assistant may be able to read a file: one it doesn't know is worth a try. */
export function readable(name: string): boolean {
  const ext = name.includes(".") ? name.split(".").pop()!.toLowerCase() : "";
  return !UNREADABLE.test(ext);
}

/** What "Ask AI" on an attachment asks the assistant. */
export function fileQuestion(name: string): string {
  return `What's in "${name}"?`;
}
