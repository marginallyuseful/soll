/** Simulated database utility shared by route handlers. */
export interface Order {
  id: number;
  userId: number;
  item: string;
}

export function getOrders(): Order[] {
  return [
    { id: 101, userId: 1, item: "Widget" },
    { id: 102, userId: 2, item: "Gadget" },
    { id: 103, userId: 1, item: "Sprocket" },
  ];
}
