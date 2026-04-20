/** Cart utility — shared between server and client. */
export function getCartTotal(items: { price: number; qty: number }[]) {
  return items.reduce((sum, item) => sum + item.price * item.qty, 0);
}
