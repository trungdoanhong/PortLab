// Palette search: accent-insensitive (Vietnamese typed without diacritics matches),
// multi-word, prefix > substring > fuzzy subsequence. Pure + unit-tested.

export function normalize(s: string): string {
  return s
    .normalize("NFD")
    .replace(/\p{M}+/gu, "")
    .replace(/đ/g, "d")
    .replace(/Đ/g, "D")
    .toLowerCase()
    .replace(/\s+/g, " ")
    .trim();
}

export interface Searchable {
  title: string;
  group?: string;
  keywords?: string[];
}

function isSubsequence(needle: string, hay: string): boolean {
  let i = 0;
  for (let j = 0; j < hay.length && i < needle.length; j++) if (hay[j] === needle[i]) i++;
  return i === needle.length;
}

function tokenScore(tok: string, title: string, words: string[], keywords: string[], group: string): number {
  if (title.startsWith(tok)) return 10;
  if (words.some((w) => w.startsWith(tok))) return 8;
  if (title.includes(tok)) return 6;
  if (keywords.some((k) => k.startsWith(tok))) return 5;
  if (keywords.some((k) => k.includes(tok))) return 4;
  if (group.includes(tok)) return 2;
  if (tok.length >= 2 && isSubsequence(tok, title.replace(/ /g, ""))) return 1;
  return 0;
}

/** 0 = no match; higher is better. An empty query matches everything with score 1. */
export function scoreCommand(query: string, item: Searchable): number {
  const q = normalize(query);
  if (!q) return 1;
  const title = normalize(item.title);
  const words = title.split(/[\s:·/,.()-]+/).filter(Boolean);
  const keywords = (item.keywords ?? []).map(normalize);
  const group = normalize(item.group ?? "");
  let total = 0;
  for (const tok of q.split(" ")) {
    const s = tokenScore(tok, title, words, keywords, group);
    if (s === 0) return 0;
    total += s;
  }
  // Exact title wins; shorter titles slightly preferred.
  if (title === q) total += 20;
  return total + 1 / (1 + title.length / 40);
}

export function filterAndRank<T extends Searchable>(items: T[], query: string): T[] {
  if (!normalize(query)) return items;
  return items
    .map((item, i) => ({ item, i, s: scoreCommand(query, item) }))
    .filter((x) => x.s > 0)
    .sort((a, b) => b.s - a.s || a.i - b.i)
    .map((x) => x.item);
}
