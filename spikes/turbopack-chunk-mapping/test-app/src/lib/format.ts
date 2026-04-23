/** Shared utility — should appear in sourcemaps for chunks that use it. */
export function formatPrice(cents: number): string {
  return `$${(cents / 100).toFixed(2)}`;
}

export function formatDate(date: Date): string {
  return date.toISOString().split("T")[0];
}
