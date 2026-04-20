import type { LoaderFunctionArgs } from "@remix-run/node";
import { json } from "@remix-run/node";
import { useLoaderData } from "@remix-run/react";
import { query } from "../lib/db.server";

export async function loader({}: LoaderFunctionArgs) {
  const orders = await query("SELECT * FROM orders");
  return json({ orders });
}

export default function Orders() {
  const { orders } = useLoaderData<typeof loader>();
  return (
    <div>
      <h1>Orders</h1>
      <ul>
        {orders.map((o) => (
          <li key={o.id}>{o.name}</li>
        ))}
      </ul>
    </div>
  );
}
