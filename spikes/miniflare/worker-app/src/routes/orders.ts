import { getOrders } from "../lib/db";

export function handleOrders(): Response {
  const orders = getOrders();
  return Response.json({ orders });
}
