import { NextResponse } from "next/server";
import { getItems } from "@/lib/data";
import { formatPrice } from "@/lib/format";

/** API route — server-only, uses both shared modules. */
export async function GET() {
  const items = getItems().map((item) => ({
    ...item,
    formattedPrice: formatPrice(item.price),
  }));
  return NextResponse.json(items);
}
