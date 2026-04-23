"use client";

import { useState } from "react";
import { formatPrice } from "@/lib/format";

/** Client component — should appear in client chunk sourcemaps. */
export function ItemCard({ name, price }: { name: string; price: number }) {
  const [expanded, setExpanded] = useState(false);
  return (
    <div onClick={() => setExpanded(!expanded)}>
      <h3>{name}</h3>
      <p>{formatPrice(price)}</p>
      {expanded && <p>Details for {name}</p>}
    </div>
  );
}
