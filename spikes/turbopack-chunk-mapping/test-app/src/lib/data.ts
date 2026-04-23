/** Server-side data module — should appear only in server chunk sourcemaps. */
export interface Item {
  id: number;
  name: string;
  price: number;
  createdAt: Date;
}

export function getItems(): Item[] {
  return [
    { id: 1, name: "Widget", price: 999, createdAt: new Date("2025-01-01") },
    { id: 2, name: "Gadget", price: 1499, createdAt: new Date("2025-02-15") },
    { id: 3, name: "Doohickey", price: 2999, createdAt: new Date("2025-03-20") },
  ];
}
