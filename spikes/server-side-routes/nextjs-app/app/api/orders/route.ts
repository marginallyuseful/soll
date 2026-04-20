import { query } from "../../../lib/db";

/** API route — imports server-only db. */
export async function GET() {
  const orders = await query("SELECT * FROM orders");
  return Response.json(orders);
}
