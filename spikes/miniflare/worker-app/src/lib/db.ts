/** Simulated database utility shared by route handlers. */
export interface Record {
  id: number;
  name: string;
}

export function getUsers(): Record[] {
  return [
    { id: 1, name: "Alice" },
    { id: 2, name: "Bob" },
    { id: 3, name: "Charlie" },
  ];
}

export function getOrders(): { id: number; userId: number; item: string }[] {
  return [
    { id: 101, userId: 1, item: "Widget" },
    { id: 102, userId: 2, item: "Gadget" },
    { id: 103, userId: 1, item: "Sprocket" },
  ];
}
