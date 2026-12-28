/** The pictures among what's on the clipboard, one for each item that is one. */
export async function copiedPictures(items: Pick<ClipboardItem, "types" | "getType">[]): Promise<File[]> {
  const pictures = items.map(async (item) => {
    const type = item.types.find((t) => t.startsWith("image/"));
    return type ? [new File([await item.getType(type)], "", { type })] : [];
  });
  return (await Promise.all(pictures)).flat();
}
