import { getItems } from "@/lib/data";
import { formatDate } from "@/lib/format";
import { ItemCard } from "@/components/ItemCard";

/** Server Component page — imports both server data and client component. */
export default function HomePage() {
  const items = getItems();
  return (
    <main>
      <h1>Items ({formatDate(new Date())})</h1>
      {items.map((item) => (
        <ItemCard key={item.id} name={item.name} price={item.price} />
      ))}
    </main>
  );
}
