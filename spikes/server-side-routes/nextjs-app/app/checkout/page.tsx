import { query } from "../../lib/db";
import { getCartTotal } from "../../lib/cart";

/** Server Component — imports server-only db + shared cart utility. */
export default async function CheckoutPage() {
  const items = await query("SELECT * FROM cart_items");
  const total = getCartTotal([{ price: 10, qty: 2 }]);
  return (
    <div>
      <h1>Checkout</h1>
      <p>Items: {items.length}</p>
      <p>Total: {total}</p>
    </div>
  );
}
