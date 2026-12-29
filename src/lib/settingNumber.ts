export function settingNumber(text: string, previous: number, min = 0, max = 4294967295) {
  const value = Number(text);
  if (!text.trim() || !Number.isFinite(value)) return previous;
  return Math.min(max, Math.max(min, Math.trunc(value)));
}
