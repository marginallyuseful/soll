import { getConnectionPool } from "./connection.server";

/** Server-only DB module. */
export async function query(sql: string) {
  const pool = getConnectionPool();
  console.log(`Querying ${pool.database}: ${sql}`);
  return [{ id: 1, name: "test" }];
}
