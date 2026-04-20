import { getUser } from "../../lib/auth";

/** Layout for checkout — imports server-only auth. */
export default async function CheckoutLayout({
  children,
}: {
  children: React.ReactNode;
}) {
  const user = await getUser();
  return (
    <div>
      <nav>User: {user.name}</nav>
      {children}
    </div>
  );
}
