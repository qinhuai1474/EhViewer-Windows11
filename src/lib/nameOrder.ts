const collator = new Intl.Collator("zh-CN", { numeric: true, sensitivity: "accent" });

// Only sort a copy. Search history and marker IDs share the original recency order.
export function byName(names: readonly string[]): string[] {
  return [...names].sort(collator.compare);
}
