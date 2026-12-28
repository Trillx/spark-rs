import { folderInitials, type ListLook } from "../lib/listIcons";

/** The system's color emoji before Inter's or a terminal theme's plain ones. */
export const EMOJI_FONT = '"Segoe UI Emoji", "Apple Color Emoji", "Noto Color Emoji", sans-serif';

/** A list's icon as `listIcon` says: an emoji as it is, any other in the list's color. */
export default function ListIcon({
  look,
  size = 18,
  name,
}: {
  look: ListLook;
  size?: number;
  /** Puts the name's first letters on the icon's corner, unless the user picked the icon. */
  name?: string;
}) {
  const { Icon, emoji, color } = look;
  if (emoji) {
    return (
      <span
        aria-hidden
        className="grid shrink-0 place-items-center leading-none"
        style={{ width: size, height: size, fontSize: size - 3, fontFamily: EMOJI_FONT }}
      >
        {emoji}
      </span>
    );
  }
  const style = color ? { color } : undefined;
  const letters = name && !look.chosen ? folderInitials(name) : "";
  if (!letters) return <Icon size={size} className="shrink-0" style={style} />;
  return (
    <span className="relative grid place-items-center" style={style}>
      <Icon size={size} />
      <span
        aria-hidden
        className="absolute -bottom-1.5 -right-1.5 rounded bg-neutral px-[3px] text-[9px] font-bold leading-[11px]"
      >
        {letters}
      </span>
    </span>
  );
}
