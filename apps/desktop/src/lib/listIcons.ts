import {
  Archive,
  Bell,
  BookOpen,
  Briefcase,
  Bug,
  Building2,
  Calendar,
  Camera,
  Car,
  ChartColumn,
  ClipboardList,
  Code,
  CreditCard,
  DollarSign,
  Dumbbell,
  Factory,
  FileText,
  Flag,
  Folder,
  Gamepad2,
  Gift,
  Globe,
  GraduationCap,
  Hammer,
  Heart,
  House,
  KeyRound,
  Landmark,
  Lightbulb,
  Mail,
  MapPin,
  Megaphone,
  Music,
  Newspaper,
  Package,
  PawPrint,
  Phone,
  Plane,
  Receipt,
  Rocket,
  Scale,
  Server,
  Shield,
  ShoppingCart,
  Star,
  Stethoscope,
  Ticket,
  Truck,
  User,
  Users,
  Utensils,
  Wrench,
  type LucideIcon,
} from "lucide-react";
import type { ListInfo, ListKey, SidebarLayout } from "./sidebar";

// The icon a folder, smart folder or Auto-Label's list has in place of its
// own: one of the icons below, saved as "icon:truck", or an emoji, saved as
// "emoji:📦". Only type imports besides the icons, so Node can test it.

export interface IconChoice {
  id: string;
  name: string;
  Icon: LucideIcon;
  /** Other words the picker's search finds it by. */
  keywords: string;
}

const icon = (id: string, name: string, Icon: LucideIcon, keywords: string): IconChoice => ({ id, name, Icon, keywords });

/** The icon picker's icons, in its order. A saved list refers to one by `id`, so an id can't change. */
export const LIST_ICONS: IconChoice[] = [
  icon("folder", "Folder", Folder, "directory plain"),
  icon("briefcase", "Briefcase", Briefcase, "work job business office"),
  icon("receipt", "Receipt", Receipt, "invoice bill purchase expense order"),
  icon("truck", "Truck", Truck, "delivery shipping freight logistics"),
  icon("package", "Package", Package, "box parcel order delivery shipping"),
  icon("factory", "Factory", Factory, "manufacturing plant production industry"),
  icon("wrench", "Wrench", Wrench, "tools repair maintenance service"),
  icon("hammer", "Hammer", Hammer, "tools build construction project"),
  icon("users", "People", Users, "team group customers clients contacts family"),
  icon("user", "Person", User, "contact personal client me"),
  icon("building", "Building", Building2, "office company property real estate"),
  icon("home", "Home", House, "house family household"),
  icon("plane", "Plane", Plane, "travel trip flight airport vacation"),
  icon("map-pin", "Place", MapPin, "location travel address map"),
  icon("car", "Car", Car, "vehicle auto driving"),
  icon("ticket", "Ticket", Ticket, "event concert support booking"),
  icon("dollar", "Money", DollarSign, "dollar finance payment sales price"),
  icon("credit-card", "Credit Card", CreditCard, "payment bank subscription billing"),
  icon("bank", "Bank", Landmark, "finance tax government institution"),
  icon("shopping-cart", "Shopping Cart", ShoppingCart, "store purchase buy orders"),
  icon("chart", "Chart", ChartColumn, "report statistics analytics sales"),
  icon("file-text", "Document", FileText, "file paper contract report"),
  icon("clipboard", "Clipboard", ClipboardList, "list tasks checklist quotes to do"),
  icon("scale", "Scale", Scale, "legal law contract justice"),
  icon("calendar", "Calendar", Calendar, "date meeting event schedule"),
  icon("mail", "Mail", Mail, "email envelope letter"),
  icon("phone", "Phone", Phone, "call contact"),
  icon("newspaper", "Newspaper", Newspaper, "news newsletter reading"),
  icon("megaphone", "Megaphone", Megaphone, "marketing announcement promotion ads"),
  icon("bell", "Bell", Bell, "alert notification reminder"),
  icon("star", "Star", Star, "favorite important"),
  icon("heart", "Heart", Heart, "love favorite health"),
  icon("flag", "Flag", Flag, "important follow up"),
  icon("graduation-cap", "Graduation Cap", GraduationCap, "school education university course"),
  icon("book", "Book", BookOpen, "reading manual study"),
  icon("lightbulb", "Light Bulb", Lightbulb, "idea inspiration"),
  icon("code", "Code", Code, "software development programming"),
  icon("bug", "Bug", Bug, "software issue error"),
  icon("server", "Server", Server, "hosting it computer infrastructure"),
  icon("globe", "Globe", Globe, "web website internet world domain"),
  icon("shield", "Shield", Shield, "security insurance protection"),
  icon("key", "Key", KeyRound, "password login access account"),
  icon("health", "Stethoscope", Stethoscope, "health doctor medical"),
  icon("food", "Food", Utensils, "restaurant dinner recipes lunch"),
  icon("gift", "Gift", Gift, "present birthday offers"),
  icon("camera", "Camera", Camera, "photo pictures"),
  icon("music", "Music", Music, "audio songs"),
  icon("gamepad", "Game", Gamepad2, "gaming play controller"),
  icon("fitness", "Dumbbell", Dumbbell, "gym sport fitness"),
  icon("pet", "Paw", PawPrint, "pet dog cat vet animal"),
  icon("rocket", "Rocket", Rocket, "launch startup project"),
  icon("archive", "Archive", Archive, "old box storage"),
];

