/** Server-only auth utility. */
export async function getUser() {
  return { id: "user-1", name: "Alice", role: "admin" };
}