const BY_ID = new Map(LIST_ICONS.map((c) => [c.id, c]));

/** A few emoji to start from; any other can be typed or pasted. */
export const EMOJI_CHOICES: { emoji: string; name: string }[] = [
  { emoji: "📦", name: "Package" },
  { emoji: "🚚", name: "Truck" },
  { emoji: "🏭", name: "Factory" },
  { emoji: "🧾", name: "Receipt" },
  { emoji: "💰", name: "Money" },
  { emoji: "💼", name: "Briefcase" },
  { emoji: "🏠", name: "House" },
  { emoji: "✈️", name: "Airplane" },
  { emoji: "🛒", name: "Shopping Cart" },
  { emoji: "📅", name: "Calendar" },
  { emoji: "📈", name: "Chart" },
  { emoji: "🔥", name: "Fire" },
  { emoji: "⭐", name: "Star" },
  { emoji: "❤️", name: "Heart" },
  { emoji: "🎓", name: "Graduation Cap" },
  { emoji: "🎉", name: "Party" },
];

/** What the picker's search finds: every word typed is in the name or keywords. */
export function searchIcons(query: string): IconChoice[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return LIST_ICONS.filter((c) => {
    const text = `${c.name} ${c.keywords}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
}

/** Longer than any real emoji, families and flags included: a letter can carry endless marks. */
const EMOJI_MAX = 32;

/**
 * The emoji that typed or pasted text starts with, whole: a flag, a family or a skin tone is several
 * characters. `undefined` if it starts with anything else.
 */
export function firstEmoji(text: string): string | undefined {
  const [first] = new Intl.Segmenter(undefined, { granularity: "grapheme" }).segment(text.trim());
  const emoji = first?.segment;
  if (!emoji || emoji.length > EMOJI_MAX) return undefined;
  // A pictograph, two letters that make a flag, or a digit in a keycap.
  if (!/^(\p{Extended_Pictographic}|\p{Regional_Indicator}{2}|[0-9#*]\uFE0F?\u20E3)/u.test(emoji)) return undefined;
  // "❤" and the like draw as plain text unless asked to be an emoji.
  return /^\P{Emoji_Presentation}$/u.test(emoji) ? `${emoji}\uFE0F` : emoji;
}

export const iconValue = (id: string) => `icon:${id}`;
export const emojiValue = (emoji: string) => `emoji:${emoji}`;

/** A saved icon that can be drawn. */
export function isListIcon(value: unknown): value is string {
  if (typeof value !== "string") return false;
  if (value.startsWith("icon:")) return BY_ID.has(value.slice(5));
  return value.startsWith("emoji:") && firstEmoji(value.slice(6)) === value.slice(6);
}

/** Folders, smart folders and Auto-Labels' lists can have an icon; the shared lists keep their own. */
export const canHaveIcon = (key: ListKey) => /^(folder:\d+|smart:.+|auto:.+)$/.test(key);

export type SavedIcons = SidebarLayout["icons"];

/** The saved icons, without any this version can't draw. */
export function loadIcons(saved: unknown): SavedIcons {
  if (!saved || typeof saved !== "object") return {};
  return Object.fromEntries(Object.entries(saved).filter(([key, value]) => canHaveIcon(key as ListKey) && isListIcon(value)));
}

/** How to draw a list's icon: the emoji if there is one, else `Icon` in `color`. */
export interface ListLook {
  Icon: LucideIcon;
  emoji?: string;
  color?: string;
  /** The user picked the icon, so it needs no letters to tell it from other folders. */
  chosen: boolean;
}

/** A list's icon: the user's, or the one `info` (`listInfo`) gives it. Draw it with `ListIcon`. */
export function listIcon(
  key: ListKey,
  layout: Pick<SidebarLayout, "icons" | "colors">,
  info: Pick<ListInfo, "Icon" | "color">,
): ListLook {
  const color = layout.colors[key] ?? info.color;
  const saved = layout.icons[key];
  if (isListIcon(saved)) {
    if (saved.startsWith("emoji:")) return { Icon: info.Icon, emoji: saved.slice(6), color, chosen: true };
    return { Icon: BY_ID.get(saved.slice(5))!.Icon, color, chosen: true };
  }
  return { Icon: info.Icon, color, chosen: false };
}

/**
 * One or two letters that stand for a folder's name on the narrow sidebar: "Purchase Orders" is PO, "Finance" Fi.
 */
export function folderInitials(name: string): string {
  const words = name.match(/[\p{L}\p{N}][\p{L}\p{N}\p{M}'’]*/gu) ?? [];
  const letters = words.length > 1 ? words.slice(0, 2).map((w) => [...w][0].toUpperCase()) : [...(words[0] ?? "")].slice(0, 2);
  return letters.map((c, i) => (i === 0 ? c.toUpperCase() : c)).join("");
}
